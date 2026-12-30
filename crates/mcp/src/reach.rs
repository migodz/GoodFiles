//! Which files one application may reach, decided anew for every call.
//!
//! Every path from outside goes through [`Reach::locate`]. It decides by the text alone as long
//! as it can, and never lets Windows follow a link: a path or a link to another computer would
//! sign the user in there, and different answers would tell what exists in other folders.

use gf_access::{Closed, Folders, changed_by_windows, real};
use gf_contracts::ErrorCode;
use gf_contracts::path::{path_from_text, path_text};
use gf_runtime::{Context, Result};
use std::fs::Metadata;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

#[cfg(test)]
pub use tests::touched;

/// Links on the way to one item.
const LINKS: usize = 16;

pub struct Reach {
    folders: Vec<Folder>,
    pub closed: Closed,
}

struct Folder {
    /// As it is stored: where it really was when the user chose it.
    text: String,
    parts: Vec<String>,
    /// `None` when it is gone or a link took its place, which the user has not allowed.
    place: OnceLock<Option<PathBuf>>,
}

/// Where a path leads.
#[derive(Debug, PartialEq, Eq)]
pub struct Place {
    /// The part that exists, as it really is.
    pub path: PathBuf,
    /// What does not exist below it.
    pub missing: Vec<String>,
    /// The item itself is a link, and `path` is where that leads.
    pub link: bool,
}

impl Place {
    pub fn whole(&self) -> PathBuf {
        let names = self.missing.iter().map(|name| path_from_text(name));
        names.fold(self.path.clone(), |path, name| path.join(name))
    }
}

impl Reach {
    /// Fails when nobody can tell which folders the user excluded.
    pub fn new(ctx: &Context, folders: &[String]) -> Result<Self> {
        let folder = |text: &String| {
            Some(Folder {
                text: text.clone(),
                parts: parts(text)?,
                place: OnceLock::new(),
            })
        };
        Ok(Self {
            folders: folders.iter().filter_map(folder).collect(),
            closed: Folders::closed(ctx)?,
        })
    }

    pub fn folders(&self) -> Vec<String> {
        let texts = self.folders.iter().map(|folder| folder.text.clone());
        texts.collect()
    }

    /// `None` whenever the path leads out of the allowed folders or into an excluded one, and
    /// when that is not certain. Nobody may be told more than that.
    pub fn locate(&self, text: &str) -> Option<Place> {
        let mut parts = parts(text)?;
        // The target of a link has to exist, what the caller added to it does not.
        let (mut target, mut link) = (0, false);
        for _ in 0..LINKS {
            if self.closed.contain(&path_of(&parts)) {
                return None;
            }
            let folder = self.folders.iter().find(|folder| folder.is_above(&parts))?;
            let root = folder.place()?;
            let mut path = root.to_owned();
            let mut at = folder.parts.len();
            let next = loop {
                let Some(name) = parts.get(at) else {
                    break None;
                };
                let next = path.join(path_from_text(name));
                match look(&next) {
                    Ok(info) if info.is_symlink() => break Some(next),
                    Ok(_) => path = next,
                    Err(error) if error.kind() == ErrorKind::NotFound && at >= target => {
                        break None;
                    }
                    Err(_) => return None,
                }
                at += 1;
            };
            let rest = parts.split_off(at);
            let Some(next) = next else {
                let path = follow(&path)?;
                let place = Place {
                    path,
                    missing: rest,
                    link,
                };
                let open = place.path.starts_with(root) && !self.closed.contain(&place.whole());
                return open.then_some(place);
            };
            link |= rest.len() == 1;
            parts = leads_to(&next, parts)?;
            target = parts.len();
            parts.extend(rest.into_iter().skip(1));
        }
        None
    }

    /// Where an item really is.
    pub fn find(&self, text: &str) -> std::result::Result<PathBuf, String> {
        self.locate(text)
            .filter(|place| place.missing.is_empty())
            .map(|place| place.path)
            .ok_or_else(|| self.refusal(text))
    }

    /// Whether `path` is still where it was found.
    pub fn holds(&self, path: &Path) -> bool {
        let place = self.locate(&path_text(path));
        place.is_some_and(|place| !place.link && place.missing.is_empty() && place.path == path)
    }

    /// Whether an item can get the path `to`, or whether `by` already has it and only changes
    /// between upper and lower case.
    pub fn is_vacant(&self, to: &Path, by: Option<&Path>) -> bool {
        let Some(place) = self.locate(&path_text(to)) else {
            return false;
        };
        let lower = |path: &Path| path_text(path).to_lowercase();
        if place.missing.is_empty() {
            !place.link && by == Some(&*place.path) && lower(to) == lower(&place.path)
        } else {
            place.whole() == to
        }
    }

    /// Whether the application was given this very folder. It must stay where it is.
    pub fn is_root(&self, path: &Path) -> bool {
        let parts = parts(&path_text(path)).unwrap_or_default();
        let same = |folder: &Folder| folder.is_above(&parts) && folder.parts.len() == parts.len();
        self.folders.iter().any(same)
    }

    /// The same for everything that the application cannot reach, whatever the reason.
    pub fn refusal(&self, text: &str) -> String {
        format!(
            "{text:?} does not exist or is not in a folder that the user has allowed. {}",
            self.allowed()
        )
    }

    pub fn allowed(&self) -> String {
        if self.folders.is_empty() {
            return "The user has not allowed any folder. They can change this in GoodFiles under \
                Settings > MCP server."
                .into();
        }
        format!(
            "Allowed folders: {}. Write paths as they begin there.",
            self.folders().join("; ")
        )
    }
}

impl Folder {
    fn is_above(&self, parts: &[String]) -> bool {
        let same = |(a, b): (&String, &String)| a.to_lowercase() == b.to_lowercase();
        parts.len() >= self.parts.len() && self.parts.iter().zip(parts).all(same)
    }

    fn place(&self) -> Option<&Path> {
        let place = || {
            let path = path_from_text(&self.text);
            let above: Vec<_> = path.ancestors().collect();
            let mut above = above.into_iter().rev();
            // Windows may not show folders further up.
            let replaced = above.any(|path| {
                look(path).is_ok_and(|info| info.is_symlink()) && !is_mounted_drive(path)
            });
            let real = (!replaced).then(|| follow(&path)).flatten()?;
            let same = path_text(&real).to_lowercase() == self.text.to_lowercase();
            same.then_some(real)
        };
        self.place.get_or_init(place).as_deref()
    }
}

/// Whether the link is a drive that the user mounted in a folder. It is always one of this
/// computer, and Windows names the files on it by this folder when it has no letter.
fn is_mounted_drive(link: &Path) -> bool {
    let target = link.read_link();
    target.is_ok_and(|target| is_drive_name(&path_text(target)))
}

/// `\\?\Volume{…}\` and nothing below it.
fn is_drive_name(target: &str) -> bool {
    let name = [r"\\?\Volume{", r"\??\Volume{"]
        .iter()
        .find_map(|start| target.strip_prefix(start));
    let id = name.and_then(|name| name.trim_end_matches('\\').strip_suffix('}'));
    id.is_some_and(|id| id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

/// Does not follow a link.
fn look(path: &Path) -> io::Result<Metadata> {
    #[cfg(test)]
    tests::touch(path);
    path.symlink_metadata()
}

/// Only for a path without links, whose names may still be written in another way.
fn follow(path: &Path) -> Option<PathBuf> {
    #[cfg(test)]
    tests::touch_links(path);
    real(path).ok()
}

/// The parts of a full path: the drive, or the computer and its shared folder, then names.
/// `None` for whatever Windows could take for something else than it looks like: devices, such
/// as `\\.\C:`, other streams of a file, such as `a.txt:b`, steps upwards, and names that Windows
/// changes.
fn parts(text: &str) -> Option<Vec<String>> {
    let drive = has_drive(text);
    let start: Vec<char> = text
        .chars()
        .skip(if drive { 2 } else { 0 })
        .take(3)
        .collect();
    let device = matches!(start[..], [_, b, '.' | '?'] if is_separator(b));
    if device || !start.first().copied().is_some_and(is_separator) {
        return None;
    }
    let mut parts = vec![];
    for part in text.split(is_separator) {
        if part.is_empty() || part == "." {
            continue;
        }
        let is_drive = drive && parts.is_empty();
        if !is_drive && !is_name(part) {
            return None;
        }
        parts.push(part.to_owned());
    }
    Some(parts)
}

/// `..` is among the names that Windows changes.
fn is_name(part: &str) -> bool {
    !part.contains([':', '?', '*']) && !changed_by_windows(part)
}

fn has_drive(text: &str) -> bool {
    let mut start = text.chars();
    start.next().is_some_and(|c| c.is_ascii_alphabetic()) && start.next() == Some(':')
}

fn is_separator(c: char) -> bool {
    matches!(c, '\\' | '/')
}

fn path_of(parts: &[String]) -> PathBuf {
    let separator = std::path::MAIN_SEPARATOR_STR;
    let start = match parts.first() {
        Some(first) if has_drive(first) => "",
        _ if cfg!(windows) => r"\\",
        _ => separator,
    };
    let end = if parts.len() == 1 { separator } else { "" };
    path_from_text(&format!("{start}{}{end}", parts.join(separator)))
}

/// The target of a link, only read and not opened. `folder` are the parts above the link.
fn leads_to(link: &Path, folder: Vec<String>) -> Option<Vec<String>> {
    let target = link.read_link().ok()?;
    if target.is_absolute() {
        let text = path_text(&target);
        let shared = [r"\\?\UNC\", r"\??\UNC\"]
            .iter()
            .find_map(|p| text.strip_prefix(p));
        if let Some(shared) = shared {
            return parts(&format!(r"\\{shared}"));
        }
        let plain = [r"\\?\", r"\??\"].iter().find_map(|p| text.strip_prefix(p));
        return parts(plain.unwrap_or(&text));
    }
    let mut parts = folder;
    for part in target.components() {
        match part {
            Component::Normal(name) => {
                let name = path_text(name);
                is_name(&name).then(|| parts.push(name))?;
            }
            // Nothing above the link is one itself.
            Component::ParentDir => drop(parts.pop()?),
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir => return None,
        }
    }
    Some(parts)
}

/// Checks folders that the user chose for an application, and returns them as they are stored.
/// Those in `known` were stored before; they may be on a drive that is not connected now.
pub fn chosen(ctx: &Context, folders: &[String], known: &[String]) -> Result<Vec<String>> {
    let closed = Folders::closed(ctx)?;
    let mut all: Vec<String> = vec![];
    for text in folders {
        let path = path_from_text(text);
        if !path.is_absolute() || parts(text).is_none() {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let folder = if known.contains(text) && !closed.contain(&path) {
            text.clone()
        } else {
            let real = closed
                .check(&path)
                .map_err(|error| error.at(text.clone()))?;
            if !real.is_dir() {
                return Err(gf_contracts::ErrorInfo::new(ErrorCode::NotAFolder).at(text.clone()));
            }
            path_text(real)
        };
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock;
    use std::sync::Mutex;

    static TOUCHED: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

    pub fn touch(path: &Path) {
        lock(&TOUCHED).push(path.to_owned());
    }

    /// What Windows would follow by itself.
    pub fn touch_links(path: &Path) {
        touch(path);
        let links = path.ancestors().filter_map(|path| path.read_link().ok());
        links.for_each(|target| touch(&target));
    }

    /// Whether anything with this in its path was looked at, by any test.
    pub fn touched(text: &str) -> bool {
        let all = lock(&TOUCHED);
        all.iter().any(|path| path_text(path).contains(text))
    }

    #[test]
    fn paths_are_judged_by_their_text() {
        for text in [
            r"\\.\C:\a",
            r"\\?\C:\a",
            r"\\?\UNC\a\b",
            r"\\.\UNC\a\b",
            r"\??\C:\a",
            r"\??\UNC\a\b",
            r"/\?/C:/a",
            r"\/.\pipe\a",
            "//./pipe/a",
            r"C:\a.txt:b",
            r"C:\a.txt::$DATA",
            r"C:a",
            r"C:",
            r"C:\a\..\b",
            r"C:\a\b.",
            r"C:\a\b ",
            r"C:\a\NUL",
            r"C:\com1.txt\a",
            r"\\nas\share\a:b",
            r"\C:\a",
            "a",
            r"a\b",
            "",
        ] {
            assert_eq!(parts(text), None, "{text}");
        }
        for (text, expected) in [
            (r"C:\a.txt", &["C:", "a.txt"][..]),
            ("c:/a//b/./c", &["c:", "a", "b", "c"]),
            (r"\\nas\share\a", &["nas", "share", "a"]),
            (r"//nas\share/a", &["nas", "share", "a"]),
            (r"\\nas@SSL\DavWWWRoot\a", &["nas@SSL", "DavWWWRoot", "a"]),
            (r"C:\.a", &["C:", ".a"]),
            (r"C:\é", &["C:", "é"]),
        ] {
            assert_eq!(parts(text).unwrap(), expected, "{text}");
        }
    }

    #[test]
    fn only_a_whole_drive_counts_as_mounted() {
        let id = "0a1b2c3d-0000-0000-0000-100000000000";
        for text in [r"\\?\Volume{id}\", r"\??\Volume{id}\", r"\\?\Volume{id}"] {
            assert!(is_drive_name(&text.replace("id", id)), "{text}");
        }
        for text in [
            r"\\?\Volume{id}\a",
            r"\\?\Volume{id}\a}",
            r"\\?\UNC\nas\Volume{id}\",
            r"\\nas\Volume{id}\",
            r"C:\Volume{id}\",
            r"C:\",
            "",
        ] {
            assert!(!is_drive_name(&text.replace("id", id)), "{text}");
        }
    }

    #[test]
    fn only_what_is_written_below_a_folder_counts() {
        let folder = |text: &str| Folder {
            text: text.into(),
            parts: parts(text).unwrap(),
            place: OnceLock::from(None),
        };
        let below = |folder: &Folder, text| folder.is_above(&parts(text).unwrap());
        let shared = folder(r"\\nas\share\work");
        assert!(below(&shared, r"\\NAS\Share\Work\a"));
        assert!(below(&shared, "//nas/share/work"));
        for text in [
            r"\\nas\share\workshop",
            r"\\nas\share",
            r"\\nas@SSL\share\work\a",
            r"\\nas.evil\share\work",
            r"\\evil\nas\share\work",
            r"C:\nas\share\work",
        ] {
            assert!(!below(&shared, text), "{text}");
        }
        let local = folder(r"C:\Work");
        assert!(below(&local, "c:/work/a"));
        assert!(!below(&local, r"D:\Work\a"));
        assert!(!below(&local, r"\\localhost\C$\Work\a"));
    }
}
