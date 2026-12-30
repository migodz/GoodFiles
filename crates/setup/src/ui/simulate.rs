//! Every state of the window without an installation, for tests and pictures.

use super::model::{Model, Screen};
use super::work::{Application, Choice, Installed, Problem, Progress, Start, Step, Task, Work};
use std::io;
use std::path::PathBuf;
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
}

pub const NAMES: &[&str] = &[
    "install",
    "install-long-path",
    "install-focus",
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
    "damaged",
    "no-webview",
    "old-windows",
    "in-use",
    "install-error",
    "uninstall",
    "uninstall-data",
    "uninstall-running",
    "uninstall-transferring",
    "uninstall-focus",
    "uninstalling",
    "uninstalled",
    "uninstalled-all",
    "uninstall-error",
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
                    "update" | "update-running" | "updated" | "in-use" => {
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
            application: match name {
                "update-running" | "uninstall-running" => Application::Running,
                "uninstall-transferring" => Application::Transferring,
                _ => Application::Closed,
            },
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
            "damaged" => Some(Problem::Damaged),
            "no-webview" => Some(Problem::WebView),
            "old-windows" => Some(Problem::Windows {
                required: "Windows 10 1809".to_owned(),
            }),
            "in-use" => Some(Problem::InUse {
                program: Some("Code.exe".to_owned()),
            }),
            "install-error" | "uninstall-error" => Some(Problem::Other {
                code: "0x80070057".to_owned(),
            }),
            _ => None,
        };
        Some(Self {
            start: match &problem {
                Some(problem @ Problem::Windows { .. }) => Err(problem.clone()),
                _ => Ok(start),
            },
            webview: matches!(name, "webview" | "no-webview"),
            result: problem.map_or(Ok(()), Err),
            pace: Duration::from_millis(40),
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
            "uninstalling" => model.screen = working(Step::Remove, Some(0.4), false),
            "installed" | "updated" | "repaired" | "uninstalled" => model.screen = Screen::Done,
            "uninstall-data" => model.delete_data = true,
            "uninstalled-all" => {
                model.delete_data = true;
                model.screen = Screen::Done;
            }
            _ => {
                if let Err(problem) = &self.result {
                    model.screen = Screen::Failed(problem.clone());
                }
            }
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
    fn start(&self) -> Result<Start, Problem> {
        self.start.clone()
    }

    fn install(&self, _: &Choice, progress: &Progress) -> Result<(), Problem> {
        self.run(Step::Files, progress)?;
        if self.webview {
            self.run(Step::WebView, progress)?;
        }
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
