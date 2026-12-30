//! Paths as text.
//!
//! Windows allows names with unpaired surrogates, which text cannot hold. Contracts carry them
//! as `<D83D>`: the unit in four hexadecimal digits between two characters that no name can
//! contain. So every path has exactly one text, and the text leads back to the same file. Use
//! these two functions wherever a path enters or leaves a contract. The interface has
//! `nameInPath` for names that it adds to a path.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub fn path_text(path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    match path.to_str() {
        Some(text) => text.to_owned(),
        None => text_of(&units(path.as_os_str())),
    }
}

/// Text that is not written as `path_text` does it means the path with exactly these
/// characters, so that no path can be written in two ways.
pub fn path_from_text(text: &str) -> PathBuf {
    match units_of(text) {
        Some(units) => from_units(&units).into(),
        None => text.into(),
    }
}

fn text_of(units: &[u16]) -> String {
    let mut text = String::with_capacity(units.len() + 8);
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok(character) => text.push(character),
            Err(broken) => text.push_str(&format!("<{:04X}>", broken.unpaired_surrogate())),
        }
    }
    text
}

/// `None` when the text stands for itself.
fn units_of(text: &str) -> Option<Vec<u16>> {
    if !text.contains('<') {
        return None;
    }
    let mut units = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        units.extend(rest[..at].encode_utf16());
        rest = &rest[at..];
        let unit = rest
            .get(1..5)
            .filter(|_| rest.as_bytes().get(5) == Some(&b'>'))
            .and_then(|digits| u16::from_str_radix(digits, 16).ok())
            .filter(|unit| (0xD800..0xE000).contains(unit));
        match unit {
            Some(unit) => {
                units.push(unit);
                rest = &rest[6..];
            }
            None => {
                units.push(u16::from(b'<'));
                rest = &rest[1..];
            }
        }
    }
    units.extend(rest.encode_utf16());
    (text_of(&units) == text).then_some(units)
}

#[cfg(windows)]
fn units(text: &OsStr) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(text).collect()
}

#[cfg(windows)]
fn from_units(units: &[u16]) -> OsString {
    std::os::windows::ffi::OsStringExt::from_wide(units)
}

/// Other systems store bytes; only Windows needs to be exact.
#[cfg(not(windows))]
fn units(text: &OsStr) -> Vec<u16> {
    text.to_string_lossy().encode_utf16().collect()
}

#[cfg(not(windows))]
fn from_units(units: &[u16]) -> OsString {
    text_of(units).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpaired_surrogates_have_one_text_that_leads_back() {
        let name = |parts: &[&[u16]]| parts.concat();
        let plain: Vec<u16> = "D:\\样片 😀\\a".encode_utf16().collect();
        for (units, text) in [
            (name(&[&plain, &[0xD83D]]), "D:\\样片 😀\\a<D83D>"),
            (name(&[&[0xDE00, 0xD83D], &plain[..3]]), "<DE00><D83D>D:\\"),
        ] {
            assert_eq!(text_of(&units), text);
            assert_eq!(units_of(text), Some(units));
        }
        // Neither a character that has a text of its own, nor anything else in brackets.
        for text in [
            "D:\\样片",
            "<D83D><DE00>",
            "<d83d>",
            "<0041>",
            "<+D83>",
            "<D83D",
            "<<",
            "<样片>",
        ] {
            let plain: Vec<u16> = text.encode_utf16().collect();
            assert_eq!(units_of(text).unwrap_or(plain.clone()), plain, "{text}");
            assert_eq!(path_text(path_from_text(text)), text);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_file_with_such_a_name_is_reached_by_its_text() {
        let folder = std::env::temp_dir().join(format!("gf-path-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(from_units(&[0x61, 0xD83D, 0x62]));
        std::fs::write(&file, "found").unwrap();
        let text = path_text(&file);
        assert!(text.ends_with("a<D83D>b"), "{text}");
        assert_eq!(std::fs::read(path_from_text(&text)).unwrap(), b"found");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
