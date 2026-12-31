//! The side of the separate process: decodes, edits and encodes.
//!
//! The values of the pixels stay in the color space of the file, and its profile goes with
//! them, into the saved picture as well as into the preview. So nothing is lost of a picture
//! with more colors than a screen shows, and both look the same. The adjustments treat the
//! values as those of sRGB, whose steps are the same as in Display P3 and close to them in
//! Adobe RGB. Only pictures for print are converted to sRGB.

mod bases;
#[cfg(not(windows))]
#[path = "other.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
mod quick;
#[cfg(test)]
mod tests;

use super::engine::{self, Pixels};
use super::metadata::{self, Metadata, holds_one_picture, write_tiff};
use crate::pictures::contents::Format;
use crate::pictures::isolated::{Opened, pixels, with_file};
use bases::Bases;
use gf_contracts::media::{EditSuggestion, Histogram, ImageEdit, ImageFormat};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_worker::{Answer, Call, FilePath, Services};
pub use quick::KIND;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// Bytes of the pixels before and after an edit. The process may use 2 GB.
const MOST_BYTES: u64 = 1536 << 20;
/// Above this quality, a JPEG also keeps the sharpness of its colors.
const HIGH_QUALITY: u8 = 90;

/// What has to be known before a picture is saved.
pub enum Look {}

impl Call for Look {
    const NAME: &'static str = "media.lookAtPicture";
    type Params = FilePath;
    type Result = Looked;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looked {
    /// As the picture is shown.
    pub width: u32,
    pub height: u32,
    /// `None` when files of this format cannot be written.
    pub format: Option<ImageFormat>,
    /// See `Preview::Image`.
    pub replaceable: bool,
}

/// Edits a reduced picture for the screen.
pub enum Show {}

impl Call for Show {
    const NAME: &'static str = "media.showEdit";
    type Params = View;
    /// The binary contents are the picture, as [`quick::KIND`].
    type Result = ();
}

pub enum Count {}

impl Call for Count {
    const NAME: &'static str = "media.countEdit";
    type Params = View;
    type Result = Histogram;
}

pub enum Suggest {}

impl Call for Suggest {
    const NAME: &'static str = "media.suggestFor";
    type Params = View;
    type Result = EditSuggestion;
}

/// An edit of a picture, seen from a distance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct View {
    pub file: FilePath,
    /// The longer side of the picture before the edit has at least so many pixels, if there
    /// are so many.
    pub step: u32,
    pub edit: ImageEdit,
}

/// Edits the whole picture and makes a file of it.
pub enum Make {}

impl Call for Make {
    const NAME: &'static str = "media.makePicture";
    /// A hundred million pixels with every adjustment, on a slow computer.
    const LIMIT: Option<Duration> = Some(Duration::from_secs(60));
    type Params = Wanted;
    /// The binary contents are the file.
    type Result = Made;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wanted {
    pub file: FilePath,
    pub edit: ImageEdit,
    pub format: ImageFormat,
    /// 1 to 100, for JPEG.
    pub quality: u8,
    pub keep_metadata: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub width: u32,
    pub height: u32,
}

/// Pixels of a file, as they are shown.
struct Decoded {
    pixels: Pixels,
    /// Of the pixels. Found by the decoder, for formats that `metadata` does not know.
    profile: Option<Vec<u8>>,
    /// The values are no longer those of the file but sRGB.
    converted: bool,
}

pub fn register(services: &mut Services) {
    services.add::<Look>(|task, file| Ok(look(&file.0, &|| task.alive())?.into()));
    services.add::<Make>(|task, wanted| {
        let (result, bytes) = make(&wanted, &|| task.alive())?;
        Ok(Answer { result, bytes })
    });
    let bases = Rc::new(RefCell::new(Bases::default()));
    let kept = bases.clone();
    services.add::<Show>(move |task, view| {
        let mut bases = kept.borrow_mut();
        let base = bases.get(&view.file.0, view.step, &|| task.alive())?;
        let edit = for_the_screen(view.edit);
        let (size, shown) = engine::render_behind(quick::ROOM, &base.pixels, &edit, base.scale)?;
        Ok(Answer {
            result: (),
            bytes: quick::finish(size, shown, base.profile.as_deref())?,
        })
    });
    let kept = bases.clone();
    services.add::<Count>(move |task, view| {
        let mut bases = kept.borrow_mut();
        let base = bases.get(&view.file.0, view.step, &|| task.alive())?;
        let shown = engine::render(&base.pixels, &for_the_screen(view.edit), base.scale)?;
        Ok(engine::histogram(&shown).into())
    });
    services.add::<Suggest>(move |task, view| {
        let mut bases = bases.borrow_mut();
        let base = bases.get(&view.file.0, view.step, &|| task.alive())?;
        let turned = ImageEdit {
            quarter_turns: view.edit.quarter_turns,
            flip_horizontal: view.edit.flip_horizontal,
            flip_vertical: view.edit.flip_vertical,
            ..ImageEdit::default()
        };
        if turned == ImageEdit::default() {
            return Ok(engine::suggest(&base.pixels).into());
        }
        let turned = engine::render(&base.pixels, &turned, base.scale)?;
        Ok(engine::suggest(&turned).into())
    });
}

/// The size after cropping only counts for saving.
fn for_the_screen(edit: ImageEdit) -> ImageEdit {
    ImageEdit {
        output_width: None,
        output_height: None,
        ..edit
    }
}

pub fn look(path: &Path, alive: &dyn Fn()) -> Result<Looked, ErrorInfo> {
    with_file(path, alive, |file| {
        if !file.is_picture() {
            return Err(ErrorCode::Unsupported.into());
        }
        let (width, height) = file.size()?.shown();
        Ok(Looked {
            width,
            height,
            format: format_of(file),
            replaceable: replaceable(file)?,
        })
    })
}

/// `None` when files of this format cannot be written.
fn format_of(file: &Opened) -> Option<ImageFormat> {
    match file.format? {
        Format::Jpeg => Some(ImageFormat::Jpeg),
        Format::Png => Some(ImageFormat::Png),
        Format::Tiff if !file.is_raw() => Some(ImageFormat::Tiff),
        _ => None,
    }
}

/// See `Preview::Image`. Also for the previews, so that both say the same.
pub fn replaceable(file: &mut Opened) -> Result<bool, ErrorInfo> {
    match (format_of(file), file.format) {
        // Does not need the contents.
        (Some(ImageFormat::Jpeg), _) => Ok(true),
        (Some(_), Some(format)) => Ok(holds_one_picture(format, &file.whole()?)),
        _ => Ok(false),
    }
}

/// The picture of a file whose longer side has at most `step` pixels.
fn decode(path: &Path, step: u32, alive: &dyn Fn()) -> Result<(Decoded, Metadata), ErrorInfo> {
    with_file(path, alive, |file| {
        if !file.is_picture() {
            return Err(ErrorCode::Unsupported.into());
        }
        if let Some(merged) = file.merged(step) {
            let decoded = Decoded {
                pixels: colored(merged?),
                profile: None,
                converted: true,
            };
            return Ok((decoded, Metadata::default()));
        }
        let (mut decoded, mut about) = file.decode_with(step, |contents, header, place| {
            alive();
            let decoded = platform::decode(contents, header, place, step)?;
            let format = Format::of(contents);
            let about = format.map(|format| metadata::read(format, contents));
            Ok((decoded, about.unwrap_or_default()))
        })?;
        if file.is_raw() && file.format == Some(Format::Tiff) {
            // The JPEG inside may say less than the file around it.
            let around = metadata::read(Format::Tiff, &file.whole()?);
            about.exif = around.exif.or(about.exif);
            about.xmp = around.xmp.or(about.xmp);
        }
        about.profile = about.profile.or(decoded.profile.take());
        if decoded.converted || !about.has_color_profile() {
            about.profile = None;
        }
        Ok((decoded, about))
    })
}

/// The same picture in the order red, green, blue.
fn colored(pixels: pixels::Pixels) -> Pixels {
    let data = match pixels.channels {
        4 => {
            let mut data = pixels.data;
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            data
        }
        _ => {
            let colors = pixels.data.as_chunks::<3>().0.iter();
            colors.flat_map(|&[b, g, r]| [r, g, b, 255]).collect()
        }
    };
    Pixels {
        width: pixels.width,
        height: pixels.height,
        data,
    }
}

pub fn make(wanted: &Wanted, alive: &dyn Fn()) -> Result<(Made, Vec<u8>), ErrorInfo> {
    // Refused before the picture is decoded: this one would not fit into memory.
    let looked = with_file(&wanted.file.0, alive, |file| Ok(file.size()?.shown()))?;
    let (width, height) = engine::size_after(looked.0, looked.1, &wanted.edit)?;
    let bytes = |(width, height): (u32, u32)| u64::from(width) * u64::from(height) * 4;
    if bytes(looked) + bytes((width, height)) > MOST_BYTES {
        return Err(ErrorCode::TooLarge.into());
    }
    let (decoded, mut about) = decode(&wanted.file.0, u32::MAX, alive)?;
    alive();
    let pixels = match wanted.edit == ImageEdit::default() {
        true => decoded.pixels,
        false => engine::render(&decoded.pixels, &wanted.edit, 1.0)?,
    };
    alive();
    if !wanted.keep_metadata {
        about = about.without_descriptions();
    }
    about.correct(pixels.width, pixels.height);
    let made = Made {
        width: pixels.width,
        height: pixels.height,
    };
    Ok((made, encode(pixels, wanted, &about, alive)?))
}

fn encode(
    mut pixels: Pixels,
    wanted: &Wanted,
    about: &Metadata,
    alive: &dyn Fn(),
) -> Result<Vec<u8>, ErrorInfo> {
    let mut opaque = pixels.opaque();
    let (format, quality) = match wanted.format {
        ImageFormat::Tiff => return write_tiff(&pixels, opaque, about),
        ImageFormat::Png => (Format::Png, None),
        ImageFormat::Jpeg => {
            if !opaque {
                pixels.put_on_white();
                opaque = true;
            }
            (Format::Jpeg, Some(wanted.quality.clamp(1, 100)))
        }
    };
    let file = platform::encode(&pixels, opaque, quality, alive)?;
    drop(pixels);
    alive();
    Ok(about.write_into(format, &file).ok_or(ErrorCode::Internal)?)
}
