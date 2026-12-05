//! Protocol 1: newline-delimited JSON over a Unix socket or a named pipe. The
//! engine is a separate program, so what it sends is bounded and checked.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

use crate::error::{AppError, AppResult};

pub const MAX_LINE: usize = 4 * 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq)]
pub struct EngineEvent {
    pub name: String,
    pub data: Value,
}

type Reply = AppResult<Value>;
/// `None` once the connection is gone: nothing more can be asked.
type Pending = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Reply>>>>>;

pub fn unavailable() -> AppError {
    AppError::new("engine_unavailable", "The tool's engine is not running.")
}

static CONNECTIONS: AtomicU64 = AtomicU64::new(1);

struct Inner {
    id: u64,
    writer: tokio::sync::Mutex<Box<dyn AsyncWrite + Send + Unpin>>,
    pending: Pending,
    next: AtomicU64,
    reader: tokio::task::AbortHandle,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.reader.abort();
        lock(&self.pending).take();
    }
}

#[derive(Clone)]
pub struct Client(Arc<Inner>);

fn lock(pending: &Pending) -> MutexGuard<'_, Option<HashMap<u64, oneshot::Sender<Reply>>>> {
    pending.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Deserialize)]
struct Incoming {
    id: Option<u64>,
    ok: Option<bool>,
    result: Option<Value>,
    error: Option<Failure>,
    event: Option<String>,
    data: Option<Value>,
}

#[derive(Deserialize)]
struct Failure {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

/// Method and event names: `word(.word){0,3}`, at most 64 characters.
pub fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.split('.').count() <= 4
        && name.split('.').all(|part| {
            part.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
                && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

/// An engine's error as a tool is given it.
fn failure(f: Option<Failure>) -> AppError {
    let (code, message) = f.map_or_else(Default::default, |f| (f.code, f.message));
    let code_ok = !code.is_empty()
        && code.len() <= 64
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
    let message: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(500)
        .collect();

    AppError::new(
        if code_ok {
            code
        } else {
            "internal".to_string()
        },
        if message.is_empty() {
            "The engine refused the request.".to_string()
        } else {
            message
        },
    )
}

/// Hand one line on. `false`: nobody is listening any more.
async fn deliver(line: &[u8], pending: &Pending, events: &mpsc::Sender<EngineEvent>) -> bool {
    let Ok(message) = serde_json::from_slice::<Incoming>(line) else {
        tracing::warn!("an engine sent a line that is not protocol");
        return true;
    };

    if let Some(name) = message.event {
        if !valid_name(&name) {
            return true;
        }
        let event = EngineEvent {
            name,
            data: message.data.unwrap_or(Value::Null),
        };
        return events.send(event).await.is_ok();
    }

    let waiting = message
        .id
        .and_then(|id| lock(pending).as_mut().and_then(|p| p.remove(&id)));
    if let Some(waiting) = waiting {
        let reply = if message.ok == Some(true) {
            Ok(message.result.unwrap_or(Value::Null))
        } else {
            Err(failure(message.error))
        };
        let _ = waiting.send(reply);
    }

    true
}

async fn read_loop(
    mut from: impl AsyncRead + Unpin,
    pending: Pending,
    events: mpsc::Sender<EngineEvent>,
) {
    let mut buffer = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];

    'read: loop {
        let n = match from.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        // Only what is new can hold a line end.
        let mut scanned = buffer.len();
        buffer.extend_from_slice(&chunk[..n]);
        let mut start = 0;
        while let Some(at) = buffer[scanned..].iter().position(|&b| b == b'\n') {
            let end = scanned + at;
            if end - start > MAX_LINE {
                break 'read;
            }
            if !deliver(&buffer[start..end], &pending, &events).await {
                break 'read;
            }
            start = end + 1;
            scanned = start;
        }
        buffer.drain(..start);
        if buffer.len() > MAX_LINE {
            tracing::warn!("an engine sent a line over 4 MiB; disconnected");
            break;
        }
    }

    // Everyone waiting learns the engine is gone.
    lock(&pending).take();
}

#[cfg(unix)]
async fn open(endpoint: &str) -> std::io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(endpoint).await
}

/// The pipe, once its owner is known to be this user or SYSTEM. Opened with
/// identification-level impersonation (Tokio's default), so that a stranger's
/// server cannot act as us meanwhile.
#[cfg(windows)]
async fn open(endpoint: &str) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use std::os::windows::io::AsRawHandle;

    let pipe = connect_pipe(endpoint).await?;
    if let Err(e) = super::pipe_owner::verify_owner(pipe.as_raw_handle()) {
        tracing::warn!("refused the pipe {endpoint}: {e}");
        return Err(e);
    }

    Ok(pipe)
}

#[cfg(windows)]
async fn connect_pipe(
    endpoint: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;

    // ERROR_PIPE_BUSY: every instance is taken for a moment.
    for _ in 0..20 {
        match ClientOptions::new().open(endpoint) {
            Err(e) if e.raw_os_error() == Some(231) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            done => return done,
        }
    }

    ClientOptions::new().open(endpoint)
}

impl Client {
    /// Connect, without saying `hello` yet. Events arrive on the receiver,
    /// which closes when the connection does.
    pub async fn connect(endpoint: &str) -> std::io::Result<(Self, mpsc::Receiver<EngineEvent>)> {
        #[cfg(any(unix, windows))]
        {
            Ok(Self::over(open(endpoint).await?))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = endpoint;
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }

    pub fn over(
        stream: impl AsyncRead + AsyncWrite + Send + 'static,
    ) -> (Self, mpsc::Receiver<EngineEvent>) {
        let (read, write) = tokio::io::split(stream);
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let (events, received) = mpsc::channel(1024);
        let reader = tokio::spawn(read_loop(read, pending.clone(), events)).abort_handle();

        (
            Self(Arc::new(Inner {
                id: CONNECTIONS.fetch_add(1, Ordering::Relaxed),
                writer: tokio::sync::Mutex::new(Box::new(write)),
                pending,
                next: AtomicU64::new(1),
                reader,
            })),
            received,
        )
    }

    /// Differs for every connection.
    pub fn id(&self) -> u64 {
        self.0.id
    }

    pub async fn call(&self, method: &str, params: Value, timeout: Duration) -> AppResult<Value> {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let mut line =
            serde_json::to_vec(&json!({ "id": id, "method": method, "params": params }))?;
        if line.len() >= MAX_LINE {
            return Err(AppError::new("limit", "The request is too large."));
        }
        line.push(b'\n');

        let (send, receive) = oneshot::channel();
        lock(&self.0.pending)
            .as_mut()
            .ok_or_else(unavailable)?
            .insert(id, send);
        // Forget the request however this ends.
        let _forget = Forget(&self.0.pending, id);

        let written = tokio::time::timeout(WRITE_TIMEOUT, async {
            let mut writer = self.0.writer.lock().await;
            writer.write_all(&line).await?;
            writer.flush().await
        })
        .await;
        if !matches!(written, Ok(Ok(()))) {
            // Half a line may be on the wire: this connection is finished.
            self.0.reader.abort();
            lock(&self.0.pending).take();
            return Err(unavailable());
        }

        match tokio::time::timeout(timeout, receive).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => Err(unavailable()),
            Err(_) => Err(AppError::new(
                "timeout",
                "The engine did not answer in time.",
            )),
        }
    }

    /// The first request of every connection.
    pub async fn hello(&self, token: &str) -> AppResult<String> {
        let result = self
            .call(
                "hello",
                json!({ "token": token, "protocol": 1 }),
                Duration::from_secs(10),
            )
            .await?;
        if result["protocol"] != 1 {
            return Err(AppError::new(
                "incompatible",
                "The engine speaks another protocol version.",
            ));
        }

        Ok(result["version"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(64)
            .collect())
    }
}

struct Forget<'a>(&'a Pending, u64);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        if let Some(pending) = lock(self.0).as_mut() {
            pending.remove(&self.1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader};

    #[test]
    fn names() {
        for good in ["a", "status", "monitors.runNow", "a.b.c.d", "alert.changed"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            "A",
            "a.",
            ".a",
            "a..b",
            "a.b.c.d.e",
            "a_b",
            "a-b",
            "1a",
            &"a".repeat(65),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn replies_find_their_request_in_any_order_and_events_pass() {
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        let (client, mut events) = Client::over(ours);
        let server = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(theirs);
            let mut lines = BufReader::new(read).lines();
            let mut ids = Vec::new();
            for _ in 0..2 {
                let line = lines.next_line().await.unwrap().unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                ids.push(request["id"].clone());
            }
            let out = format!(
                "garbage\n{{\"event\":\"tick\",\"data\":1}}\n\
                 {{\"id\":{},\"ok\":false,\"error\":{{\"code\":\"limit\",\"message\":\"no\\u0007\"}}}}\n\
                 {{\"id\":{},\"ok\":true,\"result\":\"first\"}}\n",
                ids[1], ids[0]
            );
            write.write_all(out.as_bytes()).await.unwrap();
            (lines, write)
        });
        let wait = Duration::from_secs(5);
        let (a, b) = tokio::join!(
            client.call("one", Value::Null, wait),
            client.call("two", Value::Null, wait)
        );
        assert_eq!(a.unwrap(), "first");
        let b = b.unwrap_err();
        assert_eq!((b.code.as_str(), b.message.as_str()), ("limit", "no "));
        assert_eq!(events.recv().await.unwrap().name, "tick");

        let held = server.await.unwrap();
        let e = client
            .call("slow", Value::Null, Duration::from_millis(20))
            .await
            .unwrap_err();
        assert_eq!(e.code, "timeout");
        drop(held);
        assert!(events.recv().await.is_none());
        let e = client.call("late", Value::Null, wait).await.unwrap_err();
        assert_eq!(e.code, "engine_unavailable");
    }

    #[tokio::test]
    async fn an_endless_line_ends_the_connection() {
        let (ours, mut theirs) = tokio::io::duplex(64 * 1024);
        let (_client, mut events) = Client::over(ours);
        let writer = tokio::spawn(async move {
            let block = vec![b'x'; 64 * 1024];
            for _ in 0..80 {
                if theirs.write_all(&block).await.is_err() {
                    return true;
                }
            }
            false
        });
        assert!(events.recv().await.is_none());
        drop(_client);
        let _ = writer.await;
    }
}
