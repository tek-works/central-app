//! Which Central this build talks to.
//!
//! Never a setting and never an argument from the webview: whoever chooses the
//! base chooses where the bearer token is sent.

use std::sync::OnceLock;

use url::{Host, Url};

pub const DEFAULT_BASE: &str = "https://central.tekworks.net";

static RESOLVED: OnceLock<String> = OnceLock::new();

/// The base of this process, resolved once: an origin without a trailing slash.
pub fn api_base() -> &'static str {
    RESOLVED.get_or_init(|| {
        let debug = cfg!(debug_assertions);
        // The run-time environment is consulted in debug builds only.
        let runtime = debug
            .then(|| std::env::var("TEKWORKS_API_BASE").ok())
            .flatten();

        resolve(option_env!("TEKWORKS_API_BASE"), runtime.as_deref(), debug)
    })
}

/// Run-time value (debug only), else build-time value, else the default. A value
/// that does not validate is skipped and logged.
pub fn resolve(built: Option<&str>, runtime: Option<&str>, debug: bool) -> String {
    let runtime = runtime.filter(|_| debug);

    for (source, value) in [("run-time", runtime), ("build-time", built)] {
        let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            continue;
        };

        match normalise(raw, debug) {
            Ok(base) => return base,
            Err(why) => tracing::error!("{source} TEKWORKS_API_BASE ignored: {why}"),
        }
    }

    DEFAULT_BASE.to_string()
}

/// `https` anywhere; `http` only in a debug build or for loopback. Origin only.
pub fn normalise(raw: &str, debug: bool) -> Result<String, &'static str> {
    let url = Url::parse(raw.trim()).map_err(|_| "not a URL")?;
    let host = url.host().ok_or("no host")?;

    match url.scheme() {
        "https" => {}
        "http" if debug || is_loopback(&host) => {}
        "http" => return Err("http is only allowed for loopback"),
        _ => return Err("not http(s)"),
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err("credentials in the URL");
    }

    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err("a base is a scheme, host and port only");
    }

    Ok(url.origin().ascii_serialization())
}

fn is_loopback(host: &Host<&str>) -> bool {
    match host {
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
        Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
    }
}

/// `None` for the default base, else a tag that keeps another base's stored
/// session apart, so a dev server is never sent the production refresh token.
pub fn scope(base: &str) -> Option<String> {
    (base != DEFAULT_BASE).then(|| {
        base.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_needs_debug_or_loopback() {
        assert!(normalise("https://central.example.com/", false).is_ok());
        assert_eq!(
            normalise("http://localhost:3000", false).unwrap(),
            "http://localhost:3000"
        );
        assert!(normalise("http://127.0.0.1:3000", false).is_ok());
        assert!(normalise("http://[::1]:3000", false).is_ok());
        assert!(normalise("http://192.168.1.5:3000", false).is_err());
        assert!(normalise("http://192.168.1.5:3000", true).is_ok());

        for bad in [
            "ftp://x.example",
            "https://u:p@x.example",
            "https://x.example/path",
            "https://x.example/?a=1",
            "nonsense",
        ] {
            assert!(normalise(bad, true).is_err(), "{bad}");
        }
    }

    #[test]
    fn runtime_wins_only_in_debug() {
        let built = Some("https://built.example");
        let run = Some("https://run.example");

        assert_eq!(resolve(built, run, true), "https://run.example");
        assert_eq!(resolve(built, run, false), "https://built.example");
        assert_eq!(resolve(Some(""), None, false), DEFAULT_BASE);
        assert_eq!(
            resolve(Some("http://evil.example"), None, false),
            DEFAULT_BASE
        );
    }

    #[test]
    fn only_other_bases_are_scoped() {
        assert_eq!(scope(DEFAULT_BASE), None);
        assert_eq!(
            scope("http://localhost:3000").unwrap(),
            "http---localhost-3000"
        );
    }
}
