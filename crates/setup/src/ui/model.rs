//! What the window shows and how it changes, without any drawing.

use super::messages::{Label, Messages, shorten, size};
use super::work::{Installed, Problem, Start, Step, Task, Unsuitable};
use std::path::PathBuf;

#[derive(Debug)]
pub struct Model {
    pub messages: Messages,
    pub start: Option<Start>,
    pub folder: PathBuf,
    pub desktop_shortcut: bool,
    pub delete_data: bool,
    pub screen: Screen,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    /// Asks before anything happens.
    Ready,
    Working {
        step: Step,
        done: Option<f32>,
        canceling: bool,
    },
    Done,
    Failed(Problem),
    /// The application is there but did not start.
    NotOpened {
        code: String,
    },
}

/// What a control does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Installs, updates, repairs or uninstalls.
    Begin,
    ChangeFolder,
    DesktopShortcut,
    DeleteData,
    Cancel,
    Close,
    Open,
    License,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub version: String,
    pub title: String,
    pub text: String,
    /// Shown before closing the running application.
    pub notice: Option<String>,
    pub middle: Middle,
    /// From left to right; the last one is what the window is for.
    pub buttons: Vec<Button>,
    pub license: Option<Label>,
    pub badge: Option<Badge>,
    pub folder: FolderPose,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Middle {
    None,
    Install {
        title: String,
        folder: String,
        /// The folder in full, for screen readers.
        folder_name: String,
        change: Label,
        /// Tells a screen reader what changes.
        change_name: String,
        shortcut: Label,
        shortcut_on: bool,
    },
    Uninstall {
        data: Label,
        text: String,
        on: bool,
    },
    Progress {
        name: String,
        done: Option<f32>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub action: Action,
    pub label: Label,
    pub look: Look,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Primary,
    Secondary,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    Done,
    Failed,
}

/// The picture of the window tells the state too: while the application is installed, one sheet
/// after the other drops into the folder. Uninstalling takes them out again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FolderPose {
    /// How far the contents stand higher than usual, as a part of the height.
    pub lift: f32,
    /// For every sheet, from the back to the front: 1 in the folder, 0 above it and not visible.
    pub sheets: [f32; 3],
}

impl FolderPose {
    const FULL: Self = Self {
        lift: 0.0,
        sheets: [1.0; 3],
    };
    const EMPTY: Self = Self {
        lift: 0.0,
        sheets: [0.0; 3],
    };

    /// `done` is the part of the work that each sheet stands for.
    fn after(done: f32) -> Self {
        // The first comes at once, so that the person sees that it has begun.
        let sheets = [0.0, 0.36, 0.72].map(|at| f32::from(u8::from(done >= at)));
        Self { lift: 0.0, sheets }
    }
}

const LIFTED: f32 = 0.16;
const LOWERED: f32 = -0.1;

impl Model {
    pub fn new(messages: Messages, start: Result<Start, Problem>) -> Self {
        let (start, screen) = match start {
            Ok(start) => (Some(start), Screen::Ready),
            Err(problem) => (None, Screen::Failed(problem)),
        };
        Self {
            folder: start
                .as_ref()
                .map(|start| start.folder.clone())
                .unwrap_or_default(),
            messages,
            start,
            desktop_shortcut: true,
            delete_data: false,
            screen,
        }
    }

    pub fn uninstalls(&self) -> bool {
        matches!(
            self.start,
            Some(Start {
                task: Task::Uninstall,
                ..
            })
        )
    }

    /// Closing the window would leave something half done.
    pub fn is_busy(&self) -> bool {
        matches!(self.screen, Screen::Working { .. })
    }

    /// The folder can be chosen only for the first installation.
    fn is_new(&self) -> bool {
        matches!(
            self.start,
            Some(Start {
                task: Task::Install {
                    installed: Installed::No,
                    ..
                },
                ..
            })
        )
    }

    pub fn begin(&mut self) {
        self.screen = Screen::Working {
            step: if self.uninstalls() {
                Step::Remove
            } else {
                Step::Files
            },
            done: None,
            canceling: false,
        };
    }

    pub fn cancel(&mut self) {
        if let Screen::Working { canceling, .. } = &mut self.screen {
            *canceling = true;
        }
    }

    /// Within a step the progress never goes back.
    pub fn report(&mut self, to: Step, at: Option<f32>) {
        if let Screen::Working { step, done, .. } = &mut self.screen {
            let at = at.map(|at| at.clamp(0.0, 1.0));
            *done = match (*done, at) {
                (Some(before), Some(now)) if *step == to => Some(before.max(now)),
                _ => at,
            };
            *step = to;
        }
    }

    pub fn finish(&mut self, result: Result<(), Problem>) {
        self.screen = match result {
            Ok(()) => Screen::Done,
            Err(Problem::Canceled) => Screen::Ready,
            Err(Problem::Newer { installed: newer }) => {
                if let Some(Start {
                    task: Task::Install { installed, .. },
                    ..
                }) = &mut self.start
                {
                    *installed = Installed::Newer(newer);
                }
                Screen::Ready
            }
            Err(problem) => Screen::Failed(problem),
        };
    }

    /// Only a first installation can choose; an update stays where the application is.
    pub fn set_folder(&mut self, folder: PathBuf) {
        if self.is_new() {
            self.folder = folder;
            // The old reason, such as a full disk, belongs to the old folder.
            if matches!(self.screen, Screen::Failed(_)) {
                self.screen = Screen::Ready;
            }
        }
    }

    pub fn view(&self) -> View {
        let mut view = View {
            version: self
                .start
                .as_ref()
                .map(|start| start.version.clone())
                .unwrap_or_default(),
            title: String::new(),
            text: String::new(),
            notice: None,
            middle: Middle::None,
            buttons: Vec::new(),
            license: None,
            badge: None,
            folder: FolderPose::FULL,
        };
        match (&self.screen, &self.start) {
            (Screen::Failed(problem), _) => self.failed(&mut view, problem),
            (Screen::NotOpened { code }, _) => {
                view.badge = Some(Badge::Failed);
                view.title = self.text("failed.open");
                view.text = self.format("failed.otherText", &[("code", code)]);
                view.buttons = vec![
                    self.secondary(Action::Close, "action.close"),
                    self.button(Action::Open, "action.retry", Look::Primary),
                ];
            }
            (_, None) => {}
            (Screen::Ready, Some(start)) => self.ready(&mut view, start),
            (Screen::Done, Some(start)) => self.done(&mut view, start),
            (
                Screen::Working {
                    step,
                    done,
                    canceling,
                },
                Some(start),
            ) => {
                view.title = self.text(match &start.task {
                    Task::Uninstall => "working.uninstall",
                    Task::Install { installed, .. } => match installed {
                        Installed::No => "working.install",
                        Installed::Older(_) => "working.update",
                        Installed::Same | Installed::Newer(_) => "working.repair",
                    },
                });
                view.text = self.text(match step {
                    _ if *canceling => "step.canceling",
                    Step::Files => "step.files",
                    Step::WebView => "step.webview",
                    Step::Remove => "step.remove",
                });
                view.middle = Middle::Progress {
                    name: self.text("working.progress"),
                    done: *done,
                };
                view.folder = match (step, *done) {
                    (Step::Remove, None) => FolderPose::EMPTY,
                    (Step::Remove, Some(done)) => FolderPose::after(1.0 - done),
                    (Step::Files, Some(done)) => FolderPose::after(done),
                    (Step::Files, None) | (Step::WebView, _) => FolderPose::after(0.0),
                };
                if *step != Step::Remove {
                    let mut cancel = self.secondary(Action::Cancel, "action.cancel");
                    cancel.enabled = !canceling;
                    view.buttons = vec![cancel];
                }
            }
        }
        view
    }

    fn ready(&self, view: &mut View, start: &Start) {
        let version = start.version.as_str();
        let notice = start.running.then(|| self.text("notice.running"));
        let Task::Install {
            installed,
            size: needed,
        } = &start.task
        else {
            view.title = self.text("uninstall.title");
            // The title says the rest.
            view.text = notice.unwrap_or_else(|| self.text("uninstall.text"));
            view.middle = Middle::Uninstall {
                data: self.messages.label("uninstall.data"),
                text: self.text("uninstall.dataText"),
                on: self.delete_data,
            };
            view.buttons = vec![
                self.secondary(Action::Close, "action.cancel"),
                self.button(Action::Begin, "uninstall.action", Look::Danger),
            ];
            return;
        };
        view.notice = notice;
        let begin = match installed {
            Installed::No => {
                view.title = self.text("install.title");
                view.text = self.format("install.text", &[("size", &size(*needed))]);
                let folder = self.folder.display().to_string();
                view.middle = Middle::Install {
                    title: self.text("install.location"),
                    folder: folder.clone(),
                    folder_name: self.format("install.locationDescription", &[("folder", &folder)]),
                    change: self.messages.label("install.change"),
                    change_name: self.text("install.changeDescription"),
                    shortcut: self.messages.label("install.shortcut"),
                    shortcut_on: self.desktop_shortcut,
                };
                "install.action"
            }
            Installed::Older(from) => {
                view.title = self.text("update.title");
                view.text = self.format("update.text", &[("from", from), ("to", version)]);
                "update.action"
            }
            Installed::Same => {
                view.title = self.text("repair.title");
                view.text = self.format("repair.text", &[("version", version)]);
                "repair.action"
            }
            Installed::Newer(newer) => {
                view.title = self.text("newer.title");
                view.text =
                    self.format("newer.text", &[("installed", newer), ("version", version)]);
                view.notice = None;
                view.buttons = vec![
                    self.secondary(Action::Close, "action.close"),
                    self.button(Action::Open, "done.open", Look::Primary),
                ];
                return;
            }
        };
        view.buttons = vec![self.button(Action::Begin, begin, Look::Primary)];
        view.license = Some(self.messages.label("install.license"));
    }

    fn done(&self, view: &mut View, start: &Start) {
        view.badge = Some(Badge::Done);
        view.folder.lift = LIFTED;
        let (title, text) = match &start.task {
            Task::Uninstall => {
                view.folder = FolderPose::EMPTY;
                let text = if self.delete_data {
                    "done.uninstallAllText"
                } else {
                    "done.uninstallText"
                };
                ("done.uninstall", text)
            }
            Task::Install { installed, .. } => match installed {
                Installed::No => ("done.install", "done.installText"),
                Installed::Older(_) => ("done.update", "done.updateText"),
                Installed::Same | Installed::Newer(_) => ("done.repair", "done.repairText"),
            },
        };
        view.title = self.text(title);
        view.text = self.format(text, &[("version", &start.version)]);
        view.buttons = vec![if self.uninstalls() {
            self.button(Action::Close, "action.close", Look::Primary)
        } else {
            self.button(Action::Open, "done.open", Look::Primary)
        }];
    }

    fn failed(&self, view: &mut View, problem: &Problem) {
        view.badge = Some(Badge::Failed);
        view.folder.lift = LOWERED;
        let short = |name: &str| {
            // Inside a sentence, where the window cannot measure it on its own.
            shorten(name, |text| {
                text.chars()
                    .map(|c| if c.is_ascii() { 1 } else { 2 })
                    .sum::<usize>()
                    <= 34
            })
        };
        let uninstalls = self.uninstalls();
        let mut other_folder = false;
        let (title, text) = match problem {
            Problem::DiskFull {
                needed,
                free,
                drive,
            } => {
                other_folder = true;
                let (needed, free) = (size(*needed), size(*free));
                let values = [
                    ("needed", needed.as_str()),
                    ("free", &free),
                    ("drive", drive),
                ];
                (
                    "failed.diskFull",
                    self.format("failed.diskFullText", &values),
                )
            }
            Problem::AccessDenied { folder } => {
                other_folder = true;
                let key = if self.is_new() {
                    "failed.accessDeniedText"
                } else {
                    "failed.accessDeniedInstalledText"
                };
                (
                    "failed.accessDenied",
                    self.format(key, &[("folder", &short(&folder.display().to_string()))]),
                )
            }
            Problem::Folder(reason) => (
                "failed.folder",
                self.text(match reason {
                    Unsuitable::Network => "failed.folderNetwork",
                    Unsuitable::Removable => "failed.folderRemovable",
                    Unsuitable::System => "failed.folderSystem",
                    Unsuitable::Data => "failed.folderData",
                    Unsuitable::TooLong => "failed.folderTooLong",
                    Unsuitable::Unavailable => "failed.folderUnavailable",
                }),
            ),
            Problem::Damaged => ("failed.damaged", self.text("failed.damagedText")),
            Problem::NoKey => ("failed.noKey", self.text("failed.noKeyText")),
            Problem::Busy => ("failed.busy", self.text("failed.busyText")),
            Problem::Data { folder } => {
                view.folder = FolderPose::EMPTY;
                let folder = short(&folder.display().to_string());
                (
                    "failed.data",
                    self.format("failed.dataText", &[("folder", &folder)]),
                )
            }
            Problem::WebView => ("failed.webview", self.text("failed.webviewText")),
            Problem::Windows { required } => (
                "failed.windows",
                self.format("failed.windowsText", &[("required", required)]),
            ),
            Problem::InUse { program: None } => ("failed.inUse", self.text("failed.inUseText")),
            Problem::InUse {
                program: Some(program),
            } => (
                "failed.inUse",
                self.format("failed.inUseByText", &[("program", &short(program))]),
            ),
            Problem::Other { code } => (
                if uninstalls {
                    "failed.uninstall"
                } else {
                    "failed.install"
                },
                self.format("failed.otherText", &[("code", code)]),
            ),
            // Handled by `finish`.
            Problem::Canceled | Problem::Newer { .. } => ("step.canceling", String::new()),
        };
        view.title = self.text(title);
        view.text = text;
        // Trying again would end the same way.
        let is_final = matches!(
            problem,
            Problem::Windows { .. } | Problem::NoKey | Problem::Data { .. }
        );
        view.buttons = if self.start.is_none() || is_final {
            vec![self.button(Action::Close, "action.close", Look::Primary)]
        } else if matches!(problem, Problem::Folder(_)) && self.is_new() {
            vec![
                self.secondary(Action::Close, "action.close"),
                self.button(Action::ChangeFolder, "action.location", Look::Primary),
            ]
        } else {
            vec![
                if other_folder && self.is_new() {
                    self.secondary(Action::ChangeFolder, "action.location")
                } else {
                    self.secondary(Action::Close, "action.close")
                },
                self.button(Action::Begin, "action.retry", Look::Primary),
            ]
        };
    }

    fn text(&self, key: &str) -> String {
        self.messages.text(key).to_owned()
    }

    fn format(&self, key: &str, values: &[(&str, &str)]) -> String {
        self.messages.format(key, values)
    }

    fn button(&self, action: Action, key: &str, look: Look) -> Button {
        Button {
            action,
            label: self.messages.label(key),
            look,
            enabled: true,
        }
    }

    fn secondary(&self, action: Action, key: &str) -> Button {
        self.button(action, key, Look::Secondary)
    }
}

impl View {
    /// Every label on the window, for its keys.
    pub fn labels(&self) -> Vec<(Action, &Label)> {
        let mut labels: Vec<_> = self
            .buttons
            .iter()
            .filter(|button| button.enabled)
            .map(|button| (button.action, &button.label))
            .collect();
        match &self.middle {
            Middle::Install {
                change, shortcut, ..
            } => {
                labels.push((Action::ChangeFolder, change));
                labels.push((Action::DesktopShortcut, shortcut));
            }
            Middle::Uninstall { data, .. } => labels.push((Action::DeleteData, data)),
            Middle::None | Middle::Progress { .. } => {}
        }
        labels.extend(self.license.iter().map(|label| (Action::License, label)));
        labels
    }

    /// What Enter does when the focus is not on a button.
    pub fn main_button(&self) -> Option<&Button> {
        self.buttons.last().filter(|button| button.enabled)
    }

    /// Where the focus starts. What cannot be undone must not be one careless Enter away.
    pub fn first_focus(&self) -> Option<Action> {
        let main = self.buttons.last()?;
        match main.look {
            Look::Danger => self.buttons.first().map(|button| button.action),
            Look::Primary | Look::Secondary => Some(main.action),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::messages::Language;
    use super::*;
    use std::collections::HashSet;
    use std::path::Path;

    fn model(task: Task) -> Model {
        let start = Start {
            version: "1.0.0".to_owned(),
            folder: PathBuf::from("Programs/GoodFiles"),
            running: false,
            task,
        };
        Model::new(Messages::new(Language::English), Ok(start))
    }

    fn install(installed: Installed) -> Model {
        model(Task::Install {
            installed,
            size: 190_840_832,
        })
    }

    fn actions(model: &Model) -> Vec<Action> {
        let view = model.view();
        view.buttons.iter().map(|button| button.action).collect()
    }

    #[test]
    fn the_task_depends_on_what_is_installed() {
        for (installed, title, main) in [
            (Installed::No, "Install GoodFiles", "Install"),
            (
                Installed::Older("0.9.0".into()),
                "Update GoodFiles",
                "Update",
            ),
            (Installed::Same, "Repair GoodFiles", "Repair"),
        ] {
            let view = install(installed).view();
            assert_eq!(view.title, title);
            assert_eq!(view.main_button().unwrap().label.text, main);
            assert_eq!(view.main_button().unwrap().action, Action::Begin);
        }
        let newer = install(Installed::Newer("2.0.0".into()));
        assert!(!actions(&newer).contains(&Action::Begin));
        assert!(newer.view().text.contains("2.0.0"));
        // Only a first installation can choose where to go.
        let can_choose = |model: Model| matches!(model.view().middle, Middle::Install { .. });
        assert!(can_choose(install(Installed::No)));
        assert!(!can_choose(install(Installed::Same)));
    }

    #[test]
    fn an_installation_can_be_canceled_once_and_starts_over() {
        let mut model = install(Installed::No);
        model.begin();
        assert_eq!(actions(&model), [Action::Cancel]);
        assert!(model.view().buttons[0].enabled);
        model.cancel();
        assert!(!model.view().buttons[0].enabled);
        // Reports that were on their way do not enable the button again.
        model.report(Step::Files, Some(0.5));
        assert!(!model.view().buttons[0].enabled);
        model.finish(Err(Problem::Canceled));
        assert_eq!(model.screen, Screen::Ready);
    }

    #[test]
    fn uninstalling_starts_at_cancel_and_cannot_be_canceled_later() {
        let mut model = model(Task::Uninstall);
        let view = model.view();
        assert_eq!(view.first_focus(), Some(Action::Close));
        assert_eq!(view.main_button().unwrap().look, Look::Danger);
        assert!(!model.delete_data);
        model.begin();
        assert!(actions(&model).is_empty());
        model.finish(Ok(()));
        assert_eq!(actions(&model), [Action::Close]);
    }

    #[test]
    fn progress_never_goes_back_within_a_step() {
        let mut model = install(Installed::No);
        model.begin();
        let done = |model: &Model| match model.view().middle {
            Middle::Progress { done, .. } => done,
            _ => panic!(),
        };
        model.report(Step::Files, Some(0.6));
        model.report(Step::Files, Some(0.4));
        assert_eq!(done(&model), Some(0.6));
        model.report(Step::WebView, None);
        assert_eq!(done(&model), None);
        model.report(Step::WebView, Some(0.1));
        assert_eq!(done(&model), Some(0.1));
    }

    #[test]
    fn every_failure_says_what_to_do_and_can_be_tried_again() {
        let problems = [
            Problem::DiskFull {
                needed: 1 << 28,
                free: 1 << 20,
                drive: "D:".to_owned(),
            },
            Problem::AccessDenied {
                folder: PathBuf::from("x"),
            },
            Problem::Damaged,
            Problem::WebView,
            Problem::Busy,
            Problem::Other {
                code: "0x80070005".to_owned(),
            },
        ];
        for mut model in [
            install(Installed::No),
            install(Installed::Same),
            model(Task::Uninstall),
        ] {
            for problem in &problems {
                model.finish(Err(problem.clone()));
                let view = model.view();
                assert!(!view.text.is_empty() && !view.text.contains('{'));
                assert_eq!(view.main_button().unwrap().action, Action::Begin);
                assert_eq!(view.badge, Some(Badge::Failed));
            }
        }
        let codes: HashSet<_> = problems.iter().map(Problem::exit_code).collect();
        assert_eq!(codes.len(), problems.len());
    }

    #[test]
    fn a_computer_that_is_too_old_offers_only_to_close() {
        let required = "Windows 10 22H2".to_owned();
        let messages = Messages::new(Language::English);
        let model = Model::new(messages, Err(Problem::Windows { required }));
        assert_eq!(actions(&model), [Action::Close]);
        assert!(model.view().text.contains("Windows 10 22H2"));
    }

    #[test]
    fn a_full_disk_leads_to_another_folder() {
        let mut model = install(Installed::No);
        model.finish(Err(Problem::DiskFull {
            needed: 2,
            free: 1,
            drive: "C:".to_owned(),
        }));
        assert_eq!(actions(&model), [Action::ChangeFolder, Action::Begin]);
        model.set_folder("Tools/GoodFiles".into());
        assert_eq!(model.screen, Screen::Ready);
        assert_eq!(model.folder, Path::new("Tools/GoodFiles"));
        // The same folder again would not help here.
        model.finish(Err(Problem::Folder(Unsuitable::Network)));
        assert_eq!(actions(&model), [Action::Close, Action::ChangeFolder]);
    }

    #[test]
    fn a_newer_version_in_the_chosen_folder_stays() {
        let mut model = install(Installed::No);
        model.begin();
        model.finish(Err(Problem::Newer {
            installed: "2.0.0".to_owned(),
        }));
        assert_eq!(actions(&model), [Action::Close, Action::Open]);
        assert!(model.view().text.contains("2.0.0"));
    }

    #[test]
    fn the_sheets_drop_into_the_folder_as_the_work_goes_on() {
        let mut model = install(Installed::No);
        assert_eq!(model.view().folder.sheets, [1.0; 3]);
        model.begin();
        let mut seen = Vec::new();
        for done in [None, Some(0.2), Some(0.5), Some(0.99)] {
            model.report(Step::Files, done);
            seen.push(model.view().folder.sheets.iter().sum::<f32>());
        }
        assert_eq!(seen, [1.0, 1.0, 2.0, 3.0]);
        model.finish(Ok(()));
        assert_eq!(model.view().folder.sheets, [1.0; 3]);

        let mut model = self::model(Task::Uninstall);
        model.begin();
        model.report(Step::Remove, Some(0.5));
        assert_eq!(model.view().folder.sheets, [1.0, 1.0, 0.0]);
        model.finish(Ok(()));
        assert_eq!(model.view().folder.sheets, [0.0; 3]);
    }

    #[test]
    fn no_letter_presses_two_controls() {
        for language in [Language::Chinese, Language::English] {
            for task in [
                Task::Install {
                    installed: Installed::No,
                    size: 1,
                },
                Task::Uninstall,
            ] {
                let mut model = model(task);
                model.messages = Messages::new(language);
                for failed in [false, true] {
                    if failed {
                        model.finish(Err(Problem::AccessDenied {
                            folder: PathBuf::new(),
                        }));
                    }
                    let view = model.view();
                    let keys: Vec<_> = view
                        .labels()
                        .iter()
                        .filter_map(|(_, label)| label.key)
                        .collect();
                    assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
                }
            }
        }
        for language in [Language::Chinese, Language::English] {
            let messages = Messages::new(language);
            let key = |name| messages.label(name).key;
            assert_eq!(key("install.change"), key("install.changeDescription"));
        }
    }
}
