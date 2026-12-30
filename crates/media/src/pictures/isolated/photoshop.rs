//! Photoshop files (PSD and PSB): their layers, and the picture of all layers together that
//! Photoshop stores for other programs. Windows has no decoder for them.

use super::headers::{Header, bytes};
use super::pixels::{Pixels, fit};
use crate::text::plain::encoding_of;
use gf_contracts::ErrorCode;
use gf_contracts::media::{Layer, LayerKind, Layers};
use std::io::{Read, Seek, SeekFrom};

const MOST_LAYERS: usize = 200;
/// Longest side that the format allows.
const LONGEST_SIDE: u32 = 300_000;
const LONGEST_NAME: usize = 255;

/// The beginning of a file, and where its parts are.
struct Layout {
    /// Lengths of 8 bytes in some places.
    big: bool,
    channels: u16,
    width: u32,
    height: u32,
    depth: u16,
    mode: u16,
    palette: u64,
    /// Start and end of the part with the layers.
    layers: (u64, u64),
}

/// Color modes that can be shown. The others need profiles.
const GRAY: u16 = 1;
const INDEXED: u16 = 2;
const RGB: u16 = 3;
const CMYK: u16 = 4;
const DUOTONE: u16 = 8;

fn two(file: &mut impl Read) -> Option<u16> {
    bytes(file).map(u16::from_be_bytes)
}

fn four(file: &mut impl Read) -> Option<u32> {
    bytes(file).map(u32::from_be_bytes)
}

fn length(file: &mut impl Read, wide: bool) -> Option<u64> {
    match wide {
        true => bytes(file).map(u64::from_be_bytes),
        false => four(file).map(u64::from),
    }
}

fn go_to(file: &mut impl Seek, position: u64) -> Option<()> {
    file.seek(SeekFrom::Start(position)).ok().map(drop)
}

/// Passes over a part that begins with its length. Returns where its contents begin and end.
fn part(file: &mut (impl Read + Seek), wide: bool) -> Option<(u64, u64)> {
    let length = length(file, wide)?;
    let start = file.stream_position().ok()?;
    let end = start.checked_add(length)?;
    go_to(file, end)?;
    Some((start, end))
}

impl Layout {
    fn read(file: &mut (impl Read + Seek)) -> Option<Self> {
        file.rewind().ok()?;
        let [b'8', b'B', b'P', b'S', 0, version @ (1 | 2)] = bytes(file)? else {
            return None;
        };
        let _: [u8; 6] = bytes(file)?;
        let channels = two(file)?;
        let (height, width) = (four(file)?, four(file)?);
        let (depth, mode) = (two(file)?, two(file)?);
        let sides = 1..=LONGEST_SIDE;
        if !sides.contains(&width) || !sides.contains(&height) {
            return None;
        }
        let big = version == 2;
        let (palette, _) = part(file, false)?;
        part(file, false)?;
        Some(Self {
            big,
            channels,
            width,
            height,
            depth,
            mode,
            palette,
            layers: part(file, big)?,
        })
    }
}

pub fn size(file: &mut (impl Read + Seek)) -> Option<Header> {
    let layout = Layout::read(file)?;
    Some(Header {
        width: layout.width,
        height: layout.height,
        orientation: 1,
    })
}

/// `None` when there are none.
pub fn layers(file: &mut (impl Read + Seek)) -> Option<Layers> {
    let layout = Layout::read(file)?;
    let start = find_layers(file, &layout)?;
    go_to(file, start)?;
    // A negative number says something about transparency.
    let count = two(file)?.cast_signed().unsigned_abs();
    let mut all = Vec::new();
    for _ in 0..count {
        let Some(layer) = layer(file, layout.big) else {
            break;
        };
        all.extend(layer);
    }
    let total = u32::try_from(all.len()).ok().filter(|&total| total > 0)?;
    // The file begins with the lowest one. A group is stored above what is inside it.
    all.reverse();
    all.truncate(MOST_LAYERS);
    Some(Layers { items: all, total })
}

/// Where the number of layers stands. With more than 8 bits for each color it is in a block
/// of its own behind an empty list.
fn find_layers(file: &mut (impl Read + Seek), layout: &Layout) -> Option<u64> {
    let (start, end) = layout.layers;
    go_to(file, start)?;
    let (start, after) = part(file, layout.big)?;
    if after > start {
        return Some(start);
    }
    // Something about masks.
    part(file, false)?;
    while file.stream_position().ok()? + 12 <= end {
        let (key, start, _) = block(file, layout.big)?;
        if matches!(&key, b"Lr16" | b"Lr32" | b"Layr") {
            return Some(start);
        }
    }
    None
}

/// Name, start and end of a block with further information, and passes over it.
fn block(file: &mut (impl Read + Seek), big: bool) -> Option<([u8; 4], u64, u64)> {
    let (b"8BIM" | b"8B64") = &bytes(file)? else {
        return None;
    };
    let key: [u8; 4] = bytes(file)?;
    let long = [
        b"LMsk", b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mt32", b"Mtrn", b"Alph", b"FMsk", b"lnk2",
        b"FEid", b"FXid", b"PxSD",
    ];
    let (start, end) = part(file, big && long.contains(&&key))?;
    if end % 2 == 1 {
        go_to(file, end + 1)?;
    }
    Some((key, start, end))
}

/// Reads one layer, or nothing for the mark at the lower end of a group. Fails when the file
/// is damaged here.
fn layer(file: &mut (impl Read + Seek), big: bool) -> Option<Option<Layer>> {
    let _: [u8; 16] = bytes(file)?;
    let channels = two(file)?;
    let each = if big { 10 } else { 6 };
    file.seek_relative(i64::from(channels) * each).ok()?;
    let [b'8', b'B', b'I', b'M', ..] = bytes::<12>(file)? else {
        return None;
    };
    let length = length(file, false)?;
    let end = file.stream_position().ok()?.checked_add(length)?;
    // A mask, and how the layer mixes with the others.
    part(file, false)?;
    part(file, false)?;
    let [name_length] = bytes(file)?;
    let mut name = vec![0; name_length.into()];
    file.read_exact(&mut name).ok()?;
    // Together with its length, the name fills groups of four bytes.
    file.seek_relative(3 - i64::from(name_length % 4)).ok()?;
    let mut name = encoding_of(&name, true)
        .decode_without_bom_handling(&name)
        .0
        .into_owned();
    let mut found = Marks::default();
    while file.stream_position().ok()? + 12 <= end {
        // Whatever is wrong in here concerns only this layer.
        let Some((key, start, block_end)) = block(file, big) else {
            break;
        };
        let after = file.stream_position().ok()?;
        go_to(file, start)?;
        match &key {
            b"luni" => name = long_name(file, block_end - start).unwrap_or(name),
            b"lsct" | b"lsdk" => match four(file)? {
                1 | 2 => found.group = true,
                3 => found.end = true,
                _ => {}
            },
            key => found.see(key),
        }
        go_to(file, after)?;
    }
    go_to(file, end)?;
    if found.end {
        return Some(None);
    }
    let clean = |c: char| if c.is_control() { ' ' } else { c };
    Some(Some(Layer {
        name: name.chars().map(clean).take(LONGEST_NAME).collect(),
        kind: found.kind(),
    }))
}

fn long_name(file: &mut impl Read, room: u64) -> Option<String> {
    let units = u64::from(four(file)?).min(room / 2);
    let mut name = Vec::new();
    // A longer one is cut anyway.
    let most = units.min(LONGEST_NAME as u64) * 2;
    file.take(most).read_to_end(&mut name).ok()?;
    let units = name
        .as_chunks()
        .0
        .iter()
        .map(|&unit| u16::from_be_bytes(unit));
    let name = char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
    // Some programs count the zero at the end.
    let name: String = name.take_while(|&c| c != '\0').collect();
    Some(name)
}

/// What the blocks of a layer tell about its kind.
#[derive(Default)]
struct Marks {
    group: bool,
    end: bool,
    text: bool,
    object: bool,
    adjustment: bool,
    fill: bool,
    path: bool,
    drawn: bool,
}

impl Marks {
    fn see(&mut self, key: &[u8; 4]) {
        match key {
            b"TySh" | b"tySh" => self.text = true,
            b"SoLd" | b"SoLE" | b"PlLd" | b"plLd" => self.object = true,
            b"vmsk" | b"vsms" => self.path = true,
            b"vscg" | b"vstk" | b"vogk" => self.drawn = true,
            b"SoCo" | b"GdFl" | b"PtFl" => self.fill = true,
            b"brit" | b"CgEd" | b"levl" | b"curv" | b"expA" | b"vibA" | b"hue " | b"hue2"
            | b"blnc" | b"blwh" | b"phfl" | b"mixr" | b"clrL" | b"nvrt" | b"post" | b"thrs"
            | b"grdm" | b"selc" => self.adjustment = true,
            _ => {}
        }
    }

    fn kind(&self) -> LayerKind {
        if self.group {
            LayerKind::Group
        } else if self.text {
            LayerKind::Text
        } else if self.object {
            LayerKind::SmartObject
        } else if self.path && (self.drawn || self.fill) {
            LayerKind::Shape
        } else if self.adjustment || self.fill {
            // Photoshop has both in one menu.
            LayerKind::Adjustment
        } else {
            LayerKind::Picture
        }
    }
}

/// The picture of all layers together. It is made smaller line by line, because such files are
/// larger than others.
pub fn merged(file: &mut (impl Read + Seek), step: u32) -> Result<Pixels, ErrorCode> {
    let layout = Layout::read(file).ok_or(ErrorCode::Corrupt)?;
    let planes = match layout.mode {
        GRAY | DUOTONE | INDEXED => 1,
        RGB => 3,
        CMYK => 4,
        _ => return Err(ErrorCode::Unsupported),
    };
    if !matches!(layout.depth, 8 | 16) {
        return Err(ErrorCode::Unsupported);
    }
    if layout.channels < planes {
        return Err(ErrorCode::Corrupt);
    }
    let palette = match layout.mode {
        INDEXED => Some(palette(file, &layout).ok_or(ErrorCode::Corrupt)?),
        _ => None,
    };
    let (_, start) = layout.layers;
    go_to(file, start).ok_or(ErrorCode::Corrupt)?;
    let packed = match two(file) {
        Some(0) => false,
        Some(1) => true,
        Some(_) => return Err(ErrorCode::Unsupported),
        None => return Err(ErrorCode::Corrupt),
    };
    let target = fit(layout.width, layout.height, step);
    let size = (layout.width, layout.height);
    let shrunk = || Shrunk::new(size, target);
    let mut shown: Vec<_> = (0..planes.max(palette.map_or(0, |_| 3)))
        .map(|_| shrunk())
        .collect();
    let mut lines = Lines::new(file, &layout, planes, packed).ok_or(ErrorCode::Corrupt)?;
    let mut colored = Vec::new();
    for plane in 0..usize::from(planes) {
        for _ in 0..layout.height {
            let line = lines.next(file).ok_or(ErrorCode::Corrupt)?;
            let Some(palette) = &palette else {
                shown[plane].add(line);
                continue;
            };
            for (color, shown) in palette.as_chunks::<256>().0.iter().zip(&mut shown) {
                colored.clear();
                colored.extend(line.iter().map(|&number| color[usize::from(number)]));
                shown.add(&colored);
            }
        }
    }
    let planes: Vec<_> = shown.iter().map(|one| one.pixels.as_slice()).collect();
    let mut data = Vec::with_capacity(target.0 as usize * target.1 as usize * 3);
    for at in 0..target.0 as usize * target.1 as usize {
        data.extend(match *planes.as_slice() {
            // As much light as neither the ink nor the black takes away.
            [cyan, magenta, yellow, black] => [yellow, magenta, cyan].map(|ink| {
                let light = u16::from(ink[at]) * u16::from(black[at]);
                (light / 255) as u8
            }),
            [red, green, blue] => [blue[at], green[at], red[at]],
            [gray, ..] => [gray[at]; 3],
            [] => [0; 3],
        });
    }
    Ok(Pixels {
        width: target.0,
        height: target.1,
        channels: 3,
        data,
    })
}

/// 256 times red, then green, then blue.
fn palette(file: &mut (impl Read + Seek), layout: &Layout) -> Option<[u8; 768]> {
    go_to(file, layout.palette)?;
    bytes(file)
}

/// The lines of the merged picture, one plane after another.
struct Lines {
    /// How long each line is in the file; none when all have the same length.
    packed: Option<std::vec::IntoIter<u32>>,
    deep: bool,
    stored: Vec<u8>,
    line: Vec<u8>,
    /// Bytes of a line that is not packed.
    length: usize,
}

impl Lines {
    /// `file` stands behind the mark that tells whether lines are packed.
    fn new(
        file: &mut (impl Read + Seek),
        layout: &Layout,
        planes: u16,
        packed: bool,
    ) -> Option<Self> {
        let deep = layout.depth == 16;
        let mut lengths = None;
        if packed {
            let each = if layout.big { 4 } else { 2 };
            let count = |planes: u16| u64::from(planes) * u64::from(layout.height);
            let start = file.stream_position().ok()?;
            let mut table = Vec::new();
            let needed = count(planes) * each;
            file.take(needed).read_to_end(&mut table).ok()?;
            if table.len() as u64 != needed {
                return None;
            }
            let all: Vec<u32> = if layout.big {
                let all = table.as_chunks().0.iter();
                all.map(|&one| u32::from_be_bytes(one)).collect()
            } else {
                let all = table.as_chunks().0.iter();
                all.map(|&one| u16::from_be_bytes(one).into()).collect()
            };
            go_to(file, start + count(layout.channels) * each)?;
            lengths = Some(all.into_iter());
        }
        Some(Self {
            packed: lengths,
            deep,
            stored: Vec::new(),
            line: Vec::new(),
            length: layout.width as usize * if deep { 2 } else { 1 },
        })
    }

    fn next(&mut self, file: &mut impl Read) -> Option<&[u8]> {
        match &mut self.packed {
            Some(lengths) => {
                // Packing never makes a line twice as long.
                let length = lengths.next()? as usize;
                if length > self.length * 2 + 2 {
                    return None;
                }
                self.stored.resize(length, 0);
                file.read_exact(&mut self.stored).ok()?;
                unpack(&self.stored, self.length, &mut self.line);
            }
            None => {
                self.line.resize(self.length, 0);
                file.read_exact(&mut self.line).ok()?;
            }
        }
        if self.deep {
            // The first of the two bytes is what a screen can show.
            for at in 0..self.length / 2 {
                self.line[at] = self.line[at * 2];
            }
            self.line.truncate(self.length / 2);
        }
        Some(&self.line)
    }
}

/// Runs of equal bytes and of different ones. What is missing at the end stays black.
fn unpack(mut from: &[u8], length: usize, to: &mut Vec<u8>) {
    to.clear();
    while to.len() < length
        && let Some((&mark, rest)) = from.split_first()
    {
        from = rest;
        match mark {
            0..=127 => {
                let (run, rest) = from.split_at(from.len().min(usize::from(mark) + 1));
                to.extend(run);
                from = rest;
            }
            128 => {}
            129.. => {
                let Some((&byte, rest)) = from.split_first() else {
                    break;
                };
                to.resize(to.len() + 257 - usize::from(mark), byte);
                from = rest;
            }
        }
    }
    to.resize(length, 0);
}

/// One plane of a picture that is made smaller while its lines arrive. Each pixel is the
/// average of those in its place.
struct Shrunk {
    pixels: Vec<u8>,
    size: (u32, u32),
    target: (u32, u32),
    /// Lines that have arrived.
    lines: u32,
    /// For the line of the target that is being made.
    sums: Vec<u64>,
    counts: Vec<u64>,
}

impl Shrunk {
    fn new(size: (u32, u32), target: (u32, u32)) -> Self {
        let width = target.0 as usize;
        Self {
            pixels: Vec::with_capacity(width * target.1 as usize),
            size,
            target,
            lines: 0,
            sums: vec![0; width],
            counts: vec![0; width],
        }
    }

    fn add(&mut self, line: &[u8]) {
        if self.size == self.target {
            self.pixels.extend(line);
            return;
        }
        let (width, target) = (u64::from(self.size.0), u64::from(self.target.0));
        for (x, &value) in (0_u64..).zip(line) {
            let at = (x * target / width) as usize;
            self.sums[at] += u64::from(value);
            self.counts[at] += 1;
        }
        self.lines += 1;
        let place = |line: u32| {
            let line = u64::from(line) * u64::from(self.target.1);
            line / u64::from(self.size.1)
        };
        if self.lines == self.size.1 || place(self.lines) > place(self.lines - 1) {
            let sums = self.sums.iter_mut().zip(&mut self.counts);
            self.pixels.extend(sums.map(|(sum, count)| {
                let average = (*sum + *count / 2) / (*count).max(1);
                (*sum, *count) = (0, 0);
                average as u8
            }));
        }
    }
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
    fn layers_come_from_the_top_with_their_kinds() {
        for name in ["layers.psd", "layers.psb"] {
            let found = layers(&mut Cursor::new(picture(name))).unwrap();
            let kinds: Vec<_> = found
                .items
                .iter()
                .map(|layer| (layer.name.as_str(), layer.kind))
                .collect();
            assert_eq!(
                kinds,
                [
                    ("嵌入", LayerKind::SmartObject),
                    ("曲线", LayerKind::Adjustment),
                    ("分组", LayerKind::Group),
                    ("标题", LayerKind::Text),
                    ("形状", LayerKind::Shape),
                    ("Background", LayerKind::Picture),
                ],
                "{name}"
            );
            assert_eq!(found.total, 6);
        }
    }

    #[test]
    fn the_merged_picture_is_shown_at_every_size() {
        for name in ["layers.psd", "layers.psb"] {
            let file = picture(name);
            assert_eq!(size(&mut Cursor::new(&file)).unwrap().shown(), (48, 32));
            for (step, width, height) in [(100, 48, 32), (24, 24, 16), (7, 7, 5), (1, 1, 1)] {
                let shown = merged(&mut Cursor::new(&file), step).unwrap();
                assert_eq!((shown.width, shown.height), (width, height));
                assert_eq!(shown.data.len(), (width * height * 3) as usize);
                if width > 1 {
                    // Blue, green and red of the first and of the last pixel.
                    assert_eq!(shown.data[..3], [30, 30, 220], "{name} {step}");
                    assert_eq!(shown.data[shown.data.len() - 3..], [240; 3]);
                }
            }
        }
    }

    #[test]
    fn other_color_modes_are_shown_as_well() {
        let file = |mode: u16, palette: &[u8], channels: u16, data: &[u8]| {
            let mut file = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
            file.extend(channels.to_be_bytes());
            file.extend([0, 0, 0, 1, 0, 0, 0, 2, 0, 8]);
            file.extend(mode.to_be_bytes());
            file.extend((palette.len() as u32).to_be_bytes());
            file.extend(palette);
            file.extend([0; 8 + 2]);
            file.extend(data);
            merged(&mut Cursor::new(file), 100).map(|shown| shown.data)
        };
        assert_eq!(
            file(GRAY, &[], 1, &[9, 200]).unwrap(),
            [9, 9, 9, 200, 200, 200]
        );
        let mut palette = [0; 768];
        (palette[5], palette[256 + 5], palette[512 + 5]) = (1, 2, 3);
        assert_eq!(
            file(INDEXED, &palette, 1, &[5, 0]).unwrap(),
            [3, 2, 1, 0, 0, 0]
        );
        // No ink at all, and full cyan.
        let inks = [255, 0, 255, 255, 255, 255, 255, 255];
        let white_and_cyan = [255, 255, 255, 255, 255, 0];
        assert_eq!(file(CMYK, &[], 4, &inks).unwrap(), white_and_cyan);
        assert_eq!(file(9, &[], 3, &[0; 6]), Err(ErrorCode::Unsupported));
        assert_eq!(file(RGB, &[], 3, &[0; 5]), Err(ErrorCode::Corrupt));
        assert_eq!(file(RGB, &[], 1, &[0; 6]), Err(ErrorCode::Corrupt));
        assert_eq!(file(INDEXED, &[], 1, &[0; 2]), Err(ErrorCode::Corrupt));
    }

    #[test]
    fn only_the_upper_layers_of_many_are_named() {
        let mut file = b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x01\0\0\0\x01\0\x08\0\x03".to_vec();
        file.extend([0; 8]);
        let mut records = (-300_i16).to_be_bytes().to_vec();
        for number in 0..300 {
            records.extend([0; 18]);
            records.extend(b"8BIMnorm\xFF\0\0\0");
            records.extend([0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0, 0]);
            records.extend(format!("\x03{number:03}").as_bytes());
        }
        file.extend((records.len() as u32 + 8).to_be_bytes());
        file.extend((records.len() as u32).to_be_bytes());
        file.extend(records);
        file.extend([0; 4]);
        let found = layers(&mut Cursor::new(file)).unwrap();
        assert_eq!((found.items.len(), found.total), (200, 300));
        assert_eq!(found.items[0].name, "299");
        assert_eq!(found.items[199].name, "100");
    }

    #[test]
    fn damaged_files_end_in_an_answer() {
        for name in ["layers.psd", "layers.psb"] {
            let whole = picture(name);
            for end in 0..whole.len().min(1300) {
                let mut file = Cursor::new(&whole[..end]);
                let _ = (layers(&mut file), merged(&mut file, 20));
            }
            for at in 0..whole.len().min(1300) {
                for value in [0, 1, 0x7F, 0xFF] {
                    let mut changed = whole.clone();
                    changed[at] = value;
                    let mut file = Cursor::new(changed);
                    let _ = (size(&mut file), layers(&mut file));
                    // Its size may be anything now, so the picture is not made.
                    if at > 26 {
                        let _ = merged(&mut file, 20);
                    }
                }
            }
        }
    }
}
