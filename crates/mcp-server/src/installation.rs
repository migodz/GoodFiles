//! Which programs belong together. In an installation, the versions lie side by side and a
//! launcher, whose path never changes, starts the current one:
//!
//! ```text
//! goodfiles.exe                       the launcher
//! versions/<version>/goodfiles.exe    the application, with its other programs beside it
//! ```
//!
//! An MCP application may keep the program of an old version open for days after an update, so
//! programs of all versions belong together. Elsewhere, as in development builds, all programs
//! are in one folder.

use std::path::{Path, PathBuf};

const APP: &str = if cfg!(windows) {
    "goodfiles.exe"
} else {
    "goodfiles"
};

/// Whether both are in the same installation, or in the same folder. The files decide, not how
/// their paths are written: a link into an installation does not bring its target there.
pub fn belong_together(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => home(&a).is_some() && home(&a) == home(&b),
        _ => false,
    }
}

/// Whether `program` is the application that belongs to `own`.
pub(crate) fn is_app_of(own: &Path, program: &Path) -> bool {
    let is_app = program.canonicalize().is_ok_and(|program| {
        let name = program.file_name().unwrap_or_default();
        name.eq_ignore_ascii_case(APP)
    });
    is_app && belong_together(own, program)
}

/// What starts the application that belongs to `own`: the launcher, if there is one.
pub(crate) fn starter(own: &Path) -> PathBuf {
    home(own).unwrap_or(own).join(APP)
}

/// The folder of the installation, or else that of the program.
fn home(program: &Path) -> Option<&Path> {
    let folder = program.parent()?;
    Some(installation(folder).unwrap_or(folder))
}

/// The installation in which this is the folder of a version. Others keep versions in this way
/// too, so without the launcher it is none.
fn installation(folder: &Path) -> Option<&Path> {
    let versions = folder.parent()?;
    let named = versions.file_name()?.eq_ignore_ascii_case("versions")
        && is_version(folder.file_name()?.to_str()?);
    let root = versions.parent().filter(|_| named)?;
    root.join(APP).is_file().then_some(root)
}

/// As in `gf_install`, which is not used here because it would make this program much larger.
/// `1.2.0+2` is a repair of `1.2.0`, and `~1.2.0` is not complete yet.
fn is_version(name: &str) -> bool {
    let end = name.find(['-', '+']).unwrap_or(name.len());
    let (core, rest) = name.split_at(end);
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    core.split('.').count() == 3
        && core.split('.').all(is_number)
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-+.".contains(&b))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// Empty files in a folder of the test.
    pub(crate) struct Files(PathBuf);

    impl Files {
        pub(crate) fn new(test: &str, files: &[&str]) -> Self {
            let name = format!("gf-mcp-files-{test}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&root);
            for file in files {
                let file = root.join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "").unwrap();
            }
            Self(root)
        }

        pub(crate) fn path(&self, below: &str) -> PathBuf {
            self.0.join(below)
        }

        /// The application in this folder.
        pub(crate) fn app(&self, folder: &str) -> PathBuf {
            self.0.join(folder).join(APP)
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const CONNECTOR: &str = "goodfiles-mcp.exe";

    /// `installed` has a launcher, `unpacked` has none.
    fn files(test: &str) -> Files {
        let mut files = vec![format!("installed/{APP}")];
        for root in ["installed", "other", "unpacked"] {
            for version in ["1.2.0", "1.3.0-beta.1", "1.3.0+2", "~1.4.0", "tools"] {
                files.push(format!("{root}/versions/{version}/{APP}"));
                files.push(format!("{root}/versions/{version}/{CONNECTOR}"));
            }
        }
        files.push(format!("other/{APP}"));
        files.push(format!("installed/{CONNECTOR}"));
        let files: Vec<_> = files.iter().map(String::as_str).collect();
        Files::new(test, &files)
    }

    #[test]
    fn all_versions_of_one_installation_belong_together() {
        let files = files("versions");
        let own = files.path("installed/versions/1.2.0").join(CONNECTOR);
        for folder in ["1.2.0", "1.3.0-beta.1", "1.3.0+2"] {
            let app = files.app(&format!("installed/versions/{folder}"));
            assert!(is_app_of(&own, &app), "{folder}");
            assert!(belong_together(&app, &own), "{folder}");
            // One that lies beside the launcher.
            let fixed = files.path("installed").join(CONNECTOR);
            assert!(is_app_of(&fixed, &app), "{folder}");
        }
        for folder in [
            "installed/versions/~1.4.0",
            "installed/versions/tools",
            "other/versions/1.2.0",
            "other",
            "unpacked/versions/1.2.0",
            "missing",
        ] {
            assert!(!is_app_of(&own, &files.app(folder)), "{folder}");
        }
        assert!(!is_app_of(&own, &own));
    }

    #[test]
    fn without_a_launcher_only_the_same_folder_counts() {
        let files = files("folder");
        let own = files.path("unpacked/versions/1.2.0").join(CONNECTOR);
        assert!(is_app_of(&own, &files.app("unpacked/versions/1.2.0")));
        assert!(!is_app_of(&own, &files.app("unpacked/versions/1.3.0+2")));
    }

    #[test]
    fn the_launcher_starts_the_application_if_there_is_one() {
        let files = files("starter");
        let starter = |folder: &str| starter(&files.path(folder).join(CONNECTOR));
        let launcher = files.app("installed");
        assert_eq!(starter("installed/versions/1.2.0"), launcher);
        assert_eq!(starter("installed"), launcher);
        let beside = "unpacked/versions/1.2.0";
        assert_eq!(starter(beside), files.app(beside));
        assert_eq!(starter("target/debug"), files.app("target/debug"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_bring_a_program_into_an_installation() {
        let files = files("link");
        let link = files.path("installed/versions/9.0.0");
        std::os::unix::fs::symlink(files.path("other/versions/1.2.0"), &link).unwrap();
        let own = files.path("installed/versions/1.2.0").join(CONNECTOR);
        assert!(!is_app_of(&own, &link.join(APP)));
        // The way to the same files does not matter.
        let link = files.path("elsewhere");
        std::os::unix::fs::symlink(files.path("installed"), &link).unwrap();
        assert!(is_app_of(&own, &link.join("versions/1.3.0+2").join(APP)));
    }
}
