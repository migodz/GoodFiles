//! Which files one application may reach, decided anew for every call.

use gf_access::{Closed, Folders, real};
use gf_contracts::ErrorCode;
use gf_contracts::path::{path_from_text, path_text};
use gf_runtime::{Context, Result};
use std::path::{Path, PathBuf};

pub struct Reach {
    /// As they are stored, for messages.
    folders: Vec<String>,
    open: Folders,
    pub closed: Closed,
}

impl Reach {
    /// Fails when nobody can tell which folders the user excluded.
    pub fn new(ctx: &Context, folders: &[String]) -> Result<Self> {
        // They were stored as they really are. One that leads elsewhere now was replaced by a
        // link, which the user has not allowed.
        let same = |folder: &PathBuf| {
            let real = real(folder).map(|real| path_text(real).to_lowercase());
            real.is_ok_and(|real| real == path_text(folder).to_lowercase())
        };
        let open = folders.iter().map(|folder| path_from_text(folder));
        Ok(Self {
            folders: folders.to_vec(),
            open: Folders::open(open.filter(same)),
            closed: Folders::closed(ctx)?,
        })
    }

    pub fn folders(&self) -> &[String] {
        &self.folders
    }

    /// Where the item really is. The message is the same whether the item is missing or out of
    /// reach, so that nothing can be learned about other folders.
    pub fn find(&self, text: &str) -> std::result::Result<PathBuf, String> {
        // Asking a server for a path signs the user in there, so a name that came from outside
        // must not choose the server.
        let foreign = server(text).is_some_and(|there| {
            let known = |folder: &String| server(folder).as_ref() == Some(&there);
            cfg!(windows) && !self.folders.iter().any(known)
        });
        let found = (!foreign && is_ordinary(text))
            .then(|| self.closed.check(&path_from_text(text)).ok())
            .flatten()
            .filter(|path| self.open.contain(path));
        found.ok_or_else(|| self.refusal(text))
    }

    /// `path` comes from [`real`].
    pub fn holds(&self, path: &Path) -> bool {
        self.open.contain(path) && !self.closed.contain(path)
    }

    /// Whether the application was given this very folder. It must stay where it is.
    pub fn is_root(&self, path: &Path) -> bool {
        self.folders
            .iter()
            .any(|folder| real(&path_from_text(folder)).is_ok_and(|folder| folder == path))
    }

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
        format!("Allowed folders: {}.", self.folders.join("; "))
    }
}

/// Neither a device, such as `\\.\C:`, nor another stream of a file, such as `a.txt:b`.
pub fn is_ordinary(text: &str) -> bool {
    let start: Vec<char> = text.chars().take(3).collect();
    let device = matches!(start[..], [a, b, '.' | '?'] if is_separator(a) && is_separator(b));
    let drive = matches!(start[..], [letter, ':', ..] if letter.is_ascii_alphabetic());
    let rest = if drive { &text[2..] } else { text };
    !device && !rest.contains(':')
}

fn is_separator(c: char) -> bool {
    matches!(c, '\\' | '/')
}

/// Name of the computer and its shared folder, for a path that begins with them.
fn server(text: &str) -> Option<(String, String)> {
    let mut parts = text.split(is_separator);
    let (first, second) = (parts.next()?, parts.next()?);
    let (computer, share) = (parts.next()?, parts.next().unwrap_or_default());
    (first.is_empty() && second.is_empty() && !computer.is_empty())
        .then(|| (computer.to_lowercase(), share.to_lowercase()))
}

/// Checks folders that the user chose for an application, and returns them as they are stored.
/// Those in `known` were stored before; they may be on a drive that is not connected now.
pub fn chosen(ctx: &Context, folders: &[String], known: &[String]) -> Result<Vec<String>> {
    let closed = Folders::closed(ctx)?;
    let mut all: Vec<String> = vec![];
    for text in folders {
        let path = path_from_text(text);
        if !path.is_absolute() || !is_ordinary(text) {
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

    #[test]
    fn devices_and_streams_are_not_ordinary() {
        for text in [
            r"\\.\C:\a",
            r"\\?\C:\a",
            "//./pipe/a",
            r"\\?\UNC\a\b",
            r"C:\a.txt:b",
            r"C:\a.txt::$DATA",
            r"\\nas\share\a:b",
        ] {
            assert!(!is_ordinary(text), "{text}");
        }
        for text in [r"C:\a.txt", "c:/a", r"\\nas\share\a", r"C:\.a", r"C:\é"] {
            assert!(is_ordinary(text), "{text}");
        }
    }

    #[test]
    fn a_server_is_known_by_name_and_share() {
        let expected = Some(("nas".into(), "share".into()));
        assert_eq!(server(r"\\NAS\Share\a\b"), expected);
        assert_eq!(server("//nas/share"), expected);
        assert_ne!(server(r"\\nas\other"), expected);
        assert_eq!(server(r"C:\nas\share"), None);
        assert_eq!(server(r"\nas\share"), None);
    }
}
