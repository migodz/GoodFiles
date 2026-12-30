//! EXIF data: lists of numbered values, as in a TIFF file, which every camera writes.

use super::clock::{Local, zone};
use super::properties::Wanted;
use super::reading::{Contents, go};
use crate::pictures::isolated::headers::bytes;
use crate::text::plain::{decode, encoding_of};
use encoding_rs::UTF_16LE;
use gf_contracts::media::{PropertyKey, PropertyValue};
use std::io::Read;

const MOST_ENTRIES: u16 = 1024;
const LONGEST_TEXT: u32 = 4096;

/// What the numbers of a list stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    /// The first one, which describes the picture.
    Main,
    /// How it was taken.
    Details,
    Place,
    /// Only tells which color space is meant.
    Exchange,
}

/// Where something stands in the file: start and length.
pub type Place = (u64, u64);

#[derive(Debug, Default)]
pub struct Exif {
    /// In a TIFF file and in the RAW files that are built on it.
    pub xmp: Option<Place>,
    pub profile: Option<Place>,
    /// Size as it is stored, and the orientation.
    pub stored: [Option<u32>; 3],
    maker: Option<String>,
    model: Option<String>,
    author: Option<String>,
    title: Option<String>,
    /// Of Windows, which are better than those of the camera.
    own_author: Option<String>,
    own_title: Option<String>,
    resolution: Option<f64>,
    /// 2 for inches, 3 for centimetres.
    unit: Option<u32>,
    rating: Option<u32>,
    exposure: Option<f64>,
    aperture: Option<f64>,
    iso: Option<u32>,
    iso_index: Option<u32>,
    focal_length: Option<f64>,
    lens: Option<String>,
    /// Shortest and longest focal length, and the aperture of each.
    lens_range: Vec<f64>,
    /// First the time at which the picture was taken, then the one at which it was digitized,
    /// each with its zone and the parts of a second.
    taken: [(Option<String>, Option<String>, Option<String>); 2],
    color_space: Option<u32>,
    is_adobe: bool,
    latitude: (Option<String>, Vec<f64>),
    longitude: (Option<String>, Vec<f64>),
}

struct Entry {
    kind: u16,
    count: u32,
    value: [u8; 4],
}

/// Reads values in the order of bytes that the file has.
struct Reader<'a, F> {
    file: &'a mut F,
    little: bool,
}

impl<F: Contents> Reader<'_, F> {
    fn two(&self, bytes: [u8; 2]) -> u16 {
        if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    fn four(&self, bytes: [u8; 4]) -> u32 {
        if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    }

    /// The bytes of a value, which stand in the entry itself when four are enough.
    fn data(&mut self, entry: &Entry, most: u32) -> Option<Vec<u8>> {
        let size = match entry.kind {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return None,
        };
        let length = entry.count.min(most / size) * size;
        if entry.count.checked_mul(size)? <= 4 {
            return Some(entry.value[..length as usize].to_vec());
        }
        go(self.file, self.four(entry.value).into())?;
        let mut data = Vec::new();
        let mut part = self.file.by_ref().take(length.into());
        part.read_to_end(&mut data).ok()?;
        Some(data)
    }

    fn text(&mut self, entry: &Entry) -> Option<String> {
        if !matches!(entry.kind, 2 | 7) {
            return None;
        }
        let data = self.data(entry, LONGEST_TEXT)?;
        let end = data.iter().position(|&byte| byte == 0);
        let data = &data[..end.unwrap_or(data.len())];
        clean(&decode(data, Some(encoding_of(data, true))))
    }

    /// Text of Windows, in UTF-16.
    fn wide(&mut self, entry: &Entry) -> Option<String> {
        let data = self.data(entry, LONGEST_TEXT)?;
        clean(&decode(&data, Some(UTF_16LE)))
    }

    fn whole(&mut self, entry: &Entry) -> Option<u32> {
        let data = self.data(entry, 4)?;
        match entry.kind {
            1 => data.first().map(|&byte| byte.into()),
            3 => Some(self.two(*data.first_chunk()?).into()),
            4 => Some(self.four(*data.first_chunk()?)),
            _ => None,
        }
    }

    fn fractions(&mut self, entry: &Entry) -> Vec<f64> {
        let data = match entry.kind {
            5 | 10 | 12 => self.data(entry, 32).unwrap_or_default(),
            _ => return self.whole(entry).map(f64::from).into_iter().collect(),
        };
        let number = |bytes: [u8; 4]| match entry.kind {
            10 => f64::from(self.four(bytes).cast_signed()),
            _ => f64::from(self.four(bytes)),
        };
        let fraction = |bytes: &[u8; 8]| {
            let &[a, b, c, d, e, f, g, h] = bytes;
            match (entry.kind, self.little) {
                // Not allowed here, but in use.
                (12, true) => f64::from_le_bytes(*bytes),
                (12, false) => f64::from_be_bytes(*bytes),
                _ => number([a, b, c, d]) / number([e, f, g, h]),
            }
        };
        data.as_chunks::<8>().0.iter().map(fraction).collect()
    }

    fn fraction(&mut self, entry: &Entry) -> Option<f64> {
        let first = self.fractions(entry).first().copied();
        first.filter(|number| number.is_finite() && *number > 0.0)
    }
}

fn clean(text: &str) -> Option<String> {
    let text = text.split('\0').next()?;
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl Exif {
    /// `file` begins with the header of TIFF. `list` says what its first list is.
    pub fn read(&mut self, file: &mut impl Contents, list: List) -> Option<()> {
        go(file, 0)?;
        let [order @ .., _, _, a, b, c, d] = bytes::<8>(file)?;
        let mut reader = Reader {
            file,
            little: order == *b"II",
        };
        if !reader.little && order != *b"MM" {
            return None;
        }
        let first = reader.four([a, b, c, d]);
        // Each list is read once, whatever they say about each other.
        let mut waiting = vec![(list, first)];
        let mut seen = Vec::new();
        while let Some((list, start)) = waiting.pop() {
            if start == 0 || seen.contains(&list) {
                continue;
            }
            seen.push(list);
            self.list(&mut reader, list, start, &mut waiting);
        }
        Some(())
    }

    fn list<F: Contents>(
        &mut self,
        reader: &mut Reader<F>,
        list: List,
        start: u32,
        waiting: &mut Vec<(List, u32)>,
    ) -> Option<()> {
        go(reader.file, start.into())?;
        let count = bytes(reader.file)?;
        let count = reader.two(count).min(MOST_ENTRIES);
        let mut entries = Vec::new();
        reader
            .file
            .by_ref()
            .take(u64::from(count) * 12)
            .read_to_end(&mut entries)
            .ok()?;
        for &[t1, t2, k1, k2, n1, n2, n3, n4, value @ ..] in entries.as_chunks::<12>().0 {
            let entry = Entry {
                kind: reader.two([k1, k2]),
                count: reader.four([n1, n2, n3, n4]),
                value,
            };
            let number = reader.two([t1, t2]);
            match (list, number) {
                (List::Main, 0x8769) => waiting.push((List::Details, reader.four(value))),
                (List::Main, 0x8825) => waiting.push((List::Place, reader.four(value))),
                (List::Details, 0xA005) => waiting.push((List::Exchange, reader.four(value))),
                (List::Main, _) => self.main(reader, number, &entry),
                (List::Details, _) => self.detail(reader, number, &entry),
                (List::Place, _) => self.place(reader, number, &entry),
                (List::Exchange, 1) => {
                    self.is_adobe = reader.text(&entry).as_deref() == Some("R03");
                }
                (List::Exchange, _) => {}
            }
        }
        Some(())
    }

    fn main<F: Contents>(&mut self, reader: &mut Reader<F>, number: u16, entry: &Entry) {
        let part = |reader: &Reader<F>| {
            let start = reader.four(entry.value);
            (entry.count > 4).then_some((start.into(), entry.count.into()))
        };
        match number {
            0x0100 => self.stored[0] = reader.whole(entry),
            0x0101 => self.stored[1] = reader.whole(entry),
            0x0112 => self.stored[2] = reader.whole(entry),
            0x02BC => self.xmp = part(reader),
            0x8773 => self.profile = part(reader),
            0x010E => self.title = reader.text(entry),
            0x010F => self.maker = reader.text(entry),
            0x0110 => self.model = reader.text(entry),
            0x011A => self.resolution = reader.fraction(entry),
            0x0128 => self.unit = reader.whole(entry),
            0x013B => self.author = reader.text(entry),
            0x4746 => self.rating = reader.whole(entry),
            0x9C9B => self.own_title = reader.wide(entry),
            0x9C9D => self.own_author = reader.wide(entry),
            _ => {}
        }
    }

    fn detail<F: Contents>(&mut self, reader: &mut Reader<F>, number: u16, entry: &Entry) {
        match number {
            0x829A => self.exposure = reader.fraction(entry),
            0x829D => self.aperture = reader.fraction(entry),
            0x8827 => self.iso = reader.whole(entry),
            // The first is what the camera recommends, the other what its film would have.
            0x8832 => self.iso_index = reader.whole(entry),
            0x8831 => self.iso_index = self.iso_index.or(reader.whole(entry)),
            0x9003 => self.taken[0].0 = reader.text(entry),
            0x9004 => self.taken[1].0 = reader.text(entry),
            0x9011 => self.taken[0].1 = reader.text(entry),
            0x9012 => self.taken[1].1 = reader.text(entry),
            0x9291 => self.taken[0].2 = reader.text(entry),
            0x9292 => self.taken[1].2 = reader.text(entry),
            0x920A => self.focal_length = reader.fraction(entry),
            0xA001 => self.color_space = reader.whole(entry),
            0xA432 => self.lens_range = reader.fractions(entry),
            0xA434 => self.lens = reader.text(entry),
            _ => {}
        }
    }

    fn place<F: Contents>(&mut self, reader: &mut Reader<F>, number: u16, entry: &Entry) {
        match number {
            1 => self.latitude.0 = reader.text(entry),
            2 => self.latitude.1 = reader.fractions(entry),
            3 => self.longitude.0 = reader.text(entry),
            4 => self.longitude.1 = reader.fractions(entry),
            _ => {}
        }
    }

    pub fn list_into(&self, to_utc: &dyn Fn(Local) -> Option<f64>, wanted: &mut Wanted) {
        // Some cameras write their own name into every title.
        let title = self.title.as_deref().filter(|title| {
            let title = title.to_uppercase();
            !title.ends_with("DIGITAL CAMERA") && !title.ends_with(" DSC")
        });
        wanted.text(PropertyKey::Title, self.own_title.as_deref().or(title));
        let author = self.own_author.as_ref().or(self.author.as_ref());
        wanted.text(PropertyKey::Author, author.map(String::as_str));
        if let Some(rating @ 1..=5) = self.rating {
            wanted.number(PropertyKey::Rating, rating.into());
        }
        let factor = match self.unit {
            None | Some(2) => 1.0,
            Some(3) => 2.54,
            // Only the proportions of a pixel.
            Some(_) => 0.0,
        };
        let resolution = self.resolution.unwrap_or(0.0) * factor;
        wanted.number(
            PropertyKey::Resolution,
            (resolution * 100.0).round() / 100.0,
        );
        if let Some(time) = self.time(to_utc) {
            wanted.add(
                PropertyKey::DateTaken,
                PropertyValue::Time(time.round() as i64),
            );
        }
        wanted.text(PropertyKey::CameraMaker, self.maker.as_deref());
        wanted.text(PropertyKey::CameraModel, self.model.as_deref());
        let range = self.range_of_lens();
        wanted.text(PropertyKey::Lens, self.lens.as_deref().or(range.as_deref()));
        wanted.number(PropertyKey::Aperture, self.aperture.unwrap_or(0.0));
        wanted.number(PropertyKey::ExposureTime, self.exposure.unwrap_or(0.0));
        // The highest number of 16 bits says that the real one is higher.
        let iso = self.iso.filter(|&iso| iso != 0xFFFF).or(self.iso_index);
        wanted.number(PropertyKey::Iso, iso.unwrap_or(0).into());
        wanted.number(PropertyKey::FocalLength, self.focal_length.unwrap_or(0.0));
        let latitude = degrees(&self.latitude, "S", 90.0);
        let longitude = degrees(&self.longitude, "W", 180.0);
        if let (Some(latitude), Some(longitude)) = (latitude, longitude) {
            // Exactly there, a camera has not found its place.
            if (latitude, longitude) != (0.0, 0.0) {
                wanted.add(PropertyKey::Latitude, PropertyValue::Number(latitude));
                wanted.add(PropertyKey::Longitude, PropertyValue::Number(longitude));
            }
        }
        let space = match self.color_space {
            Some(1) => Some("sRGB"),
            // Not in the standard, but in use.
            Some(2) => Some("Adobe RGB (1998)"),
            Some(_) if self.is_adobe => Some("Adobe RGB (1998)"),
            Some(0xFFFF) => Some("Uncalibrated"),
            _ => None,
        };
        wanted.text(PropertyKey::ColorSpace, space);
    }

    fn time(&self, to_utc: &dyn Fn(Local) -> Option<f64>) -> Option<f64> {
        self.taken.iter().find_map(|(time, east, parts)| {
            let mut time = Local::read(time.as_deref()?)?;
            // Digits after the decimal point of the second.
            let parts = parts.as_deref().unwrap_or_default();
            if !parts.is_empty() && parts.bytes().all(|byte| byte.is_ascii_digit()) {
                let digits: String = parts.chars().chain("00".chars()).take(3).collect();
                time.millisecond = digits.parse().unwrap_or(0);
            }
            match east.as_deref().and_then(zone) {
                Some(east) => Some(time.as_utc() - east * 60_000.0),
                None => to_utc(time),
            }
        })
    }

    /// Such as `18-55mm f/3.5-5.6`, for a lens without a name.
    fn range_of_lens(&self) -> Option<String> {
        let [short, long, wide, narrow] = self.lens_range[..] else {
            return None;
        };
        let range = |a: f64, b: f64| match (a.is_finite() && a > 0.0, b.is_finite() && b > a) {
            (true, true) => Some(format!("{a}-{b}")),
            (true, false) => Some(a.to_string()),
            _ => None,
        };
        let length = range(short, long)?;
        Some(match range(wide, narrow) {
            Some(aperture) => format!("{length}mm f/{aperture}"),
            None => format!("{length}mm"),
        })
    }
}

/// Degrees, minutes and seconds as one number.
fn degrees((side, parts): &(Option<String>, Vec<f64>), negative: &str, most: f64) -> Option<f64> {
    let &[degrees, ref rest @ ..] = parts.as_slice() else {
        return None;
    };
    let part = |at: usize| rest.get(at).copied().filter(|part| part.is_finite());
    let all = degrees + part(0).unwrap_or(0.0) / 60.0 + part(1).unwrap_or(0.0) / 3600.0;
    // Seconds have a few decimals, so more than this is only noise.
    let all = (all * 1e7).round() / 1e7;
    if !(0.0..=most).contains(&all) {
        return None;
    }
    let behind = side
        .as_deref()
        .is_some_and(|side| side.eq_ignore_ascii_case(negative));
    Some(if behind { -all } else { all })
}
