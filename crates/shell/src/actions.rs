//! What Windows and installed applications do with items: which of it applies, and doing it.

use crate::drives::{self, Drive, Kind};
use crate::execute::{owner, starts_by_itself};
use crate::images::{DISC_IMAGES, DISK_IMAGES, Offers, offers};
use crate::items::extension;
use crate::program::Shortcut;
use crate::system::{System, Windows};
use crate::{apps, images, items, print, program, properties, registry, sta, terminal, unfinished};
use gf_contracts::shell::{
    ActionDone, GetSystemActions, PerformSystemAction, SystemAction, SystemActions,
};
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::{Builder, NativeWindow, Result};
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ASSOCSTR_PROGID, DesktopWallpaper, IDesktopWallpaper};
use windows::core::{HSTRING, PCWSTR};

/// Like File Explorer, which prints no more documents at once.
const MAX_PRINTED: usize = 15;

pub fn register(builder: &mut Builder) {
    builder.command::<GetSystemActions>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        sta::run(move || applicable(&paths))
    });
    builder.command::<PerformSystemAction>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        let owner = owner(context);
        let asked = context.clone();
        sta::run(move || {
            if !applicable(&paths)?.actions.contains(&params.action) {
                return Err(ErrorCode::Unsupported.into());
            }
            let gone = || asked.window_closed();
            let drive = perform(&Windows, owner, params.action, &paths, gone)?;
            Ok(ActionDone { drive })
        })
    });
}

/// An item, as far as the actions depend on it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Subject {
    Folder {
        /// On a drive letter of this person, which an administrator does not have.
        mapped: bool,
    },
    Drive(Kind),
    /// A link whose target is gone.
    Broken,
    File {
        extension: String,
        /// Extension of what a shortcut points at, otherwise the same. Empty when that cannot
        /// be started with other rights.
        runs: String,
        verbs: Offered,
        /// An image that is mounted now.
        mounted: bool,
    },
}

/// Verbs of a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Offered {
    print: bool,
    other_user: bool,
}

fn applicable(paths: &[PathBuf]) -> Result<SystemActions> {
    let mut verbs = HashMap::new();
    let subjects: Vec<_> = paths
        .iter()
        // Nothing is offered for so many items at once, so their types do not matter.
        .take(MAX_PRINTED + 1)
        .map(|path| subject(path, &mut verbs))
        .collect::<Result<_>>()?;
    let fonts_only = || paths.iter().all(|path| is_font(&extension(path)));
    let mut answer = actions(&subjects, offers());
    if paths.len() > subjects.len() && !fonts_only() {
        answer.actions.clear();
    }
    Ok(answer)
}

fn is_font(extension: &str) -> bool {
    ["ttf", "otf", "ttc", "fon"].contains(&extension)
}

/// Pinning to the start menu and the taskbar is missing. Windows has it only in the context
/// menu, together with the extensions of all applications, so it needs the isolated process.
/// The taskbar takes it from File Explorer alone since Windows 10 version 1809.
fn actions(subjects: &[Subject], offers: Offers) -> SystemActions {
    use SystemAction::*;
    let mut actions = Vec::new();
    let mut can_eject = false;
    match subjects {
        [Subject::Folder { mapped }] => {
            actions.push(OpenTerminal);
            if !mapped {
                actions.push(OpenTerminalAsAdministrator);
            }
        }
        [Subject::Drive(kind)] => {
            actions.push(OpenTerminal);
            if *kind != Kind::Network {
                actions.push(OpenTerminalAsAdministrator);
            }
            // Windows formats itself as little as the drive of another computer.
            if matches!(kind, Kind::Fixed | Kind::Removable | Kind::Image) {
                actions.push(FormatDrive);
            }
            if matches!(
                kind,
                Kind::Fixed | Kind::System | Kind::Removable | Kind::Image
            ) {
                actions.push(CheckDrive);
            }
            can_eject = matches!(kind, Kind::Removable | Kind::Image | Kind::Disc);
        }
        [
            Subject::File {
                extension,
                runs,
                verbs,
                mounted,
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
            if verbs.other_user {
                actions.push(RunAsOtherUser);
            }
            if is(&PICTURES, extension) {
                actions.push(SetAsWallpaper);
            }
            let disc = is(&DISC_IMAGES, extension);
            let mountable =
                disc && offers.mount_disc || is(&DISK_IMAGES, extension) && offers.mount_disk;
            if mountable && !mounted {
                actions.push(Mount);
            }
            if disc && offers.burn {
                actions.push(BurnImage);
            }
            can_eject = *mounted;
        }
        _ => {}
    }
    let files = |check: fn(&Subject) -> bool| !subjects.is_empty() && subjects.iter().all(check);
    if subjects.len() <= MAX_PRINTED
        && files(|item| matches!(item, Subject::File { verbs, .. } if verbs.print))
    {
        actions.push(Print);
    }
    if files(|item| matches!(item, Subject::File { extension, .. } if is_font(extension))) {
        actions.push(InstallFont);
    }
    SystemActions { actions, can_eject }
}

/// Asks Windows once for the `verbs` of each type.
fn subject(path: &Path, verbs: &mut HashMap<String, Offered>) -> Result<Subject> {
    let not_there = |error| Err(ErrorInfo::from_io(&error).at(path_text(path)));
    if let Some(drive) = Drive::of(path) {
        return match drive.kind {
            Kind::Missing => not_there(std::io::ErrorKind::NotFound.into()),
            kind => Ok(Subject::Drive(kind)),
        };
    }
    let about = match std::fs::metadata(path) {
        Ok(about) => about,
        Err(_) if path.is_symlink() => return Ok(Subject::Broken),
        Err(error) => return not_there(error),
    };
    if about.is_dir() {
        let mapped = drives::is_mapped(path);
        return Ok(Subject::Folder { mapped });
    }
    Ok(file(path, about.file_attributes(), verbs))
}

fn file(path: &Path, attributes: u32, verbs: &mut HashMap<String, Offered>) -> Subject {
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
    let image = DISC_IMAGES.contains(&extension.as_str()) || DISK_IMAGES.contains(&&*extension);
    let mut offers = |extension: &String| {
        *verbs
            .entry(extension.clone())
            .or_insert_with_key(|extension| Offered {
                print: class_with_verb(extension, "print").is_some(),
                other_user: class_with_verb(extension, "runasuser").is_some(),
            })
    };
    Subject::File {
        verbs: Offered {
            print: offers(&extension).print,
            other_user: offers(&runs).other_user,
        },
        mounted: image && readable && drives::of_image(path).is_some(),
        extension,
        runs,
    }
}

/// Where the type has the verb, from its application or from Windows.
pub fn class_with_verb(extension: &str, verb: &str) -> Option<String> {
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

/// Answers with the new drive after `Mount`, if it has a letter. `gone`: nobody waits for the
/// answer any more.
fn perform(
    system: &impl System,
    owner: NativeWindow,
    action: SystemAction,
    paths: &[PathBuf],
    gone: impl Fn() -> bool,
) -> Result<Option<String>> {
    let path = paths.first().ok_or(ErrorCode::InvalidRequest)?;
    match action {
        SystemAction::ChooseApp => system.choose_app(owner, path)?,
        SystemAction::RunAsAdministrator => system.start(&program::start(owner, path, "runas")?)?,
        SystemAction::RunAsOtherUser => {
            system.start(&program::start(owner, path, "runasuser")?)?;
        }
        SystemAction::Print => print::print(system, owner, paths, print::target)?,
        SystemAction::SetAsWallpaper => set_wallpaper(path)?,
        SystemAction::InstallFont => system.install_fonts(paths)?,
        SystemAction::PinToStart | SystemAction::PinToTaskbar => {
            return Err(ErrorCode::Unsupported.into());
        }
        SystemAction::Mount => return images::mount(system, owner, path, gone),
        SystemAction::BurnImage => images::burn(system, owner, path)?,
        SystemAction::OpenTerminal => terminal::open(system, owner, path, false)?,
        SystemAction::OpenTerminalAsAdministrator => terminal::open(system, owner, path, true)?,
        SystemAction::FormatDrive => unfinished::format(owner, path)?,
        SystemAction::CheckDrive => {
            properties::show(owner, vec![path.clone()], Some(properties::Page::Tools))?;
        }
    }
    Ok(None)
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

    const ALL: Offers = Offers {
        mount_disc: true,
        mount_disk: true,
        burn: true,
    };
    const NONE: Offers = Offers {
        mount_disc: false,
        mount_disk: false,
        burn: false,
    };

    fn file(extension: &str) -> Subject {
        shortcut(extension, extension)
    }

    fn shortcut(extension: &str, runs: &str) -> Subject {
        Subject::File {
            extension: extension.to_owned(),
            runs: runs.to_owned(),
            verbs: Offered {
                print: ["jpg", "txt"].contains(&extension),
                other_user: runs == "exe",
            },
            mounted: false,
        }
    }

    fn of(subjects: &[Subject], offers: Offers) -> Vec<SystemAction> {
        actions(subjects, offers).actions
    }

    #[test]
    fn documents_open_with_applications_and_programs_run() {
        assert_eq!(of(&[file("txt")], ALL), [ChooseApp, Print]);
        assert_eq!(of(&[file("jpg")], ALL), [ChooseApp, SetAsWallpaper, Print]);
        assert_eq!(of(&[file("")], ALL), [ChooseApp]);
        let program = [RunAsAdministrator, RunAsOtherUser];
        assert_eq!(of(&[file("exe")], NONE), program);
        assert_eq!(of(&[shortcut("lnk", "exe")], NONE), program);
        assert_eq!(of(&[shortcut("lnk", "txt")], ALL), []);
        assert_eq!(of(&[file("bat")], ALL), [RunAsAdministrator]);
        assert_eq!(of(&[Subject::Broken], ALL), []);
    }

    #[test]
    fn images_of_discs_and_disks_are_mounted_once() {
        assert_eq!(of(&[file("iso")], ALL), [ChooseApp, Mount, BurnImage]);
        assert_eq!(of(&[file("vhdx")], ALL), [ChooseApp, Mount]);
        assert_eq!(of(&[file("iso")], NONE), [ChooseApp]);
        let mut mounted = file("iso");
        if let Subject::File { mounted, .. } = &mut mounted {
            *mounted = true;
        }
        let answer = actions(&[mounted], ALL);
        assert_eq!(answer.actions, [ChooseApp, BurnImage]);
        assert!(answer.can_eject);
        assert!(!actions(&[file("iso")], ALL).can_eject);
    }

    #[test]
    fn a_drive_offers_only_what_cannot_harm_windows() {
        let of = |kind| {
            let answer = actions(&[Subject::Drive(kind)], ALL);
            let has = |action| answer.actions.contains(&action);
            (has(FormatDrive), has(CheckDrive), answer.can_eject)
        };
        assert_eq!(of(Kind::System), (false, true, false));
        assert_eq!(of(Kind::Fixed), (true, true, false));
        assert_eq!(of(Kind::Removable), (true, true, true));
        assert_eq!(of(Kind::Image), (true, true, true));
        assert_eq!(of(Kind::Disc), (false, false, true));
        assert_eq!(of(Kind::Network), (false, false, false));
        assert_eq!(
            self::of(&[Subject::Folder { mapped: false }], ALL),
            [OpenTerminal, OpenTerminalAsAdministrator]
        );
        assert_eq!(
            self::of(&[Subject::Folder { mapped: true }], ALL),
            [OpenTerminal]
        );
        assert_eq!(
            self::of(&[Subject::Drive(Kind::Network)], ALL),
            [OpenTerminal]
        );
    }

    #[test]
    fn several_items_offer_what_applies_to_each() {
        assert_eq!(of(&[file("txt"), file("jpg")], ALL), [Print]);
        assert_eq!(of(&[file("ttf"), file("otf")], ALL), [InstallFont]);
        assert_eq!(of(&[file("txt"), file("ttf")], ALL), []);
        let folder = Subject::Folder { mapped: false };
        assert_eq!(of(&[file("txt"), folder.clone()], ALL), []);
        assert_eq!(of(&[folder.clone(), folder], ALL), []);
        let many = vec![file("txt"); MAX_PRINTED + 1];
        assert_eq!(of(&many[1..], ALL), [Print]);
        assert_eq!(of(&many, ALL), []);
        let fonts = vec![file("ttf"); MAX_PRINTED + 1];
        assert_eq!(of(&fonts, ALL), [InstallFont]);
    }

    #[test]
    fn real_items_are_recognised() {
        let folder =
            crate::items::tests::temp_dir().join(format!("gf-actions-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let text = folder.join("说明.TXT");
        std::fs::write(&text, "x").unwrap();
        let subject = |path: &Path| subject(path, &mut HashMap::new());
        assert_eq!(subject(&folder), Ok(Subject::Folder { mapped: false }));
        assert!(matches!(
            subject(&text),
            Ok(Subject::File { extension, mounted: false, .. }) if extension == "txt"
        ));
        assert_eq!(subject(Path::new("C:\\")), Ok(Subject::Drive(Kind::System)));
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
        // Many items are not looked at one by one.
        let many = vec![text; MAX_PRINTED + 5];
        assert_eq!(sta::run(move || applicable(&many)).unwrap().actions, []);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_that_cannot_start_with_other_rights_is_not_offered() {
        let runs = |subject: Subject| match subject {
            Subject::File { runs, .. } => runs,
            other => panic!("{other:?}"),
        };
        let of = |name: &str| runs(super::file(Path::new(name), 0, &mut HashMap::new()));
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
            let of =
                |path: &Path, attributes| runs(super::file(path, attributes, &mut HashMap::new()));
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
        assert_eq!(perform(&notes, 7, action, &paths, || false), Ok(None));
        notes.calls.take()
    }

    #[test]
    fn each_action_asks_windows_for_its_own_verb() {
        let start = |verb| Call::Start(Start::new(7, Path::new("C:\\a.exe"), verb));
        for (action, verb) in [
            (RunAsAdministrator, "runas"),
            (RunAsOtherUser, "runasuser"),
            (Print, "print"),
        ] {
            assert_eq!(calls(action, &["C:\\a.exe"]), [start(verb)]);
        }
        assert_eq!(
            calls(ChooseApp, &["a.txt"]),
            [Call::ChooseApp("a.txt".into())]
        );
        let fonts = ["a.ttf", "b.otf"];
        let all = Call::InstallFonts(fonts.map(PathBuf::from).to_vec());
        assert_eq!(calls(InstallFont, &fonts), [all]);
    }
}
