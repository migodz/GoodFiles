//! Takes out removable drives, discs and mounted images.

use crate::device::Target;
use crate::removal::{Removals, Source};
use gf_contracts::shell::{Eject, EjectResult, RemovalPhase};
use gf_contracts::{ErrorCode, ErrorInfo, path_from_text};
use gf_runtime::{Builder, Result};
use std::sync::Arc;
use std::time::Duration;

/// Before the only further attempt. Virus scanners and the index of Windows often still read
/// what was written last.
const PAUSE: Duration = Duration::from_millis(500);

/// Why something was not taken out.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    InUse,
    Failed(ErrorInfo),
}

impl From<ErrorCode> for Refusal {
    fn from(code: ErrorCode) -> Self {
        Self::Failed(code.into())
    }
}

/// Something that can be taken out.
pub trait Ejectable {
    fn eject(&self) -> std::result::Result<(), Refusal>;
    /// What keeps it in use, asked right after [`Refusal::InUse`].
    fn blockers(&self) -> Vec<gf_contracts::ops::BlockingApp>;
}

pub fn register(builder: &mut Builder, removals: &Arc<Removals>) {
    let removals = removals.clone();
    builder.command::<Eject>(move |context, params| {
        let target = Target::of(&path_from_text(&params.path));
        let target = target.map_err(|error| error.at(&params.path))?;
        let letters = target.letters();
        let tell = |phase| removals.tell(context, letters, Source::Command, phase);
        eject(&target, &tell).map_err(|error| error.at(&params.path))
    });
}

/// `tell` returns from [`RemovalPhase::Requested`] when this application has let go.
fn eject(target: &dyn Ejectable, tell: &dyn Fn(RemovalPhase)) -> Result<EjectResult> {
    tell(RemovalPhase::Requested);
    let mut result = target.eject();
    if result == Err(Refusal::InUse) {
        std::thread::sleep(PAUSE);
        result = target.eject();
    }
    match result {
        Ok(()) => {
            tell(RemovalPhase::Removed);
            Ok(EjectResult {
                ejected: true,
                blockers: Vec::new(),
            })
        }
        Err(Refusal::InUse) => {
            // Before this application uses the drive again.
            let blockers = target.blockers();
            tell(RemovalPhase::Failed);
            Ok(EjectResult {
                ejected: false,
                blockers,
            })
        }
        Err(Refusal::Failed(error)) => {
            tell(RemovalPhase::Failed);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Events, Folder, windows_only};
    use gf_contracts::ops::BlockingApp;
    use gf_contracts::path_text;
    use gf_contracts::shell::EjectDrive;
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;

    /// A device that exists only here. It answers the attempts in their order.
    struct Pretended<'a> {
        answers: RefCell<Vec<std::result::Result<(), Refusal>>>,
        log: &'a RefCell<Vec<String>>,
    }

    impl Ejectable for Pretended<'_> {
        fn eject(&self) -> std::result::Result<(), Refusal> {
            self.log.borrow_mut().push("eject".into());
            self.answers.borrow_mut().remove(0)
        }
        fn blockers(&self) -> Vec<BlockingApp> {
            self.log.borrow_mut().push("blockers".into());
            vec![BlockingApp {
                name: "Word".into(),
                process_id: 7,
            }]
        }
    }

    fn run(answers: Vec<std::result::Result<(), Refusal>>) -> (Vec<String>, Result<(bool, usize)>) {
        let log = RefCell::default();
        let target = Pretended {
            answers: RefCell::new(answers),
            log: &log,
        };
        let result = eject(&target, &|phase| {
            log.borrow_mut().push(format!("{phase:?}"));
        });
        let result = result.map(|result| (result.ejected, result.blockers.len()));
        (log.take(), result)
    }

    #[test]
    fn this_application_lets_go_before_windows_is_asked() {
        let (log, result) = run(vec![Ok(())]);
        assert_eq!(log, ["Requested", "eject", "Removed"]);
        assert_eq!(result, Ok((true, 0)));
    }

    #[test]
    fn a_drive_in_use_stays_and_says_why() {
        let (log, result) = run(vec![Err(Refusal::InUse), Err(Refusal::InUse)]);
        assert_eq!(log, ["Requested", "eject", "eject", "blockers", "Failed"]);
        assert_eq!(result, Ok((false, 1)));
        // Free the second time.
        let (log, result) = run(vec![Err(Refusal::InUse), Ok(())]);
        assert_eq!(log, ["Requested", "eject", "eject", "Removed"]);
        assert_eq!(result, Ok((true, 0)));
    }

    #[test]
    fn a_failure_gives_the_drive_back() {
        let (log, result) = run(vec![Err(ErrorCode::AccessDenied.into())]);
        assert_eq!(log, ["Requested", "eject", "Failed"]);
        assert_eq!(result.unwrap_err().code, ErrorCode::AccessDenied);
    }

    #[test]
    fn what_cannot_be_taken_out_is_not_touched() {
        let folder = Folder::new("eject");
        let image = folder.file("a.iso", b"no image");
        let missing = folder.path().join("b.iso");
        let system = std::env::var("SystemDrive").unwrap();
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        for (path, expected) in [
            (Path::new(&system), ErrorCode::Unsupported),
            (&image, ErrorCode::Unsupported),
            (&missing, ErrorCode::NotFound),
        ] {
            let path = path_text(path);
            let result = runtime.context().call::<Eject>(EjectDrive { path });
            assert_eq!(result.unwrap_err().code, expected);
        }
        // Found also when its name is no text, which Wine cannot store.
        if windows_only("an image whose name is no text") {
            let name = OsString::from_wide(&[0xD800, 0x2E, 0x69, 0x73, 0x6F]);
            let path = folder.path().join(name);
            std::fs::write(&path, b"no image").unwrap();
            let path = path_text(path);
            let result = runtime.context().call::<Eject>(EjectDrive { path });
            assert_eq!(result.unwrap_err().code, ErrorCode::Unsupported);
        }
        assert!(events.removals().is_empty());
    }
}
