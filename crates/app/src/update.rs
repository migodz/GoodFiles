//! Connects the updater with the interface and its settings. See installer/README.md.

#[cfg(test)]
mod tests;

use gf_contracts::app::{
    CheckForUpdate, DownloadUpdate, GetUpdateStatus, InstallUpdate, UpdateStatus,
};
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_install::{AFTER_EXIT, Installation};
use gf_runtime::{Builder, Context, Module, Result};
use gf_updater::{Channel, Settings, Status, Updater};
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::UNIX_EPOCH;

const AUTOMATIC: &str = "settings.autoUpdate";
const CHANNEL: &str = "settings.updateChannel";

/// What an update asks of the application that runs. Called on worker threads.
pub trait Host: Send + Sync + 'static {
    /// Whether a file operation is unfinished, also one that is paused or asks something.
    fn is_busy(&self) -> bool;

    /// Stores what is open and ends the application. Answers `false`, and ends nothing, when a
    /// file operation has begun in the meantime.
    fn quit(&self) -> bool;
}

struct Engine {
    installation: Installation,
    updater: Updater,
}

type Report = Box<dyn Fn(&Status) + Send>;
type Start = Box<dyn Fn(Settings, Report) -> Option<Engine> + Send + Sync>;

/// The part of `app` that is about updates.
#[derive(Clone)]
pub struct Updates(Arc<Shared>);

struct Shared {
    host: Box<dyn Host>,
    start: Start,
    /// Empty until the first window has appeared. `None` in a copy that is not updated.
    engine: OnceLock<Option<Engine>>,
    /// Held from reading the settings until the updater has them, so that the last ones stay.
    settings: Mutex<()>,
    /// Whether the application ends for an update. Held while that is decided.
    leaving: Mutex<bool>,
}

impl Updates {
    #[cfg(windows)]
    pub fn new(host: impl Host) -> Self {
        Self::with(host, Box::new(start))
    }

    fn with(host: impl Host, start: Start) -> Self {
        Self(Arc::new(Shared {
            host: Box::new(host),
            start,
            engine: OnceLock::new(),
            settings: Mutex::default(),
            leaving: Mutex::default(),
        }))
    }

    /// Call it on a worker thread when the first window has appeared, which must not wait for
    /// any of this. Further calls do nothing.
    pub fn begin(&self, context: &Context) {
        self.0.begin(context);
    }

    #[cfg(test)]
    pub fn has_begun(&self) -> bool {
        self.0.engine.get().is_some()
    }
}

impl Module for Updates {
    fn name(&self) -> &'static str {
        "app"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let shared = self.0.clone();
        builder.command::<GetUpdateStatus>(move |_, _| Ok(shared.status()));
        let shared = self.0.clone();
        builder.command::<CheckForUpdate>(move |context, _| shared.ask(context, Updater::check));
        let shared = self.0.clone();
        builder.command::<DownloadUpdate>(move |context, _| shared.ask(context, Updater::download));
        let shared = self.0.clone();
        builder.command::<InstallUpdate>(move |_, _| shared.install());
        let shared = self.0.clone();
        builder.on::<SettingsChanged>(move |context, changed| {
            let concerns = |key: &str| {
                changed.values.contains_key(key) || changed.reset.iter().any(|it| it == key)
            };
            if concerns(AUTOMATIC) || concerns(CHANNEL) {
                shared.configure(context);
            }
        });
    }
}

impl Shared {
    fn begin(&self, context: &Context) -> Option<&Engine> {
        if let Some(engine) = self.engine.get() {
            return engine.as_ref();
        }
        let _reading = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        let start = || {
            // The thread of the updater lives as long as the runtime, which it must not keep.
            let weak = context.downgrade();
            let report = move |status: &Status| {
                if let Some(context) = weak.upgrade() {
                    context.emit(shown(status));
                }
            };
            (self.start)(read(context), Box::new(report))
        };
        self.engine.get_or_init(start).as_ref()
    }

    fn running(&self) -> Option<&Engine> {
        self.engine.get()?.as_ref()
    }

    fn status(&self) -> UpdateStatus {
        let engine = self.running();
        engine.map_or(UpdateStatus::Idle, |engine| shown(&engine.updater.status()))
    }

    fn ask(&self, context: &Context, request: fn(&Updater)) -> Result<UpdateStatus> {
        let engine = self.begin(context).ok_or(ErrorCode::Unavailable)?;
        request(&engine.updater);
        Ok(self.status())
    }

    fn configure(&self, context: &Context) {
        let _reading = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(engine) = self.running() {
            engine.updater.configure(read(context));
        }
    }

    fn install(&self) -> Result<Empty> {
        let mut leaving = self.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        if *leaving {
            return Ok(Empty {});
        }
        let is_ready = |it: &&Engine| matches!(it.updater.status(), Status::Ready { .. });
        let engine = self.running().filter(is_ready);
        let engine = engine.ok_or(ErrorCode::NotFound)?;
        if self.host.is_busy() {
            return Err(ErrorCode::InUse.into());
        }
        // Before anything closes: when security software blocks it, the application goes on. And
        // only a program that the visible application has started may show a window in front.
        let program = engine.installation.launcher();
        let mut launcher = Command::new(&program)
            .arg(AFTER_EXIT)
            .spawn()
            .map_err(|error| {
                let mut error = ErrorInfo::from_io(&error).at(program.to_string_lossy());
                if error.code == ErrorCode::NotFound {
                    // The installation is damaged. The other would say that no version is ready.
                    error.code = ErrorCode::Corrupt;
                }
                error
            })?;
        if !self.host.quit() {
            // It has only waited so far. Otherwise it would open another window.
            let _ = launcher.kill();
            let _ = launcher.wait();
            return Err(ErrorCode::InUse.into());
        }
        *leaving = true;
        Ok(Empty {})
    }
}

/// Reads the file of the settings.
fn read(context: &Context) -> Settings {
    let stored = context.call::<GetSettings>(Empty {});
    settings_of(&stored.map(|stored| stored.values).unwrap_or_default())
}

/// Names and defaults are registered in docs/architecture/modules.md.
fn settings_of(values: &BTreeMap<String, Value>) -> Settings {
    let is = |key: &str, value: Value| values.get(key) == Some(&value);
    Settings {
        automatic: !is(AUTOMATIC, false.into()),
        channel: if is(CHANNEL, "preview".into()) {
            Channel::Preview
        } else {
            Channel::Stable
        },
    }
}

/// The reasons stay here: the interface says what the person can do.
fn shown(status: &Status) -> UpdateStatus {
    let text = ToString::to_string;
    match status {
        Status::Idle => UpdateStatus::Idle,
        Status::Checking => UpdateStatus::Checking,
        Status::Latest { checked } => UpdateStatus::Latest {
            checked_ms: checked
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_millis() as i64),
        },
        Status::Available { version } => UpdateStatus::Available {
            version: text(version),
        },
        Status::Downloading { version, percent } => UpdateStatus::Downloading {
            version: text(version),
            percent: *percent,
        },
        Status::Ready { version } => UpdateStatus::Ready {
            version: text(version),
        },
        Status::CheckFailed { .. } => UpdateStatus::CheckFailed,
        Status::InstallFailed { version, .. } => UpdateStatus::InstallFailed {
            version: text(version),
        },
        Status::Managed => UpdateStatus::Managed,
    }
}

/// The key whose signature a release needs, or several while it is being replaced, separated by
/// commas. The workflow of a release sets it. A build without one is never updated.
#[cfg(windows)]
const KEYS: Option<&str> = option_env!("GOODFILES_PUBLIC_KEY");

/// Only for a copy in the folder of an installation, never for `cargo run`.
#[cfg(windows)]
fn start(settings: Settings, report: Report) -> Option<Engine> {
    let installation = Installation::current()?;
    let keys = KEYS.map(str::to_owned);
    // For tests, which make a new key every time.
    #[cfg(debug_assertions)]
    let keys = keys.or_else(|| std::env::var("GOODFILES_PUBLIC_KEY").ok());
    let keys: Vec<_> = keys?
        .split(',')
        .filter_map(|key| key.parse().ok())
        .collect();
    if keys.is_empty() {
        return None;
    }
    let data = gf_runtime::data_folder();
    let _ = std::fs::create_dir_all(&data);
    let setup = gf_updater::Setup {
        installation: Some(installation.clone()),
        keys,
        data,
        settings,
    };
    let updater = Updater::start(setup, gf_updater::Internet, report).ok()?;
    Some(Engine {
        installation,
        updater,
    })
}
