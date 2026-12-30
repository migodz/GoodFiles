//! What Windows and installed applications do with items: which of it applies, and doing it.

use crate::execute::{owner, starts_by_itself};
use crate::items::extension;
use crate::program::Shortcut;
use crate::system::{System, Windows};
use crate::{apps, items, program, registry, sta, terminal};
use gf_contracts::shell::{
    ActionDone, GetSystemActions, PerformSystemAction, SystemAction, SystemActions,
};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{Builder, NativeWindow, Result};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ASSOCSTR_PROGID, DesktopWallpaper, IDesktopWallpaper};
use windows::core::{HSTRING, PCWSTR};

pub fn register(builder: &mut Builder) {
    builder.command::<GetSystemActions>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        sta::run(move || applicable(&paths))
    });
    builder.command::<PerformSystemAction>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        let owner = owner(context);
        sta::run(move || {
            if !applicable(&paths)?.actions.contains(&params.action) {
                return Err(ErrorCode::Unsupported.into());
            }
            perform(&Windows, owner, params.action, &paths)?;
            Ok(ActionDone { drive: None })
        })
    });
}

/// An item, as far as the actions depend on it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Subject {
    Folder,
    /// A link whose target is gone.
    Broken,
    File {
        extension: String,
        /// Extension of what a shortcut points at, otherwise the same. Empty when that cannot
        /// be started with other rights.
        runs: String,
        other_user: bool,
    },
}

fn applicable(paths: &[PathBuf]) -> Result<SystemActions> {
    // Nothing is offered for several items, so their types do not matter.
    let subjects = paths.iter().take(2).map(|path| subject(path));
    Ok(actions(&subjects.collect::<Result<Vec<_>>>()?))
}

/// Pinning to the start menu and the taskbar is missing. Windows has it only in the context
/// menu, together with the extensions of all applications, so it needs the isolated process.
/// The taskbar takes it from File Explorer alone since Windows 10 version 1809.
fn actions(subjects: &[Subject]) -> SystemActions {
    use SystemAction::*;
    let mut actions = Vec::new();
    match subjects {
        [Subject::Folder] => actions.extend([OpenTerminal, OpenTerminalAsAdministrator]),
        [
            Subject::File {
                extension,
                runs,
                other_user,
            },
        ] => {
            const PROGRAMS: [&str; 6] = ["exe", "com", "bat", "cmd", "msc", "cpl"];
            const PICTURES: [&str; 10] = [
                "jpg", "jpeg", "jpe", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff",
            ];
            let is = |list: &[&str], extension: &String| list.contains(&extension.as_str());
            if !starts_by_itself(extension) {
                actions.push(ChooseApp);
            }
            if is(&PROGRAMS, runs) {
                actions.push(RunAsAdministrator);
            }
            if *other_user {
                actions.push(RunAsOtherUser);
            }
            if is(&PICTURES, extension) {
                actions.push(SetAsWallpaper);
            }
        }
        _ => {}
    }
    SystemActions {
        actions,
        can_eject: false,
    }
}

fn subject(path: &Path) -> Result<Subject> {
    let not_there = |error| Err(ErrorInfo::from_io(&error).at(path.to_string_lossy()));
    let about = match std::fs::metadata(path) {
        Ok(about) => about,
        Err(_) if path.is_symlink() => return Ok(Subject::Broken),
        Err(error) => return not_there(error),
    };
    if about.is_dir() {
        return Ok(Subject::Folder);
    }
    Ok(file(path, about.file_attributes()))
}

fn file(path: &Path, attributes: u32) -> Subject {
    // Reading a file that is only online would download it.
    let elsewhere = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    let readable = attributes & elsewhere.0 == 0;
    let extension = extension(path);
    let target = if extension != "lnk" {
        Some(path.to_owned())
    } else if readable {
        Shortcut::read(path).ok().map(|shortcut| shortcut.target)
    } else {
        None
    };
    let runs = target.filter(|target| program::can_start(target));
    let runs = runs.map_or_else(String::new, |target| self::extension(&target));
    Subject::File {
        other_user: class_with_verb(&runs, "runasuser").is_some(),
        extension,
        runs,
    }
}

/// Where the type has the verb, from its application or from Windows.
fn class_with_verb(extension: &str, verb: &str) -> Option<String> {
    if extension.is_empty() {
        return None;
    }
    let system = format!("SystemFileAssociations\\.{extension}");
    let perceived = registry::class_text(&format!(".{extension}"), "PerceivedType")
        .map(|kind| format!("SystemFileAssociations\\{kind}"));
    let app = apps::association(extension, ASSOCSTR_PROGID);
    let classes = [app, Some(system), perceived, Some(format!(".{extension}"))];
    let mut classes = classes.into_iter().flatten();
    classes.find(|class| registry::class_exists(&format!("{class}\\shell\\{verb}")))
}

fn perform(
    system: &impl System,
    owner: NativeWindow,
    action: SystemAction,
    paths: &[PathBuf],
) -> Result<()> {
    let path = paths.first().ok_or(ErrorCode::InvalidRequest)?;
    match action {
        SystemAction::ChooseApp => system.choose_app(owner, path),
        SystemAction::RunAsAdministrator => system.start(&program::start(owner, path, "runas")?),
        SystemAction::RunAsOtherUser => system.start(&program::start(owner, path, "runasuser")?),
        SystemAction::SetAsWallpaper => set_wallpaper(path),
        SystemAction::OpenTerminal => terminal::open(system, owner, path, false),
        SystemAction::OpenTerminalAsAdministrator => terminal::open(system, owner, path, true),
        SystemAction::Print
        | SystemAction::InstallFont
        | SystemAction::PinToStart
        | SystemAction::PinToTaskbar
        | SystemAction::Mount
        | SystemAction::BurnImage
        | SystemAction::FormatDrive
        | SystemAction::CheckDrive => Err(ErrorCode::Unsupported.into()),
    }
}

fn set_wallpaper(path: &Path) -> Result<()> {
    // SAFETY: plain calls; the text lives until they return.
    unsafe {
        CoCreateInstance(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER)
            .and_then(|wallpaper: IDesktopWallpaper| {
                // On all monitors.
                wallpaper.SetWallpaper(PCWSTR::null(), &HSTRING::from(path.as_os_str()))
            })
            .map_err(|cause| items::error_at(&cause, path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute::Start;
    use crate::system::tests::{Call, Notes};
    use SystemAction::*;

    fn file(extension: &str) -> Subject {
        shortcut(extension, extension)
    }

    fn shortcut(extension: &str, runs: &str) -> Subject {
        Subject::File {
            extension: extension.to_owned(),
            runs: runs.to_owned(),
            other_user: runs == "exe",
        }
    }

    fn of(subjects: &[Subject]) -> Vec<SystemAction> {
        actions(subjects).actions
    }

    #[test]
    fn documents_open_with_applications_and_programs_run() {
        assert_eq!(of(&[file("txt")]), [ChooseApp]);
        assert_eq!(of(&[file("jpg")]), [ChooseApp, SetAsWallpaper]);
        assert_eq!(of(&[file("")]), [ChooseApp]);
        let program = [RunAsAdministrator, RunAsOtherUser];
        assert_eq!(of(&[file("exe")]), program);
        assert_eq!(of(&[shortcut("lnk", "exe")]), program);
        assert_eq!(of(&[shortcut("lnk", "txt")]), []);
        assert_eq!(of(&[file("bat")]), [RunAsAdministrator]);
        assert_eq!(of(&[Subject::Broken]), []);
    }

    #[test]
    fn only_a_single_item_has_actions() {
        let folder = of(&[Subject::Folder]);
        assert_eq!(folder, [OpenTerminal, OpenTerminalAsAdministrator]);
        assert_eq!(of(&[file("txt"), file("jpg")]), []);
        assert_eq!(of(&[Subject::Folder, Subject::Folder]), []);
    }

    #[test]
    fn real_items_are_recognised() {
        let folder =
            crate::items::tests::temp_dir().join(format!("gf-actions-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let text = folder.join("说明.TXT");
        std::fs::write(&text, "x").unwrap();
        assert_eq!(subject(&folder), Ok(Subject::Folder));
        assert!(matches!(
            subject(&text),
            Ok(Subject::File { extension, .. }) if extension == "txt"
        ));
        for missing in [folder.join("没有"), "Q:\\".into()] {
            let error = subject(&missing).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotFound);
            assert_eq!(error.path.as_deref(), missing.to_str());
        }
        // Not everyone may make links.
        let link = folder.join("失效");
        let _ = std::os::windows::fs::symlink_file(folder.join("没有"), &link);
        if link.is_symlink() {
            assert_eq!(subject(&link), Ok(Subject::Broken));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_that_cannot_start_with_other_rights_is_not_offered() {
        let runs = |subject: Subject| match subject {
            Subject::File { runs, .. } => runs,
            other => panic!("{other:?}"),
        };
        let of = |name: &str| runs(super::file(Path::new(name), 0));
        assert_eq!(of("C:\\a.CMD"), "cmd");
        assert_eq!(of("C:\\100%.cmd"), "");
        assert_eq!(of("C:\\100%.exe"), "exe");

        let folder =
            crate::items::tests::temp_dir().join(format!("gf-links-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let link = folder.join("a.lnk");
        let advertised = program::tests::advertised(&folder);
        let found = sta::run(move || {
            program::tests::save_link(&link, Path::new("C:\\a.exe"));
            let of = |path: &Path, attributes| runs(super::file(path, attributes));
            Ok([
                of(&link, 0),
                // Only online: it would be downloaded.
                of(&link, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0),
                of(&advertised, 0),
            ])
        });
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(found.unwrap(), ["exe", "", ""]);
    }

    fn calls(action: SystemAction, paths: &[&str]) -> Vec<Call> {
        let paths: Vec<_> = paths.iter().map(PathBuf::from).collect();
        let notes = Notes::default();
        assert_eq!(perform(&notes, 7, action, &paths), Ok(()));
        notes.calls.take()
    }

    #[test]
    fn each_action_asks_windows_for_its_own_verb() {
        let start = |verb| Call::Start(Start::new(7, Path::new("C:\\a.exe"), verb));
        for (action, verb) in [(RunAsAdministrator, "runas"), (RunAsOtherUser, "runasuser")] {
            assert_eq!(calls(action, &["C:\\a.exe"]), [start(verb)]);
        }
        assert_eq!(
            calls(ChooseApp, &["a.txt"]),
            [Call::ChooseApp("a.txt".into())]
        );
    }
}
