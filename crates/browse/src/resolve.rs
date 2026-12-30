//! Paths as people type them, and as the interface shows them.
//!
//! A path in this module and in contracts is written plainly, such as `C:\a` or `\\server\a`.
//! [`on_disk`] gives the form that reaches exactly this file, whatever its name and length.

use gf_contracts::browse::Breadcrumb;
use gf_contracts::{ErrorCode, ErrorInfo, path_from_text, path_text};
use gf_runtime::Result;
use std::path::{Path, PathBuf};

/// Finds the folder that a text stands for: with quotation marks, `~`, `%VARIABLES%`, forward
/// slashes, as `file:` address or as a location of Windows such as `shell:Downloads`. Whether
/// it exists is not checked. Relative paths are invalid, because no folder is current.
pub fn resolve(text: &str) -> Result<PathBuf> {
    find(text).ok_or_else(|| ErrorInfo::new(ErrorCode::InvalidName).at(text))
}

/// The same for a path that another part of the application gives, which is taken literally.
pub fn given(path: &Path) -> Result<PathBuf> {
    let text = path_text(path);
    platform::plain(&text).ok_or_else(|| ErrorInfo::new(ErrorCode::InvalidName).at(text))
}

fn find(text: &str) -> Option<PathBuf> {
    let text = unquoted(text);
    if let Some(name) = after(text, "shell:") {
        return platform::shell_location(name.trim_end());
    }
    // Programs that do not know variables leave folders behind that are named like one.
    if text.contains('%')
        && let Some(path) = platform::absolute(text)
        && std::fs::symlink_metadata(on_disk(&path)).is_ok()
    {
        return Some(path);
    }
    let path = match after(text, "file:") {
        Some(address) => from_address(address)?,
        None => expanded(text, |name| {
            std::env::var_os(name).map(|value| path_text(Path::new(&value)))
        }),
    };
    platform::absolute(&path)
}

/// The part after `prefix`, in any letter case.
pub fn after<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(prefix.len())?;
    start.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// Spaces at the end stay without quotation marks too, because a name can end with one.
pub fn unquoted(text: &str) -> &str {
    let text = undirected(text.trim_start());
    match text.strip_prefix('"') {
        Some(quoted) => undirected(quoted.split('"').next().unwrap_or(quoted)),
        None => text.trim_end_matches(['\r', '\n', '\t']),
    }
}

/// Without the invisible marks for the direction of writing that dialogs of Windows put around a
/// path. A name may contain them, also at its end, so they only go together with one in front.
fn undirected(text: &str) -> &str {
    let mark = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    match text.trim_start_matches(mark) {
        inside if inside.len() < text.len() => inside.trim_end_matches(mark),
        _ => text,
    }
}

/// Replaces `~` at the start and every variable that exists. Anything else between two percent
/// signs is part of a name.
fn expanded(text: &str, variable: impl Fn(&str) -> Option<String>) -> String {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    if let Some(inside) = text.strip_prefix('~') {
        let alone = inside.trim_end().is_empty();
        if (alone || inside.starts_with(['\\', '/']))
            && let Some(home) = variable(home)
        {
            out.push_str(&home);
            rest = if alone { "" } else { inside };
        }
    }
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let value = after
            .split_once('%')
            .filter(|(name, _)| !name.is_empty() && !name.contains(['=', '\0']))
            .and_then(|(name, after)| Some((variable(name)?, after)));
        rest = match value {
            Some((value, after)) => {
                out.push_str(&value);
                after
            }
            None => {
                out.push('%');
                after
            }
        };
    }
    out + rest
}

/// The path in a `file:` address, whose scheme has been removed.
fn from_address(address: &str) -> Option<String> {
    let address = address.trim_end();
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            }
            byte => byte,
        });
    }
    let path = String::from_utf8(bytes).ok()?;
    let local = after(&path, "//localhost/").or_else(|| path.strip_prefix("///"));
    Some(match local {
        Some(local) if cfg!(windows) => local.to_owned(),
        Some(local) => format!("/{local}"),
        // `//server/share`, or a path without an authority.
        None => path,
    })
}

/// The absolute path with `\` between names and nothing superfluous; `None` for anything else.
/// Names keep spaces and full stops at their end.
#[cfg(any(windows, test))]
fn windows_path(text: &str) -> Option<String> {
    let text = text.replace('/', "\\");
    // Forms that ask Windows to take a path literally, and other ways to write one.
    let text = match text.get(..4) {
        Some("\\\\?\\" | "\\??\\") => match after(&text[4..], "UNC\\") {
            Some(share) => format!("\\\\{share}"),
            None => text[4..].to_owned(),
        },
        // Devices are no files.
        Some("\\\\.\\") => return None,
        _ => text,
    };
    let (root, names) = match text.strip_prefix("\\\\") {
        Some(share) => {
            let mut parts = share.splitn(3, '\\');
            let server = parts.next().filter(|server| !server.is_empty())?;
            match parts.next().filter(|name| !name.trim_end().is_empty()) {
                Some(name) => (
                    format!("\\\\{server}\\{name}"),
                    parts.next().unwrap_or("").to_owned(),
                ),
                None => return Some(format!("\\\\{server}")),
            }
        }
        None => {
            let letter = text.chars().next().filter(char::is_ascii_alphabetic)?;
            let names = text[1..].strip_prefix(':')?;
            // `C:name` depends on the current folder of the drive.
            if !names.trim_end().is_empty() && !names.starts_with('\\') {
                return None;
            }
            let names = names.strip_prefix('\\').unwrap_or("").to_owned();
            (format!("{}:", letter.to_ascii_uppercase()), names)
        }
    };
    let mut kept: Vec<&str> = vec![];
    for name in names.split('\\') {
        match name {
            "" | "." => {}
            ".." => {
                kept.pop();
            }
            name => kept.push(name),
        }
    }
    if kept.is_empty() {
        let drive = !root.starts_with('\\');
        return Some(if drive { root + "\\" } else { root });
    }
    Some(format!("{root}\\{}", kept.join("\\")))
}

/// Names as Windows takes them unless told otherwise: without spaces and full stops at the end.
#[cfg(any(windows, test))]
fn trimmed(path: &str) -> Option<String> {
    let names = path
        .split('\\')
        .map(|name| match name.trim_end_matches(' ') {
            step @ ("." | "..") => step,
            name => name.trim_end_matches([' ', '.']),
        });
    // Nothing may be left of a name, or it means the folder above.
    windows_path(&names.collect::<Vec<_>>().join("\\"))
}

/// How a path is written for the file system. Without this form, Windows cuts spaces and full
/// stops from the end of names, takes names such as `CON` for devices and limits the length.
pub fn on_disk(path: &Path) -> PathBuf {
    platform::on_disk(path)
}

/// The path with the letter case of the disk, and with links replaced by where they lead. The
/// path as it is when that cannot be found out. Reads the disk.
pub fn real(path: &Path) -> PathBuf {
    platform::real(path).unwrap_or_else(|| path.to_owned())
}

/// Puts `root` back in place of `real_root` in a path that the system has resolved, so that
/// `Z:\a` stays on the drive `Z:` and does not turn into the share behind it. A link that leads
/// away from the drive gives the path that it leads to.
#[cfg(any(windows, test))]
fn on_drive(root: &str, real_root: &str, real: &str) -> String {
    let (root, real_root) = (
        root.trim_end_matches('\\'),
        real_root.trim_end_matches('\\'),
    );
    let below = real
        .split_at_checked(real_root.len())
        .filter(|(start, rest)| {
            start.to_lowercase() == real_root.to_lowercase()
                && (rest.is_empty() || rest.starts_with('\\'))
        })
        .map(|(_, rest)| rest);
    match below {
        // The root of a drive needs its separator, a share does not.
        Some("" | "\\") if root.ends_with(':') => format!("{root}\\"),
        Some(rest) => format!("{root}{}", rest.trim_end_matches('\\')),
        None => real.to_owned(),
    }
}

/// Length of the part that is one step: a drive, a share or the root of another system.
fn root_len(path: &str) -> usize {
    match path.strip_prefix("\\\\") {
        Some(share) => {
            let ends = share.match_indices('\\').nth(1);
            ends.map_or(path.len(), |(at, _)| at + 2)
        }
        None if path.starts_with('/') => 1,
        None => path.find('\\').map_or(path.len(), |at| at + 1),
    }
}

/// The steps from the drive or the share to the folder.
pub fn breadcrumbs(path: &Path) -> Vec<Breadcrumb> {
    let path = path_text(path);
    let separator = if path.starts_with('/') { '/' } else { '\\' };
    let (root, names) = path.split_at(root_len(&path));
    let label = root.trim_end_matches('\\');
    // Only a drive needs the separator at its end.
    let share = label.starts_with('\\');
    let mut crumbs = vec![Breadcrumb {
        label: label.to_owned(),
        path: if share { label } else { root }.to_owned(),
    }];
    let mut at = root.len();
    for name in names.split(separator) {
        let end = at + name.len();
        if !name.is_empty() {
            crumbs.push(Breadcrumb {
                // For reading only, so without the notation of names that are not valid text.
                label: path_from_text(name).to_string_lossy().into_owned(),
                path: path[..end].to_owned(),
            });
        }
        at = end + 1;
    }
    crumbs
}

#[cfg(windows)]
mod platform {
    use super::{on_drive, path_from_text, path_text, root_len, trimmed, windows_path};
    use crate::win::{Com, take};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetNameFromIDList, SHParseDisplayName, SIGDN_FILESYSPATH};
    use windows::core::HSTRING;

    pub fn absolute(text: &str) -> Option<PathBuf> {
        let path = windows_path(text)?;
        let usual = trimmed(&path)?;
        // The name on the disk may really end like this.
        let exact = usual != path && exists(&path_from_text(&path));
        Some(path_from_text(if exact { &path } else { &usual }))
    }

    pub fn plain(text: &str) -> Option<PathBuf> {
        windows_path(text).map(|path| path_from_text(&path))
    }

    fn exists(path: &Path) -> bool {
        std::fs::symlink_metadata(on_disk(path)).is_ok()
    }

    pub fn on_disk(path: &Path) -> PathBuf {
        let text = path.as_os_str().as_encoded_bytes();
        let (prefix, skip) = match text {
            // Already in this form, or a server without a share, which is no folder.
            [b'\\', b'\\', b'?', ..] => return path.to_owned(),
            [b'\\', b'\\', server @ ..] if server.contains(&b'\\') => ("\\\\?\\UNC\\", 2),
            [_, b':', b'\\', ..] => ("\\\\?\\", 0),
            _ => return path.to_owned(),
        };
        let wide: Vec<u16> = prefix
            .encode_utf16()
            .chain(std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).skip(skip))
            .collect();
        std::ffi::OsString::from_wide(&wide).into()
    }

    pub fn real(path: &Path) -> Option<PathBuf> {
        let text = path_text(path);
        let (root, _) = text.split_at(root_len(&text));
        let resolved = final_path(path)?;
        let real_root = final_path(&path_from_text(root)).unwrap_or_else(|| root.to_owned());
        Some(path_from_text(&on_drive(root, &real_root, &resolved)))
    }

    fn final_path(path: &Path) -> Option<String> {
        let folder = std::fs::OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(on_disk(path))
            .ok()?;
        let mut buffer = vec![0; 512];
        loop {
            // SAFETY: the handle is open for the whole call.
            let len = unsafe {
                GetFinalPathNameByHandleW(
                    HANDLE(folder.as_raw_handle()),
                    &mut buffer,
                    GETFINALPATHNAMEBYHANDLE_FLAGS(0),
                )
            } as usize;
            if len == 0 {
                return None;
            }
            if let Some(found) = buffer.get(..len) {
                let found = std::ffi::OsString::from_wide(found);
                return windows_path(&path_text(Path::new(&found)));
            }
            buffer.resize(len, 0);
        }
    }

    pub fn shell_location(name: &str) -> Option<PathBuf> {
        let _com = Com::start();
        let name = HSTRING::from(format!("shell:{name}"));
        let mut item = std::ptr::null_mut();
        // SAFETY: `item` receives a list that is released below; the name is only read.
        unsafe {
            SHParseDisplayName(&name, None, &mut item, 0, None).ok()?;
            let path = SHGetNameFromIDList(item, SIGDN_FILESYSPATH);
            CoTaskMemFree(Some(item.cast()));
            // Extensions of the shell name such items too. A name that is no path, such as
            // `::{…}`, would lead nowhere.
            windows_path(&path_text(take(path.ok()?))).map(|path| path_from_text(&path))
        }
    }
}

/// Stands in while developing on other systems.
#[cfg(not(windows))]
mod platform {
    use std::path::{Component, Path, PathBuf};

    pub fn absolute(text: &str) -> Option<PathBuf> {
        let path = super::path_from_text(text);
        path.is_absolute().then(|| {
            let mut kept = PathBuf::new();
            for part in path.components() {
                match part {
                    Component::ParentDir => {
                        kept.pop();
                    }
                    part => kept.push(part),
                }
            }
            kept
        })
    }

    pub fn plain(text: &str) -> Option<PathBuf> {
        absolute(text)
    }

    pub fn on_disk(path: &Path) -> PathBuf {
        path.to_owned()
    }

    pub fn real(path: &Path) -> Option<PathBuf> {
        path.canonicalize().ok()
    }

    pub fn shell_location(name: &str) -> Option<PathBuf> {
        let home = std::env::home_dir()?;
        match name.to_ascii_lowercase().as_str() {
            "profile" => Some(home),
            "downloads" => Some(home.join("Downloads")),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_becomes_absolute_and_plain() {
        for (typed, path) in [
            ("c:", "C:\\"),
            ("C:  ", "C:\\"),
            ("c:\\", "C:\\"),
            ("D:/工作//画册/", "D:\\工作\\画册"),
            ("D:\\a\\.\\b\\..\\c", "D:\\a\\c"),
            ("D:\\..\\..\\a", "D:\\a"),
            ("\\\\?\\C:\\a.", "C:\\a."),
            ("\\\\?\\UNC\\nas\\studio\\a", "\\\\nas\\studio\\a"),
            ("//nas/studio/", "\\\\nas\\studio"),
            ("\\\\nas\\studio\\..\\a", "\\\\nas\\studio\\a"),
            ("\\\\nas\\", "\\\\nas"),
        ] {
            assert_eq!(windows_path(typed).as_deref(), Some(path), "{typed}");
        }
        for typed in [
            "",
            "a",
            "a\\b",
            "\\a",
            "C:a",
            "\\\\",
            "\\\\.\\C:",
            "::",
            // The shell writes places without a path like this.
            "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
            "样片",
        ] {
            assert_eq!(windows_path(typed), None, "{typed}");
        }
        for (path, usual) in [
            ("C:\\a. \\b .", "C:\\a\\b"),
            ("C:\\", "C:\\"),
            ("C:\\a\\...\\b", "C:\\a\\b"),
            ("C:\\a\\b\\.. ", "C:\\a"),
            ("C:\\a\\. \\b", "C:\\a\\b"),
            ("C:\\a\\ ", "C:\\a"),
            ("\\\\nas\\studio\\ ", "\\\\nas\\studio"),
        ] {
            assert_eq!(trimmed(path).as_deref(), Some(usual), "{path}");
        }
    }

    #[test]
    fn variables_and_home_are_filled_in_and_other_percent_signs_stay() {
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let variable = |name: &str| match name {
            name if name == home => Some("H".to_owned()),
            "TEMP" => Some("C:\\T".to_owned()),
            _ => None,
        };
        for (typed, text) in [
            ("~", "H"),
            ("~ ", "H"),
            ("~\\图片", "H\\图片"),
            ("~/a", "H/a"),
            ("~a", "~a"),
            ("%TEMP%\\a", "C:\\T\\a"),
            ("D:\\100%\\%TEMP", "D:\\100%\\%TEMP"),
            ("D:\\50%%TEMP%", "D:\\50%C:\\T"),
            ("%NONE%\\%%", "%NONE%\\%%"),
        ] {
            assert_eq!(expanded(typed, variable), text, "{typed}");
        }
    }

    #[test]
    fn quotation_marks_and_addresses_are_understood() {
        assert_eq!(unquoted(" \"C:\\a b\" "), "C:\\a b");
        assert_eq!(unquoted("\"C:\\a"), "C:\\a");
        assert_eq!(unquoted("C:\\a \r\n"), "C:\\a ");
        // As copied from the security page of the properties.
        assert_eq!(unquoted("\u{202A}C:\\a"), "C:\\a");
        assert_eq!(
            unquoted(" \u{202A}\"\u{2066}C:\\a\u{2069}\"\u{202C}"),
            "C:\\a"
        );
        assert_eq!(unquoted("C:\\a\u{200F}"), "C:\\a\u{200F}");
        let local = if cfg!(windows) {
            "C:/样 a"
        } else {
            "/C:/样 a"
        };
        for address in ["///C:/%E6%A0%B7%20a", "//localhost/C:/%E6%A0%B7%20a"] {
            assert_eq!(from_address(address).as_deref(), Some(local));
        }
        assert_eq!(from_address("//nas/a%23").as_deref(), Some("//nas/a#"));
        for broken in ["///C:/%E6", "///C:/%", "///C:/%+1"] {
            assert_eq!(from_address(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_relative_path_is_invalid_and_named_in_the_error() {
        let error = resolve("样片").unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidName);
        assert_eq!(error.path.as_deref(), Some("样片"));
        assert!(resolve("").is_err());
        assert!(resolve("shell:no such place").is_err());
    }

    #[test]
    fn a_folder_that_is_named_like_a_variable_is_found() {
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let folder = std::env::temp_dir().join(format!("gf-variable-{}", std::process::id()));
        let named = folder.join(format!("%{home}%"));
        std::fs::create_dir_all(&named).unwrap();
        let text = path_text(&named);
        assert_eq!(resolve(&text).unwrap(), named);
        assert_eq!(resolve(&format!("\"{text}\"")).unwrap(), named);
        std::fs::remove_dir_all(&folder).unwrap();
        // Without it, the text means the variable.
        assert_ne!(resolve(&text).ok(), Some(named));
    }

    #[cfg(windows)]
    #[test]
    fn paths_reach_the_file_system_literally() {
        for (path, literal) in [
            (r"C:\a.", r"\\?\C:\a."),
            (r"\\nas\studio\a", r"\\?\UNC\nas\studio\a"),
            (r"\\nas\studio", r"\\?\UNC\nas\studio"),
            (r"\\?\C:\a", r"\\?\C:\a"),
            (r"\\nas", r"\\nas"),
        ] {
            assert_eq!(on_disk(Path::new(path)), Path::new(literal));
        }
    }

    #[test]
    fn a_drive_or_a_share_is_one_step() {
        let steps = |path: &str| -> Vec<(String, String)> {
            let crumbs = breadcrumbs(&path_from_text(path));
            crumbs.into_iter().map(|c| (c.label, c.path)).collect()
        };
        let step = |label: &str, path: &str| (label.to_owned(), path.to_owned());
        assert_eq!(steps("D:\\"), [step("D:", "D:\\")]);
        assert_eq!(
            steps("D:\\工作\\画册"),
            [
                step("D:", "D:\\"),
                step("工作", "D:\\工作"),
                step("画册", "D:\\工作\\画册")
            ]
        );
        assert_eq!(
            steps("\\\\nas\\studio\\a"),
            [
                step("\\\\nas\\studio", "\\\\nas\\studio"),
                step("a", "\\\\nas\\studio\\a")
            ]
        );
        for share in ["\\\\wsl.localhost\\Ubuntu", "\\\\nas"] {
            assert_eq!(steps(share), [step(share, share)]);
        }
        assert_eq!(steps("/a/b")[2], step("b", "/a/b"));
    }

    #[test]
    fn a_resolved_path_stays_on_its_drive_unless_a_link_leaves_it() {
        for (root, real_root, real, shown) in [
            ("C:\\", "C:\\", "C:\\Users", "C:\\Users"),
            ("Z:\\", "\\\\nas\\studio", "\\\\NAS\\studio\\图", "Z:\\图"),
            ("Z:\\", "\\\\nas\\studio", "\\\\nas\\studio", "Z:\\"),
            (
                "Z:\\",
                "\\\\nas\\studio",
                "\\\\nas\\studio2\\a",
                "\\\\nas\\studio2\\a",
            ),
            ("C:\\", "C:\\", "D:\\Data", "D:\\Data"),
            ("S:\\", "C:\\sub", "C:\\sub\\a", "S:\\a"),
        ] {
            assert_eq!(on_drive(root, real_root, real), shown);
        }
    }

    #[cfg(windows)]
    #[test]
    fn unusual_names_and_long_paths_are_found_with_their_letter_case() {
        let folder = std::env::temp_dir().join(format!("GF-resolve-{}", std::process::id()));
        let folder = real(&{
            std::fs::create_dir_all(&folder).unwrap();
            folder
        });
        let long = folder.join("长".repeat(200)).join("Lang".repeat(50));
        for name in ["ends with a stop.", "CON", "Mixed Case"] {
            std::fs::create_dir(on_disk(&folder.join(name))).unwrap();
        }
        std::fs::create_dir_all(on_disk(&long)).unwrap();

        let text = path_text(&folder);
        let at = |name: &str| resolve(&format!("{text}\\{name}")).unwrap();
        // Exact only while such a folder exists.
        assert_eq!(at("ends with a stop."), folder.join("ends with a stop."));
        assert_eq!(at("Mixed Case. "), folder.join("Mixed Case"));
        assert_eq!(real(&at("MIXED case")), folder.join("Mixed Case"));
        assert_eq!(real(&at("CON")), folder.join("CON"));
        assert_eq!(real(&long), long);
        assert!(std::fs::read_dir(on_disk(&long)).is_ok());
        std::fs::remove_dir_all(on_disk(&folder)).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_location_of_windows_without_a_path_is_invalid() {
        assert_eq!(resolve("~").unwrap(), resolve("%USERPROFILE%").unwrap());
        for name in [
            "MyComputerFolder",
            "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
        ] {
            let found = resolve(&format!("shell:{name}"));
            assert!(found.is_err(), "{name}: {found:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_location_of_windows_leads_to_its_folder() {
        let profile = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        for typed in ["shell:Profile", "SHELL:profile "] {
            assert_eq!(resolve(typed).unwrap(), profile, "{typed}");
        }
    }
}
