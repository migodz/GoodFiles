//! What a picture file says besides its pixels: camera, date and place, title and rights, and
//! the profile that tells which colors the values stand for.
//!
//! Everything is taken out of the bytes of one file and put into those of another one, so that
//! it does not depend on the encoder, and is the same on every computer. Contents come from
//! files that nobody checked: these functions run in the separate process.

mod exif;
mod jpeg;
mod others;
mod png;
#[cfg(test)]
mod tests;
mod tiff;
mod xmp;

#[cfg(not(windows))]
pub use exif::Tiff;
pub use tiff::write as write_tiff;

use crate::pictures::contents::Format;

/// Pixels for each metre when the picture is printed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Density {
    pub across: f64,
    pub down: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    /// Begins as a TIFF file.
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
    /// Records of IPTC, without the frame that Photoshop puts around them.
    pub iptc: Option<Vec<u8>>,
    /// ICC. Stays also without the descriptions, because it belongs to the pixels.
    pub profile: Option<Vec<u8>>,
    density: Option<Density>,
    /// Of JPEG.
    comments: Vec<Vec<u8>>,
    /// Of PNG, like the next one.
    colors: Vec<png::Chunk>,
    texts: Vec<png::Chunk>,
}

/// Of the whole contents of a file. Damaged parts are left out.
pub fn read(format: Format, file: &[u8]) -> Metadata {
    match format {
        Format::Jpeg => jpeg::read(file),
        Format::Png => png::read(file),
        Format::Tiff => tiff::read(file),
        Format::WebP => others::webp(file),
        Format::Heif | Format::Avif => others::heif(file),
        _ => Metadata::default(),
    }
}

/// Whether the file holds one picture and nothing that a new version of it would lose.
pub fn holds_one_picture(format: Format, file: &[u8]) -> bool {
    match format {
        Format::Jpeg => true,
        Format::Png => !png::moves(file),
        Format::Tiff => !tiff::has_more(file),
        _ => false,
    }
}

impl Metadata {
    /// For a new picture that stands upright and has this size.
    pub fn correct(&mut self, width: u32, height: u32) {
        let correct = |exif: Vec<u8>| exif::corrected(&exif, width, height);
        self.exif = self.exif.take().and_then(correct);
        let correct = |xmp: Vec<u8>| xmp::corrected(&xmp, width, height);
        self.xmp = self.xmp.take().and_then(correct);
    }

    /// Only what is needed to show and print the picture as it was.
    pub fn without_descriptions(self) -> Self {
        Self {
            profile: self.profile,
            density: self.density,
            colors: self.colors,
            ..Self::default()
        }
    }

    /// Whether the profile describes red, green and blue. Others, for shades of gray or for
    /// inks, no longer fit once the pixels have three colors.
    pub fn has_color_profile(&self) -> bool {
        let profile = self.profile.as_ref();
        profile.is_some_and(|profile| profile.get(16..20) == Some(b"RGB "))
    }

    fn length(&self) -> usize {
        let parts = [&self.exif, &self.xmp, &self.iptc, &self.profile];
        let texts = self.texts.iter().map(|text| &text.contents);
        let parts = parts.into_iter().flatten();
        parts.chain(&self.comments).chain(texts).map(Vec::len).sum()
    }

    /// Puts everything into the bytes that an encoder has made. `None` when they are not what
    /// an encoder makes.
    pub fn write_into(&self, format: Format, file: &[u8]) -> Option<Vec<u8>> {
        match format {
            Format::Jpeg => jpeg::write(file, self),
            Format::Png => png::write(file, self),
            _ => None,
        }
    }
}

/// XMP ends with up to several kilobytes of white space, which leaves room for changes. A
/// packet that would be too long may leave it out.
fn xmp_length(xmp: &[u8], most: usize) -> usize {
    const END: &[u8] = b"</x:xmpmeta>";
    if xmp.len() <= most {
        return xmp.len();
    }
    let end = xmp.windows(END.len()).rposition(|part| part == END);
    end.map_or(xmp.len(), |start| start + END.len())
}
