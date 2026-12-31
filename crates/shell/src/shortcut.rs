//! Contents of `.lnk` files.

use crate::items::{self, error_at};
use crate::replace::{Replacer, Workplace, plain_cause, storage_error};
use crate::{native, sta};
use gf_contracts::shell::{ChangeShortcut, GetShortcut, Shortcut, ShortcutWindow};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, path_from_text, path_text};
use gf_runtime::{Builder, Result};
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    SHOW_WINDOW_CMD, SW_MINIMIZE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWMINNOACTIVE,
    SW_SHOWNORMAL,
};
use windows::core::{HSTRING, Interface};

pub fn register(builder: &mut Builder, replacer: &Replacer) {
    let replacer = replacer.clone();
    builder.command::<GetShortcut>(|context, params| {
        let path = context.path_of(&params.item)?;
        sta::run(move || Ok(shortcut(&path)?.read()))
    });
    builder.ordered::<ChangeShortcut>(
        "shell.setShortcut",
        |_| 0,
        move |context, params| {
            let path = context.path_of(&params.item)?;
            let replacer = replacer.clone();
            sta::run(move || change(&replacer, &path, &params.shortcut))?;
            Ok(Empty {})
        },
    );
}

/// The one of the person, not a copy.
fn shortcut(path: &Path) -> Result<Link> {
    items::is_here(path)?;
    Link::open(path)
}

fn change(replacer: &Replacer, path: &Path, shortcut: &Shortcut) -> Result<()> {
    if self::shortcut(path)?.read() == *shortcut {
        return Ok(());
    }
    // A shortcut also stores its target as seen from its own folder.
    replacer.rewrite(path, Workplace::Beside, |copy| {
        let link = Link::open(copy)?;
        link.write(shortcut)?;
        link.save()
    })
}

struct Link {
    link: IShellLinkW,
    path: PathBuf,
}

impl Link {
    fn open(path: &Path) -> Result<Self> {
        let is_link = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"));
        if !is_link {
            return Err(ErrorInfo::new(ErrorCode::Unsupported).at(path_text(path)));
        }
        // SAFETY: plain calls in an apartment; the text lives until they return.
        let link = unsafe {
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).and_then(
                |link: IShellLinkW| {
                    let file: IPersistFile = link.cast()?;
                    file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
                    Ok(link)
                },
            )
        };
        // Any other failure means that the contents make no sense.
        let link = link.map_err(|cause| match error_at(&plain_cause(&cause), path) {
            error if error.code == ErrorCode::Internal => ErrorInfo {
                code: ErrorCode::Corrupt,
                ..error
            },
            error => error,
        })?;
        Ok(Self {
            link,
            path: path.to_owned(),
        })
    }

    /// What cannot be read, such as the path of a setting, is empty.
    fn read(&self) -> Shortcut {
        let text = |get: &dyn Fn(&mut [u16]) -> windows::core::Result<()>| {
            // Longer than any text in a shortcut.
            let mut buffer = vec![0; 32 * 1024];
            get(&mut buffer).map_or_else(|_| PathBuf::new(), |()| native::path(&buffer))
        };
        let words = |path: PathBuf| path.to_string_lossy().into_owned();
        // SAFETY: the buffers live until the calls return.
        unsafe {
            Shortcut {
                target: path_text(text(&|buffer| {
                    let details = std::ptr::null_mut();
                    self.link.GetPath(buffer, details, SLGP_RAWPATH.0 as u32)
                })),
                arguments: words(text(&|buffer| self.link.GetArguments(buffer))),
                start_in: path_text(text(&|buffer| self.link.GetWorkingDirectory(buffer))),
                comment: words(text(&|buffer| self.link.GetDescription(buffer))),
                window: window(self.link.GetShowCmd().unwrap_or(SW_SHOWNORMAL)),
            }
        }
    }

    /// Sets only what differs, so that nothing else in the shortcut is touched.
    fn write(&self, new: &Shortcut) -> Result<()> {
        let old = self.read();
        let link = &self.link;
        let set = |old: &str, new: &str, set: &dyn Fn(&HSTRING) -> windows::core::Result<()>| {
            if old == new {
                return Ok(());
            }
            set(&HSTRING::from(new)).map_err(|cause| storage_error(&cause))
        };
        let path = |text: &str| HSTRING::from(path_from_text(text).as_os_str());
        // SAFETY: the texts live until the calls return.
        unsafe {
            if !new.target.is_empty() && new.target != old.target {
                // Windows takes a path that makes no sense without a word and stores none.
                let set = link.SetPath(&path(&new.target));
                if set.is_err() || self.read().target.is_empty() {
                    return Err(ErrorCode::InvalidName.into());
                }
            }
            set(&old.arguments, &new.arguments, &|text| {
                link.SetArguments(text)
            })?;
            set(&old.start_in, &new.start_in, &|_| {
                link.SetWorkingDirectory(&path(&new.start_in))
            })?;
            set(&old.comment, &new.comment, &|text| {
                link.SetDescription(text)
            })?;
            if new.window != old.window {
                link.SetShowCmd(show_command(new.window))
                    .map_err(|cause| storage_error(&cause))?;
            }
        }
        Ok(())
    }

    fn save(&self) -> Result<()> {
        // SAFETY: the text lives until the call returns.
        let saved = unsafe {
            let name = HSTRING::from(self.path.as_os_str());
            self.link
                .cast::<IPersistFile>()
                .and_then(|file| file.Save(&name, true))
        };
        saved.map_err(|cause| storage_error(&cause))
    }
}

fn window(command: SHOW_WINDOW_CMD) -> ShortcutWindow {
    match command {
        SW_SHOWMAXIMIZED => ShortcutWindow::Maximized,
        SW_SHOWMINIMIZED | SW_MINIMIZE | SW_SHOWMINNOACTIVE => ShortcutWindow::Minimized,
        _ => ShortcutWindow::Normal,
    }
}

/// The values that the dialog of Windows stores.
fn show_command(window: ShortcutWindow) -> SHOW_WINDOW_CMD {
    match window {
        ShortcutWindow::Normal => SW_SHOWNORMAL,
        ShortcutWindow::Minimized => SW_SHOWMINNOACTIVE,
        ShortcutWindow::Maximized => SW_SHOWMAXIMIZED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, on_wine, windows_only};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};

    /// Saves a new shortcut with an icon and a key, which the contract does not know.
    fn create(path: &Path, target: &Path) {
        let (path, target) = (path.to_owned(), target.to_owned());
        let created = sta::run(move || {
            // SAFETY: plain calls.
            unsafe {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
                link.SetArguments(&HSTRING::from("--old")).unwrap();
                link.SetIconLocation(&HSTRING::from("C:\\图标.ico"), 3)
                    .unwrap();
                link.SetHotkey(0x0641).unwrap();
                Link { link, path }.save()
            }
        });
        created.unwrap();
    }

    fn read(path: &Path) -> Result<Shortcut> {
        let path = path.to_owned();
        sta::run(move || Ok(shortcut(&path)?.read()))
    }

    fn set(path: &Path, shortcut: &Shortcut) -> Result<()> {
        let (path, shortcut) = (path.to_owned(), shortcut.clone());
        let records = Folder::new("shortcut-records");
        let replacer = Replacer::new(records.path());
        sta::run(move || change(&replacer, &path, &shortcut))
    }

    #[test]
    fn a_change_keeps_everything_else() {
        let folder = Folder::new("shortcut");
        let old = folder.file("旧.txt", b"");
        // Wine reads targets in the code page of the system and forgets the window.
        let target = folder.file(
            if on_wine() {
                "a\\b.txt"
            } else {
                "资料\\新.txt"
            },
            b"",
        );
        let path = folder.path().join("快捷方式.lnk");
        create(&path, &old);
        let mut expected = read(&path).unwrap();
        assert_eq!(expected.arguments, "--old");
        assert_eq!(expected.window, ShortcutWindow::Normal);
        for (window, stored) in [
            (ShortcutWindow::Maximized, 3),
            (ShortcutWindow::Minimized, 7),
        ] {
            expected = Shortcut {
                target: target.to_string_lossy().into_owned(),
                arguments: "--open \"一 二\"".into(),
                start_in: folder.path().to_string_lossy().into_owned(),
                comment: "说明".into(),
                window,
            };
            set(&path, &expected).unwrap();
            assert_eq!(std::fs::read(&path).unwrap()[0x3c], stored);
            if on_wine() {
                expected.window = ShortcutWindow::Normal;
            }
            assert_eq!(read(&path).unwrap(), expected);
        }
        // Empty leaves the target alone.
        let kept = Shortcut {
            target: String::new(),
            comment: String::new(),
            ..expected.clone()
        };
        set(&path, &kept).unwrap();
        expected.comment.clear();
        assert_eq!(read(&path).unwrap(), expected);

        let sent = path.clone();
        let (icon, number, key) = sta::run(move || {
            let link = Link::open(&sent)?.link;
            let (mut icon, mut number) = ([0; 260], 0);
            // SAFETY: the buffers live until the calls return.
            unsafe {
                link.GetIconLocation(&mut icon, &mut number).unwrap();
                Ok((items::text(&icon), number, link.GetHotkey().unwrap()))
            }
        })
        .unwrap();
        assert_eq!((icon.as_str(), number, key), ("C:\\图标.ico", 3, 0x0641));
        // Nothing is left beside the shortcut.
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 3);
    }

    #[test]
    fn names_that_are_no_text_come_through() {
        // Wine stores texts in the code page of the system.
        if !windows_only("a shortcut with a name that is no text") {
            return;
        }
        let folder = Folder::new("shortcut-names");
        let path = folder.path().join("a.lnk");
        create(&path, &folder.file("a.txt", b""));
        let broken = folder.path().join(OsString::from_wide(&[0xD800, 0x61]));
        std::fs::create_dir(&broken).unwrap();
        let expected = Shortcut {
            start_in: path_text(&broken),
            ..read(&path).unwrap()
        };
        set(&path, &expected).unwrap();
        assert_eq!(read(&path).unwrap(), expected);
        assert_eq!(path_from_text(&expected.start_in), broken);
    }

    #[test]
    fn a_shortcut_that_is_only_online_is_not_opened() {
        if !windows_only("files that are not on this computer") {
            return;
        }
        let folder = Folder::new("shortcut-offline");
        let path = folder.path().join("a.lnk");
        create(&path, &folder.file("a.txt", b""));
        let shortcut = Shortcut {
            comment: "新".into(),
            ..read(&path).unwrap()
        };
        let name = HSTRING::from(path.as_os_str());
        // SAFETY: the text lives until the call returns.
        unsafe { SetFileAttributesW(&name, FILE_ATTRIBUTE_OFFLINE) }.unwrap();
        for error in [read(&path).unwrap_err(), set(&path, &shortcut).unwrap_err()] {
            assert_eq!(error.code, ErrorCode::OnlyInCloud);
            assert_eq!(error.path.as_deref(), path.to_str());
        }
    }

    #[test]
    fn other_files_are_refused() {
        let folder = Folder::new("shortcut");
        for (name, expected) in [
            ("a.txt", ErrorCode::Unsupported),
            ("b.lnk", ErrorCode::Corrupt),
        ] {
            let file = folder.file(name, b"no shortcut");
            assert_eq!(read(&file).unwrap_err().code, expected, "{name}");
        }
        let missing = folder.path().join("c.lnk");
        assert_eq!(read(&missing).unwrap_err().code, ErrorCode::NotFound);
    }

    fn held(path: &Path, share: u32) -> std::fs::File {
        let mut open = std::fs::OpenOptions::new();
        open.read(true).share_mode(share).open(path).unwrap()
    }

    #[test]
    fn failures_name_the_shortcut_and_their_reason() {
        let folder = Folder::new("shortcut-fails");
        let path = folder.path().join("a.lnk");
        create(&path, &folder.file("a.txt", b""));
        let shortcut = Shortcut {
            comment: "新".into(),
            ..read(&path).unwrap()
        };
        // Others may read it, but not write.
        let open = held(&path, 1);
        let error = set(&path, &shortcut).unwrap_err();
        assert_eq!(error.code, ErrorCode::InUse);
        assert_eq!(error.path.as_deref(), path.to_str());
        drop(open);
        // Not even that. It is not damaged because of it.
        let open = held(&path, 0);
        let error = read(&path).unwrap_err();
        assert_eq!(error.code, ErrorCode::InUse);
        assert_eq!(error.path.as_deref(), path.to_str());
        drop(open);
        // Windows stores nothing for a target like this.
        let wrong = Shortcut {
            target: "\"\"\"|<>".into(),
            ..shortcut
        };
        if let Err(error) = set(&path, &wrong) {
            assert_eq!(error.path.as_deref(), path.to_str());
        }
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
