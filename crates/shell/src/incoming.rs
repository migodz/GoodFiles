//! Names and sizes of files that another application hands over without a path. The names come
//! from outside, from the sender of a mail for example, and never lead out of the folder that
//! receives the files.

use std::time::{Duration, SystemTime};

/// Size of `FILEDESCRIPTORW`.
const ENTRY: usize = 592;
/// Windows allows 255 UTF-16 units in a name; the rest is for a number that makes it unique.
const MAX_NAME: usize = 240;

const HAS_ATTRIBUTES: u32 = 0x4;
const HAS_MODIFIED: u32 = 0x20;
const HAS_SIZE: u32 = 0x40;
const IS_FOLDER: u32 = 0x10;

#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    /// Number of the contents in the data object.
    pub index: i32,
    /// Name below the receiving folder, with the folders above it. `None` when the source names
    /// a place outside.
    pub place: Option<Vec<String>>,
    /// The name as the source gave it, for messages.
    pub name: String,
    pub folder: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

/// Reads `FILEGROUPDESCRIPTORW`. Entries that the memory does not hold are left out.
pub fn read(bytes: &[u8]) -> Vec<Incoming> {
    let number = |bytes: &[u8], at: usize| {
        let bytes = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let Some(count) = number(bytes, 0) else {
        return Vec::new();
    };
    let entries = bytes[4..].as_chunks::<ENTRY>().0.iter();
    entries
        .take(count as usize)
        .enumerate()
        .filter_map(|(index, entry)| {
            let long = |low, high| {
                Some(u64::from(number(entry, high)?) << 32 | u64::from(number(entry, low)?))
            };
            let flags = number(entry, 0)?;
            let has = |flag| flags & flag != 0;
            let units: Vec<u16> = entry[72..]
                .as_chunks()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit))
                .take_while(|&unit| unit != 0)
                .collect();
            let name = String::from_utf16_lossy(&units);
            Some(Incoming {
                index: i32::try_from(index).ok()?,
                place: place(&name),
                name,
                folder: has(HAS_ATTRIBUTES) && number(entry, 36)? & IS_FOLDER != 0,
                size: long(68, 64).filter(|_| has(HAS_SIZE)),
                modified: long(56, 60).filter(|_| has(HAS_MODIFIED)).and_then(time),
            })
        })
        .collect()
}

/// From steps of 100 ns since 1601.
fn time(ticks: u64) -> Option<SystemTime> {
    const UNTIL_1970: u64 = 11_644_473_600;
    let since = Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100);
    let since = since.checked_sub(Duration::from_secs(UNTIL_1970))?;
    SystemTime::UNIX_EPOCH.checked_add(since)
}

/// Splits a relative path into names that Windows accepts. `None` when it is not relative.
fn place(path: &str) -> Option<Vec<String>> {
    let is_separator = |c| c == '\\' || c == '/';
    let mut start = path.chars();
    let (first, second) = (start.next()?, start.next());
    if is_separator(first) || (first.is_ascii_alphabetic() && second == Some(':')) {
        return None;
    }
    path.split(is_separator)
        .filter(|name| !name.is_empty() && *name != ".")
        .map(|name| (name != "..").then(|| safe_name(name)))
        .collect::<Option<Vec<_>>>()
        .filter(|names| !names.is_empty())
}

/// The closest name that a file can have.
pub fn safe_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1F' => '_',
            // Reverses the text after it, so that a program can look like a picture.
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => '_',
            _ => c,
        })
        .collect();
    // Windows removes these silently, and the file would then be another one.
    let name = name.trim_end_matches([' ', '.']).trim_start();
    let (stem, extension) = split(name);
    let device = stem.split('.').next().unwrap_or(stem).trim_end();
    let mark = if stem.is_empty() || is_device(device) {
        "_"
    } else {
        ""
    };
    // An extension this long is not one.
    let (stem, extension) = if extension.encode_utf16().count() > 40 {
        (name, "")
    } else {
        (stem, extension)
    };
    let room = MAX_NAME - extension.encode_utf16().count() - mark.len();
    if device.len() < stem.len() && !mark.is_empty() {
        // "con.tar.gz" is the device as well; the mark must follow its first part.
        let rest = &stem[device.len()..];
        return format!(
            "{device}{mark}{}{extension}",
            shorten(rest, room - device.encode_utf16().count())
        );
    }
    format!("{}{mark}{extension}", shorten(stem, room))
}

/// Name and extension; the latter with its dot.
pub fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

fn is_device(name: &str) -> bool {
    let name = name.to_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&name.as_str()) {
        return true;
    }
    let number = name.strip_prefix("COM").or(name.strip_prefix("LPT"));
    number.is_some_and(|number| {
        let mut digits = number.chars();
        matches!(digits.next(), Some('0'..='9' | '¹' | '²' | '³')) && digits.next().is_none()
    })
}

/// At most `room` UTF-16 units, without cutting a character.
fn shorten(text: &str, room: usize) -> &str {
    let mut used = 0;
    let end = text.char_indices().find(|(_, c)| {
        used += c.len_utf16();
        used > room
    });
    end.map_or(text, |(end, _)| text[..end].trim_end_matches([' ', '.']))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A descriptor as another application writes it.
    pub fn entry(name: &str, size: Option<u64>, folder: bool) -> Vec<u8> {
        let mut bytes = vec![0; ENTRY];
        let flags = size.map_or(0, |_| HAS_SIZE) | HAS_ATTRIBUTES;
        bytes[..4].copy_from_slice(&flags.to_le_bytes());
        bytes[36] = if folder { 0x10 } else { 0x20 };
        let size = size.unwrap_or_default();
        bytes[64..68].copy_from_slice(&((size >> 32) as u32).to_le_bytes());
        bytes[68..72].copy_from_slice(&(size as u32).to_le_bytes());
        for (at, unit) in name.encode_utf16().take(259).enumerate() {
            bytes[72 + 2 * at..74 + 2 * at].copy_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    pub fn group(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = (entries.len() as u32).to_le_bytes().to_vec();
        bytes.extend(entries.iter().flatten());
        bytes
    }

    #[test]
    fn the_layout_is_that_of_windows() {
        use windows::Win32::UI::Shell::FILEDESCRIPTORW;
        assert_eq!(size_of::<FILEDESCRIPTORW>(), ENTRY);
        assert_eq!(std::mem::offset_of!(FILEDESCRIPTORW, dwFileAttributes), 36);
        assert_eq!(std::mem::offset_of!(FILEDESCRIPTORW, ftLastWriteTime), 56);
        assert_eq!(std::mem::offset_of!(FILEDESCRIPTORW, nFileSizeHigh), 64);
        assert_eq!(std::mem::offset_of!(FILEDESCRIPTORW, cFileName), 72);
    }

    #[test]
    fn files_and_folders_are_read_with_their_size() {
        let large = 5_000_000_000;
        let bytes = group(&[
            entry("资料", None, true),
            entry("资料\\说明.txt", Some(large), false),
        ]);
        let read = read(&bytes);
        assert_eq!(read[0].place, Some(vec!["资料".to_owned()]));
        assert!(read[0].folder && read[0].size.is_none());
        let file = ["资料", "说明.txt"].map(str::to_owned).to_vec();
        assert_eq!((read[1].index, &read[1].place), (1, &Some(file)));
        assert_eq!((read[1].folder, read[1].size), (false, Some(large)));
    }

    #[test]
    fn a_list_that_is_shorter_than_it_says_ends_early() {
        let mut bytes = group(&[entry("a", None, false), entry("b", None, false)]);
        bytes[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&bytes).len(), 2);
        bytes.pop();
        assert_eq!(read(&bytes).len(), 1);
        assert!(read(&[1, 0]).is_empty());
        assert!(read(&[]).is_empty());
    }

    #[test]
    fn times_before_1970_are_left_out() {
        let second = 10_000_000;
        assert_eq!(time(0), None);
        assert_eq!(
            time(11_644_473_601 * second),
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1))
        );
    }

    #[test]
    fn no_name_leads_out_of_the_folder() {
        for outside in [
            "..\\a.txt",
            "a\\..\\..\\b.txt",
            "a/../b.txt",
            "\\Windows\\a.txt",
            "\\\\server\\share\\a.txt",
            "\\\\?\\C:\\a.txt",
            "/a.txt",
            "C:\\a.txt",
            "c:a.txt",
            "",
            ".",
        ] {
            assert_eq!(place(outside), None, "{outside}");
        }
        // Dots at the end vanish, which must not leave "..".
        for (name, safe) in [(".. ", "_"), ("...", "_"), ("a\\.. .\\b", "a|_|b")] {
            assert_eq!(place(name).unwrap().join("|"), safe);
        }
    }

    #[test]
    fn names_become_such_that_windows_accepts() {
        for (name, safe) in [
            ("说明.txt", "说明.txt"),
            ("Re: 方案?.eml", "Re_ 方案_.eml"),
            ("a.txt:stream", "a.txt_stream"),
            ("名称. .", "名称"),
            ("CON", "CON_"),
            ("nul.txt", "nul_.txt"),
            ("com1.tar.gz", "com1_.tar.gz"),
            ("COM¹", "COM¹_"),
            ("console.log", "console.log"),
            ("com10", "com10"),
            (".gitignore", ".gitignore"),
            ("照片\u{202E}gpj.exe", "照片_gpj.exe"),
            ("a\tb", "a_b"),
        ] {
            assert_eq!(safe_name(name), safe);
        }
    }

    #[test]
    fn a_long_name_keeps_its_extension() {
        let name = safe_name(&format!("{}.jpeg", "长".repeat(300)));
        assert!(name.ends_with("长.jpeg"));
        assert_eq!(name.encode_utf16().count(), MAX_NAME);
        let emoji = safe_name(&"😀".repeat(200));
        assert_eq!(emoji.encode_utf16().count(), MAX_NAME);
        let dots = safe_name(&format!("a.{}", "b".repeat(300)));
        assert_eq!(dots.encode_utf16().count(), MAX_NAME);
        let device = safe_name(&format!("nul.{}.txt", "b".repeat(300)));
        assert!(device.starts_with("nul_.b") && device.ends_with("b.txt"));
        assert_eq!(device.encode_utf16().count(), MAX_NAME);
    }
}
