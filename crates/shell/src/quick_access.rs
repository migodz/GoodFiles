//! Folders that the person has pinned in File Explorer.

use crate::items;
use crate::{native, sta};
use gf_contracts::path_text;
use gf_contracts::shell::{GetQuickAccess, ShellPaths};
use gf_runtime::{Builder, Result};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SHCreateItemFromParsingName,
    SIGDN_FILESYSPATH,
};
use windows::core::{Interface, w};

pub fn register(builder: &mut Builder) {
    builder.command::<GetQuickAccess>(|_, _| sta::run(|| Ok(ShellPaths { paths: pinned()? })));
}

/// In the order of File Explorer. The place also has folders that are used often; they are
/// left out.
fn pinned() -> Result<Vec<String>> {
    // SAFETY: plain calls; `key` lives until they return.
    unsafe {
        let mut key = PROPERTYKEY::default();
        PSGetPropertyKeyFromName(w!("System.Home.IsPinned"), &mut key)
            .or_else(|_| PSGetPropertyKeyFromName(w!("System.IsPinnedToNameSpaceTree"), &mut key))
            .map_err(|cause| items::error(&cause))?;
        let place = w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}");
        let entries: IEnumShellItems = SHCreateItemFromParsingName(place, None)
            .and_then(|place: IShellItem| place.BindToHandler(None, &BHID_EnumItems))
            .map_err(|cause| items::error(&cause))?;
        let mut paths = Vec::new();
        loop {
            let mut next = [None];
            let mut count = 0;
            let more = entries.Next(&mut next, Some(&mut count));
            let ([Some(item)], Ok(()), 1..) = (next, more, count) else {
                return Ok(paths);
            };
            paths.extend(pinned_folder(&item, &key));
        }
    }
}

/// # Safety
/// `item` belongs to the apartment of this thread.
unsafe fn pinned_folder(item: &IShellItem, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: plain calls; the text is allocated for the caller. Archives also call themselves
    // folders, and are streams.
    unsafe {
        let kind = item
            .GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM | SFGAO_STREAM)
            .ok()?;
        let pinned = item.cast::<IShellItem2>().ok()?.GetBool(key).ok()?;
        if kind != SFGAO_FOLDER | SFGAO_FILESYSTEM || !pinned.as_bool() {
            return None;
        }
        let path = native::owned(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
        Some(path_text(&path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::windows_only;
    use std::path::Path;

    /// Wine does not have this place. On Windows some folders are pinned from the start.
    #[test]
    fn pinned_folders_have_paths() {
        if !windows_only("folders pinned in File Explorer") {
            return;
        }
        let paths = sta::run(pinned).unwrap();
        assert!(paths.iter().all(|path| Path::new(path).is_absolute()));
    }
}
