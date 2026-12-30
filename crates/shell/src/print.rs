//! Prints files with their applications.

use crate::actions::class_with_verb;
use crate::execute::Start;
use crate::explorer::groups;
use crate::items::{each, extension};
use crate::registry;
use crate::system::System;
use gf_contracts::ErrorCode;
use gf_runtime::{NativeWindow, Result};
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CLSIDFromString;
use windows::core::{GUID, HSTRING};

/// Several pictures go to the window for printing pictures at once, not to one window each.
pub fn print(
    system: &impl System,
    owner: NativeWindow,
    paths: &[PathBuf],
    target: impl Fn(&Path) -> Option<GUID>,
) -> Result<()> {
    each(groups(paths, target), |(target, paths)| {
        if let Some(target) = target.filter(|_| paths.len() > 1) {
            match system.print_together(target, &paths) {
                // One after the other may still work.
                Err(error) if error.code != ErrorCode::Cancelled => {}
                result => return result,
            }
        }
        each(&paths, |path| {
            system.start(&Start::new(owner, path, "print"))
        })
    })
}

/// The object that takes the files to be printed, for types that have one.
pub fn target(path: &Path) -> Option<GUID> {
    let class = class_with_verb(&extension(path), "print")?;
    let id = registry::class_text(&format!("{class}\\shell\\print\\DropTarget"), "CLSID")?;
    // SAFETY: the text lives until the call returns.
    unsafe { CLSIDFromString(&HSTRING::from(id)) }.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::tests::{Call, Notes};

    #[test]
    fn pictures_are_printed_in_one_window() {
        let window = GUID::from_u128(1);
        let target = |path: &Path| (extension(path) == "jpg").then_some(window);
        let paths = ["1.jpg", "2.txt", "3.jpg"].map(PathBuf::from);
        let start = |name: &str| Call::Start(Start::new(0, Path::new(name), "print"));
        let together = Call::PrintTogether(window, vec!["1.jpg".into(), "3.jpg".into()]);

        let notes = Notes::default();
        assert_eq!(print(&notes, 0, &paths, target), Ok(()));
        assert_eq!(notes.calls.take(), [together.clone(), start("2.txt")]);

        let notes = Notes::failing(&[ErrorCode::NotFound]);
        assert_eq!(print(&notes, 0, &paths, target), Ok(()));
        let expected = [together, start("1.jpg"), start("3.jpg"), start("2.txt")];
        assert_eq!(notes.calls.take(), expected);

        // Not one window for each of them after the person has closed the first.
        let notes = Notes::failing(&[ErrorCode::Cancelled]);
        let closed = print(&notes, 0, &paths, target);
        assert_eq!(closed, Err(ErrorCode::Cancelled.into()));
        assert_eq!(notes.calls.take().len(), 2);

        let notes = Notes::default();
        assert_eq!(print(&notes, 0, &paths[..1], target), Ok(()));
        assert_eq!(notes.calls.take(), [start("1.jpg")]);
    }
}
