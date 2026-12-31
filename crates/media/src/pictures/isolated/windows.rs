//! Decodes, scales and encodes with the Windows Imaging Component, and takes pictures of
//! videos and documents from the Shell.
//!
//! The order of the steps decides the speed: the decoder already leaves out what a smaller
//! picture does not need, so that everything after it handles few pixels.

use super::headers::Header;
use super::pixels::{Pixels, fit};
use super::raw::alike;
use super::{Encoded, Encoding, Shown};
use crate::pictures::contents::Format;
use crate::pictures::facts::{Facts, State};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use std::path::Path;
use std::ptr::null;
use windows::Win32::Foundation::{
    E_FAIL, SIZE, WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_COMPONENTNOTFOUND,
    WINCODEC_ERR_UNKNOWNIMAGEFORMAT, WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory2, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppCMYK,
    GUID_WICPixelFormat32bppPBGRA, GUID_WICPixelFormat40bppCMYKAlpha, GUID_WICPixelFormat64bppCMYK,
    GUID_WICPixelFormat80bppCMYKAlpha, IWICBitmapDecoder, IWICBitmapFrameDecode, IWICBitmapSource,
    IWICBitmapSourceTransform, IWICColorContext, IWICImagingFactory, IWICPixelFormatInfo2,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapTransformRotate0,
    WICBitmapUsePremultipliedAlpha, WICColorContextProfile, WICConvertBitmapSource,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Media_Duration, PKEY_Video_FrameHeight, PKEY_Video_FrameWidth, PKEY_Video_Orientation,
};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoUninitialize, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SHCreateMemStream, SIIGBF,
    SIIGBF_INCACHEONLY, SIIGBF_THUMBNAILONLY,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// Hardly to be told from the original, at a tenth of the length of PNG.
const QUALITY: f32 = 0.85;
/// Pixels of one picture in memory. The process may use 2 GB.
const MOST_BYTES: usize = 768 << 20;
/// An icon rarely has more than ten pictures.
const MOST_FRAMES: u32 = 64;

/// A decoder that is missing says nothing about the file; everything else does, because the
/// file was read before.
pub fn refused(error: windows::core::Error) -> ErrorInfo {
    let missing = [
        WINCODEC_ERR_COMPONENTNOTFOUND,
        WINCODEC_ERR_COMPONENTINITIALIZEFAILURE,
        WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
    ];
    let code = if missing.contains(&error.code()) {
        ErrorCode::Unsupported
    } else {
        ErrorCode::Corrupt
    };
    ErrorInfo {
        os_code: Some(error.code().0.cast_unsigned()),
        ..code.into()
    }
}

/// Size as Windows finds it, for formats that `headers` does not know.
pub fn size(contents: &[u8]) -> std::result::Result<Header, ErrorInfo> {
    let (width, height) = Imaging::new()
        .and_then(|imaging| dimensions(&imaging.open(contents)?.frame))
        .map_err(refused)?;
    Ok(Header {
        width,
        height,
        orientation: 1,
    })
}

/// `place` is where the first picture of an animation lies in the whole.
pub fn decode(
    contents: &[u8],
    header: Option<Header>,
    place: Option<(u32, u32)>,
    step: u32,
) -> std::result::Result<Encoded, ErrorInfo> {
    let decode = || {
        let imaging = Imaging::new()?;
        let file = imaging.open(contents)?;
        let pixels = imaging.pixels(&file, header, place, step)?;
        let orientation = file.orientation(header)?;
        imaging.encode(&pixels.without_needless_alpha().turned(orientation), false)
    };
    decode().map_err(refused)
}

/// `sharp` keeps every pixel as it is, which is short only for pages of text.
pub fn encode(pixels: &Pixels, sharp: bool) -> std::result::Result<Encoded, ErrorInfo> {
    let encode = || Imaging::new()?.encode(pixels, sharp);
    encode().map_err(refused)
}

/// A picture file and the one of its pictures that is shown.
pub struct File<'a> {
    format: Option<Format>,
    decoder: IWICBitmapDecoder,
    pub frame: IWICBitmapFrameDecode,
    /// What the decoder reads.
    contents: &'a [u8],
}

impl File<'_> {
    /// Windows turns some formats by itself.
    pub fn orientation(&self, header: Option<Header>) -> Result<u8> {
        let Some(header) = header else { return Ok(1) };
        if matches!(self.format, Some(Format::Heif | Format::Avif)) {
            return Ok(1);
        }
        let (width, height) = dimensions(&self.frame)?;
        // So do some decoders for RAW files, which is seen when the sides are exchanged.
        let exchanged = (width > height) != (header.width > header.height);
        let turned = header.orientation >= 5 && exchanged && self.format == Some(Format::Tiff);
        Ok(if turned { 1 } else { header.orientation })
    }
}

/// Makes a picture smaller, turns it and encodes it.
pub fn encode_frame(
    pixels: &Pixels,
    orientation: u8,
    step: u32,
) -> std::result::Result<Encoded, ErrorInfo> {
    let encode = || {
        let imaging = Imaging::new()?;
        let target = fit(pixels.width, pixels.height, step);
        let smaller = imaging.scaled(&imaging.keep(pixels)?, target, false)?;
        imaging.encode(&smaller.turned(orientation), false)
    };
    encode().map_err(refused)
}

pub struct Imaging(IWICImagingFactory);

pub fn dimensions(source: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut width, mut height) = (0, 0);
    // SAFETY: Both numbers live through the call.
    unsafe { source.GetSize(&mut width, &mut height)? };
    if width == 0 || height == 0 {
        return Err(E_FAIL.into());
    }
    Ok((width, height))
}

/// Bytes of one line and of all of them, unless they are too many.
pub fn space(width: u32, height: u32, bits: u32) -> Result<(u32, usize)> {
    let line = (u64::from(width) * u64::from(bits)).div_ceil(32) * 4;
    let all = line * u64::from(height);
    match (u32::try_from(line), usize::try_from(all)) {
        (Ok(line), Ok(all)) if all <= MOST_BYTES => Ok((line, all)),
        _ => Err(E_FAIL.into()),
    }
}

fn is_for_print(format: &GUID) -> bool {
    [
        GUID_WICPixelFormat32bppCMYK,
        GUID_WICPixelFormat64bppCMYK,
        GUID_WICPixelFormat40bppCMYKAlpha,
        GUID_WICPixelFormat80bppCMYKAlpha,
    ]
    .contains(format)
}

/// The name of a property that an encoder has.
pub fn option(name: PCWSTR) -> PROPBAG2 {
    PROPBAG2 {
        pstrName: PWSTR(name.as_ptr().cast_mut()),
        ..Default::default()
    }
}

impl Imaging {
    pub fn factory(&self) -> &IWICImagingFactory {
        &self.0
    }

    /// Whether the values of the pixels are inks.
    pub fn is_for_print(&self, frame: &IWICBitmapFrameDecode) -> Result<bool> {
        // SAFETY: Only asks for a value.
        Ok(is_for_print(&unsafe { frame.GetPixelFormat()? }))
    }

    pub fn new() -> Result<Self> {
        // SAFETY: COM is initialized on every thread of this process, see `gf_worker`.
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory2, None, CLSCTX_INPROC_SERVER) }.map(Self)
    }

    pub fn open<'a>(&self, contents: &'a [u8]) -> Result<File<'a>> {
        let format = Format::of(contents);
        if format == Some(Format::Icon)
            && let Some(picture) = super::headers::png_in_icon(contents)
        {
            return self.open(picture);
        }
        // SAFETY: The stream refers to `contents` without a copy, and only for reading. The
        // result carries its lifetime, and nothing keeps the decoder longer.
        unsafe {
            let stream = self.0.CreateStream()?;
            stream.InitializeFromMemory(contents)?;
            let options = WICDecodeMetadataCacheOnDemand;
            let decoder = self.0.CreateDecoderFromStream(&stream, null(), options)?;
            let mut frame = decoder.GetFrame(0)?;
            if format == Some(Format::Icon) {
                let mut largest = dimensions(&frame)?;
                for number in 1..decoder.GetFrameCount()?.min(MOST_FRAMES) {
                    let other = decoder.GetFrame(number)?;
                    let size = dimensions(&other)?;
                    if size > largest {
                        (frame, largest) = (other, size);
                    }
                }
            }
            Ok(File {
                format,
                decoder,
                frame,
                contents,
            })
        }
    }

    pub fn pixels(
        &self,
        file: &File,
        header: Option<Header>,
        place: Option<(u32, u32)>,
        step: u32,
    ) -> Result<Pixels> {
        let (width, height) = dimensions(&file.frame)?;
        if let (Some(whole), Some((left, top))) = (header, place)
            && (whole.width, whole.height) != (width, height)
        {
            // Only animations, which are small: their first picture on the whole area.
            let part = self.copy(&file.frame, &GUID_WICPixelFormat32bppBGRA)?;
            let whole = part.placed(left, top, whole.width, whole.height);
            let whole = self.keep(&whole.ok_or(E_FAIL)?)?;
            let target = fit(dimensions(&whole)?.0, dimensions(&whole)?.1, step);
            return self.scaled(&whole, target, true);
        }
        let target = fit(width, height, step);
        let source = match self.reduced(file, target) {
            Some(reduced) => reduced,
            None => file.frame.cast()?,
        };
        let profile = self.profile(&file.frame);
        // SAFETY: Only asks for a value.
        let format = unsafe { source.GetPixelFormat()? };
        let opaque = &GUID_WICPixelFormat24bppBGR;
        if is_for_print(&format) {
            // Such a profile describes the inks, so it comes before everything else.
            let source = profile
                .and_then(|profile| {
                    let shown = self.recolored(&source, &profile, opaque).ok()?;
                    self.keep(&self.copy(&shown, opaque).ok()?).ok()
                })
                .unwrap_or(source);
            return self.scaled(&source, target, false);
        }
        let pixels = self.scaled(&source, target, self.has_alpha(&format))?;
        let Some(profile) = profile else {
            return Ok(pixels);
        };
        let format = if pixels.channels == 4 {
            &GUID_WICPixelFormat32bppBGRA
        } else {
            opaque
        };
        // A profile that Windows cannot use, such as one for shades of gray, is left out.
        let recolored = self.keep(&pixels).and_then(|source| {
            let shown = self.recolored(&source, &profile, format)?;
            self.copy(&shown, format)
        });
        Ok(recolored.unwrap_or(pixels))
    }

    /// A smaller picture that the decoder gets with less work. It is at least as large as the
    /// target. `None` when there is none.
    pub fn reduced(&self, file: &File, target: (u32, u32)) -> Option<IWICBitmapSource> {
        let size = dimensions(&file.frame).ok()?;
        match file.format {
            Some(Format::Jpeg) => self.reduced_jpeg(&file.frame, size, target).ok()?,
            // Photos of phones contain a small copy. Decoding the whole takes a tenth of a
            // second. One that must be turned may not fit, because Windows turns only the
            // whole; its sides tell that for a quarter turn, but not for half a turn.
            Some(Format::Heif) => {
                let turned =
                    super::headers::read(Format::Heif, &mut std::io::Cursor::new(file.contents));
                if turned.is_none_or(|header| header.orientation != 1) {
                    return None;
                }
                // SAFETY: Only asks for objects that count their references.
                let small = unsafe {
                    let small = file.frame.GetThumbnail();
                    small.or_else(|_| file.decoder.GetThumbnail()).ok()?
                };
                let header = |(width, height)| Header {
                    width,
                    height,
                    orientation: 1,
                };
                let own = dimensions(&small).ok()?;
                let enough = own.0 >= target.0 && own.1 >= target.1;
                (enough && alike(header(own), header(size))).then_some(small)
            }
            _ => None,
        }
    }

    /// The decoder of JPEG can leave out details in steps of two.
    fn reduced_jpeg(
        &self,
        frame: &IWICBitmapFrameDecode,
        size: (u32, u32),
        target: (u32, u32),
    ) -> Result<Option<IWICBitmapSource>> {
        let source: IWICBitmapSourceTransform = frame.cast()?;
        // SAFETY: Every pointer refers to a local value of the type that is asked for, and the
        // buffer is as long as its size and line length say.
        unsafe {
            let (mut width, mut height) = target;
            source.GetClosestSize(&mut width, &mut height)?;
            if width < target.0 || height < target.1 {
                (width, height) = (target.0 * 2, target.1 * 2);
                source.GetClosestSize(&mut width, &mut height)?;
            }
            let smaller = width < size.0 && height < size.1;
            if !smaller || width < target.0 || height < target.1 {
                return Ok(None);
            }
            let mut format = frame.GetPixelFormat()?;
            source.GetClosestPixelFormat(&mut format)?;
            let (line, all) = space(width, height, self.info(&format)?.GetBitsPerPixel()?)?;
            let mut data = vec![0; all];
            let unturned = WICBitmapTransformRotate0;
            source.CopyPixels(null(), width, height, &format, unturned, line, &mut data)?;
            let factory = &self.0;
            let reduced = factory.CreateBitmapFromMemory(width, height, &format, line, &data)?;
            reduced.cast().map(Some)
        }
    }

    fn info(&self, format: &GUID) -> Result<IWICPixelFormatInfo2> {
        // SAFETY: `format` lives through the call.
        unsafe { self.0.CreateComponentInfo(format)? }.cast()
    }

    /// Whether pixels of this format can be transparent. A palette can always be.
    pub fn has_alpha(&self, format: &GUID) -> bool {
        let Ok(info) = self.info(format) else {
            return true;
        };
        // SAFETY: Only asks for values.
        unsafe {
            let indexed = info.GetChannelCount().is_ok_and(|count| count == 1)
                && info.GetBitsPerPixel().is_ok_and(|bits| bits <= 8);
            indexed || !info.SupportsTransparency().is_ok_and(|yes| !yes.as_bool())
        }
    }

    /// Straight alpha stays in the result; in between it is multiplied, so that the color of
    /// transparent pixels does not get into their neighbours.
    pub fn scaled(
        &self,
        source: &IWICBitmapSource,
        target: (u32, u32),
        alpha: bool,
    ) -> Result<Pixels> {
        let (between, format) = if alpha {
            (
                &GUID_WICPixelFormat32bppPBGRA,
                &GUID_WICPixelFormat32bppBGRA,
            )
        } else {
            (&GUID_WICPixelFormat24bppBGR, &GUID_WICPixelFormat24bppBGR)
        };
        // SAFETY: The objects count their references; the format is a constant.
        let source = unsafe { WICConvertBitmapSource(between, source)? };
        if dimensions(&source)? == target {
            return self.copy(&source, format);
        }
        // SAFETY: As above.
        let scaled: IWICBitmapSource = unsafe {
            let scaler = self.0.CreateBitmapScaler()?;
            let (width, height) = target;
            scaler.Initialize(&source, width, height, WICBitmapInterpolationModeFant)?;
            scaler.cast()?
        };
        self.copy(&scaled, format)
    }

    /// Computes the pixels, in one of the two formats of [`Pixels`].
    fn copy(&self, source: &IWICBitmapSource, format: &GUID) -> Result<Pixels> {
        // SAFETY: The objects count their references; `format` lives through the call.
        let source = unsafe { WICConvertBitmapSource(format, source)? };
        let (width, height) = dimensions(&source)?;
        let channels = if *format == GUID_WICPixelFormat24bppBGR {
            3
        } else {
            4
        };
        let (line, all) = space(width, height, channels * 8)?;
        let mut data = vec![0; all];
        // SAFETY: The buffer is as long as the size and the length of a line say.
        unsafe { source.CopyPixels(null(), line, &mut data)? };
        let used = (width * channels) as usize;
        if used < line as usize {
            let lines = data.chunks_exact(line as usize);
            data = lines.flat_map(|line| &line[..used]).copied().collect();
        }
        Ok(Pixels {
            width,
            height,
            channels: channels as usize,
            data,
        })
    }

    fn keep(&self, pixels: &Pixels) -> Result<IWICBitmapSource> {
        let format = if pixels.channels == 4 {
            &GUID_WICPixelFormat32bppBGRA
        } else {
            &GUID_WICPixelFormat24bppBGR
        };
        let line = pixels.width * pixels.channels as u32;
        // SAFETY: The size describes the data, of which a copy is made.
        unsafe {
            let (width, height) = (pixels.width, pixels.height);
            let factory = &self.0;
            factory.CreateBitmapFromMemory(width, height, format, line, &pixels.data)?
        }
        .cast()
    }

    /// The profile inside the file. The color space that EXIF data names is left out, as
    /// WebView2 does, so that both sizes of a picture look the same.
    pub fn profile(&self, frame: &IWICBitmapFrameDecode) -> Option<IWICColorContext> {
        // SAFETY: The list has as many places as the second call is told.
        unsafe {
            let mut count = 0;
            frame.GetColorContexts(&mut [], &mut count).ok()?;
            let new = || self.0.CreateColorContext();
            let mut all: Vec<_> = (0..count.min(8)).map(|_| new().ok()).collect();
            if all.is_empty() || all.contains(&None) {
                return None;
            }
            frame.GetColorContexts(&mut all, &mut count).ok()?;
            let mut all = all.into_iter().flatten();
            all.find(|one| {
                one.GetType()
                    .is_ok_and(|kind| kind == WICColorContextProfile)
            })
        }
    }

    fn recolored(
        &self,
        source: &IWICBitmapSource,
        from: &IWICColorContext,
        format: &GUID,
    ) -> Result<IWICBitmapSource> {
        /// Number of sRGB in EXIF data.
        const SRGB: u32 = 1;
        // SAFETY: The objects count their references; `format` lives through the call.
        unsafe {
            let to = self.0.CreateColorContext()?;
            to.InitializeFromExifColorSpace(SRGB)?;
            let transform = self.0.CreateColorTransformer()?;
            transform.Initialize(source, from, &to, format)?;
            transform.cast()
        }
    }

    fn encode(&self, pixels: &Pixels, sharp: bool) -> Result<Encoded> {
        let format = if pixels.channels == 4 {
            GUID_WICPixelFormat32bppBGRA
        } else {
            GUID_WICPixelFormat24bppBGR
        };
        let (encoding, container) = if pixels.channels == 4 || sharp {
            (Encoding::Png, &GUID_ContainerFormatPng)
        } else {
            (Encoding::Jpeg, &GUID_ContainerFormatJpeg)
        };
        // SAFETY: Pointers refer to local values that live through the calls. The option names
        // a property of the encoder with the type that it expects.
        unsafe {
            let stream = SHCreateMemStream(None).ok_or(E_FAIL)?;
            let encoder = self.0.CreateEncoder(container, null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let (mut frame, mut options) = (None, None::<IPropertyBag2>);
            encoder.CreateNewFrame(&mut frame, &mut options)?;
            let frame = frame.ok_or(E_FAIL)?;
            if encoding == Encoding::Jpeg
                && let Some(options) = &options
            {
                let quality = option(w!("ImageQuality"));
                options.Write(1, &quality, &VARIANT::from(QUALITY))?;
            }
            frame.Initialize(options.as_ref())?;
            frame.SetSize(pixels.width, pixels.height)?;
            let mut accepted = format;
            frame.SetPixelFormat(&mut accepted)?;
            if accepted != format {
                return Err(WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT.into());
            }
            let line = pixels.width * pixels.channels as u32;
            frame.WritePixels(pixels.height, line, &pixels.data)?;
            frame.Commit()?;
            encoder.Commit()?;
            let bytes = contents_of(&stream)?;
            Ok(Encoded { encoding, bytes })
        }
    }
}

pub fn contents_of(stream: &IStream) -> Result<Vec<u8>> {
    let mut about = STATSTG::default();
    // SAFETY: The buffer is as long as the call is told, and `read` lives through it.
    unsafe {
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0; usize::try_from(about.cbSize).unwrap_or(0)];
        let length = u32::try_from(bytes.len()).unwrap_or(0);
        let mut read = 0;
        let result = stream.Read(bytes.as_mut_ptr().cast(), length, Some(&mut read));
        result.ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}

/// The picture that the Shell takes from a video, an album or a document, as Explorer shows
/// it. Many of the handlers behind it work only on a single-threaded apartment, which the
/// process does not have otherwise.
///
/// Waiting here is not reported as a sign of life: a handler that hangs ends with the process.
/// The file was opened before, so the location answers.
pub fn cover(path: &Path, step: u32) -> std::result::Result<Shown, ErrorInfo> {
    in_apartment(path, step, take_cover)
}

/// The picture that the Shell has already, for a file whose contents are in the cloud. Asks for
/// nothing that would need them, not even for the length of a video.
pub fn thumbnail(path: &Path, step: u32) -> std::result::Result<Shown, ErrorInfo> {
    in_apartment(path, step, take_thumbnail)
}

fn in_apartment(
    path: &Path,
    step: u32,
    take: fn(&Path, u32) -> Result<Shown>,
) -> std::result::Result<Shown, ErrorInfo> {
    let path = path.to_owned();
    let work = move || {
        let _apartment = Apartment::enter()?;
        take(&path, step)
    };
    let thread = std::thread::Builder::new().name("cover".into()).spawn(work);
    let thread = thread.map_err(|error| ErrorInfo::from_io(&error))?;
    match thread.join() {
        Ok(result) => result.map_err(|error| ErrorInfo {
            code: ErrorCode::Unsupported,
            ..refused(error)
        }),
        Err(_) => Err(ErrorCode::Internal.into()),
    }
}

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self> {
        let kind = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        // SAFETY: Runs first on a new thread; dropping the result undoes it on the same one.
        unsafe { CoInitializeEx(None, kind) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Belongs to the successful call in `enter`.
        unsafe { CoUninitialize() };
    }
}

/// Belongs to this process until it is deleted.
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: Nothing else uses the bitmap.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

fn item_of(path: &Path) -> Result<IShellItem2> {
    // SAFETY: The path is a text with an end; the objects count their references.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }
}

fn take_thumbnail(path: &Path, step: u32) -> Result<Shown> {
    let item = item_of(path)?;
    let flags = SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY;
    // Each size is kept on its own. These are the ones that Explorer asks for.
    let mut found = [step, 256, 96].into_iter();
    let pixels = found.find_map(|step| picture_of(&item, step, flags).ok());
    let pixels = pixels.ok_or(E_FAIL)?;
    let facts = Facts {
        state: State::Thumbnail,
        width: pixels.width,
        height: pixels.height,
        duration_ms: 0,
        approximate: true,
    };
    let picture = Imaging::new()?.encode(&pixels, false)?;
    Ok(Shown {
        facts,
        picture: Some(picture),
    })
}

fn take_cover(path: &Path, step: u32) -> Result<Shown> {
    let extension = path.extension().and_then(|text| text.to_str());
    let video = FileKind::of_extension(extension.unwrap_or("")) == FileKind::Video;
    let item = item_of(path)?;
    // SAFETY: The keys are constants.
    let number = |key| unsafe { item.GetUInt32(key) }.unwrap_or(0);
    // SAFETY: As above.
    let duration = unsafe { item.GetUInt64(&PKEY_Media_Duration) }.unwrap_or(0);
    let mut facts = Facts {
        // In units of 100 ns.
        duration_ms: u32::try_from(duration / 10_000).unwrap_or(0),
        ..Facts::without_picture(State::Nothing)
    };
    let Ok(pixels) = picture_of(&item, step, SIIGBF_THUMBNAILONLY) else {
        return Ok(Shown {
            facts,
            picture: None,
        });
    };
    facts.state = State::Picture;
    (facts.width, facts.height) = (pixels.width, pixels.height);
    facts.approximate = true;
    if video {
        let (width, height) = (
            number(&PKEY_Video_FrameWidth),
            number(&PKEY_Video_FrameHeight),
        );
        if width > 0 && height > 0 {
            facts.approximate = false;
            let on_its_side = matches!(number(&PKEY_Video_Orientation), 90 | 270);
            (facts.width, facts.height) = if on_its_side {
                (height, width)
            } else {
                (width, height)
            };
        }
    }
    let picture = Imaging::new()?.encode(&pixels, false)?;
    Ok(Shown {
        facts,
        picture: Some(picture),
    })
}

fn picture_of(item: &IShellItem2, step: u32, flags: SIIGBF) -> Result<Pixels> {
    let side = i32::try_from(step).unwrap_or(i32::MAX);
    let size = SIZE { cx: side, cy: side };
    let images: IShellItemImageFactory = item.cast()?;
    // SAFETY: The bitmap that is returned belongs to the caller.
    let bitmap = Bitmap(unsafe { images.GetImage(size, flags)? });
    let imaging = Imaging::new()?;
    // SAFETY: The bitmap lives through the call, which makes a copy.
    let source: IWICBitmapSource = unsafe {
        let alpha = WICBitmapUsePremultipliedAlpha;
        let factory = &imaging.0;
        let copy = factory.CreateBitmapFromHBITMAP(bitmap.0, HPALETTE::default(), alpha)?;
        copy.cast()?
    };
    // Some handlers leave the fourth channel empty, which would make everything transparent.
    let plain = imaging.copy(&source, &GUID_WICPixelFormat32bppPBGRA)?;
    if plain
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 0)
    {
        return Ok(plain.without_alpha());
    }
    let pixels = imaging.copy(&source, &GUID_WICPixelFormat32bppBGRA)?;
    Ok(pixels.without_needless_alpha())
}

#[cfg(test)]
mod tests {
    use super::super::with_file;
    use super::*;
    use windows::Win32::Graphics::Imaging::{IWICBitmapCodecInfo, WICDecoder};
    use windows::Win32::System::Com::COINIT_MULTITHREADED;

    const RED: [u8; 3] = [220, 30, 30];
    const GREEN: [u8; 3] = [30, 180, 60];
    const BLUE: [u8; 3] = [30, 60, 220];
    const WHITE: [u8; 3] = [240, 240, 240];

    /// Decodes a file of `tests/pictures` as the separate process does, and reads the result.
    fn shown(name: &str, step: u32) -> (Encoding, Pixels) {
        // SAFETY: As in the separate process. A thread may ask for the same more than once.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures");
        let encoded = with_file(&folder.join(name), &|| {}, |file| file.decode(step));
        let encoded = encoded.unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let imaging = Imaging::new().unwrap();
        let file = imaging.open(&encoded.bytes).unwrap();
        let format = match encoded.encoding {
            Encoding::Jpeg => &GUID_WICPixelFormat24bppBGR,
            Encoding::Png => &GUID_WICPixelFormat32bppBGRA,
        };
        (encoded.encoding, imaging.copy(&file.frame, format).unwrap())
    }

    /// The color in the middle of a quarter: 0 and 1 above, 2 and 3 below.
    fn quarter(pixels: &Pixels, number: u32) -> Vec<u8> {
        let x = pixels.width * (1 + 2 * (number % 2)) / 4;
        let y = pixels.height * (1 + 2 * (number / 2)) / 4;
        let at = (y * pixels.width + x) as usize * pixels.channels;
        let mut color = pixels.data[at..][..pixels.channels].to_vec();
        color.swap(0, 2);
        color
    }

    fn assert_close(found: &[u8], expected: &[u8], what: &str) {
        let most = found
            .iter()
            .zip(expected)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        let close = found.len() == expected.len() && most <= Some(24);
        assert!(close, "{what}: {found:?} instead of {expected:?}");
    }

    fn assert_quarters(pixels: &Pixels, name: &str) {
        for (number, color) in [RED, GREEN, BLUE, WHITE].iter().enumerate() {
            let place = format!("{name}, quarter {number}");
            assert_close(&quarter(pixels, number as u32), color, &place);
        }
    }

    #[test]
    fn pictures_get_the_size_of_the_step_and_keep_their_colors() {
        for (name, step, size) in [
            ("large.jpg", 256, (256, 171)),
            ("large.jpg", 1024, (1024, 683)),
            ("large.jpg", 4096, (2400, 1600)),
            ("opaque.png", 128, (128, 64)),
            ("simple.bmp", 128, (40, 20)),
            ("sizes.ico", 128, (64, 64)),
        ] {
            let (encoding, pixels) = shown(name, step);
            assert_eq!(encoding, Encoding::Jpeg, "{name}");
            assert_eq!((pixels.width, pixels.height), size, "{name}");
            assert_quarters(&pixels, name);
        }
    }

    #[test]
    fn pictures_stand_upright() {
        for (name, step, size) in [
            ("turned.jpg", 128, (85, 128)),
            ("turned.png", 128, (20, 40)),
            ("turned.tif", 128, (40, 60)),
            // The preview of the camera, not the data of the sensor.
            ("camera.dng", 512, (341, 512)),
        ] {
            let (_, pixels) = shown(name, step);
            assert_eq!((pixels.width, pixels.height), size, "{name}");
            assert_quarters(&pixels, name);
        }
    }

    /// A model must not learn where a photo was taken.
    #[test]
    fn nothing_that_a_camera_added_stays() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        for name in ["pictures/turned.jpg", "playback/photo.jpg"] {
            let own = std::fs::read(folder.join(name)).unwrap();
            let has = |bytes: &[u8], text: &[u8]| bytes.windows(text.len()).any(|w| w == text);
            assert!(has(&own, b"Exif"), "{name}");
            // SAFETY: As in `shown`.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let encoded = with_file(&folder.join(name), &|| {}, |file| file.decode(1024));
            let encoded = encoded.unwrap().bytes;
            for text in [&b"Exif"[..], b"http://ns.adobe.com", b"Photoshop"] {
                assert!(!has(&encoded, text), "{name}");
            }
        }
    }

    #[test]
    fn profiles_and_inks_become_the_colors_of_the_screen() {
        // Its profile exchanges red and blue.
        let (_, pixels) = shown("exchanged.jpg", 128);
        let red = quarter(&pixels, 0);
        assert!(red[2] > 150 && red[0] < 100, "{red:?}");
        let blue = quarter(&pixels, 2);
        assert!(blue[0] > 150 && blue[2] < 100, "{blue:?}");

        let (encoding, pixels) = shown("cmyk.jpg", 128);
        assert_eq!(encoding, Encoding::Jpeg);
        let red = quarter(&pixels, 0);
        assert!(red[0] > 150 && red[1] < 100 && red[2] < 100, "{red:?}");

        let (_, pixels) = shown("deep.png", 128);
        assert_close(&quarter(&pixels, 0), &GREEN, "16 bits");
    }

    #[test]
    fn transparency_stays() {
        let (encoding, pixels) = shown("clear.png", 128);
        assert_eq!(encoding, Encoding::Png);
        assert_eq!((pixels.width, pixels.height), (128, 64));
        assert_eq!(quarter(&pixels, 0)[3], 0);
        let [r, g, b] = GREEN;
        assert_close(&quarter(&pixels, 1), &[r, g, b, 255], "opaque part");
    }

    #[test]
    fn an_animation_stands_still_on_its_whole_area() {
        let (encoding, pixels) = shown("moving.gif", 128);
        assert_eq!(encoding, Encoding::Png);
        assert_eq!((pixels.width, pixels.height), (48, 32));
        // The first picture covers 16 x 16 pixels from (24, 8).
        assert_eq!(quarter(&pixels, 0)[3], 0);
        let at = (16 * 48 + 32) * 4;
        let [b, g, r, alpha] = *pixels.data[at..].first_chunk().unwrap();
        assert_close(&[r, g, b, alpha], &[220, 30, 30, 255], "first picture");
    }

    /// Past the test harness, which shows what a test prints only when it fails.
    fn say(text: &str) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "[pictures] {text}");
    }

    /// Which formats Windows can decode depends on the system and on what the user installed.
    #[test]
    fn the_decoders_of_this_system_are_named() {
        // SAFETY: As in `shown`. The buffer is as long as the call is told by its type, and
        // the numbers live through the calls.
        let names = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let imaging = Imaging::new().unwrap();
            let kinds = WICDecoder.0.cast_unsigned();
            let all = imaging.0.CreateComponentEnumerator(kinds, 0).unwrap();
            let mut names = vec![];
            let mut next = [None];
            while all.Next(&mut next, None).is_ok()
                && let Some(one) = next[0].take()
            {
                let one: IWICBitmapCodecInfo = one.cast().unwrap();
                let (mut text, mut length) = ([0; 200], 0);
                one.GetFileExtensions(&mut text, &mut length).unwrap();
                let length = (length as usize).clamp(1, text.len());
                names.push(String::from_utf16_lossy(&text[..length - 1]));
            }
            names
        };
        assert!(names.iter().any(|name| name.contains(".jpg")), "{names:?}");
        say(&format!("decoders: {}", names.join(" | ")));
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures");
        for name in ["simple.webp", "exact.webp", "turned.avif"] {
            let result = with_file(&folder.join(name), &|| {}, |file| file.decode(128));
            let result = result.map(|encoded| encoded.bytes.len());
            say(&format!("{name}: {result:?}"));
        }
    }

    #[test]
    fn damaged_contents_do_not_count_as_a_location_that_fails() {
        // SAFETY: As in `shown`.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let code = |contents: &[u8]| decode(contents, None, None, 128).err().unwrap().code;
        // Which of the reasons Windows names does not matter.
        for contents in [
            &b"no picture, only a text"[..],
            b"\x89PNG\r\n\x1A\n and a text",
        ] {
            assert!(!State::after(code(contents)).can_be_shown());
        }
    }
}
