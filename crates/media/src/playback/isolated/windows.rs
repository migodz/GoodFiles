//! Media Foundation: pictures from videos, sound that Symphonia does not decode, and what the
//! parsers do not know.
//!
//! Its libraries are loaded when they are first needed. Editions of Windows without them would
//! otherwise not even start the application, which contains this code as well.

use super::about::{About, Audio, Tag, Video};
use super::riff::{audio_codec, video_codec};
use super::waveform::{Heard, Sound, measure};
use super::{Frame, apart};
use crate::pictures::isolated::encode_frame;
use crate::pictures::isolated::pixels::Pixels;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::ffi::c_void;
use std::io::Read;
use std::mem::transmute;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_FAIL, FARPROC, HMODULE, PROPERTYKEY, REGDB_E_CLASSNOTREG};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer2, IMFAttributes, IMFByteStream, IMFMediaBuffer, IMFMediaType, IMFSample,
    IMFSourceReader, MF_ACCESSMODE_READ, MF_E_INVALIDMEDIATYPE, MF_E_INVALIDSTREAMNUMBER,
    MF_E_TOPO_CANNOT_CONNECT, MF_E_TOPO_CODEC_NOT_FOUND, MF_E_UNSUPPORTED_BYTESTREAM_TYPE,
    MF_E_UNSUPPORTED_FORMAT, MF_FILE_ACCESSMODE, MF_FILE_FLAGS, MF_FILE_OPENMODE,
    MF_FILEFLAGS_NONE, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION,
    MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_PD_DURATION, MF_PROPERTY_HANDLER_SERVICE,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MF2DBuffer_LockFlags_Read,
    MFAudioFormat_Float, MFMediaType_Audio, MFMediaType_Video, MFSTARTUP_LITE, MFVideoArea,
    MFVideoFormat_Base, MFVideoFormat_RGB32,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Media_Year, PKEY_Music_AlbumTitle, PKEY_Music_Artist, PKEY_Music_Genre,
    PKEY_Music_TrackNumber, PKEY_Title,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{Error, GUID, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, Result, s, w};

type Checked<T> = std::result::Result<T, ErrorInfo>;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
/// Of 100 ns, in a millisecond.
const UNITS: f64 = 10_000.0;
const MOST_STREAMS: u32 = 32;
/// From the last complete picture up to the one that is wanted, every picture has to be
/// decoded. After this time the one that was reached is as good.
const FRAME_TIME: Duration = Duration::from_millis(400);
/// Of one picture. The process may use 2 GB.
const MOST_PIXELS: u64 = 1 << 27;
/// Without any progress, after which the location may be the reason.
const DOUBT: Duration = Duration::from_secs(3);
const LOOK: Duration = Duration::from_millis(250);

/// What `GetProcAddress` returns.
type Found = unsafe extern "system" fn() -> isize;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type CreateFile = unsafe extern "system" fn(
    MF_FILE_ACCESSMODE,
    MF_FILE_OPENMODE,
    MF_FILE_FLAGS,
    PCWSTR,
    *mut Option<IMFByteStream>,
) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type CreateMediaType = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
type CreateReader =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut Option<IMFSourceReader>) -> HRESULT;

/// The functions that are needed from the libraries.
struct Foundation {
    file: CreateFile,
    attributes: CreateAttributes,
    media_type: CreateMediaType,
    reader: CreateReader,
}

impl Foundation {
    /// Fails with `unsupported` where Windows does not have it.
    fn get() -> Result<&'static Self> {
        static LOADED: OnceLock<Option<Foundation>> = OnceLock::new();
        let loaded = LOADED.get_or_init(|| Self::load().ok()).as_ref();
        loaded.ok_or(REGDB_E_CLASSNOTREG.into())
    }

    fn load() -> Result<Self> {
        let library = |name: PCWSTR| {
            // SAFETY: The name ends with a zero. Only the folder of the system is searched.
            unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        };
        let find = |library: HMODULE, name: PCSTR| {
            // SAFETY: The library is never unloaded, and the name ends with a zero.
            let found: FARPROC = unsafe { GetProcAddress(library, name) };
            found.ok_or_else(Error::from_thread)
        };
        let platform = library(w!("mfplat.dll"))?;
        let reading = library(w!("mfreadwrite.dll"))?;
        // SAFETY: Each function has the type that its documentation names. It is started once
        // and ends with the process.
        unsafe {
            let startup = transmute::<Found, Startup>(find(platform, s!("MFStartup"))?);
            startup(MF_VERSION, MFSTARTUP_LITE).ok()?;
            Ok(Self {
                file: transmute::<Found, CreateFile>(find(platform, s!("MFCreateFile"))?),
                attributes: transmute::<Found, CreateAttributes>(find(
                    platform,
                    s!("MFCreateAttributes"),
                )?),
                media_type: transmute::<Found, CreateMediaType>(find(
                    platform,
                    s!("MFCreateMediaType"),
                )?),
                reader: transmute::<Found, CreateReader>(find(
                    reading,
                    s!("MFCreateSourceReaderFromByteStream"),
                )?),
            })
        }
    }
}

/// A codec or the whole of Media Foundation that is missing says nothing about the file.
fn refused(error: Error) -> ErrorInfo {
    let missing = [
        MF_E_INVALIDMEDIATYPE,
        MF_E_INVALIDSTREAMNUMBER,
        MF_E_TOPO_CANNOT_CONNECT,
        MF_E_TOPO_CODEC_NOT_FOUND,
        MF_E_UNSUPPORTED_BYTESTREAM_TYPE,
        MF_E_UNSUPPORTED_FORMAT,
        REGDB_E_CLASSNOTREG,
    ];
    let number = error.code().0.cast_unsigned();
    if missing.contains(&error.code()) {
        ErrorInfo {
            os_code: Some(number),
            ..ErrorCode::Unsupported.into()
        }
    } else if number >> 16 == 0x8007 {
        // From opening or reading the file.
        let number = (number & 0xFFFF).cast_signed();
        ErrorInfo::from_io(&std::io::Error::from_raw_os_error(number))
    } else {
        ErrorInfo {
            os_code: Some(number),
            ..ErrorCode::Corrupt.into()
        }
    }
}

/// Counts what has been done, for the thread that waits.
#[derive(Clone, Default)]
struct Progress(Arc<AtomicU32>);

impl Progress {
    fn step(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// Works on another thread and says that the process is alive as long as there is progress.
///
/// Media Foundation reads the file itself, so that a location that does not answer looks like
/// a codec that hangs. The one ends here with `offline`, the other with the process.
fn watched<T: Send + 'static>(
    path: &Path,
    alive: &dyn Fn(),
    work: impl FnOnce(&Path, &Progress) -> Checked<T> + Send + 'static,
) -> Checked<T> {
    let progress = Progress::default();
    let (send, answer) = sync_channel(1);
    let (own, count) = (path.to_owned(), progress.clone());
    let thread = std::thread::Builder::new().name("media".into());
    // COM needs nothing on a new thread: the process has a multithreaded apartment.
    let started = thread.spawn(move || drop(send.send(work(&own, &count))));
    started.map_err(|error| ErrorInfo::from_io(&error))?;
    let (mut seen, mut since) = (0, Instant::now());
    loop {
        match answer.recv_timeout(LOOK) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Disconnected) => return Err(ErrorCode::Internal.into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let done = progress.0.load(Ordering::Relaxed);
        if done != seen {
            (seen, since) = (done, Instant::now());
            alive();
        } else if since.elapsed() > DOUBT {
            since = Instant::now();
            let own = path.to_owned();
            apart(alive, move || {
                let file = std::fs::File::open(own);
                drop(file.and_then(|mut file| file.read(&mut [0])));
            })?;
        }
    }
}

/// Reads one file.
struct Reader {
    reader: IMFSourceReader,
    progress: Progress,
}

impl Reader {
    /// `processing` is an attribute that lets the reader convert colors.
    fn open(path: &Path, processing: Option<&GUID>, progress: &Progress) -> Result<Self> {
        let foundation = Foundation::get()?;
        let name = HSTRING::from(path.as_os_str());
        // SAFETY: Every pointer refers to a local value that lives through the call. The
        // objects count their references.
        unsafe {
            let mut file = None;
            let name = PCWSTR(name.as_ptr());
            let (mode, flags) = (MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE);
            (foundation.file)(MF_ACCESSMODE_READ, mode, flags, name, &mut file).ok()?;
            let file = file.ok_or(E_FAIL)?;
            progress.step();
            let mut attributes = None;
            (foundation.attributes)(&mut attributes, 1).ok()?;
            let attributes = attributes.ok_or(E_FAIL)?;
            if let Some(processing) = processing {
                attributes.SetUINT32(processing, 1)?;
            }
            let mut reader = None;
            (foundation.reader)(file.as_raw(), attributes.as_raw(), &mut reader).ok()?;
            progress.step();
            Ok(Self {
                reader: reader.ok_or(E_FAIL)?,
                progress: progress.clone(),
            })
        }
    }

    /// Reads only this stream, in this format.
    fn choose(&self, stream: u32, kind: &GUID, format: &GUID) -> Result<()> {
        // SAFETY: As above.
        unsafe {
            self.reader.SetStreamSelection(ALL, false)?;
            self.reader.SetStreamSelection(stream, true)?;
            let mut media_type = None;
            (Foundation::get()?.media_type)(&mut media_type).ok()?;
            let media_type = media_type.ok_or(E_FAIL)?;
            media_type.SetGUID(&MF_MT_MAJOR_TYPE, kind)?;
            media_type.SetGUID(&MF_MT_SUBTYPE, format)?;
            self.reader.SetCurrentMediaType(stream, None, &media_type)
        }
    }

    fn seek(&self, time: f64) -> Result<()> {
        let position = PROPVARIANT::from((time.max(0.0) * UNITS) as i64);
        // SAFETY: Both values live through the call. No format stands for units of 100 ns.
        unsafe {
            let units = GUID::zeroed();
            self.reader.SetCurrentPosition(&units, &position)
        }
    }

    /// The next sample and its time in milliseconds. `None` at the end.
    fn next(&self, stream: u32) -> Result<Option<(f64, IMFSample)>> {
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: As above.
            unsafe {
                let (flags, time) = (Some(&raw mut flags), Some(&raw mut time));
                let sample = Some(&raw mut sample);
                self.reader
                    .ReadSample(stream, 0, None, flags, time, sample)?;
            }
            self.progress.step();
            if flags & MF_SOURCE_READERF_ERROR.0.cast_unsigned() != 0 {
                return Err(E_FAIL.into());
            }
            if let Some(sample) = sample {
                return Ok(Some((time as f64 / UNITS, sample)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0.cast_unsigned() != 0 {
                return Ok(None);
            }
        }
    }

    fn current(&self, stream: u32) -> Result<IMFMediaType> {
        // SAFETY: Only asks for an object.
        unsafe { self.reader.GetCurrentMediaType(stream) }
    }

    fn native(&self, stream: u32) -> Result<IMFMediaType> {
        // SAFETY: Only asks for an object.
        unsafe { self.reader.GetNativeMediaType(stream, 0) }
    }
}

fn number(attributes: &IMFMediaType, key: &GUID) -> Option<u32> {
    // SAFETY: The key lives through the call.
    unsafe { attributes.GetUINT32(key) }.ok()
}

/// Two numbers that are stored as one, such as width and height.
fn pair(attributes: &IMFMediaType, key: &GUID) -> Option<(u32, u32)> {
    // SAFETY: The key lives through the call.
    let both = unsafe { attributes.GetUINT64(key) }.ok()?;
    Some(((both >> 32) as u32, both as u32))
}

/// The part of each decoded picture that is meant to be seen, and how it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shape {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    /// Bytes from one line to the next. Negative when the last one comes first.
    line: i32,
    /// Lines with those that are not shown.
    lines: u32,
}

impl Shape {
    fn of(media_type: &IMFMediaType) -> Option<Self> {
        let (width, height) = pair(media_type, &MF_MT_FRAME_SIZE)?;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MOST_PIXELS {
            return None;
        }
        let line = number(media_type, &MF_MT_DEFAULT_STRIDE).map(u32::cast_signed);
        let whole = Self {
            left: 0,
            top: 0,
            width,
            height,
            line: line.unwrap_or((width * 4).cast_signed()),
            lines: height,
        };
        Some(whole.shown(media_type).unwrap_or(whole))
    }

    /// Encoders fill up the edges, and say which part counts.
    fn shown(self, media_type: &IMFMediaType) -> Option<Self> {
        let mut data = [0; size_of::<MFVideoArea>()];
        // SAFETY: The buffer is as long as the structure, which consists of numbers only.
        let area = unsafe {
            let key = &MF_MT_MINIMUM_DISPLAY_APERTURE;
            media_type.GetBlob(key, &mut data, None).ok()?;
            data.as_ptr().cast::<MFVideoArea>().read_unaligned()
        };
        let whole = |number: i32| u32::try_from(number).ok();
        let shown = Self {
            left: whole(area.OffsetX.value.into())?,
            top: whole(area.OffsetY.value.into())?,
            width: whole(area.Area.cx).filter(|&width| width > 0)?,
            height: whole(area.Area.cy).filter(|&height| height > 0)?,
            ..self
        };
        let fits = shown.left.checked_add(shown.width)? <= self.width
            && shown.top.checked_add(shown.height)? <= self.height;
        fits.then_some(shown)
    }

    /// `first` is where the uppermost line begins in the data.
    fn cut(self, data: &[u8], first: usize, line: i32) -> Option<Pixels> {
        let (left, width) = (self.left as usize * 4, self.width as usize * 4);
        let mut colors = Vec::with_capacity(self.width as usize * self.height as usize * 3);
        for number in self.top..self.top + self.height {
            let start = i64::try_from(first).ok()? + i64::from(number) * i64::from(line);
            let start = usize::try_from(start).ok()?.checked_add(left)?;
            let pixels = data.get(start..start.checked_add(width)?)?;
            let pixels = pixels.as_chunks::<4>().0.iter();
            colors.extend(pixels.flat_map(|&[blue, green, red, _]| [blue, green, red]));
        }
        Some(Pixels {
            width: self.width,
            height: self.height,
            channels: 3,
            data: colors,
        })
    }
}

/// Calls `look` with the contents of a buffer.
fn with_contents<T>(buffer: &IMFMediaBuffer, look: impl FnOnce(&[u8]) -> T) -> Result<T> {
    let (mut data, mut length) = (null_mut(), 0);
    // SAFETY: Between `Lock` and `Unlock` the pointer refers to so many bytes, and `look`
    // cannot keep them.
    unsafe {
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let result = match data.is_null() {
            true => look(&[]),
            false => look(std::slice::from_raw_parts(data, length as usize)),
        };
        buffer.Unlock()?;
        Ok(result)
    }
}

fn pixels(sample: &IMFSample, shape: Shape) -> Result<Pixels> {
    // SAFETY: Only asks for an object.
    let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
    // Tells best in which order the lines are.
    if let Ok(plane) = buffer.cast::<IMF2DBuffer2>() {
        let (mut first, mut line) = (null_mut(), 0);
        let (mut start, mut length) = (null_mut(), 0);
        // SAFETY: Between the two calls, `start` refers to so many bytes, and the first line
        // begins somewhere in them, which `cut` checks.
        let pixels = unsafe {
            let read = MF2DBuffer_LockFlags_Read;
            plane.Lock2DSize(read, &mut first, &mut line, &mut start, &mut length)?;
            let offset = (first as usize).checked_sub(start as usize);
            let pixels = match offset.filter(|_| !start.is_null()) {
                Some(offset) => {
                    let data = std::slice::from_raw_parts(start, length as usize);
                    shape.cut(data, offset, line)
                }
                None => None,
            };
            plane.Unlock2D()?;
            pixels
        };
        return pixels.ok_or(E_FAIL.into());
    }
    let last = shape.line.unsigned_abs() as usize * (shape.lines as usize - 1);
    let first = if shape.line < 0 { last } else { 0 };
    with_contents(&buffer, |data| shape.cut(data, first, shape.line))?.ok_or(E_FAIL.into())
}

/// A video that gives its pictures in a format for WIC.
struct Pictures {
    reader: Reader,
    /// Size and degrees as the file has them.
    stored: Option<(u32, u32)>,
    degrees: u32,
}

impl Pictures {
    fn open(path: &Path, progress: &Progress) -> Result<Self> {
        // The second one knows more formats, such as those with 10 bits, but the first one is
        // what the documentation names for pictures.
        let ways = [
            &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
            &MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
        ];
        let mut failed = Error::from(E_FAIL);
        for way in ways {
            let reader = Reader::open(path, Some(way), progress)?;
            match reader.choose(VIDEO, &MFMediaType_Video, &MFVideoFormat_RGB32) {
                Ok(()) => {
                    let native = reader.native(VIDEO)?;
                    return Ok(Self {
                        stored: pair(&native, &MF_MT_FRAME_SIZE),
                        degrees: number(&native, &MF_MT_VIDEO_ROTATION).unwrap_or(0),
                        reader,
                    });
                }
                Err(error) => failed = error,
            }
        }
        Err(failed)
    }

    /// As in EXIF. The number in the file tells how far the picture lies against the clock.
    fn orientation(&self, now: (u32, u32)) -> u8 {
        let turned = self.stored.is_some_and(|(width, height)| {
            // The reader has turned it already.
            width != height && (height, width) == now
        });
        match self.degrees {
            90 if !turned => 6,
            180 => 3,
            270 if !turned => 8,
            _ => 1,
        }
    }

    /// The picture that is shown at this time, or an earlier one when it takes too long.
    fn at(&self, time: f64) -> Result<Option<(f64, Pixels, u8)>> {
        // From the beginning when the file has no index.
        let _ = self.reader.seek(time);
        let began = Instant::now();
        let mut found = None;
        while let Some((start, sample)) = self.reader.next(VIDEO)? {
            // SAFETY: Only asks for a number.
            let length = unsafe { sample.GetSampleDuration() }.unwrap_or(0).max(1);
            found = Some((start, sample));
            if start + length as f64 / UNITS > time || began.elapsed() > FRAME_TIME {
                break;
            }
        }
        let Some((start, sample)) = found else {
            return Ok(None);
        };
        // May have changed since the last one.
        let current = self.reader.current(VIDEO)?;
        let shape = Shape::of(&current).ok_or(E_FAIL)?;
        let size = pair(&current, &MF_MT_FRAME_SIZE).ok_or(E_FAIL)?;
        let pixels = pixels(&sample, shape)?;
        Ok(Some((start, pixels, self.orientation(size))))
    }
}

pub fn frames(path: &Path, times: &[f64], step: u32, alive: &dyn Fn()) -> Checked<Vec<Frame>> {
    let times = times.to_owned();
    watched(path, alive, move |path, progress| {
        let video = Pictures::open(path, progress).map_err(refused)?;
        let mut frames = Vec::new();
        for time in times {
            // The others may be fine.
            let Ok(Some((time, pixels, orientation))) = video.at(time) else {
                continue;
            };
            frames.push(Frame {
                time: time.max(0.0),
                picture: encode_frame(&pixels, orientation, step)?,
            });
            progress.step();
        }
        if frames.is_empty() {
            return Err(ErrorCode::Corrupt.into());
        }
        Ok(frames)
    })
}

struct Decoded {
    reader: Reader,
    rate: f64,
    channels: usize,
}

impl Decoded {
    fn open(path: &Path, progress: &Progress) -> Result<Self> {
        let reader = Reader::open(path, None, progress)?;
        reader.choose(AUDIO, &MFMediaType_Audio, &MFAudioFormat_Float)?;
        let current = reader.current(AUDIO)?;
        let number = |key| number(&current, key).filter(|&number| number > 0);
        Ok(Self {
            rate: number(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                .ok_or(E_FAIL)?
                .into(),
            channels: number(&MF_MT_AUDIO_NUM_CHANNELS).ok_or(E_FAIL)? as usize,
            reader,
        })
    }
}

impl Sound for Decoded {
    fn next(&mut self) -> Checked<Option<Heard>> {
        let next = self.reader.next(AUDIO).map_err(refused)?;
        let Some((time, sample)) = next else {
            return Ok(None);
        };
        // SAFETY: Only asks for an object.
        let samples = unsafe { sample.ConvertToContiguousBuffer() }.and_then(|buffer| {
            with_contents(&buffer, |data| {
                let samples = data.as_chunks::<4>().0.iter();
                samples.map(|&bytes| f32::from_le_bytes(bytes)).collect()
            })
        });
        Ok(Some(Heard {
            time,
            rate: self.rate,
            channels: self.channels,
            samples: samples.map_err(refused)?,
        }))
    }

    fn seek(&mut self, time: f64) -> bool {
        self.reader.seek(time).is_ok()
    }
}

pub fn peaks(path: &Path, (duration, length): (f64, u64), alive: &dyn Fn()) -> Checked<Vec<f32>> {
    watched(path, alive, move |path, progress| {
        let mut sound = Decoded::open(path, progress).map_err(refused)?;
        measure(&mut sound, duration, length, &|| progress.step())
    })
}

pub fn describe(path: &Path, alive: &dyn Fn()) -> Checked<About> {
    watched(path, alive, |path, progress| {
        let reader = Reader::open(path, None, progress).map_err(refused)?;
        Ok(reader.about())
    })
}

impl Reader {
    fn about(&self) -> About {
        let mut about = About::default();
        // SAFETY: The key is a constant.
        let duration = unsafe {
            self.reader
                .GetPresentationAttribute(SOURCE, &MF_PD_DURATION)
        };
        let duration = duration.and_then(|value| u64::try_from(&value));
        about.duration_ms = duration.map_or(0.0, |units| units as f64 / UNITS);
        for stream in 0..MOST_STREAMS {
            let Ok(native) = self.native(stream) else {
                break;
            };
            // SAFETY: The key is a constant.
            let kind = unsafe { native.GetGUID(&MF_MT_MAJOR_TYPE) };
            if kind == Ok(MFMediaType_Video) && about.video.is_none() {
                about.video = Some(video(&native));
            } else if kind == Ok(MFMediaType_Audio) && about.audio.is_none() {
                about.audio = Some(Audio {
                    codec: codec(&native)
                        .and_then(|[a, b, ..]| audio_codec(u16::from_le_bytes([a, b]))),
                    sample_rate: number(&native, &MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0),
                    channels: number(&native, &MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0),
                });
            }
        }
        // Not every container has them.
        let _ = self.tags(&mut about);
        about
    }

    fn tags(&self, about: &mut About) -> Result<()> {
        let mut store = null_mut();
        // SAFETY: The call returns an object of the kind that is asked for, which then belongs
        // to `store`.
        let store = unsafe {
            let (service, kind) = (&MF_PROPERTY_HANDLER_SERVICE, &IPropertyStore::IID);
            let reader = &self.reader;
            reader.GetServiceForStream(SOURCE, service, kind, &mut store)?;
            if store.is_null() {
                return Err(E_FAIL.into());
            }
            IPropertyStore::from_raw(store)
        };
        let keys: [(Tag, PROPERTYKEY); 6] = [
            (Tag::Title, PKEY_Title),
            (Tag::Artist, PKEY_Music_Artist),
            (Tag::Album, PKEY_Music_AlbumTitle),
            (Tag::Genre, PKEY_Music_Genre),
            (Tag::Track, PKEY_Music_TrackNumber),
            (Tag::Year, PKEY_Media_Year),
        ];
        for (tag, key) in keys {
            // SAFETY: The key lives through the call.
            if let Ok(value) = unsafe { store.GetValue(&key) } {
                about.tags.set_all(tag, value.to_string().split("; "));
            }
        }
        Ok(())
    }
}

/// The four letters or the number that stand at the beginning of the name of a format.
fn codec(native: &IMFMediaType) -> Option<[u8; 4]> {
    // SAFETY: The key is a constant.
    let format = unsafe { native.GetGUID(&MF_MT_SUBTYPE) }.ok()?;
    let common = GUID { data1: 0, ..format };
    (common == MFVideoFormat_Base).then(|| format.data1.to_le_bytes())
}

fn video(native: &IMFMediaType) -> Video {
    let shape = Shape::of(native);
    let (mut width, mut height) = shape.map_or((0, 0), |shape| (shape.width, shape.height));
    if matches!(number(native, &MF_MT_VIDEO_ROTATION), Some(90 | 270)) {
        (width, height) = (height, width);
    }
    let rate = pair(native, &MF_MT_FRAME_RATE);
    Video {
        codec: codec(native).and_then(video_codec),
        width,
        height,
        frames_per_second: rate.map_or(0.0, |(frames, seconds)| {
            f64::from(frames) / f64::from(seconds.max(1))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::folder;
    use gf_contracts::ErrorCode;

    /// `None` when this computer has no decoder, which editions for servers often lack.
    /// Everything else has to work.
    fn or_skip<T>(name: &str, result: Checked<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) if error.code == ErrorCode::Unsupported => {
                println!("skipped: {name}: no codec ({:X?})", error.os_code);
                None
            }
            Err(error) => panic!("{name}: {error:?}"),
        }
    }

    /// Color in the middle, and whether the gray strip lies where it should: above, or on the
    /// left in the video that is shown with a quarter turn against the clock.
    fn seen(pixels: &Pixels) -> ([u8; 3], bool) {
        let at = |x: u32, y: u32| {
            let start = (y as usize * pixels.width as usize + x as usize) * pixels.channels;
            let color = &pixels.data[start..start + 3];
            [color[2], color[1], color[0]]
        };
        let middle = at(pixels.width / 2, pixels.height / 2);
        let edge = if pixels.width > pixels.height {
            at(pixels.width / 2, 3)
        } else {
            at(3, pixels.height / 2)
        };
        (
            middle,
            edge.iter().all(|&value| (100..160).contains(&value)),
        )
    }

    #[test]
    fn pictures_are_the_right_ones_and_upright() {
        for (name, size) in [
            ("upright.mp4", (96, 64)),
            ("turned.mp4", (64, 96)),
            ("fragments.mp4", (96, 64)),
            ("tagged.mkv", (96, 64)),
            ("old.avi", (96, 64)),
            ("old.wmv", (96, 64)),
        ] {
            let progress = Progress::default();
            let video = Pictures::open(&folder().join(name), &progress).map_err(refused);
            let Some(video) = or_skip(name, video) else {
                continue;
            };
            let expected = [
                [220, 30, 30],
                [30, 180, 60],
                [30, 60, 220],
                [240, 240, 240],
                [16, 16, 16],
            ];
            for (number, color) in expected.into_iter().enumerate() {
                let time = number as f64 * 1000.0 + 500.0;
                let found = video
                    .at(time)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let (start, pixels, orientation) = found.unwrap();
                assert!((start - time).abs() < 250.0, "{name}: {start} for {time}");
                let pixels = pixels.turned(orientation);
                assert_eq!((pixels.width, pixels.height), size, "{name}");
                let (middle, upright) = seen(&pixels);
                println!("{name} at {start}: {middle:?}, {upright}");
                let near = middle
                    .iter()
                    .zip(color)
                    .all(|(&found, wanted)| found.abs_diff(wanted) < 50);
                assert!(near, "{name} at {time}: {middle:?} instead of {color:?}");
                assert!(upright, "{name} at {time} is not upright");
            }
        }
    }

    #[test]
    fn frames_are_small_jpegs() {
        let path = folder().join("upright.mp4");
        let frames = frames(&path, &[500.0, 2500.0], 48, &|| {});
        let Some(frames) = or_skip("upright.mp4", frames) else {
            return;
        };
        assert_eq!(frames.len(), 2);
        for frame in frames {
            assert_eq!(super::super::size_of(&frame.picture.bytes), Some((48, 32)));
            assert!(frame.picture.bytes.starts_with(&[0xFF, 0xD8]));
        }
    }

    #[test]
    fn what_only_windows_knows_is_asked() {
        for (name, video) in [("old.wmv", true), ("tagged.wma", false)] {
            let about = describe(&folder().join(name), &|| {});
            let Some(about) = or_skip(name, about) else {
                continue;
            };
            println!("{name}: {about:?}");
            let duration = if video { 5000.0 } else { 3000.0 };
            assert!((about.duration_ms - duration).abs() < 300.0, "{name}");
            assert_eq!(about.video.is_some(), video, "{name}");
            if let Some(found) = &about.video {
                assert_eq!((found.width, found.height), (96, 64), "{name}");
                assert!(found.codec.is_some(), "{name}");
            }
            let audio = about.audio.unwrap();
            assert_eq!((audio.sample_rate, audio.channels), (22050, 1), "{name}");
            assert!(audio.codec.is_some(), "{name}");
            assert_eq!(
                about.tags.artist.as_deref(),
                Some("Example Ensemble"),
                "{name}"
            );
        }
    }

    #[test]
    fn a_missing_file_is_named_as_such() {
        let missing = describe(&folder().join("missing.wmv"), &|| {});
        let code = missing.err().unwrap().code;
        assert!(matches!(code, ErrorCode::NotFound | ErrorCode::Unsupported));
    }

    #[test]
    fn lines_may_be_stored_from_the_last_to_the_first() {
        let shape = Shape {
            left: 1,
            top: 0,
            width: 1,
            height: 2,
            line: -8,
            lines: 2,
        };
        let data: Vec<u8> = (0..16).collect();
        let pixels = shape.cut(&data, 8, -8).unwrap();
        assert_eq!(pixels.data, [12, 13, 14, 4, 5, 6]);
        assert!(shape.cut(&data, 8, 8).is_none());
        assert!(shape.cut(&data, 0, -8).is_none());
    }
}
