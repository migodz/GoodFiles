//! EXIF data, which is a TIFF file without a picture.
//!
//! Inside JPEG, PNG and WebP it is corrected where it lies: the notes of the camera contain
//! positions that only its maker understands, so nothing may move. For TIFF files, whose own
//! directory holds the same facts, the entries are taken apart and written again.

use std::ops::Range;

const ORIENTATION: u16 = 0x112;
const WIDTH: u16 = 0x100;
const HEIGHT: u16 = 0x101;
const STRIPS: u16 = 0x111;
const STRIP_LENGTHS: u16 = 0x117;
const THUMBNAIL: u16 = 0x201;
const THUMBNAIL_LENGTH: u16 = 0x202;
pub const EXIF: u16 = 0x8769;
pub const GPS: u16 = 0x8825;
const INTEROPERABILITY: u16 = 0xA005;
const PIXELS_ACROSS: u16 = 0xA002;
const PIXELS_DOWN: u16 = 0xA003;
const MAKER_NOTE: u16 = 0x927C;
pub const XMP: u16 = 700;
pub const IPTC: u16 = 33_723;
pub const PROFILE: u16 = 34_675;

/// What the first directory says about the picture and not about its storage: description,
/// maker, model, resolution, program, time, artist, computer, white point, colors, copyright,
/// and what Windows adds, such as the rating.
const KEPT: [u16; 22] = [
    270, 271, 272, 282, 283, 296, 305, 306, 315, 316, 318, 319, 33_432, 0x4746, 0x4749, 0x9C9B,
    0x9C9C, 0x9C9D, 0x9C9E, 0x9C9F, 0x9003, 0x9211,
];

/// More has no real file.
const MOST_ENTRIES: usize = 2048;

const SHORT: u16 = 3;
const LONG: u16 = 4;

fn size_of(kind: u16) -> Option<usize> {
    Some(match kind {
        1 | 2 | 6 | 7 => 1,
        SHORT | 8 => 2,
        LONG | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

/// Numbers of these kinds consist of units of this size, in the order of the file.
fn unit(kind: u16) -> usize {
    match kind {
        5 | 10 => 4,
        kind => size_of(kind).unwrap_or(1),
    }
}

pub struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    /// Where the value lies in the file.
    pub value: Range<usize>,
}

pub struct Directory {
    pub entries: Vec<Entry>,
    /// Where the directory itself lies.
    place: Range<usize>,
    /// The next one, or 0.
    pub next: usize,
}

impl<'a> Tiff<'a> {
    pub fn read(data: &'a [u8]) -> Option<Self> {
        let little = match data.first_chunk()? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        Some(Self { data, little })
    }

    /// Whether numbers have the order of Intel.
    #[cfg(not(windows))]
    pub fn is_little(&self) -> bool {
        self.little
    }

    pub fn first(&self) -> Option<Directory> {
        self.directory(self.four(4)? as usize)
    }

    fn two(&self, at: usize) -> Option<u16> {
        let bytes = *self.data.get(at..)?.first_chunk()?;
        Some(if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }

    fn four(&self, at: usize) -> Option<u32> {
        let bytes = *self.data.get(at..)?.first_chunk()?;
        Some(if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }

    /// Entries whose value lies outside the file are left out.
    pub fn directory(&self, start: usize) -> Option<Directory> {
        if start < 8 {
            return None;
        }
        let count = usize::from(self.two(start)?);
        if count > MOST_ENTRIES {
            return None;
        }
        let end = start + 2 + count * 12;
        let entry = |number: usize| {
            let at = start + 2 + number * 12;
            let kind = self.two(at + 2)?;
            let count = self.four(at + 4)?;
            let length = size_of(kind)?.checked_mul(count as usize)?;
            let begin = if length <= 4 {
                at + 8
            } else {
                self.four(at + 8)? as usize
            };
            let value = begin..begin.checked_add(length)?;
            self.data.get(value.clone())?;
            Some(Entry {
                tag: self.two(at)?,
                kind,
                count,
                value,
            })
        };
        self.data.get(start..end)?;
        Some(Directory {
            entries: (0..count).filter_map(entry).collect(),
            place: start..end + 4,
            // Some programs forget it at the end.
            next: self.four(end).unwrap_or(0) as usize,
        })
    }

    /// The value, or the first of them.
    pub fn number(&self, entry: &Entry) -> Option<u32> {
        match (entry.kind, entry.count) {
            (_, 0) => None,
            (SHORT, _) => self.two(entry.value.start).map(u32::from),
            (LONG, _) => self.four(entry.value.start),
            _ => None,
        }
    }

    pub fn bytes(&self, entry: &Entry) -> &'a [u8] {
        &self.data[entry.value.clone()]
    }

    fn part(&self, directory: &Directory, tag: u16) -> Option<Directory> {
        let entry = directory.find(tag)?;
        self.directory(self.number(entry)? as usize)
    }

    /// With the bytes of numbers in the order of Intel.
    fn field(&self, entry: &Entry) -> Field {
        let mut value = self.bytes(entry).to_vec();
        if !self.little {
            value
                .chunks_exact_mut(unit(entry.kind))
                .for_each(<[u8]>::reverse);
        }
        Field {
            tag: entry.tag,
            kind: entry.kind,
            value,
        }
    }

    /// Everything that describes the picture, for writing it into another file.
    pub fn facts(&self) -> Option<Facts> {
        let first = self.first()?;
        let fields = |directory: Option<&Directory>, wanted: &dyn Fn(u16) -> bool| {
            let entries = directory.into_iter().flat_map(|found| &found.entries);
            let entries = entries.filter(|entry| wanted(entry.tag));
            entries.map(|entry| self.field(entry)).collect::<Vec<_>>()
        };
        let exif = self.part(&first, EXIF);
        let nested = [INTEROPERABILITY, EXIF, GPS];
        Some(Facts {
            main: fields(Some(&first), &|tag| KEPT.contains(&tag)),
            exif: fields(exif.as_ref(), &|tag| !nested.contains(&tag)),
            gps: fields(self.part(&first, GPS).as_ref(), &|tag| {
                !nested.contains(&tag)
            }),
        })
    }
}

impl Directory {
    pub fn find(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.tag == tag)
    }
}

/// An entry on its way into another file, with numbers in the order of Intel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub tag: u16,
    pub kind: u16,
    pub value: Vec<u8>,
}

impl Field {
    pub fn shorts(tag: u16, values: &[u16]) -> Self {
        Self {
            tag,
            kind: SHORT,
            value: values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
        }
    }

    pub fn longs(tag: u16, values: &[u32]) -> Self {
        Self {
            tag,
            kind: LONG,
            value: values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
        }
    }

    pub fn bytes(tag: u16, value: Vec<u8>) -> Self {
        Self {
            tag,
            kind: 7,
            value,
        }
    }
}

/// Descriptions taken out of the file in which they were.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub main: Vec<Field>,
    pub exif: Vec<Field>,
    pub gps: Vec<Field>,
}

impl Facts {
    pub fn without_maker_note(&mut self) {
        self.exif.retain(|field| field.tag != MAKER_NOTE);
    }

    /// As it is written into JPEG and PNG.
    pub fn alone(self) -> Option<Vec<u8>> {
        let mut data = b"II*\0\0\0\0\0".to_vec();
        self.append(vec![], &mut data)?;
        Some(data)
    }

    /// Appends the directories to a TIFF file whose contents so far are `data`, and lets its
    /// header point to them. `more` are entries of the first one.
    pub fn append(self, more: Vec<Field>, data: &mut Vec<u8>) -> Option<()> {
        let mut main = self.main;
        main.extend(more);
        for (tag, fields) in [(EXIF, self.exif), (GPS, self.gps)] {
            if !fields.is_empty() {
                let start = append_directory(fields, data)?;
                main.push(Field::longs(tag, &[start]));
            }
        }
        let start = append_directory(main, data)?;
        data.get_mut(4..8)?.copy_from_slice(&start.to_le_bytes());
        Some(())
    }
}

/// Returns where it begins. `None` when the file becomes longer than positions can tell.
fn append_directory(mut fields: Vec<Field>, data: &mut Vec<u8>) -> Option<u32> {
    fields.sort_by_key(|field| field.tag);
    fields.dedup_by_key(|field| field.tag);
    let mut entries = Vec::with_capacity(fields.len() * 12);
    for field in &fields {
        let count = field.value.len() / size_of(field.kind)?;
        entries.extend(field.tag.to_le_bytes());
        entries.extend(field.kind.to_le_bytes());
        entries.extend(u32::try_from(count).ok()?.to_le_bytes());
        if field.value.len() <= 4 {
            let mut value = [0; 4];
            value[..field.value.len()].copy_from_slice(&field.value);
            entries.extend(value);
        } else {
            entries.extend(even(data)?.to_le_bytes());
            data.extend(&field.value);
        }
    }
    let start = even(data)?;
    data.extend(u16::try_from(fields.len()).ok()?.to_le_bytes());
    data.extend(entries);
    data.extend([0; 4]);
    u32::try_from(data.len()).ok()?;
    Some(start)
}

/// Positions are even numbers.
fn even(data: &mut Vec<u8>) -> Option<u32> {
    if !data.len().is_multiple_of(2) {
        data.push(0);
    }
    u32::try_from(data.len()).ok()
}

/// The same data for a picture that stands upright and has this size. The small copy of the
/// picture is removed, also its bytes: it would show what was cropped away. `None` when the
/// data cannot be read.
pub fn corrected(exif: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let tiff = Tiff::read(exif)?;
    let first = tiff.first()?;
    let mut data = exif.to_vec();
    let mut set = |entry: Option<&Entry>, value: u32| {
        let Some(entry) = entry.filter(|entry| entry.count == 1) else {
            return;
        };
        let place = &mut data[entry.value.clone()];
        match (entry.kind, tiff.little) {
            (SHORT, true) => place.copy_from_slice(&(value as u16).to_le_bytes()),
            (SHORT, false) => place.copy_from_slice(&(value as u16).to_be_bytes()),
            (LONG, true) => place.copy_from_slice(&value.to_le_bytes()),
            (LONG, false) => place.copy_from_slice(&value.to_be_bytes()),
            _ => {}
        }
    };
    set(first.find(ORIENTATION), 1);
    set(first.find(WIDTH), width);
    set(first.find(HEIGHT), height);
    if let Some(details) = tiff.part(&first, EXIF) {
        set(details.find(PIXELS_ACROSS), width);
        set(details.find(PIXELS_DOWN), height);
    }
    if first.next != 0 {
        let next = first.place.end - 4..first.place.end;
        data.get_mut(next)?.fill(0);
        if let Some(second) = tiff.directory(first.next) {
            let parts = [EXIF, GPS].into_iter();
            let parts = parts.filter_map(|tag| tiff.part(&first, tag));
            let mut kept: Vec<_> = parts.collect();
            kept.push(first);
            remove(&tiff, &second, &kept, &mut data);
        }
    }
    Some(data)
}

/// Overwrites the directory of the small copy and its contents, and leaves out what then
/// remains empty at the end.
fn remove(tiff: &Tiff, second: &Directory, kept: &[Directory], data: &mut Vec<u8>) {
    let number = |tag| second.find(tag).and_then(|entry| tiff.number(entry));
    let mut places = vec![second.place.clone()];
    places.extend(second.entries.iter().map(|entry| entry.value.clone()));
    for (start, length) in [
        (number(THUMBNAIL), number(THUMBNAIL_LENGTH)),
        (number(STRIPS), number(STRIP_LENGTHS)),
    ] {
        if let (Some(start), Some(length)) = (start, length) {
            places.push(start as usize..(start as usize).saturating_add(length as usize));
        }
    }
    // Damaged data may point anywhere; what the other directories say stays.
    let kept = kept.iter().flat_map(|directory| {
        let values = directory.entries.iter().map(|entry| &entry.value);
        values.chain([&directory.place])
    });
    let kept: Vec<_> = kept.collect();
    let used = |place: &Range<usize>| {
        let mut kept = kept.iter();
        place.start < 8 || kept.any(|kept| kept.start < place.end && place.start < kept.end)
    };
    places.retain(|place| !used(place));
    places.sort_by_key(|place| place.end);
    let mut end = data.len();
    for place in places.iter().rev() {
        let place = place.start.min(data.len())..place.end.min(data.len());
        data[place.clone()].fill(0);
        // A single byte in between only makes the next position even.
        if place.end + 1 >= end && !place.is_empty() {
            end = place.start;
        }
    }
    data.truncate(end);
}
