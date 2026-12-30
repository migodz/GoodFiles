//! The commands as the interface calls them.

use crate::Shell;
use gf_contracts::shell::*;
use gf_contracts::{Command, ErrorCode, ItemRef};
use gf_runtime::{Builder, EventData, Runtime, Sink, WindowId, WindowTask};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct NoWindow;

impl Sink for NoWindow {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn runtime() -> Runtime {
    Builder::new()
        .module(Shell::default())
        .build(Arc::new(NoWindow))
}

fn code<C: Command>(params: C::Params) -> Option<ErrorCode> {
    let result = runtime().context().call::<C>(params);
    result.err().map(|error| error.code)
}

fn items(paths: &[&Path]) -> Vec<ItemRef> {
    let path = |path: &&Path| ItemRef::Path {
        path: path.to_string_lossy().into_owned(),
    };
    paths.iter().map(path).collect()
}

/// A new folder with one text file in it, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            crate::items::tests::temp_dir().join(format!("gf-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("说明.txt"), "x").unwrap();
        Self(folder)
    }

    fn file(&self) -> PathBuf {
        self.0.join("说明.txt")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_request_without_items_is_invalid() {
    let none = || ShellItems { items: vec![] };
    let invalid = Some(ErrorCode::InvalidRequest);
    let open = OpenItems {
        items: vec![],
        app: None,
    };
    assert_eq!(code::<Open>(open), invalid);
    assert_eq!(code::<GetOpenWithApps>(none()), invalid);
    assert_eq!(code::<ShowInExplorer>(none()), invalid);
    assert_eq!(code::<GetSystemActions>(none()), invalid);
    assert_eq!(code::<Share>(none()), invalid);
    let properties = SystemProperties {
        items: vec![],
        page: SystemPage::General,
    };
    assert_eq!(code::<ShowSystemProperties>(properties), invalid);
    let perform = PerformAction {
        action: SystemAction::Print,
        items: vec![],
    };
    assert_eq!(code::<PerformSystemAction>(perform), invalid);
}

#[test]
fn an_item_that_is_gone_is_named() {
    let gone = Path::new("C:\\没有这个文件夹\\a.txt");
    let items = || items(&[gone]);
    let not_found = Some(ErrorCode::NotFound);
    let open = OpenItems {
        items: items(),
        app: None,
    };
    let error = runtime().context().call::<Open>(open).unwrap_err();
    assert_eq!(Some(error.code), not_found);
    assert_eq!(error.path.as_deref(), gone.to_str());
    assert_eq!(
        code::<GetSystemActions>(ShellItems { items: items() }),
        not_found
    );
    assert_eq!(
        code::<ShowInExplorer>(ShellItems { items: items() }),
        not_found
    );
    let properties = SystemProperties {
        items: items(),
        page: SystemPage::Security,
    };
    assert_eq!(code::<ShowSystemProperties>(properties), not_found);
}

#[test]
fn only_actions_that_apply_are_carried_out() {
    let folder = Folder::new("perform");
    let perform = |action, path: &Path| {
        code::<PerformSystemAction>(PerformAction {
            action,
            items: items(&[path]),
        })
    };
    let unsupported = Some(ErrorCode::Unsupported);
    for action in [
        SystemAction::Mount,
        SystemAction::RunAsAdministrator,
        SystemAction::FormatDrive,
        SystemAction::OpenTerminal,
    ] {
        assert_eq!(perform(action, &folder.file()), unsupported);
    }
    // Never offered for the drive with Windows.
    assert_eq!(
        perform(SystemAction::FormatDrive, Path::new("C:\\")),
        unsupported
    );
}

#[test]
fn a_path_can_be_longer_than_260_characters() {
    let folder = Folder::new("long");
    let deep = (0..6).fold(folder.0.clone(), |deep, _| deep.join("长".repeat(50)));
    std::fs::create_dir_all(&deep).unwrap();
    let file = deep.join("说明.txt");
    std::fs::write(&file, "x").unwrap();
    let params = ShellItems {
        items: items(&[&file]),
    };
    let actions = runtime().context().call::<GetSystemActions>(params);
    assert!(actions.unwrap().actions.contains(&SystemAction::ChooseApp));
    let one = || ShellItems {
        items: items(&[&file]),
    };
    assert_eq!(code::<GetOpenWithApps>(one()), None);
    // The other commands would open windows. They look the path up as `items::places` does.
    let gone = Some(ErrorCode::NotFound);
    assert_ne!(code::<Share>(one()), gone);
    let batch = deep.join("说明.cmd");
    std::fs::rename(&file, &batch).unwrap();
    let open = code::<Open>(OpenItems {
        items: items(&[&batch]),
        app: None,
    });
    assert_eq!(open, Some(ErrorCode::PathTooLong));
}

#[test]
fn applications_are_asked_for_only_about_files_that_exist() {
    let folder = Folder::new("types");
    let named_like_a_file = folder.0.join("合同.txt");
    std::fs::create_dir(&named_like_a_file).unwrap();
    let apps = |path: &Path| {
        let params = ShellItems {
            items: items(&[path]),
        };
        let apps = runtime().context().call::<GetOpenWithApps>(params);
        apps.map(|apps| apps.apps.len()).map_err(|error| error.code)
    };
    assert_eq!(apps(&named_like_a_file), Ok(0));
    assert_eq!(apps(&folder.0.join("没有.txt")), Err(ErrorCode::NotFound));
}

#[test]
fn a_drive_that_is_not_there_is_not_found() {
    let params = ShellItems {
        items: items(&[Path::new("Q:\\")]),
    };
    assert_eq!(code::<GetSystemActions>(params), Some(ErrorCode::NotFound));
}

#[test]
fn many_windows_do_not_open_at_once() {
    let folder = Folder::new("many");
    let files: Vec<_> = (0..16)
        .map(|number| {
            let part = folder.0.join(number.to_string());
            std::fs::create_dir(&part).unwrap();
            let file = part.join("a.cmd");
            std::fs::write(&file, "@echo x> ran.txt\r\n").unwrap();
            file
        })
        .collect();
    let all = || items(&files.iter().map(PathBuf::as_path).collect::<Vec<_>>());
    let open = code::<Open>(OpenItems {
        items: all(),
        app: None,
    });
    assert_eq!(open, Some(ErrorCode::TooLarge));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(
        files
            .iter()
            .all(|file| !file.with_file_name("ran.txt").exists())
    );
}

#[test]
fn folders_cannot_be_shared() {
    let folder = Folder::new("share");
    let params = ShellItems {
        items: items(&[&folder.file(), &folder.0]),
    };
    let error = runtime().context().call::<Share>(params).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.path.as_deref(), folder.0.to_str());
}

#[test]
fn a_dialog_needs_a_window_and_valid_types() {
    let pick = |extension: &str| {
        code::<Pick>(PickParams {
            kind: PickKind::File,
            suggested_name: None,
            extensions: vec![extension.to_owned()],
        })
    };
    assert_eq!(pick("a;b"), Some(ErrorCode::InvalidRequest));
    assert_eq!(pick("png"), Some(ErrorCode::Unavailable));
}

#[test]
fn applications_for_a_text_file_are_listed_once() {
    let folder = Folder::new("apps");
    let params = ShellItems {
        items: items(&[&folder.file(), &folder.file()]),
    };
    let apps = runtime().context().call::<GetOpenWithApps>(params).unwrap();
    let defaults = apps.apps.iter().filter(|app| app.default).count();
    assert!(defaults <= 1);
    assert!(apps.apps.iter().all(|app| !app.name.is_empty()));
}
