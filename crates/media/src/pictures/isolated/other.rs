//! Stands in for the decoders of Windows on other systems, where only development and tests
//! run: pictures are not made smaller but passed on as they are.

use super::headers::Header;
use super::pixels::Pixels;
use super::{Encoded, Encoding, Shown};
use crate::pictures::contents::Format;
use crate::pictures::facts::{Facts, State};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::io::Write;
use std::path::Path;

pub fn size(contents: &[u8]) -> Result<Header, ErrorInfo> {
    behave(contents);
    Err(ErrorCode::Corrupt.into())
}

/// A file beside it stands for the thumbnail that Windows has.
pub fn thumbnail(path: &Path, _: u32) -> Result<Shown, ErrorInfo> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".thumbnail");
    let bytes = std::fs::read(beside).map_err(|error| ErrorInfo::from_io(&error))?;
    let format = Format::of(&bytes).ok_or(ErrorCode::Unsupported)?;
    let header = super::headers::read(format, &mut std::io::Cursor::new(&bytes));
    let (width, height) = header.ok_or(ErrorCode::Corrupt)?.shown();
    Ok(Shown {
        facts: Facts {
            state: State::Thumbnail,
            width,
            height,
            duration_ms: 0,
            approximate: true,
        },
        picture: Some(decode(&bytes, header, None, 0)?),
    })
}

pub fn cover(_: &Path, _: u32) -> Result<Shown, ErrorInfo> {
    Err(ErrorCode::Unsupported.into())
}

pub fn decode(
    contents: &[u8],
    header: Option<Header>,
    _: Option<(u32, u32)>,
    _: u32,
) -> Result<Encoded, ErrorInfo> {
    behave(contents);
    let encoding = match Format::of(contents) {
        _ if header.is_none() => return Err(ErrorCode::Corrupt.into()),
        Some(Format::Jpeg) => Encoding::Jpeg,
        Some(Format::Png) => Encoding::Png,
        _ => return Err(ErrorCode::Unsupported.into()),
    };
    Ok(Encoded {
        encoding,
        bytes: contents.to_owned(),
    })
}

/// Always as PNG.
pub fn encode(pixels: &Pixels, _: bool) -> Result<Encoded, ErrorInfo> {
    let line = pixels.width as usize * pixels.channels;
    let mut lines = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut write = || {
        for line in pixels.data.chunks_exact(line.max(1)) {
            // Not compared with the line above.
            lines.write_all(&[0])?;
            let mut line = line.to_vec();
            line.chunks_exact_mut(pixels.channels)
                .for_each(|pixel| pixel.swap(0, 2));
            lines.write_all(&line)?;
        }
        lines.try_finish()
    };
    write().map_err(|error| ErrorInfo::from_io(&error))?;
    let mut head = [pixels.width.to_be_bytes(), pixels.height.to_be_bytes()].concat();
    head.extend([8, if pixels.channels == 4 { 6 } else { 2 }, 0, 0, 0]);
    let data = lines.get_ref();
    let mut bytes = b"\x89PNG\r\n\x1A\n".to_vec();
    for (kind, contents) in [(b"IHDR", &head), (b"IDAT", data), (b"IEND", &vec![])] {
        let mut sum = flate2::Crc::new();
        sum.update(kind);
        sum.update(contents);
        bytes.extend((contents.len() as u32).to_be_bytes());
        bytes.extend(kind);
        bytes.extend(contents);
        bytes.extend(sum.sum().to_be_bytes());
    }
    Ok(Encoded {
        encoding: Encoding::Png,
        bytes,
    })
}

/// Tests need files that take long or end the process.
fn behave(contents: &[u8]) {
    if contents.ends_with(b"gf-test:slow") {
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    if contents.ends_with(b"gf-test:crash") {
        std::process::abort();
    }
}
