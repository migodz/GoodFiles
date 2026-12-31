//! `--silent`: the same work without a window, for winget and scripts.

use super::arguments::Arguments;
use super::work::{Choice, EXIT_NEWER, Installed, Progress, Task, Work};

/// Returns the exit code.
pub fn run(work: &dyn Work, arguments: &Arguments) -> u8 {
    let progress = Progress::new(|_, _| {});
    let done = work.start().and_then(|start| match start.task {
        Task::Uninstall => work.uninstall(arguments.delete_data, &progress).map(|()| 0),
        Task::Install {
            installed: Installed::Newer(_),
            ..
        } => Ok(EXIT_NEWER),
        Task::Install { installed, .. } => {
            let choice = Choice {
                // An update stays where the application is.
                folder: match (&arguments.folder, installed) {
                    (Some(folder), Installed::No) => work.folder_in(folder),
                    _ => start.folder,
                },
                desktop_shortcut: !arguments.no_desktop_shortcut,
            };
            work.install(&choice, &progress).map(|()| 0)
        }
    });
    done.unwrap_or_else(|problem| problem.exit_code())
}

#[cfg(test)]
mod tests {
    use super::super::work::{Problem, Start};
    use super::*;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    struct Recorder {
        start: Result<Start, Problem>,
        result: Result<(), Problem>,
        calls: Mutex<Vec<String>>,
    }

    impl Work for Recorder {
        fn uninstalls(&self) -> bool {
            unreachable!()
        }

        fn start(&self) -> Result<Start, Problem> {
            self.start.clone()
        }

        fn folder_in(&self, chosen: &Path) -> PathBuf {
            PathBuf::from(format!("in-{}", chosen.display()))
        }

        fn install(&self, choice: &Choice, _: &Progress) -> Result<(), Problem> {
            let folder = choice.folder.display();
            let call = format!("install {folder} {}", choice.desktop_shortcut);
            self.calls.lock().unwrap().push(call);
            self.result.clone()
        }

        fn uninstall(&self, delete_data: bool, _: &Progress) -> Result<(), Problem> {
            let call = format!("uninstall {delete_data}");
            self.calls.lock().unwrap().push(call);
            self.result.clone()
        }

        fn open(&self) -> io::Result<()> {
            unreachable!()
        }
    }

    fn run_with(task: Task, result: Result<(), Problem>, line: &str) -> (u8, Vec<String>) {
        let work = Recorder {
            start: Ok(Start {
                version: "1.0.0".to_owned(),
                folder: PathBuf::from("usual"),
                running: false,
                task,
            }),
            result,
            calls: Mutex::default(),
        };
        let line = line.split_whitespace().map(Into::into);
        let code = run(&work, &Arguments::parse(line).unwrap());
        (code, work.calls.into_inner().unwrap())
    }

    #[test]
    fn the_arguments_reach_the_work_and_its_result_the_caller() {
        let install = |installed| Task::Install { installed, size: 1 };
        let folder = "--folder other --no-desktop-shortcut";
        assert_eq!(
            run_with(install(Installed::No), Ok(()), folder),
            (0, vec!["install in-other false".to_owned()])
        );
        assert_eq!(
            run_with(install(Installed::Same), Ok(()), folder).1,
            ["install usual false"]
        );
        assert_eq!(
            run_with(install(Installed::Newer("2.0.0".into())), Ok(()), ""),
            (EXIT_NEWER, vec![])
        );
        assert_eq!(
            run_with(install(Installed::No), Err(Problem::Damaged), "").0,
            Problem::Damaged.exit_code()
        );
        assert_eq!(run_with(Task::Uninstall, Ok(()), "").1, ["uninstall false"]);
        let everything = run_with(Task::Uninstall, Ok(()), "--delete-data");
        assert_eq!(everything.1, ["uninstall true"]);
    }
}
