//! Names of files and folders: which ones Windows accepts, which ones are the same, and how a
//! free one is found.

use gf_contracts::{ErrorCode, ErrorInfo};
use std::ffi::{OsStr, OsString};

/// NTFS counts UTF-16 units.
const LONGEST: usize = 255;

/// Checks a name that the user chose. Existing names may break these rules, for example when
/// another system wrote them; they can be copied, moved and renamed all the same.
pub fn check(name: &str) -> Result<(), ErrorInfo> {
    let invalid = |c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c);
    // Windows drops a space or dot at the end, so the file would get a different name.
    if name.is_empty() || name.contains(invalid) || name.ends_with([' ', '.']) || is_device(name) {
        return Err(ErrorCode::InvalidName.into());
    }
    if name.encode_utf16().count() > LONGEST {
        return Err(ErrorCode::PathTooLong.into());
    }
    Ok(())
}

/// `NUL`, `com1.txt` and the like open a device in many applications.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    // Windows also takes the raised digits for numbers.
    number.is_some_and(|n| {
        let mut digits = n.chars();
        digits
            .next()
            .is_some_and(|c| ('1'..='9').contains(&c) || "¹²³".contains(c))
            && digits.next().is_none()
    })
}

/// The start of all temporary names, see [`crate::effects::Recorder::prefix`].
const TEMPORARY: &str = "~gf-";

pub fn is_temporary(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(TEMPORARY.as_bytes())
}

/// Two names with the same key are the same name to Windows, which ignores the letter case.
pub fn key(name: &OsStr) -> Vec<u16> {
    let mut name = wide(name);
    for unit in &mut name {
        *unit = upper(*unit);
    }
    name
}

/// With the table of the system, which differs from that of Unicode for a few rare letters.
#[cfg(windows)]
fn upper(unit: u16) -> u16 {
    use std::sync::LazyLock;
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Globalization::{LCMAP_UPPERCASE, LCMapStringEx, LOCALE_NAME_INVARIANT};

    static TABLE: LazyLock<Vec<u16>> = LazyLock::new(|| {
        let mut table: Vec<u16> = (0..=u16::MAX).collect();
        // Halves of characters stay as they are, as in the file system.
        for part in [0..0xD800, 0xE000..table.len()] {
            let from = table[part.clone()].to_vec();
            // SAFETY: both texts are passed with their length. Without the linguistic rules
            // each unit is mapped on its own, so the result has the same length.
            let mapped = unsafe {
                LCMapStringEx(
                    LOCALE_NAME_INVARIANT,
                    LCMAP_UPPERCASE,
                    &from,
                    Some(&mut table[part.clone()]),
                    None,
                    None,
                    LPARAM(0),
                )
            };
            if usize::try_from(mapped) != Ok(from.len()) {
                for (to, from) in table[part].iter_mut().zip(from) {
                    *to = unicode_upper(from);
                }
            }
        }
        table
    });
    // Most names are plain, and this is asked for every letter.
    match unit {
        0..0x80 => u8::try_from(unit).map_or(unit, |unit| unit.to_ascii_uppercase().into()),
        _ => TABLE[usize::from(unit)],
    }
}

#[cfg(not(windows))]
fn upper(unit: u16) -> u16 {
    unicode_upper(unit)
}

fn unicode_upper(unit: u16) -> u16 {
    let mut upper = char::from_u32(unit.into()).map(char::to_uppercase);
    match upper.as_mut().map(|upper| (upper.next(), upper.next())) {
        Some((Some(upper), None)) => u16::try_from(u32::from(upper)).unwrap_or(unit),
        _ => unit,
    }
}

/// Separates the names in the key of a path.
pub const SLASH: u16 = std::path::MAIN_SEPARATOR as u16;

/// Keys of everything above the path with this key, from the inside to the outside.
pub fn folders(key: &[u16]) -> impl Iterator<Item = &[u16]> {
    let above = |key: &[u16]| key.iter().rposition(|unit| *unit == SLASH);
    std::iter::successors(above(key).map(|end| &key[..end]), move |key| {
        above(key).map(|end| &key[..end])
    })
}

/// What a longer extension must leave free: the longest number, and a character before it.
const ROOM: usize = " (4294967295)".len() + 2;

/// `报告.docx` becomes `报告 (2).docx`; `number` counts on until a name is free. The name of a
/// folder has no extension.
pub fn numbered(name: &OsStr, folder: bool, number: u32) -> OsString {
    let wide = wide(name);
    let dot = u16::from(b'.');
    let end = match wide.iter().rposition(|unit| *unit == dot) {
        // What takes nearly the whole name is no extension.
        Some(dot) if dot > 0 && !folder && wide.len() - dot <= LONGEST - ROOM => dot,
        _ => wide.len(),
    };
    numbered_before(&wide, end, number)
}

/// The name with a number before what is at `end`.
fn numbered_before(wide: &[u16], end: usize, number: u32) -> OsString {
    let (stem, extension) = wide.split_at(end);
    let (stem, number) = match counted(stem) {
        // `报告 (2)` continues with `报告 (3)`.
        Some((stem, last)) => (stem, last.saturating_add(number.saturating_sub(1))),
        None => (stem, number),
    };
    let suffix: Vec<u16> = format!(" ({number})").encode_utf16().collect();
    // Shorten the stem when the name would become too long.
    let most = LONGEST.saturating_sub(suffix.len() + extension.len());
    let stem = &stem[..room(stem, most)];
    from_wide(&[stem, &suffix, extension].concat())
}

/// The name with an ending that it must have, shortened before that when it would be too long.
pub fn with_ending(name: &OsStr, ending: &str) -> OsString {
    let mut wide = wide(name);
    wide.truncate(room(&wide, LONGEST - ending.len()));
    wide.extend(ending.encode_utf16());
    from_wide(&wide)
}

/// How much of a name fits into so many units without cutting a character in half.
fn room(name: &[u16], most: usize) -> usize {
    match most.checked_sub(1).and_then(|last| name.get(last)) {
        Some(last) if most < name.len() && (0xD800..0xDC00).contains(last) => most - 1,
        _ => most.min(name.len()),
    }
}

/// Like [`numbered`] for an archive, whose name can have two extensions: `a.tar.gz` becomes
/// `a (2).tar.gz`.
pub fn numbered_archive(name: &OsStr, number: u32) -> OsString {
    let text = name.to_string_lossy().to_ascii_lowercase();
    let mut parts = text.rsplitn(3, '.');
    let last = parts.next().unwrap_or_default().encode_utf16().count();
    match (parts.next(), parts.next()) {
        (Some("tar"), Some(stem)) if !stem.is_empty() && last <= 4 => {
            let wide = wide(name);
            let end = wide.len().saturating_sub(".tar.".len() + last);
            numbered_before(&wide, end, number)
        }
        _ => numbered(name, false, number),
    }
}

/// Splits ` (12)` off the end.
fn counted(stem: &[u16]) -> Option<(&[u16], u32)> {
    let open = stem.iter().rposition(|unit| *unit == u16::from(b'('))?;
    let digits = stem.get(open + 1..)?.strip_suffix(&[u16::from(b')')])?;
    let before = stem[..open].strip_suffix(&[u16::from(b' ')])?;
    let digits = String::from_utf16(digits).ok()?;
    // Longer numbers are years or article numbers rather than copies.
    let number = digits.len() <= 3 && digits.bytes().all(|digit| digit.is_ascii_digit());
    if before.is_empty() || !number || digits.starts_with('0') {
        return None;
    }
    Some((before, digits.parse().ok()?))
}

/// Name for an item that waits while others change their names. In contrast to all other
/// names with the prefix of an operation it stands for the only copy of the item, so it tells
/// the real name, as far as there is room for it.
pub fn waiting(prefix: &str, number: usize, name: &OsStr) -> OsString {
    let mut wide: Vec<u16> = format!("{prefix}{WAITS}{number}-").encode_utf16().collect();
    let name = self::wide(name);
    let cut = name.len().saturating_sub(LONGEST - wide.len());
    // The end is worth more, because it has the extension.
    let rest = &name[cut..];
    let half = rest.first().is_some_and(|u| (0xDC00..0xE000).contains(u));
    wide.extend(&rest[usize::from(cut > 0 && half)..]);
    from_wide(&wide)
}

/// The real name, for a name made by [`waiting`].
pub fn waited(prefix: &str, name: &OsStr) -> Option<OsString> {
    let start: Vec<u16> = format!("{prefix}{WAITS}").encode_utf16().collect();
    let wide = wide(name);
    let rest = wide.strip_prefix(start.as_slice())?;
    let dash = rest.iter().position(|unit| *unit == u16::from(b'-'))?;
    Some(from_wide(&rest[dash + 1..])).filter(|name| !name.is_empty())
}

const WAITS: &str = "waits";

/// The name in the units in which Windows stores it.
#[cfg(windows)]
pub fn wide(name: &OsStr) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(name).collect()
}

#[cfg(windows)]
pub fn from_wide(name: &[u16]) -> OsString {
    std::os::windows::ffi::OsStringExt::from_wide(name)
}

#[cfg(not(windows))]
pub fn wide(name: &OsStr) -> Vec<u16> {
    name.to_string_lossy().encode_utf16().collect()
}

#[cfg(not(windows))]
pub fn from_wide(name: &[u16]) -> OsString {
    String::from_utf16_lossy(name).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_windows_cannot_store_are_refused() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            r"a\b",
            "a:b",
            "a*",
            "a?",
            "\"a\"",
            "<a>",
            "a|b",
            "a\tb",
            "a.",
            "a ",
            "NUL",
            "nul.txt",
            "com1",
            "COM¹.log",
            "Lpt9.a.b",
            "CON .txt",
            "conin$",
        ] {
            assert_eq!(
                check(name).map_err(|e| e.code),
                Err(ErrorCode::InvalidName),
                "{name:?}"
            );
        }
        for name in [
            "报告.docx",
            " a",
            ".gitignore",
            "COM",
            "COM10",
            "COM0",
            "console",
            "nullable.rs",
            "a..b",
            "😀.png",
        ] {
            assert_eq!(check(name), Ok(()), "{name:?}");
        }
        assert_eq!(check(&"长".repeat(255)), Ok(()));
        let long = check(&"长".repeat(256)).unwrap_err();
        assert_eq!(long.code, ErrorCode::PathTooLong);
    }

    #[test]
    fn the_letter_case_does_not_make_a_name_different() {
        let same = |a: &str, b: &str| key(a.as_ref()) == key(b.as_ref());
        assert!(same("Straße Ä.TXT", "straße ä.txt"));
        assert!(!same("ß", "SS"));
        assert!(!same("a", "ａ"));
        assert!(same("\u{e000}😀", "\u{e000}😀"));
        #[cfg(windows)]
        for (a, b) in [("µ", "μ"), ("ı", "i"), ("ſ", "s")] {
            // Unicode turns them into the same letter, and NTFS keeps both files.
            assert!(!same(a, b), "{a} {b}");
        }
    }

    #[test]
    fn a_name_that_waits_tells_the_real_one() {
        let prefix = "~gf-1a2b-";
        for (number, name) in [(0, "a"), (7, "报告 - 1.docx"), (123_456, "-")] {
            let waits = waiting(prefix, number, name.as_ref());
            assert!(is_temporary(&waits));
            assert_eq!(waited(prefix, &waits).unwrap(), name);
        }
        // Too long: the end stays, without half a character at its start.
        for name in ["长".repeat(251) + ".txt", "😀".repeat(125) + "a.txt"] {
            let waits = waiting(prefix, 1, name.as_ref());
            assert!(wide(&waits).len() <= LONGEST);
            let kept = waited(prefix, &waits).unwrap().into_string().unwrap();
            assert!(name.ends_with(&kept) && kept.len() > 400, "{kept}");
        }
        for name in [
            "a",
            "~gf-1a2b-3.tmp",
            "~gf-1a2b-waits1-",
            "~gf-other-waits1-a",
        ] {
            assert_eq!(waited(prefix, name.as_ref()), None, "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn half_a_character_in_a_name_is_kept() {
        let odd = from_wide(&[0x61, 0xD83D, 0x2E, 0x62]);
        let copy = numbered(&odd, false, 2);
        assert_eq!(wide(&copy)[..2], [0x61, 0xD83D]);
        assert_eq!(copy.to_string_lossy(), "a\u{fffd} (2).b");
        let waits = waiting("~gf-1-", 1, &odd);
        assert_eq!(waited("~gf-1-", &waits), Some(odd.clone()));
        assert_ne!(key(&odd), key(&from_wide(&[0x61, 0xD83E, 0x2E, 0x62])));
    }

    #[test]
    fn an_ending_always_fits() {
        let name = |text: &str| with_ending(text.as_ref(), ".lnk").into_string().unwrap();
        assert_eq!(name("报告.docx"), "报告.docx.lnk");
        assert_eq!(name(&"长".repeat(251)), "长".repeat(251) + ".lnk");
        assert_eq!(name(&"长".repeat(255)), "长".repeat(251) + ".lnk");
        // Two units for each character.
        assert_eq!(name(&"😀".repeat(127)), "😀".repeat(125) + ".lnk");
    }

    #[test]
    fn a_copy_gets_the_next_number() {
        let numbered = |name: &str, folder, number| {
            super::numbered(name.as_ref(), folder, number)
                .into_string()
                .unwrap()
        };
        assert_eq!(numbered("报告.docx", false, 2), "报告 (2).docx");
        assert_eq!(numbered("报告 (2).docx", false, 2), "报告 (3).docx");
        assert_eq!(numbered("相册 (2023).zip", false, 2), "相册 (2023) (2).zip");
        assert_eq!(numbered("版本 1.5", true, 3), "版本 1.5 (3)");
        assert_eq!(numbered(".gitignore", false, 2), ".gitignore (2)");
        assert_eq!(numbered("(2)", false, 2), "(2) (2)");
        let long = numbered(&format!("{}😀.txt", "a".repeat(246)), false, 2);
        assert_eq!(long, format!("{} (2).txt", "a".repeat(246)));
        assert_eq!(numbered("a (+1).txt", false, 2), "a (+1) (2).txt");
        // The longest names that exist, with a dot anywhere.
        for start in ["1", "😀", "(2)"] {
            for stem in 0..250 {
                let name = format!("{start}{}.", "a".repeat(stem));
                let rest = LONGEST - name.encode_utf16().count();
                let name = name + &"长".repeat(rest);
                for number in [2, u32::MAX] {
                    let copy = numbered(&name, false, number);
                    assert!(copy.encode_utf16().count() <= LONGEST, "{copy}");
                    assert!(copy.contains(&format!(" ({number})")) && !copy.contains('\u{fffd}'));
                }
            }
        }
    }
}
