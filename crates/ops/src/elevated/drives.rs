//! Drive letters that only the application knows.
//!
//! Windows keeps letters of network drives, and those made with `subst`, for each sign-in, and
//! a program with administrator rights counts as another one. So the helper gets the place to
//! which such a letter leads.

use crate::com::wide;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::core::PCWSTR;

pub fn seen_by_helper(path: &Path) -> PathBuf {
    let mut path = path.to_owned();
    // A letter made with `subst` can lead to another one.
    for _ in 0..4 {
        let Some(next) = replaced(&path, &target) else {
            break;
        };
        path = next;
    }
    path
}

/// `None` when the letter means the same for everyone.
fn replaced(path: &Path, target: &dyn Fn(char) -> Option<String>) -> Option<PathBuf> {
    // Names below the drive may be invalid Unicode, but the start is plain.
    let mut parts = path.components();
    let std::path::Component::Prefix(prefix) = parts.next()? else {
        return None;
    };
    let std::path::Prefix::VerbatimDisk(letter) = prefix.kind() else {
        return None;
    };
    let base = place(&target(char::from(letter))?)?;
    parts.next();
    let rest = parts.as_path();
    Some(if rest.as_os_str().is_empty() {
        base
    } else {
        base.join(rest)
    })
}

/// The exact path that a device name of Windows stands for; `None` for local drives.
fn place(device: &str) -> Option<PathBuf> {
    if let Some(folder) = device.strip_prefix(r"\??\") {
        return Some(format!(r"\\?\{folder}").into());
    }
    // Such as `\Device\Mup\;LanmanRedirector\;Z:0000000000012345\server\share`.
    let (_, rest) = device.rsplit_once(r"\;")?;
    let (_, share) = rest.split_once('\\')?;
    let share = share.trim_end_matches('\\');
    share
        .contains('\\')
        .then(|| format!(r"\\?\UNC\{share}").into())
}

fn target(letter: char) -> Option<String> {
    let name = wide(&format!("{letter}:"));
    let mut buffer = vec![0; 2048];
    // SAFETY: `name` ends with a zero; the buffer is passed with its length.
    let length = unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut buffer)) };
    let found = buffer.get(..length as usize)?;
    let end = found.iter().position(|unit| *unit == 0)?;
    String::from_utf16(&found[..end]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_one_sign_in_are_replaced() {
        let target = |letter| {
            let device = match letter {
                'C' => r"\Device\HarddiskVolume3",
                'S' => r"\??\C:\资料",
                'R' => r"\??\C:\",
                'Z' => r"\Device\Mup\;LanmanRedirector\;Z:0000000000012345\server\share",
                'Y' => r"\Device\LanmanRedirector\;Y:0000000000012345\server\share\folder",
                'U' => r"\??\UNC\server\share",
                _ => return None,
            };
            Some(device.to_owned())
        };
        for (path, expected) in [
            (r"\\?\C:\a", None),
            (r"\\?\Q:\a", None),
            (r"\\?\UNC\server\share\a", None),
            (r"\\?\S:\a ", Some(r"\\?\C:\资料\a ")),
            (r"\\?\R:\a", Some(r"\\?\C:\a")),
            (r"\\?\R:\", Some(r"\\?\C:\")),
            (r"\\?\Z:\", Some(r"\\?\UNC\server\share")),
            (r"\\?\Z:\a\b.", Some(r"\\?\UNC\server\share\a\b.")),
            (r"\\?\Y:\a", Some(r"\\?\UNC\server\share\folder\a")),
            (r"\\?\U:\a", Some(r"\\?\UNC\server\share\a")),
        ] {
            let found = replaced(Path::new(path), &target);
            assert_eq!(found.as_deref(), expected.map(Path::new), "{path}");
        }
        let path = Path::new(r"\\?\C:\Windows");
        assert_eq!(seen_by_helper(path), path);
    }
}
