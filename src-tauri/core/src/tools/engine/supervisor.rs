//! One task per running engine: start it, keep a connection, restart it with
//! backoff, stop it.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, watch};

use super::client::{Client, EngineEvent, unavailable};
use super::system::{CaptureState, System};
use super::{Spec, endpoint, ensure_token, prepare_data_dir, read_token, verify};
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Starting,
    Running,
    Stopped,
    Unsupported,
    Failed,
}

/// What an engine can capture, as it reports itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capture {
    pub available: bool,
    pub granted: bool,
    pub detail: String,
}

impl Capture {
    fn from_status(status: &Value) -> Option<Self> {
        let capture = status.get("capture")?;

        Some(Self {
            available: capture.get("available")?.as_bool()?,
            granted: capture.get("granted")?.as_bool()?,
            detail: capture
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(500)
                .collect(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub state: Phase,
    pub version: Option<String>,
    pub error: Option<String>,
    pub capture: Option<Capture>,
}

impl Snapshot {
    pub fn of(state: Phase) -> Self {
        Self {
            state,
            version: None,
            error: None,
            capture: None,
        }
    }
}

#[derive(Clone)]
struct State {
    snapshot: Snapshot,
    client: Option<Client>,
}

/// Where events and changes of state go. Neither may block.
pub trait Sink: Send + Sync {
    fn event(&self, tool_id: &str, event: EngineEvent);
    fn changed(&self, tool_id: &str);
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// First restart delay; it doubles up to `max_delay`.
    pub delay: Duration,
    pub max_delay: Duration,
    /// This many short runs in a row and the app gives up until asked.
    pub attempts: u32,
    /// A run this long was a good one.
    pub steady: Duration,
    /// How long a started engine has to answer.
    pub connect: Duration,
    /// How long a stopping engine has before it is killed.
    pub stop: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
            attempts: 8,
            steady: Duration::from_secs(60),
            connect: Duration::from_secs(15),
            stop: Duration::from_secs(5),
        }
    }
}

enum Order {
    Stop(oneshot::Sender<()>),
    Restart,
}

struct Slot {
    spec: Spec,
    orders: mpsc::UnboundedSender<Order>,
    state: watch::Receiver<State>,
    restarted: Option<Instant>,
}

pub struct Engines {
    system: Arc<dyn System>,
    sink: Arc<dyn Sink>,
    timing: Timing,
    slots: Mutex<HashMap<String, Slot>>,
    /// One start or stop at a time.
    changing: tokio::sync::Mutex<()>,
}

impl Engines {
    pub fn new(system: Arc<dyn System>, sink: Arc<dyn Sink>, timing: Timing) -> Self {
        Self {
            system,
            sink,
            timing,
            slots: Default::default(),
            changing: Default::default(),
        }
    }

    pub fn system(&self) -> &Arc<dyn System> {
        &self.system
    }

    /// The program that would be run for `spec`, its hash just checked.
    pub fn program(&self, spec: &Spec) -> AppResult<PathBuf> {
        program(self.system.as_ref(), spec)
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot(&self, tool_id: &str) -> Snapshot {
        self.slots().get(tool_id).map_or_else(
            || Snapshot::of(Phase::Stopped),
            |s| s.state.borrow().snapshot.clone(),
        )
    }

    /// Make `spec` run, replacing whatever runs for that tool if it differs.
    pub async fn run(&self, spec: Spec) {
        let _one = self.changing.lock().await;
        let same = self
            .slots()
            .get(&spec.tool_id)
            .is_some_and(|s| s.spec == spec);
        if same {
            return;
        }
        self.halt(&spec.tool_id).await;

        let (orders, receive) = mpsc::unbounded_channel();
        let (state, watch) = watch::channel(State {
            snapshot: Snapshot::of(Phase::Starting),
            client: None,
        });
        let task = Task {
            spec: spec.clone(),
            system: self.system.clone(),
            sink: self.sink.clone(),
            timing: self.timing,
            state,
            orders: receive,
        };
        self.slots().insert(
            spec.tool_id.clone(),
            Slot {
                spec,
                orders,
                state: watch,
                restarted: None,
            },
        );
        tokio::spawn(task.run());
    }

    async fn halt(&self, tool_id: &str) {
        let slot = self.slots().remove(tool_id);
        if let Some(slot) = slot {
            let (done, wait) = oneshot::channel();
            if slot.orders.send(Order::Stop(done)).is_ok() {
                let _ = wait.await;
            }
        }
    }

    /// Stop the tool's engine, including a background one this app did not
    /// start. `data_dir` is where it keeps its token.
    pub async fn stop(&self, tool_id: &str, data_dir: &Path) {
        let _one = self.changing.lock().await;
        self.halt(tool_id).await;
        make_stop(self.system.as_ref(), tool_id, data_dir, self.timing.stop).await;
        self.sink.changed(tool_id);
    }

    pub fn restart(&self, tool_id: &str) -> AppResult<()> {
        let mut slots = self.slots();
        let slot = slots.get_mut(tool_id).ok_or_else(unavailable)?;
        if slot
            .restarted
            .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
        {
            return Ok(());
        }
        slot.restarted = Some(Instant::now());
        slot.orders.send(Order::Restart).map_err(|_| unavailable())
    }

    /// The connection, waiting a while for an engine that is starting.
    pub async fn client(&self, tool_id: &str, wait: Duration) -> AppResult<Client> {
        let mut state = self
            .slots()
            .get(tool_id)
            .map(|s| s.state.clone())
            .ok_or_else(unavailable)?;
        let ready = tokio::time::timeout(
            wait,
            state.wait_for(|s| s.snapshot.state != Phase::Starting),
        )
        .await;

        match ready {
            Ok(Ok(state)) => state.client.clone().ok_or_else(unavailable),
            _ => Err(unavailable()),
        }
    }

    pub fn running(&self) -> Vec<(String, Client)> {
        self.slots()
            .iter()
            .filter_map(|(id, s)| s.state.borrow().client.clone().map(|c| (id.clone(), c)))
            .collect()
    }

    /// The snapshot with the capture report asked for again.
    pub async fn status(&self, tool_id: &str) -> Snapshot {
        let mut snapshot = self.snapshot(tool_id);
        if snapshot.state == Phase::Running
            && let Ok(client) = self.client(tool_id, Duration::ZERO).await
            && let Ok(status) = client
                .call("status", json!({}), Duration::from_secs(3))
                .await
        {
            snapshot.capture = Capture::from_status(&status);
        }

        snapshot
    }
}

fn broken(message: impl Into<String>) -> AppError {
    AppError::new("engine_unavailable", message)
}

/// The copy with capture rights while it is the same file as the installed
/// one, else the installed one.
fn program(system: &dyn System, spec: &Spec) -> AppResult<PathBuf> {
    if spec.capture
        && system.capture_state(&spec.tool_id, &spec.sha256) == CaptureState::Current
        && let Some(copy) = system.capture_binary(&spec.tool_id)
        && verify(&copy, &spec.sha256).is_ok()
    {
        return Ok(copy);
    }
    verify(&spec.binary, &spec.sha256)?;

    Ok(spec.binary.clone())
}

/// Stop whatever runs for the tool: ask it, have the service manager stop it,
/// and kill what still listens after that.
async fn make_stop(system: &dyn System, tool_id: &str, data_dir: &Path, wait: Duration) {
    ask_to_stop(tool_id, data_dir, wait).await;
    system.login_stop(tool_id);
    let Ok(endpoint) = endpoint(data_dir, tool_id) else {
        return;
    };
    let until = Instant::now() + wait;
    while let Some(pid) = listener(&endpoint, data_dir).await {
        if Instant::now() >= until {
            tracing::warn!("the engine of {tool_id} would not stop; ending process {pid}");
            kill(pid);
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The process serving `endpoint`, as the system names it (not as it says
/// itself), and only if it is this user's.
#[cfg(unix)]
async fn listener(endpoint: &str, data_dir: &Path) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;

    let connect = tokio::net::UnixStream::connect(endpoint);
    let stream = tokio::time::timeout(Duration::from_secs(2), connect)
        .await
        .ok()?
        .ok()?;
    let peer = stream.peer_cred().ok()?;
    let pid = u32::try_from(peer.pid()?).ok()?;
    let ours = peer.uid() == std::fs::metadata(data_dir).ok()?.uid();

    (ours && pid > 1 && pid != std::process::id()).then_some(pid)
}

#[cfg(windows)]
async fn listener(endpoint: &str, _data_dir: &Path) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;

    let pipe = tokio::net::windows::named_pipe::ClientOptions::new()
        .open(endpoint)
        .ok()?;
    super::pipe_owner::verify_owner(pipe.as_raw_handle()).ok()?;
    let pid = super::pipe_owner::server_pid(pipe.as_raw_handle())?;

    (pid != std::process::id()).then_some(pid)
}

#[cfg(not(any(unix, windows)))]
async fn listener(_: &str, _: &Path) -> Option<u32> {
    None
}

fn kill(pid: u32) {
    // The shell's own `kill`: there on every Unix, wherever programs live.
    #[cfg(unix)]
    let _ = std::process::Command::new("/bin/sh")
        .args(["-c", r#"kill -KILL "$1""#, "sh", &pid.to_string()])
        .status();
    #[cfg(windows)]
    super::pipe_owner::terminate(pid);
    #[cfg(not(any(unix, windows)))]
    let _ = pid;
}

/// Connect with the tool's token and ask the engine to exit.
async fn ask_to_stop(tool_id: &str, data_dir: &Path, wait: Duration) {
    let Some(token) = read_token(data_dir) else {
        return;
    };
    let Ok(endpoint) = endpoint(data_dir, tool_id) else {
        return;
    };
    let Ok((client, mut events)) = Client::connect(&endpoint).await else {
        return;
    };
    if client.hello(&token).await.is_ok() {
        let _ = client.call("shutdown", json!({}), wait).await;
        // The connection closing is the engine having gone.
        let _ = tokio::time::timeout(wait, async { while events.recv().await.is_some() {} }).await;
    }
}

fn command(program: &Path, args: &[String]) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    // An AppImage's library path is for the app, not for what it starts.
    if std::env::var_os("APPDIR").is_some() {
        command.env_remove("LD_LIBRARY_PATH");
        command.env_remove("LD_PRELOAD");
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    command
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// An engine that outlives the app.
pub(super) fn detached(program: &Path, args: &[String]) -> Command {
    let mut command = command(program, args);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Its own group, so that closing the app's terminal does not end it.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW | 0x0000_0200);

    command
}

/// The last of what a child wrote to stderr.
type Tail = Arc<Mutex<VecDeque<u8>>>;

fn keep_tail(child: &mut Child) -> Tail {
    let tail: Tail = Default::default();
    if let Some(mut stderr) = child.stderr.take() {
        let keep = tail.clone();
        tokio::spawn(async move {
            let mut chunk = [0u8; 1024];
            while let Ok(n) = stderr.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let mut tail = keep.lock().unwrap_or_else(|e| e.into_inner());
                tail.extend(&chunk[..n]);
                while tail.len() > 2048 {
                    tail.pop_front();
                }
            }
        });
    }

    tail
}

fn last_line(tail: &Tail) -> Option<String> {
    let bytes: Vec<u8> = tail
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .copied()
        .collect();
    String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().filter(|c| !c.is_control()).take(300).collect())
}

struct Running {
    client: Client,
    events: mpsc::Receiver<EngineEvent>,
    /// Only for an engine this task started in the foreground; holding it
    /// holds its stdin.
    child: Option<Child>,
    version: String,
}

struct Task {
    spec: Spec,
    system: Arc<dyn System>,
    sink: Arc<dyn Sink>,
    timing: Timing,
    state: watch::Sender<State>,
    orders: mpsc::UnboundedReceiver<Order>,
}

enum End {
    Stop(Option<oneshot::Sender<()>>),
    Restart,
    Gone(String),
}

impl Task {
    fn publish(&self, snapshot: Snapshot, client: Option<Client>) {
        self.state.send_replace(State { snapshot, client });
        self.sink.changed(&self.spec.tool_id);
    }

    fn failed(&self, state: Phase, error: &str) {
        let mut snapshot = Snapshot::of(state);
        snapshot.error = Some(error.to_string());
        self.publish(snapshot, None);
    }

    async fn run(mut self) {
        let mut failures = 0u32;
        loop {
            self.publish(Snapshot::of(Phase::Starting), None);
            let started = Instant::now();
            let end = match self.start().await {
                Ok(running) => self.watch(running).await,
                Err(e) => End::Gone(e.message),
            };

            let error = match end {
                End::Stop(done) => {
                    self.publish(Snapshot::of(Phase::Stopped), None);
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                    return;
                }
                End::Restart => {
                    failures = 0;
                    continue;
                }
                End::Gone(error) => error,
            };

            if started.elapsed() >= self.timing.steady {
                failures = 0;
            }
            failures += 1;
            tracing::warn!("engine of {}: {error}", self.spec.tool_id);

            let order = if failures >= self.timing.attempts {
                self.failed(Phase::Failed, &error);
                self.orders.recv().await
            } else {
                self.failed(Phase::Starting, &error);
                let delay = self
                    .timing
                    .delay
                    .saturating_mul(1 << (failures - 1).min(16))
                    .min(self.timing.max_delay);
                tokio::select! {
                    order = self.orders.recv() => order,
                    () = tokio::time::sleep(delay) => continue,
                }
            };
            match order {
                Some(Order::Restart) => failures = 0,
                Some(Order::Stop(done)) => {
                    self.publish(Snapshot::of(Phase::Stopped), None);
                    let _ = done.send(());
                    return;
                }
                None => return,
            }
        }
    }

    async fn connect(
        endpoint: &str,
        token: &str,
    ) -> AppResult<(Client, mpsc::Receiver<EngineEvent>, String)> {
        let (client, events) = Client::connect(endpoint).await.map_err(|_| unavailable())?;
        let version = client.hello(token).await?;

        Ok((client, events, version))
    }

    async fn start(&self) -> AppResult<Running> {
        prepare_data_dir(&self.spec.data_dir)?;
        let token = ensure_token(&self.spec.data_dir)?;
        let endpoint = endpoint(&self.spec.data_dir, &self.spec.tool_id)?;

        // Something already answers: the background engine, which is attached
        // to, or one left behind, which is replaced.
        if let Ok((client, events, version)) = Self::connect(&endpoint, &token).await {
            if self.spec.background {
                return Ok(Running {
                    client,
                    events,
                    child: None,
                    version,
                });
            }
            drop((client, events));
            self.make_stop().await;
        }

        // Hashing the engine takes a moment: not on a thread others wait for.
        let (system, spec) = (self.system.clone(), self.spec.clone());
        let program = tokio::task::spawn_blocking(move || program(system.as_ref(), &spec))
            .await
            .map_err(|e| AppError::internal(format!("engine check: {e}")))??;
        let mut args = self.spec.serve_args(&endpoint);
        let mut child = None;
        // A background engine started by the app itself.
        let mut spawned = None;
        let mut tail = Tail::default();
        let spawn_error =
            |e: std::io::Error| broken(format!("The engine could not be started: {e}"));

        if !self.spec.background {
            args.push("--exit-with-stdin".to_string());
            let mut started = command(&program, &args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(spawn_error)?;
            tail = keep_tail(&mut started);
            child = Some(started);
        } else if !self.system.login_start(&self.spec.tool_id) {
            spawned = Some(detached(&program, &args).spawn().map_err(spawn_error)?);
        }

        match self.answer(&endpoint, &token, &mut child, &tail).await {
            Ok((client, events, version)) => {
                if let Some(mut started) = spawned {
                    // Reaped when it ends, however much later.
                    tokio::spawn(async move {
                        let _ = started.wait().await;
                    });
                }
                Ok(Running {
                    client,
                    events,
                    child,
                    version,
                })
            }
            // Nothing is left running behind a start that failed.
            Err(e) => {
                for mut started in [child, spawned].into_iter().flatten() {
                    let _ = started.kill().await;
                }
                if self.spec.background {
                    self.make_stop().await;
                }
                Err(e)
            }
        }
    }

    async fn make_stop(&self) {
        make_stop(
            self.system.as_ref(),
            &self.spec.tool_id,
            &self.spec.data_dir,
            self.timing.stop,
        )
        .await;
    }

    /// Wait for the engine just started to take a connection.
    async fn answer(
        &self,
        endpoint: &str,
        token: &str,
        child: &mut Option<Child>,
        tail: &Tail,
    ) -> AppResult<(Client, mpsc::Receiver<EngineEvent>, String)> {
        let deadline = Instant::now() + self.timing.connect;
        loop {
            match Self::connect(endpoint, token).await {
                Ok(connected) => return Ok(connected),
                Err(e) if e.code != "engine_unavailable" => return Err(e),
                Err(_) => {}
            }
            let exited = child.as_mut().and_then(|c| c.try_wait().ok().flatten());
            // Exit 0 means another engine has the endpoint; keep trying it.
            if let Some(status) = exited.filter(|s| !s.success()) {
                tokio::time::sleep(Duration::from_millis(50)).await;
                return Err(broken(match last_line(tail) {
                    Some(line) => format!("The engine stopped while starting: {line}"),
                    None => format!("The engine stopped while starting ({status})."),
                }));
            }
            if Instant::now() >= deadline {
                return Err(broken("The engine did not answer after starting."));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn watch(&mut self, mut running: Running) -> End {
        let capture = running
            .client
            .call("status", json!({}), Duration::from_secs(10))
            .await
            .ok()
            .and_then(|s| Capture::from_status(&s));
        self.publish(
            Snapshot {
                state: Phase::Running,
                version: Some(running.version.clone()),
                error: None,
                capture,
            },
            Some(running.client.clone()),
        );

        loop {
            tokio::select! {
                event = running.events.recv() => match event {
                    Some(event) => self.sink.event(&self.spec.tool_id, event),
                    None => {
                        self.end(running).await;
                        return End::Gone("The engine stopped.".to_string());
                    }
                },
                order = self.orders.recv() => {
                    let end = match order {
                        Some(Order::Restart) => End::Restart,
                        Some(Order::Stop(done)) => End::Stop(Some(done)),
                        None => End::Stop(None),
                    };
                    self.publish(Snapshot::of(Phase::Stopped), None);
                    let _ = running
                        .client
                        .call("shutdown", json!({}), self.timing.stop)
                        .await;
                    let events = &mut running.events;
                    let _ = tokio::time::timeout(self.timing.stop, async {
                        while events.recv().await.is_some() {}
                    })
                    .await;
                    self.end(running).await;
                    return end;
                }
            }
        }
    }

    /// Let go of the child: closing its stdin asks it to exit, and it is
    /// killed if it will not.
    async fn end(&self, running: Running) {
        if let Some(mut child) = running.child {
            drop(child.stdin.take());
            if tokio::time::timeout(self.timing.stop, child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        }
    }
}
