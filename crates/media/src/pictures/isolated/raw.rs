//! TIFF, and the RAW files of cameras that are built on it.
//!
//! A RAW file contains a JPEG that the camera made. Showing it takes a fraction of the time of
//! developing the data of the sensor, needs no decoder that may be missing, and looks as the
//! photographer saw it.

use super::headers::{Header, bytes, jpeg};
use std::io::{self, Read, Seek, SeekFrom};

const MOST_DIRECTORIES: usize = 32;
const MOST_ENTRIES: u16 = 1024;

/// A JPEG inside another file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Embedded {
    pub start: u64,
    pub length: u64,
    /// The orientation is that of the RAW file when the JPEG names none.
    pub header: Header,
}

#[derive(Debug, Default)]
pub struct Raw {
    /// The largest JPEG.
    pub embedded: Option<Embedded>,
    /// Size of the picture itself, which can be larger.
    pub full: Option<Header>,
}

/// Extensions of files that contain nothing but pictures, although RAW files begin like them.
pub fn is_plain(extension: &str) -> bool {
    matches!(extension, "tif" | "tiff")
}

/// What a RAW file contains. `None` when nothing in it can be shown.
pub fn read(file: &mut (impl Read + Seek)) -> Option<Raw> {
    file.rewind().ok()?;
    let head: [u8; 16] = bytes(file)?;
    if &head == b"FUJIFILMCCD-RAW " {
        file.seek(SeekFrom::Start(84)).ok()?;
        let start = u32::from_be_bytes(bytes(file)?).into();
        let length = u32::from_be_bytes(bytes(file)?).into();
        let embedded = embedded(file, start, length, 1)?;
        return Some(Raw {
            embedded: Some(embedded),
            full: Some(embedded.header),
        });
    }
    let directories = directories(file)?;
    let orientation = directories.first()?.orientation;
    let mut raw = Raw::default();
    for directory in &directories {
        for (start, length) in directory.contents {
            if length == 0 {
                continue;
            }
            let found = embedded(file, start, length, orientation);
            let best = raw.embedded.map_or(0, |best| area(best.header));
            if let Some(found) = found.filter(|found| area(found.header) > best) {
                raw.embedded = Some(found);
            }
        }
    }
    // The sensor sees a few more pixels at the edges than the camera shows.
    let shape = raw.embedded.map(|embedded| embedded.header);
    raw.full = directories
        .iter()
        .map(|directory| Header {
            width: directory.width,
            height: directory.height,
            orientation: shape.map_or(orientation, |shape| shape.orientation),
        })
        .chain(shape)
        .filter(|size| size.width > 0 && size.height > 0)
        .filter(|&size| shape.is_none_or(|shape| alike(size, shape)))
        .max_by_key(|&size| area(size));
    raw.full.is_some().then_some(raw)
}

/// Size of the first picture of a TIFF file.
pub fn plain(file: &mut (impl Read + Seek)) -> Option<Header> {
    let directory = directories(file)?.into_iter().next()?;
    (directory.width > 0 && directory.height > 0).then_some(Header {
        width: directory.width,
        height: directory.height,
        orientation: directory.orientation,
    })
}

/// Whether a TIFF file has more than its first picture: further pages, or the layers of
/// Photoshop.
pub fn has_more(file: &mut (impl Read + Seek)) -> bool {
    const LAYERS: u16 = 37_724;
    let mut look = || {
        file.rewind().ok()?;
        let head: [u8; 8] = bytes(file)?;
        let order = Order(head[0] == b'I');
        let [_, _, _, _, first @ ..] = head;
        file.seek(SeekFrom::Start(order.four(first).into())).ok()?;
        for _ in 0..order.two(bytes(file)?) {
            let [t1, t2, ..] = bytes::<12>(file)?;
            if order.two([t1, t2]) == LAYERS {
                return Some(true);
            }
        }
        Some(order.four(bytes(file)?) != 0)
    };
    // One that cannot be read had better not be replaced.
    look().unwrap_or(true)
}

fn area(header: Header) -> u64 {
    u64::from(header.width) * u64::from(header.height)
}

/// Whether two sizes have the same ratio, up to rounding and a few pixels at the edges.
pub fn alike(a: Header, b: Header) -> bool {
    let across = f64::from(a.width) * f64::from(b.height);
    let down = f64::from(b.width) * f64::from(a.height);
    (across / down - 1.0).abs() < 0.03
}

fn embedded(
    file: &mut (impl Read + Seek),
    start: u64,
    length: u64,
    orientation: u8,
) -> Option<Embedded> {
    file.seek(SeekFrom::Start(start)).ok()?;
    let (mut header, ordinary) = jpeg(file)?;
    if header.orientation == 1 {
        header.orientation = orientation;
    }
    (ordinary && area(header) > 0).then_some(Embedded {
        start,
        length,
        header,
    })
}

#[derive(Debug, Default)]
struct Directory {
    width: u32,
    height: u32,
    orientation: u8,
    /// Start and length of what may be a JPEG: written as a strip, as a thumbnail, or in the
    /// way of Panasonic.
    contents: [(u64, u64); 3],
}

struct Order(bool);

impl Order {
    fn two(&self, bytes: [u8; 2]) -> u16 {
        if self.0 {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    fn four(&self, bytes: [u8; 4]) -> u32 {
        if self.0 {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    }
}

fn directories(file: &mut (impl Read + Seek)) -> Option<Vec<Directory>> {
    file.rewind().ok()?;
    let head: [u8; 8] = bytes(file)?;
    let order = Order(head[0] == b'I');
    let [_, _, _, _, first @ ..] = head;
    let mut found = Vec::new();
    let mut waiting = vec![order.four(first)];
    let mut seen = Vec::new();
    while let Some(start) = waiting.pop()
        && found.len() < MOST_DIRECTORIES
    {
        if start == 0 || seen.contains(&start) {
            continue;
        }
        seen.push(start);
        match directory(file, &order, start, &mut waiting) {
            Some(directory) => found.push(directory),
            // The others may be fine.
            None if found.is_empty() => return None,
            None => {}
        }
    }
    Some(found)
}

fn directory(
    file: &mut (impl Read + Seek),
    order: &Order,
    start: u32,
    waiting: &mut Vec<u32>,
) -> Option<Directory> {
    file.seek(SeekFrom::Start(start.into())).ok()?;
    let count = order.two(bytes(file)?);
    if count > MOST_ENTRIES {
        return None;
    }
    let mut found = Directory {
        orientation: 1,
        ..Directory::default()
    };
    let mut below = None;
    let [strip, thumbnail, panasonic] = &mut found.contents;
    for _ in 0..count {
        let [t1, t2, k1, k2, count @ .., v1, v2, v3, v4] = bytes::<12>(file)?;
        let short = order.two([k1, k2]) == 3;
        let count = order.four(count);
        let value = if short {
            order.two([v1, v2]).into()
        } else {
            order.four([v1, v2, v3, v4])
        };
        match order.two([t1, t2]) {
            0x100 => found.width = value,
            0x101 => found.height = value,
            0x112 if (1..=8).contains(&value) => found.orientation = value as u8,
            // One strip only: a JPEG is not divided.
            0x111 if count == 1 => strip.0 = value.into(),
            0x117 if count == 1 => strip.1 = value.into(),
            0x201 => thumbnail.0 = value.into(),
            0x202 => thumbnail.1 = value.into(),
            0x2E => *panasonic = (value.into(), count.into()),
            0x14A => below = Some((count, value)),
            _ => {}
        }
    }
    waiting.extend(bytes(file).map(|next| order.four(next)));
    match below {
        Some((1, start)) => waiting.push(start),
        Some((count, list)) => {
            let at = file.seek(SeekFrom::Start(list.into()));
            at.ok()?;
            for _ in 0..count.min(MOST_DIRECTORIES as u32) {
                waiting.push(order.four(bytes(file)?));
            }
        }
        None => {}
    }
    Some(found)
}

/// Reads the JPEG.
pub fn contents(
    embedded: &Embedded,
    file: &mut (impl Read + Seek),
    most: u64,
) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(embedded.start))?;
    let mut contents = Vec::new();
    file.take(embedded.length.min(most))
        .read_to_end(&mut contents)?;
    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn picture(name: &str) -> Vec<u8> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pictures/");
        std::fs::read(format!("{folder}{name}")).unwrap()
    }

    #[test]
    fn the_picture_of_the_camera_is_found_inside_a_raw_file() {
        let mut file = Cursor::new(picture("camera.dng"));
        let raw = read(&mut file).unwrap();
        // The sensor has the largest picture, which only its own decoder can read.
        assert_eq!(raw.full.unwrap().shown(), (1208, 1808));
        let embedded = raw.embedded.unwrap();
        assert_eq!(embedded.header.shown(), (800, 1200));
        assert_eq!(embedded.header.orientation, 6);
        let contents = contents(&embedded, &mut file, 1 << 20).unwrap();
        assert_eq!(contents.len() as u64, embedded.length);
        assert!(contents.starts_with(b"\xFF\xD8") && contents.ends_with(b"\xFF\xD9"));
    }

    #[test]
    fn fujifilm_names_the_place_at_the_beginning() {
        let shown = picture("turned.jpg");
        let mut file = b"FUJIFILMCCD-RAW 0201".to_vec();
        file.resize(84, 0);
        file.extend(148_u32.to_be_bytes());
        file.extend((shown.len() as u32).to_be_bytes());
        file.resize(148, 0);
        file.extend(&shown);
        let embedded = read(&mut Cursor::new(&file)).unwrap().embedded.unwrap();
        assert_eq!(embedded.header.shown(), (200, 300));
        assert_eq!(&file[embedded.start as usize..], shown);
    }

    #[test]
    fn a_scan_has_the_size_of_its_first_page() {
        let header = plain(&mut Cursor::new(picture("turned.tif"))).unwrap();
        assert_eq!((header.shown(), header.orientation), ((40, 60), 6));
    }

    #[test]
    fn further_pages_are_noticed() {
        assert!(has_more(&mut Cursor::new(picture("pages.tif"))));
        assert!(!has_more(&mut Cursor::new(picture("turned.tif"))));
        assert!(has_more(&mut Cursor::new(b"II*\0")));
    }

    #[test]
    fn damaged_files_never_cause_a_panic_or_an_endless_loop() {
        let contents = picture("camera.dng");
        for at in 0..400 {
            let _ = read(&mut Cursor::new(&contents[..at]));
            for value in [0, 8, 0x7F, 0xFF] {
                let mut changed = contents.clone();
                changed[at] = value;
                let _ = read(&mut Cursor::new(&changed));
            }
        }
    }
}
