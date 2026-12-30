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
    assert_eq!(code::<GetOpenWithApps>(none()), invalid);
    assert_eq!(code::<ShowInExplorer>(none()), invalid);
}

#[test]
fn an_item_that_is_gone_is_named() {
    let gone = Path::new("C:\\没有这个文件夹\\a.txt");
    let params = ShellItems {
        items: items(&[gone]),
    };
    let error = runtime()
        .context()
        .call::<ShowInExplorer>(params)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.path.as_deref(), gone.to_str());
}

#[test]
fn a_path_can_be_longer_than_260_characters() {
    let folder = Folder::new("long");
    let deep = (0..6).fold(folder.0.clone(), |deep, _| deep.join("长".repeat(50)));
    std::fs::create_dir_all(&deep).unwrap();
    let file = deep.join("说明.txt");
    std::fs::write(&file, "x").unwrap();
    let one = || ShellItems {
        items: items(&[&file]),
    };
    assert_eq!(code::<GetOpenWithApps>(one()), None);
    // Windows may not be able to do the rest. It must not say that the file is gone.
    let gone = Some(ErrorCode::NotFound);
    assert_ne!(code::<ShowInExplorer>(one()), gone);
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
