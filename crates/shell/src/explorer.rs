//! Shows items in File Explorer.

use crate::items::each;
use crate::{items, sta};
use gf_contracts::shell::ShowInExplorer;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, Result};
use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{ILFindLastID, SHOpenFolderAndSelectItems};

/// Windows and starts of applications for one request. File Explorer stops at the same number:
/// https://learn.microsoft.com/windows/win32/shell/how-to-employ-the-verb-selection-model
pub const MAX_STARTS: usize = 15;

pub fn register(builder: &mut Builder) {
    builder.command::<ShowInExplorer>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        sta::run(move || show_in_explorer(&paths))?;
        Ok(Empty {})
    });
}

/// Items with the same key, in the order of their first item. An item without one stays alone.
pub fn groups<K: Clone + Eq + Hash>(
    paths: &[PathBuf],
    mut key: impl FnMut(&Path) -> Option<K>,
) -> Vec<(Option<K>, Vec<PathBuf>)> {
    let mut groups: Vec<(Option<K>, Vec<PathBuf>)> = Vec::new();
    let mut known = HashMap::new();
    for path in paths {
        let key = key(path);
        let group = key.as_ref().and_then(|key| known.get(key).copied());
        if let Some((_, group)) = group.and_then(|index: usize| groups.get_mut(index)) {
            group.push(path.clone());
            continue;
        }
        if let Some(key) = &key {
            known.insert(key.clone(), groups.len());
        }
        groups.push((key, vec![path.clone()]));
    }
    groups
}

/// One window of File Explorer for each folder, as long as they are few.
fn show_in_explorer(paths: &[PathBuf]) -> Result<()> {
    let folder = |path: &Path| Some(path.parent()?.as_os_str().to_ascii_lowercase());
    let folders = groups(paths, folder);
    if folders.len() > MAX_STARTS {
        return Err(ErrorCode::TooLarge.into());
    }
    each(folders, |(_, paths)| select(&paths))
}

fn select(paths: &[PathBuf]) -> Result<()> {
    let places = items::places(paths)?;
    let (Some(first), Some(place)) = (paths.first(), places.first()) else {
        return Ok(());
    };
    let shown = match first.parent() {
        Some(folder) => {
            let folder = items::Place::of(folder)?;
            // SAFETY: points into the places, which live until the end of this function.
            let names: Vec<_> = places
                .iter()
                .map(|place| unsafe { ILFindLastID(place.0) }.cast_const())
                .collect();
            // SAFETY: as above.
            unsafe { SHOpenFolderAndSelectItems(folder.0, Some(&names), 0) }
        }
        // A drive, which is selected in "This PC".
        // SAFETY: as above.
        None => unsafe { SHOpenFolderAndSelectItems(place.0, None, 0) },
    };
    shown.map_err(|cause| items::error_at(&cause, first))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn an_item_that_is_gone_cannot_be_shown() {
        let gone = paths(&["C:\\没有这个文件夹\\a.txt"]);
        let error = sta::run(move || show_in_explorer(&gone)).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    }

    #[test]
    fn items_are_grouped_in_the_order_of_their_first_one() {
        let key = |path: &Path| path.extension().map(|key| key.to_owned());
        let groups = groups(&paths(&["1.a", "2", "3.b", "4.a", "5"]), key);
        let groups: Vec<_> = groups.into_iter().map(|(_, paths)| paths).collect();
        let expected = [&["1.a", "4.a"][..], &["2"], &["3.b"], &["5"]];
        assert_eq!(groups, expected.map(paths));
    }

    #[test]
    fn nothing_opens_when_it_would_be_too_many_windows() {
        let folders: Vec<_> = (0..16).map(|n| format!("C:\\{n}\\a").into()).collect();
        assert_eq!(show_in_explorer(&folders), Err(ErrorCode::TooLarge.into()));
    }
}
