//! The side of the separate process: everything that reads the contents of pictures.

pub mod headers;
mod photoshop;
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the decoders of Windows need all of it")
)]
pub mod pixels;
#[cfg(not(windows))]
#[path = "other.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
pub mod platform;
pub mod raw;

use super::contents::{Format, HEAD};
use super::facts::{Facts, State};
use crate::edit::replaceable;
use crate::source::{self, Source, Trouble, whole};
use gf_contracts::media::Layers;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_worker::{Answer, Call, FilePath, Services};
use headers::Header;
use pixels::Pixels;
use raw::Raw;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::sync::Arc;

/// Longer files are not read. Pictures of this length are scans of whole walls.
const LONGEST_FILE: u64 = 512 << 20;
/// Longer side of a picture that Windows takes from a video or a document.
pub const COVER: u32 = 512;

/// Reads size and duration of some files, at most a few dozen.
pub enum Measure {}

impl Call for Measure {
    const NAME: &'static str = "media.measurePictures";
    type Params = Vec<FilePath>;
    /// Same order as the files. The binary contents are the covers, one after another.
    type Result = Vec<Measured>;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Measured {
    pub facts: Facts,
    /// Whether a video or a document has a picture is known only after taking it, so it comes
    /// along instead of being taken a second time.
    pub cover: Option<Cover>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Cover {
    pub encoding: Encoding,
    pub length: u32,
}

/// Decodes one file.
pub enum Decode {}

impl Call for Decode {
    const NAME: &'static str = "media.decodePicture";
    type Params = DecodeParams;
    /// The binary contents are the picture.
    type Result = Encoding;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecodeParams {
    pub file: FilePath,
    /// The longer side has at most this many pixels.
    pub step: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    Jpeg,
    /// Only for pictures with transparency, because it is several times as long.
    Png,
}

/// A picture on its way to the application.
pub struct Encoded {
    pub encoding: Encoding,
    pub bytes: Vec<u8>,
}

pub fn register(services: &mut Services) {
    services.add::<Measure>(|task, files| {
        let alive = || task.alive();
        let mut covers = Vec::new();
        let measured = files.iter().map(|file| {
            alive();
            let (facts, cover) = measure(&file.0, &alive).unwrap_or_else(|error| {
                let state = State::after(error.code);
                (Facts::without_picture(state), None)
            });
            let cover = cover.and_then(|cover| {
                let length = u32::try_from(cover.bytes.len()).ok()?;
                covers.extend_from_slice(&cover.bytes);
                Some(Cover {
                    encoding: cover.encoding,
                    length,
                })
            });
            Measured { facts, cover }
        });
        let measured = measured.collect();
        Ok(Answer {
            result: measured,
            bytes: covers,
        })
    });
    services.add::<Decode>(|task, params| {
        let alive = || task.alive();
        let picture = with_file(&params.file.0, &alive, |file| file.decode(params.step))?;
        Ok(Answer {
            result: picture.encoding,
            bytes: picture.bytes,
        })
    });
}

/// What `Preview::Image` says about a file.
pub struct Described {
    pub facts: Facts,
    pub animated: bool,
    /// See `Preview::Image`.
    pub replaceable: bool,
    pub layers: Option<Layers>,
}

/// Fails with `unsupported` when the file is not a picture, or one for which a decoder is
/// missing.
pub fn describe(path: &Path, alive: &dyn Fn()) -> Result<Described, ErrorInfo> {
    with_file(path, alive, |file| {
        if !file.is_picture() {
            return Err(ErrorCode::Unsupported.into());
        }
        let facts = file.facts()?;
        let animated = file
            .format
            .is_some_and(|format| headers::moves(format, &mut file.source));
        Ok(Described {
            facts,
            animated,
            replaceable: replaceable(file)?,
            layers: match file.format {
                Some(Format::Photoshop) => photoshop::layers(&mut file.source),
                _ => None,
            },
        })
    })
}

/// How large a picture inside a document or an archive is needed.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Size {
    /// At least so many pixels wide, if it has them.
    Wide(u32),
    /// As it is, if WebView2 can show that.
    Full,
}

/// Makes a picture from the contents of a file that lies inside another one. `None` together
/// with these contents when WebView2 shows them as they are.
pub fn decode(
    name: &str,
    contents: Vec<u8>,
    size: Size,
    alive: &dyn Fn(),
) -> Result<(Option<Encoding>, Vec<u8>), ErrorInfo> {
    let format = Format::of(&contents[..contents.len().min(HEAD)]);
    let shown_as_it_is = format.and_then(Format::media_type).is_some();
    // A drawing is sharp at every size.
    if shown_as_it_is && (matches!(size, Size::Full) || format == Some(Format::Svg)) {
        return Ok((None, contents));
    }
    let contents = Arc::new(contents);
    let memory = contents.clone();
    let open = move || {
        Ok(source::Opened {
            length: memory.len() as u64,
            modified: None,
            read: Box::new(move |block, start, length| {
                let start = usize::try_from(start)
                    .unwrap_or(usize::MAX)
                    .min(memory.len());
                let end = start.saturating_add(length).min(memory.len());
                block.extend_from_slice(&memory[start..end]);
                Ok(())
            }),
        })
    };
    let trouble = Trouble::default();
    let source = Source::start(open, source::PATIENCE, alive, trouble.clone())?;
    let decoded = with_source(Path::new(name), source, &trouble, |file| {
        if !file.is_picture() {
            return Err(ErrorCode::Unsupported.into());
        }
        let (width, height) = file.size()?.shown();
        let longer = width.max(height).min(super::LARGEST);
        let step = match size {
            Size::Full => longer,
            Size::Wide(wanted) => {
                let needed = u64::from(wanted) * u64::from(width.max(height));
                let needed = needed.div_ceil(width.max(1).into());
                u32::try_from(needed).map_or(longer, |needed| needed.clamp(1, longer))
            }
        };
        file.decode(step)
    });
    match decoded {
        Ok(picture) => Ok((Some(picture.encoding), picture.bytes)),
        // A codec is missing that WebView2 has.
        Err(error) if error.code == ErrorCode::Unsupported && shown_as_it_is => {
            Ok((None, Arc::unwrap_or_clone(contents)))
        }
        Err(error) => Err(error),
    }
}

/// A drawn page: its size and four bytes for each pixel, red, green, blue and one that says
/// nothing.
pub fn encode_page(width: u32, height: u32, drawn: &[u8]) -> Result<Encoded, ErrorInfo> {
    let pixels = Pixels::of_page(width, height, drawn);
    platform::encode(&pixels, pixels.is_plain())
}

/// Decodes a picture that lies inside another file, such as the cover of an album.
pub fn from_memory(contents: &[u8], step: u32) -> Result<Encoded, ErrorInfo> {
    let format = Format::of(&contents[..contents.len().min(HEAD)]);
    let format = format.filter(|format| *format != Format::Svg);
    let format = format.ok_or(ErrorCode::Unsupported)?;
    let header = headers::read(format, &mut Cursor::new(contents));
    platform::decode(contents, header, None, step)
}

#[cfg(windows)]
pub use platform::encode_frame;

/// A file that has begun to answer.
pub struct Opened<'a> {
    path: &'a Path,
    source: Source<'a>,
    pub format: Option<Format>,
}

/// A location that does not answer must not make a file count as damaged, whatever the
/// decoders make of it.
pub fn with_file<T>(
    path: &Path,
    alive: &dyn Fn(),
    work: impl FnOnce(&mut Opened) -> Result<T, ErrorInfo>,
) -> Result<T, ErrorInfo> {
    let trouble = Trouble::default();
    let source = Source::open(path, alive, trouble.clone())?;
    with_source(path, source, &trouble, work)
}

fn with_source<T>(
    path: &Path,
    mut source: Source,
    trouble: &Trouble,
    work: impl FnOnce(&mut Opened) -> Result<T, ErrorInfo>,
) -> Result<T, ErrorInfo> {
    let mut head = Vec::with_capacity(HEAD);
    let read = source.by_ref().take(HEAD as u64).read_to_end(&mut head);
    let result = match read {
        Err(error) => Err(ErrorInfo::from_io(&error)),
        Ok(0) => Err(ErrorCode::Unsupported.into()),
        Ok(_) => work(&mut Opened {
            path,
            format: Format::of(&head),
            source,
        }),
    };
    result.map_err(|error| trouble.take().unwrap_or(error))
}

fn measure(path: &Path, alive: &dyn Fn()) -> Result<(Facts, Option<Encoded>), ErrorInfo> {
    let measured = with_file(path, alive, |file| {
        if !file.is_picture() {
            return file.cover();
        }
        Ok((file.facts()?, None))
    });
    match measured {
        Err(error) if error.code == ErrorCode::OnlyInCloud => {
            // Without one, the file stays unknown: Windows may have one later.
            let shown = platform::thumbnail(path, COVER).map_err(|_| error)?;
            Ok((shown.facts, shown.picture))
        }
        measured => measured,
    }
}

impl Opened<'_> {
    fn extension(&self) -> String {
        let extension = self.path.extension().and_then(|text| text.to_str());
        extension.unwrap_or_default().to_ascii_lowercase()
    }

    /// Anything else gets the picture that Windows takes from it.
    pub fn is_picture(&self) -> bool {
        self.format.is_some() || FileKind::of_extension(&self.extension()) == FileKind::Image
    }

    fn facts(&mut self) -> Result<Facts, ErrorInfo> {
        let (width, height) = self.size()?.shown();
        Ok(Facts {
            state: match self.format {
                Some(Format::Svg) => State::Itself,
                _ => State::Picture,
            },
            width,
            height,
            duration_ms: 0,
            approximate: false,
        })
    }

    fn cover(&self) -> Result<(Facts, Option<Encoded>), ErrorInfo> {
        let shown = platform::cover(self.path, COVER)?;
        Ok((shown.facts, shown.picture))
    }

    pub fn is_raw(&self) -> bool {
        match self.format {
            Some(Format::Raf) => true,
            Some(Format::Tiff) => !raw::is_plain(&self.extension()),
            _ => false,
        }
    }

    fn raw(&mut self) -> Option<Raw> {
        if self.is_raw() {
            raw::read(&mut self.source)
        } else {
            None
        }
    }

    /// Size as it is stored, when that can be read without a decoder.
    fn header(&mut self) -> Option<Header> {
        match self.format? {
            Format::Tiff => raw::plain(&mut self.source),
            Format::Photoshop => photoshop::size(&mut self.source),
            format => headers::read(format, &mut self.source),
        }
    }

    pub fn size(&mut self) -> Result<Header, ErrorInfo> {
        if let Some(size) = self.raw().and_then(|raw| raw.full) {
            return Ok(size);
        }
        // The first picture of a RAW file may be only a small one.
        if !self.is_raw()
            && let Some(header) = self.header()
        {
            return Ok(header);
        }
        if self.format == Some(Format::Photoshop) {
            return Err(ErrorCode::Corrupt.into());
        }
        platform::size(&self.whole()?)
    }

    pub fn whole(&mut self) -> Result<Vec<u8>, ErrorInfo> {
        let read = self
            .source
            .rewind()
            .and_then(|()| whole(&mut self.source, LONGEST_FILE));
        Ok(read.map_err(|error| ErrorInfo::from_io(&error))??)
    }

    fn decode(&mut self, step: u32) -> Result<Encoded, ErrorInfo> {
        if !self.is_picture() {
            let shown = platform::cover(self.path, step)?;
            return shown.picture.ok_or(ErrorCode::Unsupported.into());
        }
        if let Some(merged) = self.merged(step) {
            return platform::encode(&merged?, false);
        }
        self.decode_with(step, |contents, header, place| {
            platform::decode(contents, header, place, step)
        })
    }

    /// The picture of all layers of a Photoshop file. `None` for other files.
    pub fn merged(&mut self, step: u32) -> Option<Result<Pixels, ErrorInfo>> {
        (self.format == Some(Format::Photoshop))
            .then(|| Ok(photoshop::merged(&mut self.source, step)?))
    }

    /// Hands the contents of the picture that is best for this step to `decode`: those of the
    /// file, or for a RAW file those of the JPEG in it. With them come the size, if it is
    /// known, and the place of the first picture of an animation in the whole.
    pub fn decode_with<T>(
        &mut self,
        step: u32,
        decode: impl Fn(&[u8], Option<Header>, Option<(u32, u32)>) -> Result<T, ErrorInfo>,
    ) -> Result<T, ErrorInfo> {
        let Some(raw) = self.raw() else {
            let header = self.header();
            let place = match self.format {
                Some(Format::Gif) => headers::first_of_gif(&mut self.source),
                _ => None,
            };
            return decode(&self.whole()?, header, place);
        };
        let longer = |size: Header| size.width.max(size.height);
        let largest = raw.embedded.map_or(0, |embedded| longer(embedded.header));
        // Developing the sensor's data takes seconds: only when the camera's picture is small.
        if largest < step.min(raw.full.map_or(0, longer)) {
            let developed = decode(&self.whole()?, raw.full, None);
            if developed.is_ok() || raw.embedded.is_none() {
                return developed;
            }
        }
        let embedded = raw.embedded.ok_or(ErrorCode::Unsupported)?;
        let contents = raw::contents(&embedded, &mut self.source, LONGEST_FILE)
            .map_err(|error| ErrorInfo::from_io(&error))?;
        decode(&contents, Some(embedded.header), None)
    }
}

/// What Windows shows for a file that is not a picture.
pub struct Shown {
    facts: Facts,
    picture: Option<Encoded>,
}
