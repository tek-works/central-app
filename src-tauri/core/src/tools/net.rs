//! The only way a tool or monitor touches the network.
//!
//! A host is resolved **once**, every answer is checked, and the connection is
//! made to the checked addresses and nothing else. Resolving to check and then
//! connecting by name would be a DNS-rebinding hole: the second answer can
//! differ. The HTTP client is therefore given a resolver that can only return
//! what was checked, no proxy (a proxy would resolve for itself) and no
//! redirects (each hop must be asked for, and checked, separately).

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use url::{Host, Url};

use crate::error::{AppError, AppResult};

pub const MAX_BODY: usize = 256 * 1024;
const MAX_ADDRESSES: usize = 32;
const MAX_URL: usize = 4096;
const MAX_REQUEST_HEADERS: usize = 32;

pub type Lookup<'a> = Pin<Box<dyn Future<Output = std::io::Result<Vec<IpAddr>>> + Send + 'a>>;

/// Name resolution, replaceable in tests.
pub trait Resolver: Send + Sync {
    fn lookup<'a>(&'a self, host: &'a str) -> Lookup<'a>;
}

pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn lookup<'a>(&'a self, host: &'a str) -> Lookup<'a> {
        Box::pin(async move {
            Ok(tokio::net::lookup_host((host, 0))
                .await?
                .map(|a| a.ip())
                .collect())
        })
    }
}

// ------------------------------------------------------------------ Addresses

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Public,
    /// This computer or the local network: needs `net.private`.
    Local,
    /// Never a destination: unspecified, multicast, broadcast and reserved. One
    /// packet to a multicast group reaches every listener on the segment.
    Never,
}

pub fn classify(ip: IpAddr) -> Class {
    match ip {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => classify_v6(v6),
    }
}

fn classify_v4(ip: Ipv4Addr) -> Class {
    let [a, b, c, _] = ip.octets();

    if a == 0 || a >= 224 {
        // 0.0.0.0/8, multicast, reserved and broadcast.
        Class::Never
    } else if ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        // Carrier-grade NAT, also used by VPN overlays.
        || (a == 100 && (64..128).contains(&b))
        // IETF protocol assignments and benchmarking.
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        // Documentation and the old 6to4 relay: not real destinations.
        || ip.is_documentation()
        || (a == 192 && b == 88 && c == 99)
    {
        Class::Local
    } else {
        Class::Public
    }
}

fn embedded(high: u16, low: u16) -> Ipv4Addr {
    let [a, b] = high.to_be_bytes();
    let [c, d] = low.to_be_bytes();
    Ipv4Addr::new(a, b, c, d)
}

fn classify_v6(ip: Ipv6Addr) -> Class {
    let s = ip.segments();

    if ip.is_unspecified() || ip.is_multicast() {
        return Class::Never;
    }
    if ip.is_loopback() {
        return Class::Local;
    }
    // Forms that carry an IPv4 address are judged by it: mapped, the deprecated
    // compatible form, NAT64 and 6to4 would otherwise smuggle in 127.0.0.1.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return classify_v4(v4);
    }
    if s[..6].iter().all(|g| *g == 0) {
        return classify_v4(embedded(s[6], s[7]));
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6].iter().all(|g| *g == 0) {
        return classify_v4(embedded(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return classify_v4(embedded(s[1], s[2]));
    }

    // Only global unicast (2000::/3) is public, minus the special blocks inside
    // it; unique-local, link-local, site-local and the rest fall out here.
    if (s[0] & 0xe000) != 0x2000
        // Teredo and other IETF assignments (2001::/23).
        || (s[0] == 0x2001 && s[1] < 0x200)
        // Documentation.
        || (s[0] == 0x2001 && s[1] == 0xdb8)
        || (s[0] == 0x3fff && s[1] < 0x1000)
    {
        Class::Local
    } else {
        Class::Public
    }
}

fn blocked(host: &str) -> AppError {
    AppError::new(
        "blocked_address",
        format!("{host} leads to an address this tool may not reach."),
    )
}

fn plain_host(host: &str) -> AppResult<()> {
    let ok = !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b));

    ok.then_some(())
        .ok_or_else(|| AppError::invalid("That is not a host name or address."))
}

/// Resolve `host` and return its addresses only if all of them may be reached.
/// A name that answers with both a public and a local address is refused: which
/// one a connection used would be the name's owner's choice.
pub async fn resolve(
    resolver: &dyn Resolver,
    host: &str,
    private: bool,
    timeout: Duration,
) -> AppResult<Vec<IpAddr>> {
    let bare = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    plain_host(bare)?;

    let addresses = match bare.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        // A colon in anything but an address is not a name.
        Err(_) if bare.contains(':') => {
            return Err(AppError::invalid("That is not a host name or address."));
        }
        Err(_) => tokio::time::timeout(timeout, resolver.lookup(bare))
            .await
            .map_err(|_| AppError::network(format!("Looking up {bare} timed out.")))?
            .map_err(|_| AppError::network(format!("Could not resolve {bare}.")))?,
    };

    if addresses.is_empty() {
        return Err(AppError::network(format!("Could not resolve {bare}.")));
    }
    let allowed = |ip: &IpAddr| match classify(*ip) {
        Class::Public => true,
        Class::Local => private,
        Class::Never => false,
    };
    if !addresses.iter().all(allowed) {
        return Err(blocked(bare));
    }

    Ok(addresses.into_iter().take(MAX_ADDRESSES).collect())
}

fn millis(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub fn timeout_of(ms: Option<u64>) -> Duration {
    Duration::from_millis(ms.unwrap_or(10_000).clamp(100, 30_000))
}

// ------------------------------------------------------------------ DNS

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsResult {
    pub addresses: Vec<String>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

/// Errors that are an answer about the target, not about the call.
fn answer(e: AppError) -> AppResult<String> {
    match e.code.as_str() {
        "network" => Ok(e.message),
        _ => Err(e),
    }
}

pub async fn dns(
    resolver: &dyn Resolver,
    host: &str,
    private: bool,
    timeout: Duration,
) -> AppResult<DnsResult> {
    let started = Instant::now();

    match resolve(resolver, host, private, timeout).await {
        Ok(found) => Ok(DnsResult {
            addresses: found.iter().map(ToString::to_string).collect(),
            latency_ms: millis(started),
            error: None,
        }),
        Err(e) => Ok(DnsResult {
            addresses: Vec::new(),
            latency_ms: millis(started),
            error: Some(answer(e)?),
        }),
    }
}

// ------------------------------------------------------------------ TCP

/// What a connection attempt found. The words are part of the tool API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Open,
    Refused,
    Timeout,
    Unreachable,
    Error,
}

pub struct Attempt {
    pub reason: Reason,
    /// For an answer from the host: open or refused.
    pub latency_ms: Option<u64>,
    /// For people.
    pub error: Option<String>,
}

fn reason_of(kind: std::io::ErrorKind) -> Reason {
    use std::io::ErrorKind as Kind;

    match kind {
        Kind::ConnectionRefused => Reason::Refused,
        Kind::TimedOut => Reason::Timeout,
        Kind::HostUnreachable
        | Kind::NetworkUnreachable
        | Kind::NetworkDown
        | Kind::AddrNotAvailable => Reason::Unreachable,
        _ => Reason::Error,
    }
}

/// One connection to an address that was already checked, closed again at once.
/// Nothing is sent. Dropping the future abandons the connect.
pub(super) async fn attempt(address: SocketAddr, timeout: Duration) -> Attempt {
    let started = Instant::now();
    let failed = |reason, error: String, latency_ms| Attempt {
        reason,
        latency_ms,
        error: Some(error),
    };

    match tokio::time::timeout(timeout, TcpStream::connect(address)).await {
        Ok(Ok(stream)) => {
            let latency_ms = Some(millis(started));
            // On this computer, a connect to a port nobody listens on can be
            // given that very port as its own and reach itself.
            if stream.local_addr().ok() == Some(address) {
                let error = std::io::ErrorKind::ConnectionRefused.to_string();
                return failed(Reason::Refused, error, latency_ms);
            }
            Attempt {
                reason: Reason::Open,
                latency_ms,
                error: None,
            }
        }
        Ok(Err(e)) => {
            let reason = reason_of(e.kind());
            let latency_ms = (reason == Reason::Refused).then(|| millis(started));
            failed(reason, e.kind().to_string(), latency_ms)
        }
        Err(_) => failed(Reason::Timeout, "timed out".to_string(), None),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpResult {
    pub open: bool,
    pub reason: Reason,
    pub latency_ms: Option<u64>,
    /// The address connected to; `None` if none was tried.
    pub address: Option<String>,
    pub error: Option<String>,
}

/// Open a connection and close it again; nothing is sent.
pub async fn tcp(
    resolver: &dyn Resolver,
    host: &str,
    port: u16,
    private: bool,
    timeout: Duration,
) -> AppResult<TcpResult> {
    if port == 0 {
        return Err(AppError::invalid("Bad port."));
    }
    let addresses = match resolve(resolver, host, private, timeout).await {
        Ok(a) => a,
        Err(e) => {
            return Ok(TcpResult {
                open: false,
                reason: Reason::Error,
                latency_ms: None,
                address: None,
                error: Some(answer(e)?),
            });
        }
    };

    // The first address of each family, so a dead IPv6 route is not the verdict.
    let mut tries: Vec<IpAddr> = Vec::new();
    for ip in addresses {
        if !tries.iter().any(|t| t.is_ipv4() == ip.is_ipv4()) {
            tries.push(ip);
        }
    }
    let mut result = TcpResult {
        open: false,
        reason: Reason::Error,
        latency_ms: None,
        address: None,
        error: Some("no address".to_string()),
    };

    for ip in tries {
        let found = attempt(SocketAddr::new(ip, port), timeout).await;
        result = TcpResult {
            open: found.reason == Reason::Open,
            reason: found.reason,
            latency_ms: found.latency_ms,
            address: Some(ip.to_string()),
            error: found.error,
        };
        if result.open {
            break;
        }
    }

    Ok(result)
}

// ------------------------------------------------------------------ HTTP

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlsInfo {
    /// SHA-256 of the server's certificate, hex.
    pub certificate_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpResult {
    /// 0 when no response arrived; `error` then says why.
    pub status: u16,
    pub headers: serde_json::Map<String, Value>,
    pub body: String,
    pub truncated: bool,
    pub latency_ms: u64,
    pub tls: Option<TlsInfo>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    pub head: bool,
    pub headers: Vec<(String, String)>,
    pub timeout: Duration,
}

/// Hands out exactly the checked addresses, whatever name is asked.
struct Pinned(Vec<IpAddr>);

impl reqwest::dns::Resolve for Pinned {
    fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let addresses: Vec<SocketAddr> = self.0.iter().map(|ip| SocketAddr::new(*ip, 0)).collect();
        Box::pin(async move { Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs) })
    }
}

pub fn parse_url(raw: &str) -> AppResult<Url> {
    let bad = || AppError::invalid("That is not an http or https address.");
    if raw.len() > MAX_URL {
        return Err(bad());
    }
    let url = Url::parse(raw).map_err(|_| bad())?;
    let ok = matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.port_or_known_default().is_some_and(|p| p != 0)
        && url.username().is_empty()
        && url.password().is_none();

    ok.then_some(url).ok_or_else(bad)
}

fn request_headers(headers: &[(String, String)]) -> AppResult<HeaderMap> {
    if headers.len() > MAX_REQUEST_HEADERS {
        return Err(AppError::invalid("Too many headers."));
    }
    let mut map = HeaderMap::new();

    for (name, value) in headers {
        let bad = || AppError::invalid(format!("The header {name:?} may not be set."));
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| bad())?;
        let n = name.as_str();
        // What routes, frames or hides a request stays the app's business.
        if matches!(
            n,
            "host"
                | "connection"
                | "content-length"
                | "transfer-encoding"
                | "te"
                | "trailer"
                | "upgrade"
                | "keep-alive"
                | "expect"
                | "user-agent"
        ) || n.starts_with("proxy-")
            || value.len() > 2048
        {
            return Err(bad());
        }
        map.append(name, HeaderValue::from_str(value).map_err(|_| bad())?);
    }

    Ok(map)
}

pub async fn http(
    resolver: &dyn Resolver,
    request: &HttpRequest,
    app_version: &str,
    private: bool,
) -> AppResult<HttpResult> {
    let url = parse_url(&request.url)?;
    let headers = request_headers(&request.headers)?;
    let started = Instant::now();
    let failed = |error: String, started: Instant| HttpResult {
        status: 0,
        headers: Default::default(),
        body: String::new(),
        truncated: false,
        latency_ms: millis(started),
        tls: None,
        error: Some(error),
    };
    let host = match url.host() {
        Some(Host::Domain(d)) => d.to_string(),
        Some(Host::Ipv4(ip)) => ip.to_string(),
        Some(Host::Ipv6(ip)) => ip.to_string(),
        None => return Err(AppError::invalid("That address has no host.")),
    };
    let addresses = match resolve(resolver, &host, private, request.timeout).await {
        Ok(a) => a,
        Err(e) => return Ok(failed(answer(e)?, started)),
    };

    // Installs the TLS provider as a side effect.
    crate::api::http_client(app_version)?;
    let client = reqwest::Client::builder()
        .user_agent(format!("TekWorks-App/{app_version} (tool)"))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .dns_resolver(Arc::new(Pinned(addresses)))
        .pool_max_idle_per_host(0)
        .referer(false)
        .tls_info(true)
        .timeout(request.timeout)
        .build()
        .map_err(|e| AppError::internal(format!("http client: {e}")))?;

    let method = if request.head {
        reqwest::Method::HEAD
    } else {
        reqwest::Method::GET
    };
    let latency_from = Instant::now();
    let why = |e: reqwest::Error| {
        if e.is_timeout() {
            "timed out".to_string()
        } else if e.is_connect() {
            "could not connect".to_string()
        } else {
            "the request failed".to_string()
        }
    };
    let mut response = match client
        .request(method, url.clone())
        .headers(headers)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return Ok(failed(why(e), latency_from)),
    };
    let latency_ms = millis(latency_from);

    let tls = (url.scheme() == "https").then(|| TlsInfo {
        certificate_sha256: response
            .extensions()
            .get::<reqwest::tls::TlsInfo>()
            .and_then(|t| t.peer_certificate())
            .map(|der| {
                Sha256::digest(der)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            }),
    });
    let status = response.status().as_u16();
    let mut out = serde_json::Map::new();
    for name in response.headers().keys().take(100) {
        let joined = response
            .headers()
            .get_all(name)
            .iter()
            .map(|v| String::from_utf8_lossy(v.as_bytes()))
            .collect::<Vec<_>>()
            .join(", ");
        out.insert(
            name.as_str().to_string(),
            Value::String(joined.chars().take(4096).collect()),
        );
    }

    let mut body = Vec::new();
    let mut truncated = false;
    let mut error = None;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let room = MAX_BODY - body.len();
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                if chunk.len() > room {
                    truncated = true;
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                error = Some(why(e));
                break;
            }
        }
    }

    Ok(HttpResult {
        status,
        headers: out,
        body: String::from_utf8_lossy(&body).into_owned(),
        truncated,
        latency_ms,
        tls,
        error,
    })
}
