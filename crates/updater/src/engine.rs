//! Checks for updates and prepares them, on one thread that sleeps in between. What becomes of a
//! prepared version is up to the launcher.

#[cfg(test)]
mod tests;

use crate::FetchError;
use crate::feed::{self, Channel, Request};
use gf_install::{Installation, PackageError, PublicKey, Release, Source, version_of};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fs;
use std::io::{self, ErrorKind};
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

/// What the user sees of all this. Automatic checks say nothing before they have found something,
/// nor when they fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Never checked, or a development build.
    Idle,
    Checking,
    Latest {
        checked: SystemTime,
    },
    /// Waits for [`Updater::download`].
    Available {
        version: Version,
    },
    Downloading {
        version: Version,
        percent: u8,
    },
    /// Starts instead of the current version the next time.
    Ready {
        version: Version,
    },
    /// The reasons are for reports of problems, not for the user.
    CheckFailed {
        reason: String,
    },
    /// Could not be prepared, or did not work and was taken back.
    InstallFailed {
        version: Version,
        reason: String,
    },
    /// The user may not write to the installation. Nothing is ever checked.
    Managed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Whether to check, download and prepare without being asked.
    pub automatic: bool,
    pub channel: Channel,
}

pub struct Setup {
    /// [`Installation::current`]. Without one, nothing is ever checked.
    pub installation: Option<Installation>,
    /// One of them must have signed a release.
    pub keys: Vec<PublicKey>,
    /// An existing folder for the time and the result of the last check.
    pub data: PathBuf,
    pub settings: Settings,
}

/// The connections of one check and its download.
pub trait Web {
    /// A small file, of at most `limit` bytes.
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError>;

    /// Parts of a large file.
    fn source(&self, url: &str) -> Box<dyn Source + '_>;
}

pub trait Transport: Send {
    /// Everything done with the result ends soon after `cancelled` returns true.
    fn connect<'a>(
        &self,
        cancelled: &'a (dyn Fn() -> bool + Sync),
    ) -> Result<Box<dyn Web + 'a>, FetchError>;
}

struct Timing {
    /// From the start of the application to the first check, which is not to slow it down.
    start: Duration,
    /// Between two checks.
    day: Duration,
    /// After a failure; doubles with each further one, up to `day`.
    retry: Duration,
}

const TIMING: Timing = Timing {
    start: Duration::from_secs(60),
    day: Duration::from_hours(24),
    retry: Duration::from_hours(1),
};

/// The longest sleep: its clock stops together with the computer.
const NAP: Duration = Duration::from_hours(1);

/// Every method returns at once. The results arrive at the `report` of [`Updater::start`].
pub struct Updater {
    shared: Arc<Shared>,
}

impl Updater {
    /// `report` is called for every change of the status, always from the same other thread.
    pub fn start(
        setup: Setup,
        transport: impl Transport + 'static,
        report: impl Fn(&Status) + Send + 'static,
    ) -> io::Result<Self> {
        Self::with(TIMING, setup, transport, report)
    }

    fn with(
        timing: Timing,
        setup: Setup,
        transport: impl Transport + 'static,
        report: impl Fn(&Status) + Send + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                status: Status::Idle,
                settings: setup.settings,
                asked: None,
                cancelled: false,
                stopping: false,
            }),
            wake: Condvar::new(),
        });
        if let Some(installation) = setup.installation {
            let worker = Worker {
                installation,
                keys: setup.keys,
                file: setup.data.join("update-check.json"),
                last: LastCheck::default(),
                transport: Box::new(transport),
                report: Box::new(report),
                shared: shared.clone(),
                timing,
            };
            thread::Builder::new()
                .name("updater".into())
                .spawn(move || worker.run())?;
        }
        Ok(Self { shared })
    }

    pub fn status(&self) -> Status {
        self.shared.lock().status.clone()
    }

    /// Checks now. Goes on with the download when updates are automatic. Also offers a version
    /// again that was taken back.
    pub fn check(&self) {
        self.shared.ask(Request::Check);
    }

    /// Checks now, and downloads and prepares what there is.
    pub fn download(&self) {
        self.shared.ask(Request::Download);
    }

    /// Ends what is going on. The next automatic check is a day later.
    pub fn cancel(&self) {
        let mut inner = self.shared.lock();
        inner.asked = None;
        inner.cancelled = true;
    }

    /// Turning automatic updates off ends a download that nobody asked for; turning them on, or
    /// another channel, starts a check.
    pub fn configure(&self, settings: Settings) {
        let old = std::mem::replace(&mut self.shared.lock().settings, settings);
        if settings.channel != old.channel {
            self.shared.ask(Request::Check);
        } else if settings.automatic && !old.automatic {
            self.shared.ask(Request::Automatic);
        }
    }
}

impl Drop for Updater {
    /// Does not wait for the thread, which ends soon and may just as well end with the process:
    /// whatever is unfinished then does no harm and goes away with the next update.
    fn drop(&mut self) {
        self.shared.lock().stopping = true;
        self.shared.wake.notify_one();
    }
}

struct Shared {
    inner: Mutex<Inner>,
    wake: Condvar,
}

struct Inner {
    status: Status,
    settings: Settings,
    /// Comes after what is going on.
    asked: Option<Request>,
    cancelled: bool,
    stopping: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, request: Request) {
        let mut inner = self.lock();
        inner.asked = inner.asked.max(Some(request));
        self.wake.notify_one();
    }

    /// Whether to end the request that is going on.
    fn is_cancelled(&self, request: Request) -> bool {
        let inner = self.lock();
        let downloading = matches!(inner.status, Status::Downloading { .. });
        let wanted = match request {
            // Whoever asks does not wait for a check that nobody sees.
            Request::Automatic => {
                inner.settings.automatic && (downloading || inner.asked.is_none())
            }
            Request::Check => inner.settings.automatic || !downloading,
            Request::Download => true,
        };
        inner.stopping || inner.cancelled || !wanted
    }

    /// Sleeps until there is something to do. `None` when the application ends.
    fn next(&self, since: SystemTime, wait: Duration) -> Option<Request> {
        let mut inner = self.lock();
        loop {
            if inner.stopping {
                return None;
            }
            // Someone may have set the clock back.
            let passed = since.elapsed().unwrap_or(wait);
            let left = wait.saturating_sub(passed);
            let automatic = inner.settings.automatic;
            let request = inner
                .asked
                .take()
                .or(left.is_zero().then_some(Request::Automatic))
                .filter(|request| automatic || *request != Request::Automatic);
            if request.is_some() {
                inner.cancelled = false;
                return request;
            }
            let nap = if automatic { left.min(NAP) } else { NAP };
            let woken = self.wake.wait_timeout(inner, nap);
            inner = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// Without the file, there is only one more check.
#[derive(Default, Serialize, Deserialize)]
struct LastCheck {
    time: Option<SystemTime>,
    offered: Option<Version>,
}

struct Worker {
    installation: Installation,
    keys: Vec<PublicKey>,
    file: PathBuf,
    last: LastCheck,
    transport: Box<dyn Transport>,
    report: Box<dyn Fn(&Status) + Send>,
    shared: Arc<Shared>,
    timing: Timing,
}

impl Worker {
    fn run(mut self) {
        // Changes nothing, but needs the same rights as an update.
        if let Err(error) = self.installation.change(|_| ())
            && matches!(
                error.kind(),
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
            )
        {
            return self.set(Status::Managed);
        }
        self.last = fs::read(&self.file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let status = self.resting(Request::Automatic);
        // The last run ended before it had prepared what it found.
        let unfinished = matches!(status, Status::Available { .. });
        self.set(status);

        let passed = self.last.time.and_then(|time| time.elapsed().ok());
        let mut wait = match passed {
            Some(passed) if !unfinished => self.timing.day.saturating_sub(passed),
            _ => Duration::ZERO,
        }
        .max(self.timing.start);
        let mut since = SystemTime::now();
        let mut failures = 0;
        while let Some(request) = self.shared.next(since, wait) {
            let result = self.work(request);
            let failure = result
                .err()
                .filter(|_| !self.shared.is_cancelled(request))
                .map(|error| error.to_string());
            since = SystemTime::now();
            wait = self.timing.day;
            if failure.is_some() {
                wait = wait.min(self.timing.retry * 2_u32.pow(failures));
                failures = (failures + 1).min(16);
            } else {
                failures = 0;
            }
            self.finish(request, failure);
            let _ = self.installation.tidy();
        }
    }

    fn work(&mut self, request: Request) -> Result<(), Box<dyn Error>> {
        if request != Request::Automatic {
            self.set(Status::Checking);
        }
        let shared = self.shared.clone();
        let cancelled = || shared.is_cancelled(request);
        let web = self.transport.connect(&cancelled)?;
        let channel = shared.lock().settings.channel;
        let release = feed::newest(channel, |url, limit| web.get(url, limit))?
            .map(|envelope| Release::open(&envelope, &self.keys))
            .transpose()?;
        self.last = LastCheck {
            time: Some(SystemTime::now()),
            offered: release.as_ref().map(|r| r.manifest().version.clone()),
        };
        let _ = fs::write(&self.file, serde_json::to_vec(&self.last)?);

        let Some(release) = release else {
            return Ok(());
        };
        let version = &release.manifest().version;
        let goes_on = request == Request::Download || shared.lock().settings.automatic;
        if !goes_on || !self.is_wanted(version, request)? {
            return Ok(());
        }
        let downloading = |percent| Status::Downloading {
            version: version.clone(),
            percent,
        };
        self.set(downloading(0));
        let prepared = self.installation.prepare(
            &release,
            &mut *web.source(&feed::package_address(version)),
            &mut |progress| {
                let percent = (progress.done * 100).checked_div(progress.total);
                self.set(downloading(percent.unwrap_or(0) as u8));
                if cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );
        let name = match prepared {
            // Someone else was faster.
            Err(PackageError::Older(_)) => return Ok(()),
            prepared => prepared?,
        };
        // By now the installer or another session may have brought a newer version, or this one
        // may have been taken back. A version on trial stays so: the launcher deals with both.
        self.installation.change(|state| {
            if self.is_wanted(version, request)? {
                state.next = Some(name);
            }
            Ok(())
        })?
    }

    fn finish(&self, request: Request, failure: Option<String>) {
        let downloading = matches!(self.shared.lock().status, Status::Downloading { .. });
        let status = match failure.filter(|_| request != Request::Automatic) {
            None => self.resting(request),
            Some(reason) => match &self.last.offered {
                Some(version) if downloading => Status::InstallFailed {
                    version: version.clone(),
                    reason,
                },
                _ => Status::CheckFailed { reason },
            },
        };
        self.set(status);
    }

    /// The status between two checks, after this request.
    fn resting(&self, request: Request) -> Status {
        if let Some(version) = self.ready() {
            return Status::Ready { version };
        }
        if let Some(version) = self.last.offered.clone() {
            let is_wanted = |request| self.is_wanted(&version, request).unwrap_or(false);
            if is_wanted(request) {
                return Status::Available { version };
            }
            if is_wanted(Request::Check) {
                let failed = self
                    .installation
                    .state()
                    .ok()
                    .and_then(|state| state.failed);
                let reason = failed.map(|failed| failed.reason).unwrap_or_default();
                return Status::InstallFailed { version, reason };
            }
        }
        match self.last.time {
            Some(checked) => Status::Latest { checked },
            None => Status::Idle,
        }
    }

    /// The version that waits for the next start.
    fn ready(&self) -> Option<Version> {
        let next = self.installation.state().ok()?.next?;
        version_of(&next).filter(|_| self.installation.has(&next))
    }

    /// Whether the version is better than both the current one and the one that waits. Never goes
    /// back, also when the user has just left the preview channel.
    fn is_wanted(&self, version: &Version, request: Request) -> io::Result<bool> {
        let installed = self.installation.installed_version()?;
        Ok(installed.is_some_and(|installed| *version > installed)
            && (request >= Request::Check || !self.installation.state()?.has_failed(version)))
    }

    fn set(&self, status: Status) {
        let mut inner = self.shared.lock();
        if !inner.stopping && inner.status != status {
            inner.status = status.clone();
            drop(inner);
            (self.report)(&status);
        }
    }
}
