//! From a menu of Windows to entries for the interface.

use super::open::{FIRST, LAST, Open, message};
use super::own::{Own, is_own};
use super::picture;
use crate::items;
use gf_contracts::shell::ShellVerb;
use std::collections::HashSet;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Shell::{GCS_HELPTEXTW, GCS_VERBA, GCS_VERBW, IContextMenu};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW, MFS_DISABLED, MFT_SEPARATOR,
    MIIM_BITMAP, MIIM_CHECKMARKS, MIIM_DATA, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
    MIIM_SUBMENU, WM_INITMENUPOPUP,
};
use windows::core::{PSTR, PWSTR};

/// Nobody finds an entry among more. An extension with an error could also add them for ever.
const MOST: usize = 300;
const DEPTH: usize = 5;

/// Entries that other applications have added. `own` knows those of Windows.
pub fn read(open: &Open, own: &dyn Own) -> Vec<ShellVerb> {
    let mut reader = Reader {
        open,
        own,
        windows: None,
        left: MOST,
        groups: LAST + 1,
    };
    reader.level(open.menu, 0)
}

struct Reader<'a> {
    open: &'a Open,
    own: &'a dyn Own,
    /// Names of the groups that Windows adds, looked up for the first group.
    windows: Option<HashSet<String>>,
    left: usize,
    /// Number for the next group, which Windows does not count.
    groups: u32,
}

impl Reader<'_> {
    fn level(&mut self, menu: HMENU, depth: usize) -> Vec<ShellVerb> {
        // SAFETY: a plain call.
        let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
        (0..count)
            .filter_map(|position| {
                if self.left == 0 {
                    return None;
                }
                let entry = self.entry(menu, position, depth)?;
                self.left = self.left.saturating_sub(1);
                Some(entry)
            })
            .collect()
    }

    fn entry(&mut self, menu: HMENU, position: u32, depth: usize) -> Option<ShellVerb> {
        let mut text = [0; 512];
        let item = item(menu, position, &mut text)?;
        if item.fType.contains(MFT_SEPARATOR) {
            return None;
        }
        let verbs = &self.open.verbs;
        let command = item.wID.checked_sub(FIRST).filter(|id| *id <= LAST - FIRST);
        let verb = command.and_then(|command| verb(verbs, command));
        if depth == 0 && verb.as_deref().is_some_and(is_own) {
            return None;
        }
        // Extensions that draw their entries often describe them for the status bar.
        let label = Some(plain(&items::text(&text)))
            .filter(|label| !label.is_empty())
            .or_else(|| command.and_then(|command| string(verbs, command, GCS_HELPTEXTW)))
            .filter(|label| !label.trim().is_empty())?;
        let group = !item.hSubMenu.is_invalid();
        if depth == 0 && group && self.of_windows(&label) {
            return None;
        }
        let icon = picture::of(verbs, menu, &item);
        let (id, children) = if group {
            if depth == DEPTH {
                return None;
            }
            // Most groups are empty until they open.
            let place = LPARAM(position as isize);
            message(
                verbs,
                WM_INITMENUPOPUP,
                WPARAM(item.hSubMenu.0 as usize),
                place,
            );
            let children = self.level(item.hSubMenu, depth + 1);
            if children.is_empty() {
                return None;
            }
            self.groups += 1;
            (self.groups, children)
        } else {
            (command?, Vec::new())
        };
        Some(ShellVerb {
            id,
            label,
            icon,
            enabled: (item.fState.0 & MFS_DISABLED.0) == 0,
            children,
        })
    }

    fn of_windows(&mut self, label: &str) -> bool {
        let names = self
            .windows
            .get_or_insert_with(|| self.own.groups(self.open));
        names.contains(label)
    }
}

fn item(menu: HMENU, position: u32, text: &mut [u16]) -> Option<MENUITEMINFOW> {
    let mut item = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_BITMAP
            | MIIM_CHECKMARKS
            | MIIM_DATA
            | MIIM_FTYPE
            | MIIM_ID
            | MIIM_STATE
            | MIIM_STRING
            | MIIM_SUBMENU,
        dwTypeData: PWSTR(text.as_mut_ptr()),
        cch: text.len() as u32,
        ..Default::default()
    };
    // SAFETY: the buffer has the size that the structure names, and both live until the call
    // returns.
    unsafe { GetMenuItemInfoW(menu, position, true, &mut item) }.ok()?;
    Some(item)
}

/// Names of the groups at the top of a menu.
pub fn groups(menu: HMENU) -> Vec<String> {
    // SAFETY: a plain call.
    let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
    let names = (0..count).filter_map(|position| {
        let mut text = [0; 512];
        let item = item(menu, position, &mut text)?;
        (!item.hSubMenu.is_invalid()).then(|| plain(&items::text(&text)))
    });
    names.filter(|name| !name.is_empty()).collect()
}

/// The name by which programs know an entry, in every language of Windows.
pub fn verb(verbs: &IContextMenu, entry: u32) -> Option<String> {
    string(verbs, entry, GCS_VERBW).or_else(|| string(verbs, entry, GCS_VERBA))
}

fn string(verbs: &IContextMenu, entry: u32, kind: u32) -> Option<String> {
    // Zeros at the end, which not every extension writes, and more room than is told.
    let mut text = [0_u16; 512];
    let place = PSTR(text.as_mut_ptr().cast());
    // SAFETY: the buffer is larger than the length that is passed, also in wide characters.
    unsafe { verbs.GetCommandString(entry as usize, kind, None, place, 256) }.ok()?;
    let text = if kind == GCS_VERBA {
        let bytes = text.iter().flat_map(|unit| unit.to_le_bytes());
        let bytes: Vec<_> = bytes.take_while(|&byte| byte != 0).collect();
        String::from_utf8(bytes).ok()?
    } else {
        items::text(&text)
    };
    (!text.is_empty()).then_some(text)
}

/// Without the letter for the keyboard, which the interface chooses itself, and without the
/// shortcut that follows a tab.
pub fn plain(label: &str) -> String {
    let label = label.split('\t').next().unwrap_or_default();
    let mut plain = String::with_capacity(label.len());
    let mut signs = label.chars().peekable();
    while let Some(sign) = signs.next() {
        match sign {
            '&' if signs.peek() == Some(&'&') => plain.extend(signs.next()),
            // "打开(&O)" in languages that have other letters.
            '(' if signs.peek() == Some(&'&') => {
                let rest: String = signs.clone().take(3).collect();
                let letter = rest.chars().nth(1).is_some_and(|sign| sign != '&');
                if letter && rest.ends_with(')') {
                    signs.nth(2);
                } else {
                    plain.push(sign);
                }
            }
            '&' => {}
            _ => plain.push(sign),
        }
    }
    plain.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_lose_what_is_for_the_keyboard() {
        for (label, text) in [
            ("Open &Git Bash here", "Open Git Bash here"),
            ("添加到压缩文件(&A)...", "添加到压缩文件..."),
            ("用 R&&D 打开", "用 R&D 打开"),
            ("Copy\tCtrl+C", "Copy"),
            ("f(&&x)", "f(&x)"),
            ("a(&bc)", "a(bc)"),
            ("  &  ", ""),
            ("(&", "("),
        ] {
            assert_eq!(plain(label), text, "{label}");
        }
    }
}
