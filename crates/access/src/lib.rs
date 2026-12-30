//! Which files models and other applications may reach. Used by `ai` and `mcp`.
//!
//! Links, junctions and short names are resolved before anything is compared, so that a link in
//! an open folder does not lead into a closed one.

use gf_contracts::path::path_from_text;
use gf_contracts::search::GetIndexStatus;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Context, Result};
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf, Prefix};

/// Folders, each with everything inside.
#[derive(Debug, Clone, Default)]
pub struct Folders(Vec<Vec<OsString>>);

impl Folders {
    /// Folders that are closed: those that the user excluded from the search. One that cannot be
    /// reached now counts as it is written, and upper and lower case count as the same, because
    /// one folder too many does less harm than one too few.
    pub fn closed(ctx: &Context) -> Result<Closed> {
        let status = ctx.call::<GetIndexStatus>(Empty {})?;
        Ok(Closed::new(
            status.excluded.iter().map(|f| path_from_text(f)),
        ))
    }

    /// Folders that were opened. One that cannot be reached now does not count.
    pub fn open(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        Self(
            folders
                .into_iter()
                .filter_map(|folder| real(&folder).ok())
                .map(|folder| parts(&folder))
                .collect(),
        )
    }

    /// `path` comes from [`real`].
    pub fn contain(&self, path: &Path) -> bool {
        let path = parts(path);
        self.0.iter().any(|folder| path.starts_with(folder))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Closed(Folders);

impl Closed {
    pub fn new(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut all = vec![];
        for folder in folders {
            all.extend(real(&folder).map(|folder| folded(&folder)));
            all.push(folded(&folder));
        }
        Self(Folders(all))
    }

    pub fn contain(&self, path: &Path) -> bool {
        let path = folded(path);
        self.0.0.iter().any(|folder| path.starts_with(folder))
    }

    /// Whether a closed folder is inside `path`, so that whatever happens to `path` happens to
    /// it as well.
    pub fn begin_in(&self, path: &Path) -> bool {
        let path = folded(path);
        self.0.0.iter().any(|folder| folder.starts_with(&path))
    }

    /// Where the item really is. Fails with `excluded` when that, or the path as it is written,
    /// is in a closed folder.
    pub fn check(&self, path: &Path) -> Result<PathBuf> {
        if self.contain(path) {
            return Err(ErrorCode::Excluded.into());
        }
        let real = real(path)?;
        if self.contain(&real) {
            return Err(ErrorCode::Excluded.into());
        }
        Ok(real)
    }
}

/// Where the item really is, without the prefix `\\?\` wherever the path works without it.
/// Fails when it does not exist. Does not download files that are in the cloud only.
pub fn real(path: &Path) -> Result<PathBuf> {
    let full = path.canonicalize().map_err(|error| failure(&error))?;
    let mut components = full.components();
    let start: OsString = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(disk) => format!("{}:", char::from(disk)).into(),
            Prefix::VerbatimUNC(server, share) => {
                let mut start = OsString::from(r"\\");
                start.push(server);
                start.push(r"\");
                start.push(share);
                start
            }
            _ => return Ok(full),
        },
        _ => return Ok(full),
    };
    let rest = components.as_path();
    let needs_prefix = rest.components().any(|part| match part {
        Component::Normal(name) => changed_by_windows(&name.to_string_lossy()),
        _ => false,
    });
    if needs_prefix {
        return Ok(full);
    }
    let mut short = start;
    short.push(rest);
    Ok(short.into())
}

/// Why Windows could not reach an item.
pub fn failure(error: &io::Error) -> ErrorCode {
    // No path to the network, the server is gone, or the drive holds no disk.
    const OFFLINE: [i32; 8] = [21, 51, 53, 55, 64, 67, 1222, 1231];
    match error.kind() {
        ErrorKind::NotFound => ErrorCode::NotFound,
        ErrorKind::PermissionDenied => ErrorCode::AccessDenied,
        _ if cfg!(windows)
            && error
                .raw_os_error()
                .is_some_and(|code| OFFLINE.contains(&code)) =>
        {
            ErrorCode::Offline
        }
        _ => ErrorCode::Internal,
    }
}

/// Without the prefix, Windows drops dots and spaces at the end of a name and takes some names
/// for devices.
fn changed_by_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || (stem.chars().count() == 4
            && stem.get(..3).is_some_and(|start| {
                start.eq_ignore_ascii_case("COM") || start.eq_ignore_ascii_case("LPT")
            }));
    device || name.ends_with(['.', ' '])
}

/// The same for both ways to write a path, with and without the prefix `\\?\`.
fn parts(path: &Path) -> Vec<OsString> {
    let mut parts = vec![];
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(disk) | Prefix::VerbatimDisk(disk) => {
                    parts.push(char::from(disk.to_ascii_uppercase()).to_string().into());
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    parts.push(r"\\".into());
                    parts.push(server.to_ascii_lowercase());
                    parts.push(share.to_ascii_lowercase());
                }
                _ => parts.push(prefix.as_os_str().to_owned()),
            },
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(name) => parts.push(name.to_owned()),
        }
    }
    parts
}

fn folded(path: &Path) -> Vec<OsString> {
    parts(path)
        .into_iter()
        .map(|part| match part.to_str() {
            Some(text) => text.to_lowercase().into(),
            None => part,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Removed with everything inside at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("gf-access-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.0.join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(windows)]
    fn link(target: &Path, at: &Path) {
        // A junction needs no rights, unlike a symbolic link.
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/j"])
            .args([at, target])
            .output()
            .unwrap();
        assert!(made.status.success());
    }

    #[cfg(unix)]
    fn link(target: &Path, at: &Path) {
        std::os::unix::fs::symlink(target, at).unwrap();
    }

    #[test]
    fn a_folder_contains_what_is_inside_and_no_neighbour() {
        let scratch = Scratch::new("inside");
        let work = scratch.folder("work");
        let inner = scratch.folder("work/a/b");
        let other = scratch.folder("workshop");
        let open = Folders::open([work.clone()]);
        assert!(open.contain(&real(&work).unwrap()));
        assert!(open.contain(&real(&inner).unwrap()));
        assert!(!open.contain(&real(&other).unwrap()));
        assert!(!open.contain(&real(&work.join("..")).unwrap()));
    }

    #[test]
    fn links_are_followed_in_both_directions() {
        let scratch = Scratch::new("links");
        let open = scratch.folder("open");
        let secret = scratch.folder("secret");
        fs::write(secret.join("key.txt"), "x").unwrap();
        link(&secret, &open.join("way"));
        let through = open.join("way").join("key.txt");

        let folders = Folders::open([open.clone()]);
        assert!(!folders.contain(&real(&through).unwrap()));
        let closed = Closed::new([secret.clone()]);
        assert_eq!(
            closed.check(&through).unwrap_err().code,
            ErrorCode::Excluded
        );
        // The user closed the link itself.
        let closed = Closed::new([open.join("way")]);
        assert_eq!(
            closed.check(&secret.join("key.txt")).unwrap_err().code,
            ErrorCode::Excluded
        );
        assert!(closed.check(&open).is_ok());
    }

    #[test]
    fn a_closed_folder_counts_in_any_case_and_when_it_is_missing() {
        let closed = Closed::new([PathBuf::from("/gone/Private")]);
        assert!(closed.contain(Path::new("/gone/private/a.txt")));
        assert!(!closed.contain(Path::new("/gone/privately")));
        assert!(closed.begin_in(Path::new("/GONE")));
        assert!(!closed.begin_in(Path::new("/gone/private/a")));
        assert!(Folders::open([PathBuf::from("/gone/Private")]).0.is_empty());
    }

    #[test]
    fn names_that_windows_changes_are_known() {
        for name in ["a.", "a ", "nul", "NUL.txt", "com1", "LPT³.log", "aux .c"] {
            assert!(changed_by_windows(name), "{name}");
        }
        for name in ["a", ".a", "null", "company", "com10", "console.txt"] {
            assert!(!changed_by_windows(name), "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn both_ways_to_write_a_path_are_the_same() {
        for (plain, long) in [
            (r"c:\Work\a", r"\\?\C:\Work\a"),
            (r"\\Server\Share\a", r"\\?\UNC\server\share\a"),
        ] {
            assert_eq!(parts(Path::new(plain)), parts(Path::new(long)));
        }
        let folder = real(&std::env::temp_dir()).unwrap();
        assert!(!folder.to_string_lossy().starts_with(r"\\?\"));
    }
}
