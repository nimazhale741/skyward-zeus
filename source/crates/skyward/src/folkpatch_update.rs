//! Asking GitHub for FolkPatch's newest release, and downloading its APK to
//! be installed on the phone: on a thread of its own that tells the screen
//! how far it has come.

use anyhow::Result;
use skyward_net::download::{self, Damaged, NoRoom, Progress, Refused, Sum};
use skyward_net::folkpatch::{self, Newest};
use skyward_net::http::{self, Servers};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The most often how far a download has come is told.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// How long the speed shown is taken over.
const RATE_OVER: Duration = Duration::from_secs(3);

/// How many tries in a row may fail with nothing more downloaded before
/// the download gives up, and how long it waits between them.
const TRIES: u32 = 5;
const BETWEEN: Duration = Duration::from_secs(3);

pub enum Task {
    /// Ask GitHub for FolkPatch's newest release and its APK.
    Check,
    /// Download `newest`'s APK to `path`, checked against the SHA-256 GitHub
    /// gave.
    Download { newest: Newest, path: PathBuf },
}

pub enum Event {
    /// What GitHub answered of FolkPatch's newest release.
    Checked(Result<Newest, String>),
    /// How far the download has come, and how fast it goes, in bytes a
    /// second.
    Progress(Progress, u64),
    Ended(End),
}

pub enum End {
    Downloaded,
    Stopped,
    Failed(String),
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    /// The connection in use, which stopping cuts at once.
    agent: Arc<Mutex<Option<ureq::Agent>>>,
    /// The screen lets it go once the work has ended, or once it has been
    /// told to stop.
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start(task: Task, servers: Servers) -> Result<Worker> {
        let stop = Arc::new(AtomicBool::new(false));
        let agent: Arc<Mutex<Option<ureq::Agent>>> = Arc::new(Mutex::new(None));
        let (stopping, using) = (stop.clone(), agent.clone());
        let worker = skyward_sys::worker::Worker::start("folkpatch", move |teller| {
            let tell = |event: Event| {
                teller.tell(event);
            };
            match task {
                Task::Check => {
                    let a = http::agent(servers.clone());
                    *using.lock().expect("the agent is not held by a thread that panicked") = Some(a.clone());
                    let answer = folkpatch::ask(&a).map_err(|e| format!("{e:#}"));
                    let _ = skyward_sys::kmsg(&format!("GitHub told of FolkPatch's newest release: {answer:?}"));
                    tell(Event::Checked(answer));
                }
                Task::Download { newest, path } => {
                    let end = fetch(&servers, &newest, &path, &stopping, &using, &tell);
                    tell(Event::Ended(end));
                }
            }
        })?;
        Ok(Worker { stop, agent, worker })
    }

    /// Readable while events wait.
    pub fn fd(&self) -> std::os::fd::RawFd {
        self.worker.fd()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    /// Stop at once, cutting the connection in use.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(a) = self.agent.lock().expect("the agent is not held by a thread that panicked").take() {
            a.shutdown();
        }
    }
}

/// Download `newest`'s APK to `path`, from its addresses in turn, trying
/// again while the connection fails and something more comes each time.
fn fetch(servers: &Servers, newest: &Newest, path: &Path, stop: &AtomicBool, using: &Mutex<Option<ureq::Agent>>, tell: &dyn Fn(Event)) -> End {
    let Some(sha256) = &newest.sha256 else {
        return End::Failed(format!("GitHub gives no SHA-256 of {}, which is not downloaded unchecked", newest.asset_name));
    };
    let sum = Sum::Sha256(sha256.clone());
    let mut url = 0;
    let mut failed = 0;
    let mut samples: Vec<(Instant, u64)> = Vec::new();
    let mut told = Instant::now() - PROGRESS_EVERY;
    loop {
        if stop.load(Ordering::Relaxed) {
            return End::Stopped;
        }
        let a = http::agent(servers.clone());
        *using.lock().expect("the agent is not held by a thread that panicked") = Some(a.clone());
        let mut came = None::<u64>;
        let mut gained = false;
        let mut last = None;
        let mut progress = |p: Progress| {
            if let Progress::Downloading { done, .. } = p {
                let now = Instant::now();
                if came.is_some_and(|before| done > before) {
                    gained = true;
                }
                came = Some(done);
                samples.push((now, done));
                samples.retain(|(at, _)| now.duration_since(*at) <= RATE_OVER);
            }
            let rate = match (samples.first(), samples.last()) {
                (Some((t0, d0)), Some((t1, d1))) if t1 > t0 => ((d1 - d0) as f64 / t1.duration_since(*t0).as_secs_f64()) as u64,
                _ => 0,
            };
            if told.elapsed() >= PROGRESS_EVERY {
                told = Instant::now();
                tell(Event::Progress(p, rate));
            }
            last = Some((p, rate));
        };
        let result = download::fetch(&a, &newest.urls[url], path, &sum, stop, &mut progress);
        // How far it came shows in the end, whatever stopped it.
        if let Some((p, rate)) = last {
            tell(Event::Progress(p, rate));
        }
        let e = match result {
            Ok(()) if stop.load(Ordering::Relaxed) => return End::Stopped,
            Ok(()) => return End::Downloaded,
            Err(e) => e,
        };
        if e.is::<skyward_net::Stopped>() || stop.load(Ordering::Relaxed) {
            return End::Stopped;
        }
        if let Some(room) = e.downcast_ref::<NoRoom>() {
            return End::Failed(format!("{} bytes more are needed, and {} are free", room.needed, room.free));
        }
        if e.is::<Damaged>() {
            return End::Failed(format!("{} does not have the SHA-256 GitHub gave, and what was downloaded of it is gone", newest.asset_name));
        }
        let _ = skyward_sys::kmsg(&format!("downloading {} from {}: {e:#}", newest.asset_name, host(&newest.urls[url])));
        if e.is::<Refused>() {
            failed += 1;
        } else {
            failed = if gained { 1 } else { failed + 1 };
        }
        if failed >= TRIES {
            return End::Failed(format!("{e:#}"));
        }
        url = (url + 1) % newest.urls.len();
        let until = Instant::now() + BETWEEN;
        while Instant::now() < until {
            if stop.load(Ordering::Relaxed) {
                return End::Stopped;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The host of a download's address, for the log.
fn host(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or(url)
}
