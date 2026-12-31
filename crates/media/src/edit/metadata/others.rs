//! Descriptions in formats that are only read: WebP, and HEIF with its relative AVIF.

use super::Metadata;

pub fn webp(file: &[u8]) -> Metadata {
    let mut found = Metadata::default();
    let mut rest = file.get(12..).unwrap_or_default();
    while let Some((kind, after)) = rest.split_first_chunk::<4>()
        && let Some((length, after)) = after.split_first_chunk()
    {
        let length = u32::from_le_bytes(*length) as usize;
        let Some(contents) = after.get(..length) else {
            break;
        };
        match kind {
            b"ICCP" => found.profile = Some(contents.to_vec()),
            b"EXIF" => {
                let exif = contents.strip_prefix(b"Exif\0\0").unwrap_or(contents);
                found.exif = Some(exif.to_vec());
            }
            b"XMP " => found.xmp = Some(contents.to_vec()),
            _ => {}
        }
        rest = after.get(length.next_multiple_of(2)..).unwrap_or_default();
    }
    found
}

struct Numbers<'a>(&'a [u8]);

impl<'a> Numbers<'a> {
    /// A number with this many bytes.
    fn take(&mut self, length: usize) -> Option<usize> {
        let bytes = self.some(length)?;
        Some(
            bytes
                .iter()
                .fold(0, |all, &byte| all << 8 | usize::from(byte)),
        )
    }

    fn some(&mut self, length: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(bytes)
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let length = self.0.iter().position(|&byte| byte == 0)?;
        let text = self.some(length)?;
        self.some(1)?;
        Some(text)
    }
}

/// Kind and contents of the boxes in some data.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let mut numbers = Numbers(data);
        let mut length = numbers.take(4)?;
        let kind = numbers.some(4)?.first_chunk()?;
        let mut head = 8;
        if length == 1 {
            (length, head) = (numbers.take(8)?, 16);
        } else if length == 0 {
            length = data.len();
        }
        let contents = data.get(head..length)?;
        data = &data[length..];
        Some((kind, contents))
    })
}

fn find<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    Some(boxes(data).find(|(found, _)| *found == kind)?.1)
}

pub fn heif(file: &[u8]) -> Metadata {
    // Version and flags come first.
    let meta = find(file, b"meta").and_then(|meta| meta.get(4..));
    let Some(meta) = meta else {
        return Metadata::default();
    };
    let item = |wanted: &dyn Fn(&[u8], &[u8]) -> bool| {
        let number = item(find(meta, b"iinf")?, wanted)?;
        place(file, find(meta, b"iloc")?, number)
    };
    let exif = item(&|kind, _| kind == b"Exif").and_then(|exif| {
        // Says how much stands before the data itself.
        let mut numbers = Numbers(exif);
        let before = numbers.take(4)?;
        numbers.0.get(before..).map(<[u8]>::to_vec)
    });
    let xmp = item(&|kind, rest| {
        kind == b"mime" && {
            let mut rest = Numbers(rest);
            rest.text();
            rest.text() == Some(b"application/rdf+xml")
        }
    });
    let properties = find(meta, b"iprp").and_then(|all| find(all, b"ipco"));
    let profile = boxes(properties.unwrap_or_default()).find_map(|(kind, contents)| {
        let profile = contents.strip_prefix(b"prof");
        let profile = profile.or(contents.strip_prefix(b"rICC"));
        profile.filter(|_| kind == b"colr")
    });
    Metadata {
        exif,
        xmp: xmp.map(<[u8]>::to_vec),
        profile: profile.map(<[u8]>::to_vec),
        ..Metadata::default()
    }
}

/// Number of the first item that is wanted by its kind and what follows it.
fn item(list: &[u8], wanted: &dyn Fn(&[u8], &[u8]) -> bool) -> Option<usize> {
    let (version, rest) = list.split_first()?;
    let entries = rest.get(3 + if *version == 0 { 2 } else { 4 }..)?;
    boxes(entries).find_map(|(kind, contents)| {
        let mut numbers = Numbers(contents);
        let version = numbers.take(1)?;
        numbers.some(3)?;
        let number = numbers.take(if version == 3 { 4 } else { 2 })?;
        numbers.some(2)?;
        let own = numbers.some(4)?;
        (kind == b"infe" && version >= 2 && wanted(own, numbers.0)).then_some(number)
    })
}

/// Contents of an item that lies in one piece in the file, as usual programs write them.
fn place<'a>(file: &'a [u8], list: &[u8], wanted: usize) -> Option<&'a [u8]> {
    let mut numbers = Numbers(list);
    let version = numbers.take(1)?;
    numbers.some(3)?;
    let sizes = numbers.take(2)?;
    let size = |shift: usize| sizes >> shift & 0xF;
    let wide = if version == 2 { 4 } else { 2 };
    for _ in 0..numbers.take(wide)? {
        let number = numbers.take(wide)?;
        let method = if version > 0 {
            numbers.take(2)? & 0xF
        } else {
            0
        };
        numbers.some(2)?;
        let base = numbers.take(size(4))?;
        let parts = numbers.take(2)?;
        let mut found = None;
        for _ in 0..parts {
            if version > 0 {
                numbers.some(size(0))?;
            }
            let start = base.checked_add(numbers.take(size(12))?)?;
            let end = start.checked_add(numbers.take(size(8))?)?;
            found = Some(start..end);
        }
        if number == wanted {
            return file.get(found.filter(|_| method == 0 && parts == 1)?);
        }
    }
    None
}
