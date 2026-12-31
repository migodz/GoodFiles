//! The applications that open files.

use crate::items::{extension, taken, text};
use crate::{execute, icon, items, sta};
use gf_contracts::shell::{GetOpenWithApps, OpenWithApp, OpenWithApps};
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::{Builder, Result};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::S_OK;
use windows::Win32::UI::Shell::{
    ASSOC_FILTER_NONE, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE,
    AssocQueryStringW, BHID_EnumAssocHandlers, IAssocHandler, IEnumAssocHandlers,
    SHAssocEnumHandlers,
};
use windows::core::{HSTRING, PWSTR};

pub fn register(builder: &mut Builder) {
    builder.command::<GetOpenWithApps>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        sta::run(move || {
            Ok(OpenWithApps {
                apps: apps(&paths)?,
            })
        })
    });
}

/// See `System::hand_over`.
pub fn hand_over(paths: &[PathBuf], app: Option<&str>) -> Result<()> {
    let first = paths.first().ok_or(ErrorCode::InvalidRequest)?;
    let found = match app {
        Some(app) => one_of_each_type(paths).into_iter().find_map(|path| {
            let mut apps = handlers(path).into_iter();
            apps.find(|other| same(&other.id, app))
        }),
        None => {
            let default = DefaultApp::of(&extension(first));
            handlers(first).into_iter().find(|app| default.is(&app.id))
        }
    };
    // Uninstalled since the list was shown.
    let found = found.ok_or_else(|| {
        let missing = app.map_or_else(|| path_text(first), str::to_owned);
        ErrorInfo::new(ErrorCode::NotFound).at(missing)
    })?;
    let data = items::data_object(paths)?;
    // SAFETY: a plain call on live objects of this thread.
    unsafe { found.handler.Invoke(&data) }.map_err(|cause| execute::error(&cause, first))
}

/// What opens a type unless the person chooses something else.
pub struct DefaultApp {
    pub program: Option<String>,
    /// Identifier of a packaged application; `program` is then only what starts it.
    pub package: Option<String>,
}

impl DefaultApp {
    pub fn of(extension: &str) -> Self {
        Self {
            program: association(extension, ASSOCSTR_EXECUTABLE),
            package: association(extension, ASSOCSTR_APPID),
        }
    }

    fn is(&self, id: &str) -> bool {
        let apps = [&self.package, &self.program];
        apps.into_iter().flatten().any(|app| same(app, id))
    }
}

pub fn association(extension: &str, about: ASSOCSTR) -> Option<String> {
    let mut found = [0; 1024];
    let mut size = found.len() as u32;
    let extension = HSTRING::from(format!(".{extension}"));
    // SAFETY: the texts live until the call returns, and `size` is that of the buffer.
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            about,
            &extension,
            None,
            Some(PWSTR(found.as_mut_ptr())),
            &mut size,
        )
    };
    let found = text(&found);
    (result.is_ok() && !found.is_empty()).then_some(found)
}

/// Identifiers are paths or names of packages; Windows tells no case apart in either.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

struct Handler {
    id: String,
    handler: IAssocHandler,
}

/// The applications that can open an item. None for a folder.
fn handlers(path: &Path) -> Vec<Handler> {
    let extension = extension(path);
    // SAFETY: plain calls; the text lives until the call returns.
    let list = unsafe {
        if extension.is_empty() {
            items::shell_item(path)
                .ok()
                .and_then(|item| item.BindToHandler(None, &BHID_EnumAssocHandlers).ok())
        } else {
            let extension = HSTRING::from(format!(".{extension}"));
            SHAssocEnumHandlers(&extension, ASSOC_FILTER_NONE).ok()
        }
    };
    let Some(list): Option<IEnumAssocHandlers> = list else {
        return Vec::new();
    };
    let mut handlers = Vec::new();
    let mut next = [None];
    // SAFETY: as above. The names are allocated for the caller.
    unsafe {
        while list.Next(&mut next, None).is_ok() {
            let Some(handler) = next[0].take() else {
                break;
            };
            if let Ok(id) = handler.GetName() {
                let id = taken(id);
                handlers.push(Handler { id, handler });
            }
        }
    }
    handlers
}

/// The applications that can open all of the items: the default one, those that Windows
/// recommends, then the others. None when there is a folder. Only the first item of each type
/// is looked at, because there can be thousands, on a slow drive too.
fn apps(paths: &[PathBuf]) -> Result<Vec<OpenWithApp>> {
    let types = one_of_each_type(paths);
    for path in &types {
        let about = std::fs::metadata(path)
            .map_err(|error| ErrorInfo::from_io(&error).at(path_text(path)))?;
        if about.is_dir() {
            return Ok(Vec::new());
        }
    }
    let Some((first, others)) = types.split_first() else {
        return Ok(Vec::new());
    };
    let mut common = handlers(first);
    for path in others {
        if common.is_empty() {
            break;
        }
        let also = handlers(path);
        common.retain(|app| also.iter().any(|other| same(&app.id, &other.id)));
    }
    let defaults: Vec<_> = types
        .iter()
        .map(|path| DefaultApp::of(&extension(path)))
        .collect();
    let mut apps: Vec<_> = common
        .iter()
        .map(|app| described(app, defaults.iter().all(|default| default.is(&app.id))))
        .collect();
    apps.sort_by_key(|app| (!app.default, !app.recommended));
    Ok(apps)
}

/// A folder with thousands of pictures asks Windows once.
fn one_of_each_type(paths: &[PathBuf]) -> Vec<&PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let new = |path: &&PathBuf| seen.insert(extension(path));
    paths.iter().filter(new).collect()
}

fn described(app: &Handler, default: bool) -> OpenWithApp {
    // SAFETY: plain calls on a live object; the texts are allocated for the caller.
    let (name, recommended, icon) = unsafe {
        let name = app.handler.GetUIName().map(|name| taken(name));
        let recommended = app.handler.IsRecommended() == S_OK;
        let (mut location, mut index) = (PWSTR::null(), 0);
        let found = app.handler.GetIconLocation(&mut location, &mut index);
        let location = taken(location);
        let icon = found.ok().and_then(|()| icon::at(&location, index));
        (name, recommended, icon)
    };
    OpenWithApp {
        id: app.id.clone(),
        name: name.unwrap_or_else(|_| app.id.clone()),
        default,
        recommended,
        icon,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_default_is_recognised_in_any_case() {
        let default = DefaultApp {
            program: Some("C:\\Windows\\notepad.exe".to_owned()),
            package: Some("Editor_8wekyb3d8bbwe!App".to_owned()),
        };
        assert!(default.is("c:\\windows\\NOTEPAD.EXE"));
        assert!(default.is("editor_8wekyb3d8bbwe!app"));
        assert!(!default.is("C:\\Windows\\write.exe"));
    }

    #[test]
    fn an_application_that_is_gone_is_not_found() {
        let error = sta::run(|| hand_over(&paths(&["C:\\a.txt"]), Some("C:\\gone.exe")));
        let error = error.unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path.as_deref(), Some("C:\\gone.exe"));
    }

    #[test]
    fn a_folder_has_no_applications() {
        let folder = vec![crate::items::tests::temp_dir()];
        assert_eq!(sta::run(move || Ok(apps(&folder)?.len())), Ok(0));
    }

    #[test]
    fn only_one_item_of_each_type_is_looked_at() {
        let file =
            crate::items::tests::temp_dir().join(format!("gf-apps-{}.txt", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let of = |second: &str| {
            let sent = vec![file.clone(), file.with_file_name(second)];
            sta::run(move || Ok(apps(&sent)?.len())).map_err(|error| error.code)
        };
        assert!(of("没有.txt").is_ok());
        assert_eq!(of("没有.jpg"), Err(gf_contracts::ErrorCode::NotFound));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn windows_is_asked_once_for_each_type() {
        let mixed = paths(&["1.jpg", "2.JPG", "README", "LICENSE", "3.txt"]);
        let types: Vec<_> = one_of_each_type(&mixed).into_iter().cloned().collect();
        assert_eq!(types, paths(&["1.jpg", "README", "3.txt"]));
    }
}
