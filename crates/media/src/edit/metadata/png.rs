//! The chunks of a PNG file that are not the picture.

use super::{Density, Metadata};
use flate2::Compression;
use flate2::Crc;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use std::io::{Read, Write};

const HEAD: &[u8] = b"\x89PNG\r\n\x1A\n";
const XMP: &[u8] = b"XML:com.adobe.xmp\0";
/// No real profile is longer.
const LONGEST_PROFILE: u64 = 16 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub kind: [u8; 4],
    pub contents: Vec<u8>,
}

fn chunks(file: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut rest = file.strip_prefix(HEAD).unwrap_or_default();
    std::iter::from_fn(move || {
        let length = u32::from_be_bytes(*rest.first_chunk()?) as usize;
        let kind = *rest.get(4..)?.first_chunk()?;
        let end = length.checked_add(8)?;
        let contents = rest.get(8..end)?;
        rest = rest.get(end + 4..)?;
        Some((kind, contents))
    })
}

/// Whether the file is an animation, of which a changed copy would keep only one picture.
pub fn moves(file: &[u8]) -> bool {
    let mut before = chunks(file).take_while(|(kind, _)| kind != b"IDAT");
    before.any(|(kind, _)| &kind == b"acTL")
}

pub fn read(file: &[u8]) -> Metadata {
    let mut found = Metadata::default();
    for (kind, contents) in chunks(file) {
        let chunk = || Chunk {
            kind,
            contents: contents.to_vec(),
        };
        match &kind {
            b"eXIf" => found.exif = Some(contents.to_vec()),
            b"iCCP" => found.profile = profile(contents),
            // Which colors the values stand for, without a profile.
            b"sRGB" | b"gAMA" | b"cHRM" | b"cICP" => found.colors.push(chunk()),
            b"pHYs" => {
                if let [a, b, c, d, e, f, g, h, 1] = *contents {
                    let side = |bytes| f64::from(u32::from_be_bytes(bytes));
                    found.density = Some(Density {
                        across: side([a, b, c, d]),
                        down: side([e, f, g, h]),
                    });
                }
            }
            b"iTXt" if contents.starts_with(XMP) => {
                // Not compressed, without language and translated name.
                let xmp = contents[XMP.len()..].strip_prefix(b"\0\0\0\0");
                found.xmp = xmp.map(<[u8]>::to_vec);
            }
            // Old programs hide EXIF data here, which would keep the old orientation.
            b"tEXt" | b"zTXt" | b"iTXt" if !contents.starts_with(b"Raw profile type ") => {
                found.texts.push(chunk());
            }
            _ => {}
        }
    }
    found
}

fn profile(contents: &[u8]) -> Option<Vec<u8>> {
    let name = contents.iter().position(|&byte| byte == 0)?;
    let mut profile = Vec::new();
    let packed = ZlibDecoder::new(contents.get(name + 2..)?);
    packed
        .take(LONGEST_PROFILE)
        .read_to_end(&mut profile)
        .ok()?;
    Some(profile)
}

/// Puts the descriptions into a file that an encoder has made, in the place of its own.
/// `None` when the file is not what an encoder makes.
pub fn write(file: &[u8], metadata: &Metadata) -> Option<Vec<u8>> {
    let mut result = Vec::with_capacity(file.len() + metadata.length() + 1024);
    result.extend(HEAD);
    let mut parts = chunks(file);
    let (b"IHDR", head) = parts.next().as_ref().map(|(kind, head)| (kind, *head))? else {
        return None;
    };
    add(&mut result, b"IHDR", head)?;
    if let Some(profile) = &metadata.profile {
        let mut packed = ZlibEncoder::new(b"profile\0\0".to_vec(), Compression::default());
        packed.write_all(profile).ok()?;
        add(&mut result, b"iCCP", &packed.finish().ok()?)?;
    } else {
        for chunk in &metadata.colors {
            add(&mut result, &chunk.kind, &chunk.contents)?;
        }
    }
    if let Some(density) = &metadata.density {
        let side = |per_metre: f64| (per_metre.round() as u32).to_be_bytes();
        let density = [&side(density.across)[..], &side(density.down), &[1]].concat();
        add(&mut result, b"pHYs", &density)?;
    }
    if let Some(exif) = &metadata.exif {
        add(&mut result, b"eXIf", exif)?;
    }
    if let Some(xmp) = &metadata.xmp {
        add(&mut result, b"iTXt", &[XMP, b"\0\0\0\0", xmp].concat())?;
    }
    for chunk in &metadata.texts {
        add(&mut result, &chunk.kind, &chunk.contents)?;
    }
    let mut ended = false;
    for (kind, contents) in parts {
        if matches!(&kind, b"PLTE" | b"tRNS" | b"IDAT" | b"IEND") {
            add(&mut result, &kind, contents)?;
            ended = &kind == b"IEND";
        }
    }
    ended.then_some(result)
}

fn add(file: &mut Vec<u8>, kind: &[u8; 4], contents: &[u8]) -> Option<()> {
    let mut sum = Crc::new();
    sum.update(kind);
    sum.update(contents);
    file.extend(u32::try_from(contents.len()).ok()?.to_be_bytes());
    file.extend(kind);
    file.extend(contents);
    file.extend(sum.sum().to_be_bytes());
    Some(())
}
