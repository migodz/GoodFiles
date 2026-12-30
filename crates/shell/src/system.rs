//! What starts applications or opens windows of Windows. Tests use another implementation,
//! which writes down what it is asked for.

use crate::execute::{Start, handle};
use crate::{apps, execute, items};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{NativeWindow, Result};
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{
    OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OAIF_REGISTER_EXT, OPENASINFO, SHOpenWithDialog,
};
use windows::core::{HSTRING, PCWSTR};

/// Called on threads with an apartment that stay as long as they are needed.
pub trait System {
    fn start(&self, start: &Start) -> Result<()>;
    /// The dialog in which the person chooses an application, once or as the default.
    fn choose_app(&self, owner: NativeWindow, path: &Path) -> Result<()>;
    /// Gives all files to one application: the one with the identifier, or the default one.
    fn hand_over(&self, paths: &[PathBuf], app: Option<&str>) -> Result<()>;
}

pub struct Windows;

impl System for Windows {
    fn start(&self, start: &Start) -> Result<()> {
        start.run()
    }

    fn choose_app(&self, owner: NativeWindow, path: &Path) -> Result<()> {
        // The dialog belongs to Windows alone, without extensions of other applications, so it
        // may have the window as its owner.
        // SAFETY: the structure and its text live until the call returns.
        ask_for_app(path, |question| unsafe {
            SHOpenWithDialog(Some(handle(owner)), question)
        })
    }

    fn hand_over(&self, paths: &[PathBuf], app: Option<&str>) -> Result<()> {
        apps::hand_over(paths, app)
    }
}

fn ask_for_app(
    path: &Path,
    dialog: impl FnOnce(&OPENASINFO) -> windows::core::Result<()>,
) -> Result<()> {
    if items::is_long(path) {
        return Err(ErrorInfo::new(ErrorCode::PathTooLong).at(path.to_string_lossy()));
    }
    let file = HSTRING::from(path.as_os_str());
    let question = OPENASINFO {
        pcszFile: PCWSTR(file.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC,
    };
    dialog(&question).map_err(|cause| execute::error(&cause, path))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::Foundation::ERROR_CANCELLED;

    #[test]
    fn closing_the_dialog_for_applications_is_no_failure() {
        let ask = |name: &str, answer: windows::core::Result<()>| {
            let result = ask_for_app(Path::new(name), |question| {
                // SAFETY: the text lives while the dialog is open.
                assert_eq!(unsafe { question.pcszFile.to_string() }.unwrap(), name);
                assert!(question.oaifInFlags.contains(OAIF_EXEC));
                answer
            });
            result.map_err(|error| error.code)
        };
        let closed = ERROR_CANCELLED.to_hresult().into();
        assert_eq!(ask("C:\\说明.txt", Err(closed)), Err(ErrorCode::Cancelled));
        assert_eq!(ask("C:\\说明.txt", Ok(())), Ok(()));
        // Not shown at all.
        let long = format!("C:\\{}", "长".repeat(260));
        assert_eq!(ask(&long, Ok(())), Err(ErrorCode::PathTooLong));
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Call {
        Start(Start),
        ChooseApp(PathBuf),
        HandOver(Vec<PathBuf>, Option<String>),
    }

    /// Answers with the errors in turn, then with success.
    #[derive(Default)]
    pub struct Notes {
        pub calls: RefCell<Vec<Call>>,
        pub errors: RefCell<Vec<ErrorCode>>,
    }

    impl Notes {
        pub fn failing(errors: &[ErrorCode]) -> Self {
            Self {
                calls: RefCell::default(),
                errors: RefCell::new(errors.iter().rev().copied().collect()),
            }
        }

        fn note(&self, call: Call) -> Result<()> {
            self.calls.borrow_mut().push(call);
            let error = self.errors.borrow_mut().pop();
            error.map_or(Ok(()), |code| Err(code.into()))
        }
    }

    impl System for Notes {
        fn start(&self, start: &Start) -> Result<()> {
            self.note(Call::Start(start.clone()))
        }

        fn choose_app(&self, _: NativeWindow, path: &Path) -> Result<()> {
            self.note(Call::ChooseApp(path.to_owned()))
        }

        fn hand_over(&self, paths: &[PathBuf], app: Option<&str>) -> Result<()> {
            self.note(Call::HandOver(paths.to_vec(), app.map(str::to_owned)))
        }
    }
}
