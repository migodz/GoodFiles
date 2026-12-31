//! What Windows itself puts into the menu. The interface has all of this already.

use super::entries;
use super::open::{FIRST, LAST, Open};
use gf_contracts::shell::MenuCommand;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{CMF_NORMAL, IContextMenu, IShellExtInit};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu};
use windows::core::{GUID, Interface};

/// Commands that the application carries out itself.
pub fn ours(verb: &str) -> Option<MenuCommand> {
    Some(match verb.to_ascii_lowercase().as_str() {
        "open" => MenuCommand::Open,
        "cut" => MenuCommand::Cut,
        "copy" => MenuCommand::Copy,
        "paste" => MenuCommand::Paste,
        "pastelink" => MenuCommand::PasteShortcut,
        "link" => MenuCommand::CreateShortcut,
        "delete" => MenuCommand::Delete,
        "rename" => MenuCommand::Rename,
        "properties" => MenuCommand::Properties,
        _ => return None,
    })
}

/// Other names of commands of Windows for which the interface has its own, or which only mean
/// something in File Explorer. Those that applications register as well, such as `edit`, are
/// not among them.
const NAMES: [&str; 42] = [
    "arrange",
    "burn",
    "cmd",
    "copyaspath",
    "copyto",
    "eject",
    "explore",
    "extract",
    "find",
    "format",
    "install",
    "installallusers",
    "invertselection",
    "mount",
    "moveto",
    "new",
    "newfolder",
    "openas",
    "opencontaining",
    "opencontainingfolder",
    "openinnewtab",
    "opennewprocess",
    "opennewtab",
    "opennewwindow",
    "openwith",
    "pintohome",
    "pintohomefile",
    "pintostartscreen",
    "powershell",
    "preview",
    "previousversions",
    "print",
    "printto",
    "redo",
    "refresh",
    "runas",
    "runasuser",
    "sendto",
    "setdesktopwallpaper",
    "taskbarpin",
    "undo",
    "view",
];

pub fn is_own(verb: &str) -> bool {
    let verb = verb.to_ascii_lowercase();
    verb.starts_with("windows.")
        || ours(&verb).is_some()
        || NAMES.binary_search(&verb.as_str()).is_ok()
}

/// Knows the names of groups that Windows adds. A group has no verb.
pub trait Own {
    fn groups(&self, open: &Open) -> HashSet<String>;
}

/// The handlers of Windows that add groups. Each is asked alone for the names of its groups,
/// which are in the language of Windows. One that a version of Windows does not have is left
/// out; the person then sees its group once more, below "other applications".
pub struct Handlers;

const HANDLERS: [GUID; 5] = [
    // "Open with".
    GUID::from_u128(0x09799AFB_AD67_11D1_ABCD_00C04FC30936),
    // "Send to".
    GUID::from_u128(0x7BA4C740_9E81_11CF_99D3_00AA004AE837),
    // "Give access to".
    GUID::from_u128(0xF81E9010_6EA4_11CE_A7FF_00AA003CA9F6),
    // "Include in library".
    GUID::from_u128(0x3DAD6C5D_2167_4CAE_9914_F99E41C12CFA),
    // "New".
    GUID::from_u128(0xD969A300_E7FF_11D0_A93B_00A0C90F2719),
];

impl Own for Handlers {
    fn groups(&self, open: &Open) -> HashSet<String> {
        thread_local! {
            /// The names stay the same, so each handler is asked until it has added one.
            static KNOWN: RefCell<HashMap<u128, Vec<String>>> = RefCell::default();
        }
        KNOWN.with(|known| {
            let mut known = known.borrow_mut();
            for class in HANDLERS {
                let names = known.entry(class.to_u128()).or_default();
                if names.is_empty() {
                    *names = of(class, open).unwrap_or_default();
                }
            }
            known.values().flatten().cloned().collect()
        })
    }
}

fn of(class: GUID, open: &Open) -> windows::core::Result<Vec<String>> {
    // SAFETY: plain calls on objects of this thread; what is passed lives until they return.
    // The menu is our own and destroyed once.
    unsafe {
        let handler: IShellExtInit = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        let folder = open.folder.as_ref().map(|place| place.0.cast_const());
        handler.Initialize(folder, open.data.as_ref(), None)?;
        let verbs: IContextMenu = handler.cast()?;
        let menu = CreatePopupMenu()?;
        let asked = verbs.QueryContextMenu(menu, 0, FIRST, LAST, CMF_NORMAL);
        let names = entries::groups(menu);
        let _ = DestroyMenu(menu);
        asked.ok()?;
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_of_windows_are_known_by_name() {
        assert!(NAMES.is_sorted());
        for verb in [
            "Copy",
            "openas",
            "Windows.ModernShare",
            "print",
            "PinToHome",
        ] {
            assert!(is_own(verb), "{verb}");
        }
        for verb in ["edit", "7-Zip", "git_gui", "VSCode", "windows", ""] {
            assert!(!is_own(verb), "{verb}");
        }
        assert_eq!(ours("Delete"), Some(MenuCommand::Delete));
        assert_eq!(ours("explore"), None);
    }
}
