//! The picture for the editor, which is looked at for a fraction of a second.

use crate::edit::engine::Pixels;
use gf_contracts::{ErrorCode, ErrorInfo};

/// Making a JPEG or a PNG would take longer than the edit itself. This is only a head in front
/// of the pixels, and the browser has nothing to unpack either.
pub const KIND: &str = "image/bmp";

/// Of the head with a profile and transparency (`BITMAPV5HEADER`).
const HEAD: u32 = 124;
/// Of what comes before it.
const START: u32 = 14;

pub fn encode(pixels: &Pixels, profile: Option<&[u8]>) -> Result<Vec<u8>, ErrorInfo> {
    const SRGB: u32 = u32::from_be_bytes(*b"sRGB");
    const EMBEDDED: u32 = u32::from_be_bytes(*b"MBED");
    let too_large = |_| ErrorCode::TooLarge;
    let profile = profile.unwrap_or_default();
    let length = u32::try_from(pixels.data.len()).map_err(too_large)?;
    let whole = (START + HEAD) as usize + pixels.data.len() + profile.len();
    let (space, place) = match profile.is_empty() {
        true => (SRGB, 0),
        false => (EMBEDDED, HEAD + length),
    };
    let numbers = [
        // Where the pixels begin.
        START + HEAD,
        HEAD,
        pixels.width,
        // Negative: from top to bottom.
        pixels.height.wrapping_neg(),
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
    let mut file = Vec::with_capacity(whole);
    file.extend(b"BM");
    file.extend(u32::try_from(whole).map_err(too_large)?.to_le_bytes());
    file.extend([0; 4]);
    file.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
    // Primary colors and curves, which count only for a third kind of space.
    file.extend([0; 12 * 4]);
    let end = [4, place, profile.len() as u32, 0];
    file.extend(end.iter().flat_map(|number| number.to_le_bytes()));
    file.extend(&pixels.data);
    file.extend(profile);
    Ok(file)
}
