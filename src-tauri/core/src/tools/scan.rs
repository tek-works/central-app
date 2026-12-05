//! Many ports of one host at once (`net.tcpScan`). See docs/tools-contract.md,
//! "Port scans".
//!
//! The host is resolved and checked by the caller, once; everything here goes to
//! that one address. Every connect is a task of one set owned by [`run`], so
//! stopping, or dropping the future, closes all of them.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior};

use super::net::{self, Reason};

/// Scan connects open at once, all tools together: well inside the 256 files a
/// process gets by default on macOS.
pub const AT_ONCE: usize = 128;
/// New connections a second, per tool, after a burst.
pub const PER_SECOND: f64 = 200.0;
pub const BURST: f64 = 100.0;

const REPORT_EVERY: Duration = Duration::from_millis(100);
/// Sooner than the interval only if this many are waiting.
const REPORT_AT: usize = 2000;

/// `[port, reason, latencyMs]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Hit(pub u16, pub Reason, pub Option<u64>);

/// A token bucket that makes its caller wait rather than refusing. Starts with
/// `burst` tokens and gains `per_second`; both are for [`Job::pace`].
pub struct Pace {
    tokens: f64,
    at: Instant,
    burst: f64,
    per_second: f64,
}

impl Pace {
    pub fn new(burst: f64, per_second: f64) -> Self {
        Self {
            tokens: burst,
            at: Instant::now(),
            burst,
            per_second,
        }
    }

    /// Take one if there is one, else how long until there is.
    fn take(&mut self) -> Result<(), Duration> {
        let now = Instant::now();
        let gained = now.duration_since(self.at).as_secs_f64() * self.per_second;
        self.tokens = (self.tokens + gained).min(self.burst);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64(
                (1.0 - self.tokens) / self.per_second,
            ))
        }
    }
}

/// A place and a token. The token is taken last, with nothing awaited after it,
/// so an abandoned wait costs nothing.
async fn turn(
    places: &Arc<Semaphore>,
    pace: &std::sync::Mutex<Pace>,
) -> Option<OwnedSemaphorePermit> {
    let permit = places.clone().acquire_owned().await.ok()?;
    loop {
        let wait = pace.lock().unwrap_or_else(|e| e.into_inner()).take();
        match wait {
            Ok(()) => return Some(permit),
            Err(wait) => tokio::time::sleep(wait).await,
        }
    }
}

/// One scan. Needs a Tokio runtime with time and I/O enabled.
pub struct Job {
    pub address: IpAddr,
    /// In the order to try them, without duplicates.
    pub ports: Vec<u16>,
    pub timeout: Duration,
    /// Connects open at once; share it between scans to bound them together.
    pub places: Arc<Semaphore>,
    pub pace: Arc<std::sync::Mutex<Pace>>,
}

/// Try every port, until done or `stop` changes (or its sender goes away).
/// `report` is given what is new and how many are done so far. Returns what was
/// tried, ascending, and whether it was stopped.
pub async fn run(
    job: Job,
    mut stop: watch::Receiver<bool>,
    mut report: impl FnMut(&[Hit], usize),
) -> (Vec<Hit>, bool) {
    let mut hits = Vec::with_capacity(job.ports.len());
    let mut reported = 0;
    let mut next = 0;
    let mut stopped = false;
    let mut connects: JoinSet<Hit> = JoinSet::new();
    let mut tick = tokio::time::interval_at(Instant::now() + REPORT_EVERY, REPORT_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

    while next < job.ports.len() || !connects.is_empty() {
        tokio::select! {
            biased;
            _ = stop.changed() => {
                stopped = true;
                break;
            }
            _ = tick.tick() => {
                if hits.len() > reported {
                    report(&hits[reported..], hits.len());
                    reported = hits.len();
                }
            }
            Some(done) = connects.join_next(), if !connects.is_empty() => {
                // A task can only fail by panicking; there is no result then.
                if let Ok(hit) = done {
                    hits.push(hit);
                }
                if hits.len() - reported >= REPORT_AT {
                    report(&hits[reported..], hits.len());
                    reported = hits.len();
                }
            }
            Some(permit) = turn(&job.places, &job.pace), if next < job.ports.len() => {
                let port = job.ports[next];
                next += 1;
                let address = SocketAddr::new(job.address, port);
                let timeout = job.timeout;
                connects.spawn(async move {
                    let found = net::attempt(address, timeout).await;
                    drop(permit);
                    Hit(port, found.reason, found.latency_ms)
                });
            }
        }
    }
    // Abandoned connects are closed before the answer says the scan ended.
    connects.shutdown().await;
    if hits.len() > reported {
        report(&hits[reported..], hits.len());
    }
    hits.sort_unstable_by_key(|h| h.0);

    (hits, stopped)
}
