//! Failures that pass: a full drive, a drive that was removed, a connection that is lost. An
//! operation pauses for them and makes the same step again, instead of failing for each item.

use crate::control::Control;
use crate::disk::Disk;
use crate::paths::{from_text, shown};
use gf_contracts::ops::PauseReason;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    Full,
    Connection,
    Drive,
    /// Something is missing, perhaps because the whole drive is.
    Missing,
}

/// What a failure means for the step that failed.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// It would fail again.
    Fails,
    /// The trouble is over already, so the step can be made again at once. Something that keeps
    /// failing like this fails after a few times.
    Again,
    /// Give this to [`crate::control::Control::halt`], then make the step again.
    Waits(PauseReason),
}

/// Judges a failure while something in `source`, a file or folder, is written into the folder
/// `target`. `needed` are the bytes that still have to be written there. Looks at the disk, so
/// that a failure from before the trouble was over does not count. `control` knows the drives,
/// see [`know`].
pub fn judge(
    disk: &dyn Disk,
    control: &Control,
    error: &ErrorInfo,
    source: Option<&Path>,
    target: &Path,
    needed: u64,
) -> Verdict {
    let Some(trouble) = trouble(error) else {
        return Verdict::Fails;
    };
    if trouble == Trouble::Full {
        return missing(disk, target, needed).map_or(Verdict::Again, Verdict::Waits);
    }
    for path in [Some(target), source].into_iter().flatten() {
        let there = |path: &Path| disk.facts(path).map(drop);
        let root = root(path);
        let result = match trouble {
            Trouble::Missing => root.as_deref().map_or(Ok(()), there),
            _ => there(path),
        };
        let now = match result.map_err(|e| self::trouble(&ErrorInfo::from_io(&e))) {
            // Only the item is gone.
            Err(Some(Trouble::Missing))
                if root.as_deref().is_none_or(|root| there(root).is_ok()) =>
            {
                None
            }
            Err(Some(Trouble::Missing)) => Some(Trouble::Drive),
            Err(now) => now,
            Ok(()) => None,
        };
        let root = root.unwrap_or_else(|| path.to_owned());
        let path = shown(&root);
        let now = now.or_else(|| is_other(disk, control, &path).then_some(Trouble::Drive));
        let Some(now) = now else { continue };
        return Verdict::Waits(if now == Trouble::Connection || is_remote(&root) {
            PauseReason::ConnectionLost { path }
        } else {
            PauseReason::DriveRemoved { path }
        });
    }
    if trouble == Trouble::Missing {
        Verdict::Fails
    } else {
        Verdict::Again
    }
}

/// Notes which drive is there now, so that another one with the same letter is not taken for it
/// later.
pub fn know(disk: &dyn Disk, control: &Control, path: &Path) {
    let root = root(path).unwrap_or_else(|| path.to_owned());
    control.know_drive(&shown(&root), || disk.volume(&root));
}

fn is_other(disk: &dyn Disk, control: &Control, root: &str) -> bool {
    let now = || disk.volume(&from_text(root).ok()?);
    let differ = |(known, now)| known != now;
    control.drive(root).zip(now()).is_some_and(differ)
}

/// Whether work that waits for `reason` can go on. A drive that was removed has to be there again.
pub fn is_over(disk: &dyn Disk, control: &Control, reason: &PauseReason) -> bool {
    let PauseReason::DriveRemoved { path } = reason else {
        return true;
    };
    let there = from_text(path).is_ok_and(|root| disk.facts(&root).is_ok());
    there && !is_other(disk, control, path)
}

/// The reason to pause when `needed` bytes do not fit into a folder. `None` also when nobody
/// knows.
pub fn missing(disk: &dyn Disk, folder: &Path, needed: u64) -> Option<PauseReason> {
    let missing = needed
        .checked_sub(disk.free(folder)?)
        .filter(|missing| *missing > 0)?;
    Some(PauseReason::DiskFull {
        path: shown(&root(folder).unwrap_or_else(|| folder.to_owned())),
        missing_bytes: missing as f64,
    })
}

/// Whether the location `path` of a [`PauseReason`] answers.
pub fn answers(disk: &dyn Disk, path: &Path) -> bool {
    match disk.facts(path) {
        Ok(_) => true,
        // The folder on it is gone, which the step that is made again reports.
        Err(e) => e.kind() == ErrorKind::NotFound && root(path).is_none(),
    }
}

fn trouble(error: &ErrorInfo) -> Option<Trouble> {
    let win32 = error
        .os_code
        .filter(|code| code >> 16 == 0x8007)
        .and_then(|code| of_win32(code & 0xFFFF));
    win32.or(match error.code {
        ErrorCode::DiskFull => Some(Trouble::Full),
        ErrorCode::Offline => Some(Trouble::Connection),
        ErrorCode::NotFound => Some(Trouble::Missing),
        _ => None,
    })
}

/// The contracts call all of the second and third group `offline`, or do not know them.
fn of_win32(code: u32) -> Option<Trouble> {
    Some(match code {
        // Handle disk full, disk full, quota exceeded.
        39 | 112 | 1295 => Trouble::Full,
        // Not ready; no such device; volume changed; not connected; removed.
        21 | 433 | 1006 | 1167 | 1617 => Trouble::Drive,
        // Not there (remote); path, busy, device gone, unexpected; name deleted, name not found;
        // no answer in time; no session; the drive letter leads nowhere now; network, host,
        // port unreachable; aborted, refused, reset.
        51
        | 53..=55
        | 59
        | 64
        | 67
        | 121
        | 240
        | 1201
        | 1203
        | 1222
        | 1225
        | 1231..=1233
        | 1236
        | 10053
        | 10054
        | 10060
        | 10065 => Trouble::Connection,
        _ => return None,
    })
}

/// The root of the drive, or the share. `None` where the system has no drives.
pub fn root(path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut parts = path.components();
    let drive = parts.next().filter(|p| matches!(p, Component::Prefix(_)))?;
    let mut root = PathBuf::from(drive.as_os_str());
    root.push(Component::RootDir.as_os_str());
    Some(root)
}

#[cfg(windows)]
fn is_remote(root: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    const DRIVE_REMOTE: u32 = 4;
    let unc = matches!(root.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)));
    // SAFETY: the text lives until the call returns.
    unc || unsafe { GetDriveTypeW(&HSTRING::from(shown(root))) } == DRIVE_REMOTE
}

#[cfg(not(windows))]
fn is_remote(_: &Path) -> bool {
    false
}

/// See [`Disk::free`].
#[cfg(windows)]
pub fn free(folder: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    folder.ancestors().find_map(|folder| {
        let mut free = 0;
        let name = HSTRING::from(folder.as_os_str());
        // SAFETY: both pointers are valid until the call returns.
        unsafe { GetDiskFreeSpaceExW(&name, Some(&raw mut free), None, None) }.ok()?;
        Some(free)
    })
}

#[cfg(not(windows))]
pub fn free(_: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troubles_that_pass_are_told_from_failures() {
        let of = |code: u32| {
            trouble(&ErrorInfo {
                code: ErrorCode::Internal,
                path: None,
                os_code: Some(0x8007_0000 | code),
            })
        };
        for code in [39, 112, 1295] {
            assert_eq!(of(code), Some(Trouble::Full), "{code}");
        }
        for code in [53, 59, 64, 67, 121, 1231, 1232] {
            assert_eq!(of(code), Some(Trouble::Connection), "{code}");
        }
        for code in [21, 1167, 1617] {
            assert_eq!(of(code), Some(Trouble::Drive), "{code}");
        }
        for code in [5, 32, 80, 183, 1224] {
            assert_eq!(of(code), None, "{code}");
        }
        assert_eq!(trouble(&ErrorCode::DiskFull.into()), Some(Trouble::Full));
        assert_eq!(trouble(&ErrorCode::AccessDenied.into()), None);
    }

    #[test]
    fn another_drive_with_the_same_letter_is_not_taken_for_the_one_from_before() {
        let place = crate::testing::Place::new();
        place.put(&["a/x"]);
        let (disk, control) = (place.frail(), Control::new(std::sync::Arc::default()));
        let (there, folder) = (place.at("a/x"), place.at("a"));
        for path in [&there, &folder] {
            know(&*disk, &control, path);
        }
        let error = ErrorCode::NotFound.into();
        let judge = || judge(&*disk, &control, &error, Some(&there), &folder, 1);
        assert_eq!(judge(), Verdict::Fails);
        disk.swap(true);
        let Verdict::Waits(reason) = judge() else {
            panic!("somebody else's drive");
        };
        assert!(matches!(reason, PauseReason::DriveRemoved { .. }));
        assert!(!is_over(&*disk, &control, &reason));
        disk.swap(false);
        assert!(is_over(&*disk, &control, &reason));
        assert_eq!(judge(), Verdict::Fails);
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_and_a_share_have_a_root() {
        for (path, wanted) in [
            (r"\\?\C:\a\b", r"\\?\C:\"),
            (r"\\?\UNC\nas\share\a", r"\\?\UNC\nas\share\"),
        ] {
            assert_eq!(root(Path::new(path)).unwrap(), Path::new(wanted));
        }
        let folder = std::env::temp_dir();
        assert!(free(&folder.join("not there")).unwrap() > 0);
        assert!(!is_remote(&root(&folder).unwrap()));
    }
}
