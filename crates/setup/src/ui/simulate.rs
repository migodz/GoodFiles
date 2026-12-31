//! Every state of the window without an installation, for tests and pictures.

use super::model::{Model, Screen};
use super::work::{Choice, Installed, Problem, Progress, Start, Step, Task, Unsuitable, Work};
use std::io;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

/// Pretends to work for a few seconds.
#[derive(Debug, Clone)]
pub struct Simulation {
    pub start: Result<Start, Problem>,
    /// Whether WebView2 is missing.
    pub webview: bool,
    /// How the work ends.
    pub result: Result<(), Problem>,
    /// Time for each of a hundred steps.
    pub pace: Duration,
    /// Time until it is known what is installed.
    pub delay: Duration,
}

pub const NAMES: &[&str] = &[
    "install",
    "install-long-path",
    "install-focus",
    "install-tip",
    "update",
    "update-running",
    "repair",
    "newer",
    "files",
    "webview",
    "canceling",
    "installed",
    "updated",
    "repaired",
    "disk-full",
    "access-denied",
    "wrong-folder",
    "damaged",
    "no-key",
    "no-webview",
    "old-windows",
    "in-use",
    "busy",
    "install-error",
    "not-opened",
    "install-running",
    "uninstall",
    "uninstall-data",
    "uninstall-running",
    "uninstall-focus",
    "uninstalling",
    "uninstalling-tip",
    "uninstalled",
    "uninstalled-all",
    "uninstall-error",
    "uninstall-data-error",
    "uninstall-data-needed",
    "uninstalled-kept",
];

impl Simulation {
    /// The work behind a state; a state after the first page begins at that page.
    pub fn named(name: &str) -> Option<Self> {
        if !NAMES.contains(&name) {
            return None;
        }
        let folder = PathBuf::from(match name {
            "install-long-path" => {
                r"D:\软件\Portable Applications\2026\设计部门的共享工具\Programs\GoodFiles"
            }
            _ => r"C:\Users\name\AppData\Local\Programs\GoodFiles",
        });
        let task = if name.starts_with("uninstall") {
            Task::Uninstall
        } else {
            Task::Install {
                installed: match name {
                    "update" | "update-running" | "updated" | "in-use" | "busy" => {
                        Installed::Older("0.9.2".to_owned())
                    }
                    "repair" | "repaired" => Installed::Same,
                    "newer" => Installed::Newer("1.2.0".to_owned()),
                    _ => Installed::No,
                },
                size: 190_840_832,
            }
        };
        let start = Start {
            version: "1.0.0".to_owned(),
            running: matches!(
                name,
                "install-running" | "update-running" | "uninstall-running"
            ),
            folder: folder.clone(),
            task,
        };
        let problem = match name {
            "disk-full" => Some(Problem::DiskFull {
                needed: 190_840_832,
                free: 100_663_296,
                drive: "C:".to_owned(),
            }),
            "access-denied" => Some(Problem::AccessDenied { folder }),
            "wrong-folder" => Some(Problem::Folder(Unsuitable::System)),
            "damaged" => Some(Problem::Damaged),
            "no-key" => Some(Problem::NoKey),
            "no-webview" => Some(Problem::WebView),
            "old-windows" => Some(Problem::Windows {
                required: "Windows 10 22H2".to_owned(),
            }),
            "in-use" => Some(Problem::InUse {
                program: Some("Code.exe".to_owned()),
            }),
            "busy" => Some(Problem::Busy),
            "uninstall-data-error" => Some(Problem::Data {
                folder: r"C:\Users\name\AppData\Local\GoodFiles".into(),
            }),
            "uninstall-data-needed" => Some(Problem::DataNeeded {
                by: r"D:\Tools\GoodFiles".into(),
            }),
            "uninstalled-kept" => Some(Problem::Kept {
                folder: r"C:\Users\name\AppData\Local\Programs\GoodFiles\versions\3.1.4".into(),
            }),
            "install-error" | "uninstall-error" => Some(Problem::Other {
                code: "0x80070057".to_owned(),
            }),
            _ => None,
        };
        Some(Self {
            start: match &problem {
                Some(problem @ (Problem::Windows { .. } | Problem::NoKey)) => Err(problem.clone()),
                _ => Ok(start),
            },
            webview: matches!(name, "webview" | "no-webview"),
            result: problem.map_or(Ok(()), Err),
            pace: Duration::from_millis(40),
            delay: Duration::ZERO,
        })
    }

    /// Brings a model that has just started to the page of a state.
    pub fn advance(&self, name: &str, model: &mut Model) {
        let working = |step, done, canceling| Screen::Working {
            step,
            done,
            canceling,
        };
        match name {
            "files" => model.screen = working(Step::Files, Some(0.62), false),
            "webview" => model.screen = working(Step::WebView, None, false),
            "canceling" => model.screen = working(Step::Files, Some(0.38), true),
            "uninstalling" | "uninstalling-tip" => {
                model.screen = working(Step::Remove, Some(0.4), false)
            }
            "installed" | "updated" | "repaired" | "uninstalled" => model.screen = Screen::Done,
            "not-opened" => model.not_opened("0x800704C7".to_owned()),
            "uninstall-data" => model.delete_data = true,
            "uninstalled-all" => {
                model.delete_data = true;
                model.screen = Screen::Done;
            }
            _ if model.start.is_some() => {
                if let Err(problem) = &self.result {
                    model.begin();
                    model.finish(Err(problem.clone()));
                }
            }
            _ => {}
        }
    }

    fn run(&self, step: Step, progress: &Progress) -> Result<(), Problem> {
        for done in 0..=100 {
            if progress.canceled() {
                return Err(Problem::Canceled);
            }
            let known = step != Step::WebView;
            progress.report(step, known.then_some(done as f32 / 100.0));
            sleep(self.pace);
        }
        Ok(())
    }
}

impl Work for Simulation {
    fn uninstalls(&self) -> bool {
        matches!(
            self.start,
            Ok(Start {
                task: Task::Uninstall,
                ..
            })
        )
    }

    fn start(&self) -> Result<Start, Problem> {
        sleep(self.delay);
        self.start.clone()
    }

    fn folder_in(&self, chosen: &Path) -> PathBuf {
        chosen.join("GoodFiles")
    }

    fn install(&self, _: &Choice, progress: &Progress) -> Result<(), Problem> {
        if self.webview {
            self.run(Step::WebView, progress)?;
        }
        self.run(Step::Files, progress)?;
        self.result.clone()
    }

    fn uninstall(&self, _: bool, progress: &Progress) -> Result<(), Problem> {
        self.run(Step::Remove, progress)?;
        self.result.clone()
    }

    fn open(&self) -> io::Result<()> {
        Ok(())
    }
}
