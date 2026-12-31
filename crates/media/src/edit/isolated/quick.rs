//! The picture for the editor, which is looked at for a fraction of a second.

use gf_contracts::{ErrorCode, ErrorInfo};

/// Making a JPEG or a PNG would take longer than the edit itself. This is only a head in front
/// of the pixels, and the browser has nothing to unpack either.
pub const KIND: &str = "image/bmp";

/// Of the head with a profile and transparency (`BITMAPV5HEADER`).
const HEAD: u32 = 124;
/// Of what comes before it.
const START: u32 = 14;

/// Bytes in front of the pixels.
pub const ROOM: usize = (START + HEAD) as usize;

/// Makes a file of pixels that come after [`ROOM`] bytes.
pub fn finish(
    (width, height): (u32, u32),
    mut file: Vec<u8>,
    profile: Option<&[u8]>,
) -> Result<Vec<u8>, ErrorInfo> {
    const SRGB: u32 = u32::from_be_bytes(*b"sRGB");
    const EMBEDDED: u32 = u32::from_be_bytes(*b"MBED");
    let profile = profile.unwrap_or_default();
    file.extend(profile);
    // All numbers in the head are below this one.
    let whole = u32::try_from(file.len()).map_err(|_| ErrorCode::TooLarge)?;
    let length = whole - START - HEAD - profile.len() as u32;
    let (space, place) = match profile.is_empty() {
        true => (SRGB, 0),
        false => (EMBEDDED, HEAD + length),
    };
    let numbers = [
        // Where the pixels begin.
        START + HEAD,
        HEAD,
        width,
        // Negative: from top to bottom.
        height.wrapping_neg(),
        // One plane with 32 bits, in which the colors lie as told below.
        1 | 32 << 16,
        3,
        length,
        // Resolution and number of colors.
        0,
        0,
        0,
        0,
        0x0000_00FF,
        0x0000_FF00,
        0x00FF_0000,
        0xFF00_0000,
        space,
    ];
    let end = [4, place, profile.len() as u32, 0];
    let mut head = [0; ROOM];
    head[..2].copy_from_slice(b"BM");
    head[2..6].copy_from_slice(&whole.to_le_bytes());
    // Between them are primary colors and curves, which count only for a third kind of space.
    for (from, numbers) in [(10, &numbers[..]), (ROOM - 16, &end[..])] {
        for (out, number) in head[from..].as_chunks_mut().0.iter_mut().zip(numbers) {
            *out = number.to_le_bytes();
        }
    }
    file[..ROOM].copy_from_slice(&head);
    Ok(file)
}
