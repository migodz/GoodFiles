//! Paths as text, so that one folder is always written in the same way. Nothing here looks at
//! the disk, so links and short names (`PROGRA~1`) are left as they are.

use crate::store::{lower, same_name};
use std::path::MAIN_SEPARATOR;

/// The usual form of an absolute path: `\` between the names, no `.` and `..`, no `\\?\` in
/// front. A drive ends with `\`, everything else does not. `None` for other text.
pub fn absolute(text: &str) -> Option<String> {
    #[cfg(windows)]
    {
        windows(text)
    }
    #[cfg(not(windows))]
    {
        let names = text.strip_prefix('/')?.split('/');
        Some(format!("/{}", tidy(names).join("/")))
    }
}

#[cfg(any(windows, test))]
fn windows(text: &str) -> Option<String> {
    let text = text.replace('/', r"\");
    let exact = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\\.\"));
    let share = match exact {
        Some(exact) => exact
            .get(..4)
            .filter(|start| start.eq_ignore_ascii_case(r"UNC\"))
            .map(|_| &exact[4..]),
        None => text.strip_prefix(r"\\"),
    };
    if let Some(share) = share {
        let mut parts = share.split('\\').filter(|name| !name.is_empty());
        let (server, share) = (parts.next()?, parts.next()?);
        let path = [&[server, share], &tidy(parts)[..]].concat();
        return Some(format!(r"\\{}", path.join(r"\")));
    }
    let path = exact.unwrap_or(&text);
    let mut start = path.chars();
    let letter = start.next().filter(char::is_ascii_alphabetic)?;
    let rest = start.as_str().strip_prefix(':')?;
    // `D:` alone means the drive here, not the folder that some program is in.
    if !rest.is_empty() && !rest.starts_with('\\') {
        return None;
    }
    let names = tidy(rest.split('\\')).join(r"\");
    Some(format!(r"{}:\{names}", letter.to_ascii_uppercase()))
}

fn tidy<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut tidy = vec![];
    for name in names {
        match name {
            "" | "." => {}
            ".." => drop(tidy.pop()),
            name => tidy.push(name),
        }
    }
    tidy
}

/// The rest of `path` when it is `folder` or below it. Both as [`absolute`] writes them.
pub fn below<'a>(folder: &str, path: &'a str) -> Option<&'a str> {
    // Names that differ in upper and lower case can differ in length as well.
    let mut rest = path.chars();
    let same = trimmed(folder).chars().map(lower);
    if !same.eq(rest
        .by_ref()
        .map(lower)
        .take(trimmed(folder).chars().count()))
    {
        return None;
    }
    match rest.as_str() {
        "" => Some(""),
        rest => rest.strip_prefix(MAIN_SEPARATOR),
    }
}

pub fn covers(folder: &str, path: &str) -> bool {
    below(folder, path).is_some()
}

pub fn is_same(one: &str, other: &str) -> bool {
    same_name(trimmed(one), trimmed(other))
}

fn trimmed(folder: &str) -> &str {
    folder.strip_suffix(MAIN_SEPARATOR).unwrap_or(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_one_text() {
        for (text, expected) in [
            (r"D:\", Some(r"D:\")),
            ("d:", Some(r"D:\")),
            (r"D:\项目\", Some(r"D:\项目")),
            ("D:/项目//2026/", Some(r"D:\项目\2026")),
            (r"D:\项目\.\草稿\..\2026", Some(r"D:\项目\2026")),
            (r"D:\..\..", Some(r"D:\")),
            (r"\\?\D:\项目", Some(r"D:\项目")),
            (r"D:\项目 \草稿 ", Some(r"D:\项目 \草稿 ")),
            (r"\\server\share\", Some(r"\\server\share")),
            (r"\\server\share\..\a", Some(r"\\server\share\a")),
            (r"\\?\UNC\server\share\a", Some(r"\\server\share\a")),
            (r"\\server", None),
            (r"\\?\Volume{1}\a", None),
            ("D:项目", None),
            ("项目", None),
            (r"\项目", None),
            ("", None),
            ("https://example.com/a", None),
        ] {
            assert_eq!(windows(text).as_deref(), expected, "{text}");
        }
    }

    #[test]
    fn folders_cover_what_is_in_them() {
        let path = |text: &str| text.replace('/', std::path::MAIN_SEPARATOR_STR);
        for (folder, inner, expected) in [
            ("/工作", "/工作", Some("")),
            ("/工作", "/工作/A/b", Some("A/b")),
            ("/Work", "/WORK/a", Some("a")),
            ("/工作", "/工作2", None),
            ("/工作/a", "/工作", None),
            ("/", "/工作", Some("工作")),
            ("D:/", "D:/a", Some("a")),
            ("D:/", "E:/a", None),
        ] {
            let inner = path(inner);
            let found = below(&path(folder), &inner);
            assert_eq!(found, expected.map(path).as_deref(), "{folder} {inner}");
        }
        assert!(is_same(&path("D:/"), "d:"));
        assert!(!is_same(&path("D:/a"), &path("D:/")));
    }
}
