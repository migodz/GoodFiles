//! Paths in the form in which this module hands them to Windows.
//!
//! Windows changes ordinary paths before it uses them: it drops spaces and dots at the end of
//! a name, reads `NUL` as a device and limits the length. The exact form, which starts with
//! `\\?\`, reaches every item under the name that is stored. All file work here uses it, and
//! it is turned back before anything is shown.

use gf_contracts::{ErrorCode, ErrorInfo, path_from_text, path_text};
use gf_runtime::Result;
use std::ffi::OsStr;
use std::path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path, PathBuf};

/// Exact form of a full path. Relative paths, and paths that contain `.` or `..`, are refused:
/// what they mean depends on something that the user does not see.
#[cfg(windows)]
pub fn exact(path: &Path) -> Result<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    const SLASH: u16 = b'\\' as u16;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .map(|unit| if unit == u16::from(b'/') { SLASH } else { unit })
        .collect();
    let refused = || ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(path));
    let text = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let (prefix, rest) = if let Some(rest) = wide.strip_prefix(text(r"\\?\UNC\").as_slice()) {
        (r"\\?\UNC\", rest)
    } else if let Some(rest) = wide.strip_prefix(text(r"\\?\").as_slice()) {
        (r"\\?\", rest)
    } else if wide.starts_with(&text(r"\\.\")) {
        return Err(refused());
    } else if let Some(rest) = wide.strip_prefix(text(r"\\").as_slice()) {
        (r"\\?\UNC\", rest)
    } else {
        (r"\\?\", wide.as_slice())
    };
    let network = prefix.ends_with(r"UNC\");
    let drive = matches!(rest, [letter, colon, SLASH, ..]
        if u8::try_from(*letter).is_ok_and(|l| l.is_ascii_alphabetic()) && *colon == u16::from(b':'));
    let volume = rest.starts_with(&text("Volume{"));
    // A name for each part; the root of a drive has none.
    let mut parts: Vec<&[u16]> = rest.split(|unit| *unit == SLASH).collect();
    if parts.last().is_some_and(|last| last.is_empty()) {
        parts.pop();
    }
    let odd = |part: &&[u16]| part.is_empty() || **part == [46] || **part == [46, 46];
    // Would lead to the alternate data of a file, which is no item.
    let stream = |part: &&[u16]| part.contains(&u16::from(b':'));
    let complete = if network {
        parts.len() >= 2
    } else {
        drive || (volume && rest.contains(&SLASH))
    };
    if !complete || parts.iter().any(odd) || wide.contains(&0) {
        return Err(refused());
    }
    if parts.iter().skip(usize::from(drive)).any(stream) {
        return Err(ErrorInfo::new(ErrorCode::InvalidName).at(shown(path)));
    }
    let mut exact = text(prefix);
    exact.extend(parts.join(&SLASH));
    if parts.len() == 1 {
        // `C:\` is the drive, `C:` something else.
        exact.push(SLASH);
    }
    Ok(OsString::from_wide(&exact).into())
}

#[cfg(not(windows))]
pub fn exact(path: &Path) -> Result<PathBuf> {
    use std::path::Component;
    let odd = |part: Component<'_>| matches!(part, Component::CurDir | Component::ParentDir);
    if !path.is_absolute() || path.components().any(odd) {
        return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(path)));
    }
    Ok(path.components().collect())
}

/// Exact form of a path that the interface or another module sent.
pub fn from_text(text: &str) -> Result<PathBuf> {
    exact(&path_from_text(text))
}

/// The path as the interface and other modules write it.
pub fn shown(path: &Path) -> String {
    let text = path_text(path);
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        rest.to_owned()
    } else {
        text
    }
}

/// The path of an item in a folder. Unlike [`Path::join`], this never takes a name for another
/// path, such as `a:b` on Windows, also when nobody has checked it yet.
pub fn item(folder: &Path, name: impl AsRef<OsStr>) -> PathBuf {
    let mut path = folder.as_os_str().to_owned();
    if !folder
        .as_os_str()
        .to_string_lossy()
        .ends_with(MAIN_SEPARATOR)
    {
        path.push(MAIN_SEPARATOR_STR);
    }
    path.push(name);
    path.into()
}

/// An error of the file system together with the item it is about.
pub fn failed(error: &std::io::Error, path: &Path) -> ErrorInfo {
    ErrorInfo::from_io(error).at(shown(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_name_leads_out_of_the_folder() {
        let folder = std::env::temp_dir().join("folder");
        for name in ["a", "a:b", "C:"] {
            let path = item(&folder, name);
            let above = format!("{}{MAIN_SEPARATOR}", folder.display());
            assert_eq!(path.to_str().unwrap(), format!("{above}{name}"));
            assert_eq!(item(Path::new(&above), name), path);
        }
    }

    #[cfg(windows)]
    #[test]
    fn paths_get_their_exact_form_and_back() {
        for (given, wanted, back) in [
            (r"D:\工作\a.txt", r"\\?\D:\工作\a.txt", r"D:\工作\a.txt"),
            ("d:/a/b/", r"\\?\d:\a\b", r"d:\a\b"),
            (r"C:\", r"\\?\C:\", r"C:\"),
            // Names that Windows would change or read as a device.
            (r"C:\a. \NUL", r"\\?\C:\a. \NUL", r"C:\a. \NUL"),
            (r"\\nas\share\a", r"\\?\UNC\nas\share\a", r"\\nas\share\a"),
            (r"\\?\C:\a", r"\\?\C:\a", r"C:\a"),
            (r"\\?\UNC\nas\share", r"\\?\UNC\nas\share", r"\\nas\share"),
        ] {
            let path = exact(Path::new(given)).unwrap();
            assert_eq!(path.to_str(), Some(wanted), "{given}");
            assert_eq!(shown(&path), back, "{given}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn paths_that_are_not_full_are_refused() {
        for given in [
            "",
            "a",
            r"\a",
            "C:",
            "C:a",
            r"C:\a\..\b",
            r"C:\.\a",
            r"C:\a\\b",
            r"\\nas",
            r"\\.\C:",
            r"\\?\",
            r"\\?\GLOBALROOT",
        ] {
            let error = exact(Path::new(given)).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{given}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_path_does_not_lead_to_alternate_data() {
        for given in [
            r"C:\a:b",
            r"C:\a.txt:Zone.Identifier",
            r"\\?\C:\a\b::$DATA",
            r"\\nas\share\会议 10:30.docx",
        ] {
            let error = exact(Path::new(given)).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidName, "{given}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn long_paths_and_half_characters_survive() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let long = format!(r"D:{}\a.txt", r"\长长长长".repeat(1600));
        let path = exact(Path::new(&long)).unwrap();
        assert_eq!(shown(&path), long);
        assert_eq!(from_text(&shown(&path)).unwrap(), path);

        let units: Vec<u16> = r"D:\x-y".encode_utf16().chain([0xD83D, 0x61]).collect();
        let path = exact(Path::new(&std::ffi::OsString::from_wide(&units))).unwrap();
        let back = from_text(&shown(&path)).unwrap();
        assert!(
            back.as_os_str()
                .encode_wide()
                .eq(path.as_os_str().encode_wide())
        );
        assert!(back.as_os_str().encode_wide().any(|unit| unit == 0xD83D));
    }

    #[cfg(not(windows))]
    #[test]
    fn only_full_paths_are_accepted() {
        assert_eq!(exact(Path::new("/a/b/")).unwrap(), Path::new("/a/b"));
        for given in ["", "a", "/a/../b"] {
            assert!(exact(Path::new(given)).is_err(), "{given}");
        }
    }
}
