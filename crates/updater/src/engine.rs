//! Checks for updates and prepares them, on one thread that sleeps in between. What becomes of a
//! prepared version is up to the launcher.

#[cfg(test)]
mod tests;

use crate::FetchError;
use crate::feed::{self, Channel, Request};
use crate::priority::{self, Background};
use gf_install::{Installation, PackageError, PublicKey, Release, Source, version_of};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// What the user sees of all this. Automatic checks say nothing before they have found something,
/// nor when they fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// There is nothing to say: never checked, a development build, or an automatic download that
    /// is still to begin or to be tried again.
    Idle,
    Checking,
    Latest {
        checked: SystemTime,
    },
    /// Waits for [`Updater::download`]. With automatic updates only after [`Updater::cancel`].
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
    /// Not reported while a version is `Ready`, which stays so. The reasons are for reports of
    /// problems, not for the user.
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
                channel: setup.settings.channel,
                asked: None,
                left_preview: false,
                declined: BTreeMap::new(),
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

    /// Checks now. Goes on with the download when updates are automatic, unless the user has
    /// cancelled it before. Also offers a version again that was taken back.
    pub fn check(&self) {
        self.shared.lock().ask(Request::Check);
        self.shared.wake.notify_one();
    }

    /// Checks now, and downloads and prepares what there is.
    pub fn download(&self) {
        self.shared.lock().ask(Request::Download);
        self.shared.wake.notify_one();
    }

    /// Ends what is going on. A check that waits for it follows, but only the user can start the
    /// download of this version again within a day.
    pub fn cancel(&self) {
        let mut inner = self.shared.lock();
        if let Status::Downloading { version, .. } = &inner.status {
            let version = version.clone();
            inner.declined.insert(version, Moment::now());
        }
        let asked = inner.asked.min(Some(Request::Check));
        inner.asked = asked.filter(|request| *request != Request::Automatic);
        inner.cancelled = true;
    }

    /// Turning automatic updates off ends a download that nobody asked for; turning them on, or
    /// another channel, starts a check. Leaving the preview channel also ends the download of a
    /// preview, and takes one back that waits for the next start.
    pub fn configure(&self, settings: Settings) {
        self.shared.lock().configure(settings);
        self.shared.wake.notify_one();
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
    /// The one that the request going on started with.
    channel: Channel,
    /// Comes after what is going on.
    asked: Option<Request>,
    /// A preview that waits for the next start is still to be taken back.
    left_preview: bool,
    /// When the user has cancelled the download of which versions.
    declined: BTreeMap<Version, Moment>,
    cancelled: bool,
    stopping: bool,
}

impl Inner {
    fn ask(&mut self, request: Request) {
        self.asked = self.asked.max(Some(request));
    }

    fn configure(&mut self, settings: Settings) {
        let old = std::mem::replace(&mut self.settings, settings);
        if settings.automatic && !old.automatic {
            self.declined.clear();
        }
        if settings.channel != old.channel {
            self.left_preview = settings.channel == Channel::Stable;
            self.ask(Request::Switched);
        } else if settings.automatic != old.automatic {
            self.ask(if settings.automatic {
                Request::Automatic
            } else {
                Request::Show
            });
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        #[cfg(test)]
        assert!(!priority::is_background(), "the window needs it, too");
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether to end the request that is going on.
    fn is_cancelled(&self, request: Request) -> bool {
        let inner = self.lock();
        let settings = inner.settings;
        let (downloading, offered) = match &inner.status {
            Status::Downloading { version, .. } => (true, settings.channel.offers(version)),
            _ => (false, settings.channel == inner.channel),
        };
        let wanted = match request {
            // Whoever asks does not wait for a check that nobody sees.
            Request::Automatic => settings.automatic && (downloading || inner.asked.is_none()),
            Request::Download => true,
            _ => settings.automatic || !downloading,
        };
        inner.stopping || inner.cancelled || !offered || !wanted
    }

    /// Takes a preview back that waits for the next start, after the user has left its channel.
    /// One that runs already stays, also on trial.
    fn leave_preview(&self, installation: &Installation) -> io::Result<()> {
        if !self.lock().left_preview {
            return Ok(());
        }
        installation.change(|state| {
            let next = state.next.as_deref().and_then(version_of);
            let is_update = next > version_of(&state.current);
            if is_update && next.is_some_and(|next| !Channel::Stable.offers(&next)) {
                state.next = None;
            }
        })?;
        self.lock().left_preview = false;
        Ok(())
    }

    /// Sleeps until there is something to do. `None` when the application ends.
    fn next(&self, since: Moment, wait: Duration) -> Option<Request> {
        let mut inner = self.lock();
        loop {
            if inner.stopping {
                return None;
            }
            let left = wait.saturating_sub(since.elapsed());
            let automatic = inner.settings.automatic;
            let request = inner
                .asked
                .take()
                .or(left.is_zero().then_some(Request::Automatic))
                .filter(|request| automatic || *request != Request::Automatic);
            if request.is_some() {
                inner.cancelled = false;
                inner.channel = inner.settings.channel;
                return request;
            }
            let nap = if automatic {
                left.min(NAP)
            } else {
                // Until somebody asks.
                Duration::MAX
            };
            let woken = self.wake.wait_timeout(inner, nap);
            inner = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// On two clocks: the first can be set back, the second may stop while the computer sleeps.
#[derive(Clone, Copy)]
struct Moment(SystemTime, Instant);

impl Moment {
    fn now() -> Self {
        Self(SystemTime::now(), Instant::now())
    }

    fn elapsed(&self) -> Duration {
        self.0.elapsed().unwrap_or_default().max(self.1.elapsed())
    }
}

/// Without the file, there is only one more check.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LastCheck {
    /// Of the check, or of the end of its download when that has failed.
    time: Option<SystemTime>,
    /// Says nothing about another one.
    channel: Channel,
    offered: Option<Version>,
    /// How often in a row the download of this version has failed. Not to be forgotten with the
    /// end of the application, or every start would download it again.
    failures: u32,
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
        self.forget_other_channel();
        self.set(self.resting(Request::Automatic));

        let passed = self.last.time.and_then(|time| time.elapsed().ok());
        // The last run may have ended before it had prepared what it found.
        let mut wait = if self.is_unfinished() {
            self.pause(self.last.failures)
        } else {
            self.timing.day
        };
        wait = passed.map_or(Duration::ZERO, |passed| wait.saturating_sub(passed));
        wait = wait.max(self.timing.start);
        let mut since = Moment::now();
        let mut failed_checks = 0;
        while let Some(request) = self.shared.next(since, wait) {
            if request == Request::Show {
                if self.shared.lock().status == Status::Idle {
                    self.set(self.resting(Request::Automatic));
                }
                continue;
            }
            let result = self.work(request);
            let is_cancelled = self.shared.is_cancelled(request);
            let failure = result
                .err()
                .filter(|_| !is_cancelled)
                .map(|error| error.to_string());
            since = Moment::now();
            wait = self.timing.day;
            if !is_cancelled {
                let downloaded = matches!(self.shared.lock().status, Status::Downloading { .. });
                let failures = if downloaded {
                    &mut self.last.failures
                } else {
                    &mut failed_checks
                };
                *failures = failure.as_ref().map_or(0, |_| *failures + 1);
                let failures = *failures;
                if failure.is_some() {
                    wait = self.pause(failures);
                }
                if downloaded {
                    failed_checks = 0;
                    if failure.is_some() {
                        self.last.time = Some(SystemTime::now());
                    }
                    self.save();
                }
            }
            self.finish(request, failure);
            let _ = self.installation.tidy();
        }
        // The settings may have changed just before.
        let _ = self.shared.leave_preview(&self.installation);
    }

    /// Before anything uses what the last check has found.
    fn forget_other_channel(&mut self) {
        let channel = self.shared.lock().channel;
        if self.last.channel != channel {
            self.last = LastCheck {
                channel,
                ..LastCheck::default()
            };
        }
    }

    /// Before the next try, after so many failures in a row.
    fn pause(&self, failures: u32) -> Duration {
        match failures.checked_sub(1) {
            Some(more) => (self.timing.retry * 2_u32.pow(more.min(16))).min(self.timing.day),
            None => Duration::ZERO,
        }
    }

    /// The file is complete at any time. When this fails, the one before stays.
    fn save(&self) {
        let temporary = self.file.with_extension("new");
        let _ = serde_json::to_vec(&self.last)
            .map_err(io::Error::from)
            .and_then(|text| {
                let mut file = File::create(&temporary)?;
                file.write_all(&text)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temporary, &self.file));
    }

    fn work(&mut self, request: Request) -> Result<(), Box<dyn Error>> {
        if request != Request::Automatic {
            self.set(Status::Checking);
        }
        self.forget_other_channel();
        let shared = self.shared.clone();
        shared.leave_preview(&self.installation)?;
        // Called all the time, so a preview does not have to wait for the end of a long download.
        // The window and the launcher need the locks, too.
        let cancelled = || {
            priority::lifted(|| {
                let _ = shared.leave_preview(&self.installation);
                shared.is_cancelled(request)
            })
        };
        let web = self.transport.connect(&cancelled)?;
        let channel = self.last.channel;
        let release = feed::newest(channel, |url, limit| web.get(url, limit))?
            .map(|envelope| Release::open(&envelope, &self.keys))
            .transpose()?
            .filter(|release| channel.offers(&release.manifest().version));
        let offered = release.as_ref().map(|r| r.manifest().version.clone());
        self.last = LastCheck {
            time: Some(SystemTime::now()),
            channel,
            failures: if offered == self.last.offered {
                self.last.failures
            } else {
                0
            },
            offered,
        };
        self.save();

        let Some(release) = release else {
            return Ok(());
        };
        let version = &release.manifest().version;
        if !self.is_wanted(version, request)? {
            return Ok(());
        }
        if request == Request::Download {
            shared.lock().declined.remove(version);
        } else if !self.is_automatic(version) {
            return Ok(());
        }
        let downloading = |percent| Status::Downloading {
            version: version.clone(),
            percent,
        };
        self.set(downloading(0));
        // Only this takes long. It does not hold `state.lock`, for which the launcher waits.
        let mut background = (request != Request::Download).then(Background::begin);
        let prepared = self.installation.prepare(
            &release,
            &mut *web.source(&feed::package_address(version)),
            &mut |progress| {
                let (go_on, is_awaited) = priority::lifted(|| {
                    let percent = (progress.done * 100).checked_div(progress.total);
                    self.set(downloading(percent.unwrap_or(0) as u8));
                    let is_awaited = shared.lock().asked == Some(Request::Download);
                    (!cancelled(), is_awaited)
                });
                if is_awaited {
                    background = None;
                }
                if go_on {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            },
        );
        drop(background);
        let name = match prepared {
            // Someone else was faster.
            Err(PackageError::Older(_)) => return Ok(()),
            prepared => prepared?,
        };
        // By now the installer or another session may have brought a newer version, or this one
        // may have been taken back. A version on trial stays so: the launcher deals with both.
        // The user may have left the channel.
        self.installation.change(|state| {
            let channel = self.shared.lock().settings.channel;
            if channel.offers(version) && self.is_wanted(version, request)? {
                state.next = Some(name);
            }
            Ok(())
        })?
    }

    fn finish(&self, request: Request, failure: Option<String>) {
        let (downloading, asked) = {
            let inner = self.shared.lock();
            let downloading = matches!(inner.status, Status::Downloading { .. });
            (downloading, inner.asked)
        };
        // Its status follows at once.
        if asked >= Some(Request::Switched) {
            return;
        }
        let failure = failure.filter(|_| request != Request::Automatic && self.ready().is_none());
        let status = match failure {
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
                return if self.is_automatic(&version) {
                    Status::Idle
                } else {
                    Status::Available { version }
                };
            }
            if is_wanted(Request::Check) {
                let state = self.installation.state().ok();
                let failed = state.and_then(|state| state.failed);
                let reason = failed.map(|failed| failed.reason).unwrap_or_default();
                return Status::InstallFailed { version, reason };
            }
        }
        match self.last.time {
            Some(checked) => Status::Latest { checked },
            None => Status::Idle,
        }
    }

    /// Whether to download the version without being asked.
    fn is_automatic(&self, version: &Version) -> bool {
        let inner = self.shared.lock();
        let declined = inner.declined.get(version);
        let is_declined = declined.is_some_and(|since| since.elapsed() < self.timing.day);
        inner.settings.automatic && !is_declined
    }

    /// Whether the last check found a version that is still to be prepared.
    fn is_unfinished(&self) -> bool {
        self.last
            .offered
            .as_ref()
            .is_some_and(|version| self.is_wanted(version, Request::Automatic).unwrap_or(false))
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
