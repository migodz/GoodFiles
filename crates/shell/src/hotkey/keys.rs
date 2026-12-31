//! Shortcuts as text, in the form of the interface: `Ctrl+Alt+Shift+key`.

use std::fmt;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F12,
    VK_F24, VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_PAUSE, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_TAB, VK_UP, VkKeyScanW,
};

const CTRL: u8 = MOD_CONTROL.0 as u8;
const ALT: u8 = MOD_ALT.0 as u8;
const SHIFT: u8 = MOD_SHIFT.0 as u8;

/// Escape, Tab and Delete are here because they are fine with some modifiers.
const NAMED: &[(&str, u16)] = &[
    ("Space", VK_SPACE.0),
    ("Enter", VK_RETURN.0),
    ("Tab", VK_TAB.0),
    ("Esc", VK_ESCAPE.0),
    ("Backspace", VK_BACK.0),
    ("Insert", VK_INSERT.0),
    ("Delete", VK_DELETE.0),
    ("Home", VK_HOME.0),
    ("End", VK_END.0),
    ("PageUp", VK_PRIOR.0),
    ("PageDown", VK_NEXT.0),
    ("Up", VK_UP.0),
    ("Down", VK_DOWN.0),
    ("Left", VK_LEFT.0),
    ("Right", VK_RIGHT.0),
    ("Pause", VK_PAUSE.0),
];

/// Combinations that Windows itself uses. It does not refuse all of them.
const RESERVED: &[(u8, u16)] = &[
    (ALT, VK_TAB.0),
    (ALT | SHIFT, VK_TAB.0),
    (CTRL | ALT, VK_TAB.0),
    (CTRL | ALT | SHIFT, VK_TAB.0),
    (ALT, VK_ESCAPE.0),
    (ALT | SHIFT, VK_ESCAPE.0),
    (CTRL, VK_ESCAPE.0),
    (CTRL | SHIFT, VK_ESCAPE.0),
    (CTRL | ALT, VK_DELETE.0),
    (ALT, VK_F1.0 + 3),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// As Windows counts them.
    modifiers: u8,
    key: u16,
    /// Of a key that is not a letter, a digit or in the lists: what it types.
    sign: Option<char>,
}

impl Chord {
    /// `None` for what cannot be a shortcut in every application: without Ctrl or Alt, unless
    /// it is a function key with Shift, because the key could not be used for typing any
    /// more; with the Windows key, which belongs to Windows; and with F12, which belongs to
    /// debuggers.
    pub fn parse(text: &str) -> Option<Self> {
        let mut modifiers = 0;
        let mut rest = text.trim();
        // The key itself can be a plus sign.
        while let Some((name, after)) = rest.split_once('+').filter(|(_, after)| !after.is_empty())
        {
            let modifier = match &*name.trim().to_ascii_lowercase() {
                "ctrl" | "control" => CTRL,
                "alt" => ALT,
                "shift" => SHIFT,
                _ => return None,
            };
            if modifiers & modifier != 0 {
                return None;
            }
            modifiers |= modifier;
            rest = after.trim();
        }
        let (key, sign) = key(rest, modifiers)?;
        let function = (VK_F1.0..=VK_F24.0).contains(&key);
        let held = modifiers & (CTRL | ALT) != 0 || (modifiers == SHIFT && function);
        let taken = key == VK_F12.0 || RESERVED.contains(&(modifiers, key));
        (held && !taken).then_some(Self {
            modifiers,
            key,
            sign,
        })
    }

    /// Both numbers in one: the modifiers above the key.
    pub fn packed(self) -> isize {
        (u32::from(self.modifiers) << 16 | u32::from(self.key)) as isize
    }
}

fn key(name: &str, modifiers: u8) -> Option<(u16, Option<char>)> {
    if let Some((_, key)) = NAMED.iter().find(|(one, _)| one.eq_ignore_ascii_case(name)) {
        return Some((*key, None));
    }
    let mut signs = name.chars();
    let first = signs.next()?;
    if signs.next().is_some() {
        let number = name.strip_prefix(['F', 'f'])?.parse::<u16>().ok()?;
        return (1..=24)
            .contains(&number)
            .then_some((VK_F1.0 + number - 1, None));
    }
    if first.is_ascii_alphanumeric() {
        return Some((first.to_ascii_uppercase() as u16, None));
    }
    if first.is_control() || first.is_whitespace() || first.is_alphanumeric() {
        return None;
    }
    let mut unit = [0; 2];
    let [unit] = *first.encode_utf16(&mut unit) else {
        return None;
    };
    // SAFETY: a plain call. It depends on the layout of the keyboard.
    let found = unsafe { VkKeyScanW(unit) };
    let [key, state] = found.to_le_bytes();
    // Bits of its own: Shift, Ctrl, Alt. Any other needs more than these keys.
    let needed = match state {
        0 => 0,
        1 => SHIFT,
        6 => CTRL | ALT,
        7 => CTRL | ALT | SHIFT,
        _ => return None,
    };
    (needed & !modifiers == 0).then_some((key.into(), Some(first)))
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (modifier, name) in [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")] {
            if self.modifiers & modifier != 0 {
                write!(f, "{name}+")?;
            }
        }
        if let Some(sign) = self.sign {
            return write!(f, "{sign}");
        }
        if let Some((name, _)) = NAMED.iter().find(|(_, key)| *key == self.key) {
            return f.write_str(name);
        }
        match self.key {
            key @ 0x30..=0x5A => write!(f, "{}", char::from(key as u8)),
            key => write!(f, "F{}", key - VK_F1.0 + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(text: &str) -> Option<String> {
        Chord::parse(text).map(|chord| chord.to_string())
    }

    #[test]
    fn shortcuts_get_one_form() {
        for (text, expected) in [
            ("Alt+Space", "Alt+Space"),
            ("shift + ALT+ctrl+f", "Ctrl+Alt+Shift+F"),
            ("Control+7", "Ctrl+7"),
            ("Ctrl+pagedown", "Ctrl+PageDown"),
            ("Shift+F5", "Shift+F5"),
            ("Alt+f24", "Alt+F24"),
            ("Ctrl+Alt+;", "Ctrl+Alt+;"),
            ("Ctrl+Shift++", "Ctrl+Shift++"),
        ] {
            assert_eq!(normal(text).as_deref(), Some(expected), "{text}");
            assert_eq!(Chord::parse(expected), Chord::parse(text));
        }
    }

    #[test]
    fn keys_that_people_need_elsewhere_are_refused() {
        for text in [
            "",
            "F",
            "F5",
            "Space",
            "Shift+A",
            "Shift+Space",
            "Ctrl",
            "Ctrl+",
            "Ctrl+Alt",
            "Ctrl+Ctrl+A",
            "Ctrl+A+B",
            "Ctrl+F25",
            "Ctrl+F0",
            "Ctrl+中",
            "Ctrl+Foo",
            "Hyper+A",
            "Win+E",
            "Ctrl+Win+A",
            "Ctrl+F12",
            "Alt+Tab",
            "Alt+Shift+Tab",
            "Alt+F4",
            "Ctrl+Esc",
            "Ctrl+Shift+Esc",
            "Alt+Esc",
            "Ctrl+Alt+Delete",
        ] {
            assert_eq!(normal(text), None, "{text}");
        }
    }
}
