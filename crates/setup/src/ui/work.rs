//! What the window needs from the installation itself. The window calls everything here on
//! another thread, so that slow disks never stop it.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub trait Work: Send + Sync {
    /// Whether this program removes the application. Known at once, for the title of the window.
    fn uninstalls(&self) -> bool;

    /// What this program would do on this computer. The window appears before the answer when
    /// that takes long.
    fn start(&self) -> Result<Start, Problem>;

    /// Where the application goes when the person, or a script, has chosen this folder. Only for
    /// a first installation.
    fn folder_in(&self, chosen: &Path) -> PathBuf;

    /// Installs, updates or repairs. Leaves the computer as it was unless it succeeds.
    fn install(&self, choice: &Choice, progress: &Progress) -> Result<(), Problem>;

    /// Closes the application, then removes it. Cannot be canceled.
    fn uninstall(&self, delete_data: bool, progress: &Progress) -> Result<(), Problem>;

    /// Starts the installed application.
    fn open(&self) -> io::Result<()>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The version in this program; for the uninstaller, the installed one.
    pub version: String,
    /// Where the application is, or will be unless the person chooses another folder.
    pub folder: PathBuf,
    /// The application is open, and closes when the work begins.
    pub running: bool,
    pub task: Task,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    Install {
        installed: Installed,
        /// Bytes that the installation takes on the disk.
        size: u64,
    },
    Uninstall,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Installed {
    No,
    /// An older version, which this program updates.
    Older(String),
    /// The version in this program, which it repairs.
    Same,
    /// A newer version, which it leaves alone.
    Newer(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub folder: PathBuf,
    pub desktop_shortcut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Downloads and installs WebView2, only where it is missing.
    WebView,
    /// Unpacks and checks the files.
    Files,
    /// Deletes the files, when uninstalling.
    Remove,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    DiskFull {
        needed: u64,
        free: u64,
        /// As the person knows it, for example `D:`.
        drive: String,
    },
    AccessDenied {
        folder: PathBuf,
    },
    /// The chosen folder cannot have the application.
    Folder(Unsuitable),
    /// The package does not match its signed list of files, or is not there in full.
    Damaged,
    /// Built without the key that the package is checked with.
    NoKey,
    WebView,
    /// Windows is older than `required`, for example `Windows 10 22H2`.
    Windows {
        required: String,
    },
    /// The chosen folder has this version already, which stays.
    Newer {
        installed: String,
    },
    /// The application is copying or changing files, and stays open for that.
    Busy,
    InUse {
        /// Name of the program that holds the files, if Windows tells it.
        program: Option<String>,
    },
    /// The application is gone, but not all of its data.
    Data {
        folder: PathBuf,
    },
    /// The application is gone, but its data is not: it is also installed in this folder.
    DataNeeded {
        by: PathBuf,
    },
    /// The application is gone. This folder has the name of one of its versions, but may be of
    /// somebody else, like every other file that stays.
    Kept {
        folder: PathBuf,
    },
    /// Ended because `Progress::canceled` became true.
    Canceled,
    Other {
        code: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsuitable {
    Network,
    Removable,
    /// Belongs to Windows or to all users.
    System,
    /// Has the settings and data.
    Data,
    /// Has files of others.
    Taken,
    TooLong,
    /// There is no such drive.
    Unavailable,
}

impl Problem {
    /// What `--silent` ends with. Named in the winget manifest, so a number never changes its
    /// meaning. 1 and 2 stay free for failures of the program itself and wrong arguments.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Other { .. } => 3,
            Self::DiskFull { .. } => 10,
            Self::AccessDenied { .. } | Self::Folder(_) => 11,
            Self::Damaged | Self::NoKey => 12,
            Self::WebView => 13,
            Self::Windows { .. } => 14,
            Self::InUse { .. } | Self::Busy => 15,
            Self::Canceled => 16,
            Self::Newer { .. } => EXIT_NEWER,
            Self::Data { .. } | Self::DataNeeded { .. } => gf_setup::EXIT_DATA,
            // Nothing is wrong, but a person should know.
            Self::Kept { .. } => 0,
        }
    }
}

/// A newer version is installed.
pub const EXIT_NEWER: u8 = 17;

/// Connects one run with the window that shows it.
pub struct Progress {
    report: Box<dyn Fn(Step, Option<f32>) + Send + Sync>,
    canceled: AtomicBool,
}

impl Progress {
    pub fn new(report: impl Fn(Step, Option<f32>) + Send + Sync + 'static) -> Self {
        Self {
            report: Box::new(report),
            canceled: AtomicBool::new(false),
        }
    }

    /// `done` runs from 0 to 1 within each step, or is `None` while it is not known. Cheap
    /// enough to call for every block of a file.
    pub fn report(&self, step: Step, done: Option<f32>) {
        (self.report)(step, done);
    }

    /// The person has pressed “Cancel”: undo, then return `Problem::Canceled`.
    pub fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Relaxed);
    }
}

impl fmt::Debug for Progress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Progress").finish_non_exhaustive()
    }
}
