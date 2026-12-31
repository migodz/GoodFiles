//! Picture or text of the clipboard, for a new file.

use gf_runtime::Result;

pub struct Content {
    pub bytes: Vec<u8>,
    /// Without the dot.
    pub extension: &'static str,
}

/// `None` when the clipboard holds neither a picture nor text. When it holds both, the one
/// that its application listed first counts, which is the one closer to the original.
#[cfg(not(windows))]
pub fn read() -> Result<Option<Content>> {
    Err(gf_contracts::ErrorCode::Unsupported.into())
}

#[cfg(windows)]
pub fn read() -> Result<Option<Content>> {
    let found = windows_only::take().map_err(|e| crate::com::failed(&e))?;
    Ok(match found {
        None => None,
        Some(windows_only::Found::Png(bytes)) => Some(Content {
            bytes,
            extension: "png",
        }),
        Some(windows_only::Found::Text(text)) => Some(Content {
            bytes: String::from_utf16_lossy(&text).into_bytes(),
            extension: "txt",
        }),
        Some(windows_only::Found::Bitmap(dib)) => {
            let bytes = bitmap_file(&dib).ok_or(gf_contracts::ErrorCode::Corrupt)?;
            let bytes = crate::com::run(move || {
                windows_only::png(&bytes).map_err(|e| crate::com::failed(&e))
            })?;
            Some(Content {
                bytes,
                extension: "png",
            })
        }
    })
}

/// The clipboard holds a `.bmp` file without its first 14 bytes, which say where the pixels
/// begin.
fn bitmap_file(dib: &[u8]) -> Option<Vec<u8>> {
    const HEADER: u32 = 14;
    let number = |at: usize| {
        let bytes = dib.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let info = number(0)?;
    let bits = number(12)? >> 16;
    let compression = number(16)?;
    let used = number(32)?;
    if info < 40 {
        return None;
    }
    // Colour masks follow the oldest header; newer ones contain them.
    let masks = match compression {
        3 if info == 40 => 12,
        6 if info == 40 => 16,
        _ => 0,
    };
    let colours = match (used, bits) {
        (0, 1..=8) => 1 << bits,
        (used, _) => used,
    };
    let pixels = HEADER
        .checked_add(info)?
        .checked_add(masks)?
        .checked_add(colours.checked_mul(4)?)?;
    let size = u32::try_from(dib.len()).ok()?.checked_add(HEADER)?;
    if pixels >= size {
        return None;
    }
    let mut file = Vec::with_capacity(size as usize);
    file.extend(b"BM");
    file.extend(size.to_le_bytes());
    file.extend([0; 4]);
    file.extend(pixels.to_le_bytes());
    file.extend(dib);
    Some(file)
}

#[cfg(windows)]
mod windows_only {
    use std::time::Duration;
    use windows::Win32::Foundation::{E_OUTOFMEMORY, HGLOBAL};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, IWICImagingFactory,
        WICBitmapEncoderNoCache, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
    use windows::Win32::UI::Shell::SHCreateMemStream;
    use windows::core::{Result, w};

    pub enum Found {
        Png(Vec<u8>),
        /// Bitmap header, colours and pixels.
        Bitmap(Vec<u8>),
        Text(Vec<u16>),
    }

    struct Open;

    impl Open {
        /// Another application may be using the clipboard for a moment.
        fn new() -> Result<Self> {
            let mut tries = 0;
            loop {
                // SAFETY: Closed when the value is dropped, on the same thread.
                match unsafe { OpenClipboard(None) } {
                    Ok(()) => return Ok(Self),
                    Err(error) if tries == 20 => return Err(error),
                    Err(_) => tries += 1,
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: This thread opened it.
            let _ = unsafe { CloseClipboard() };
        }
    }

    pub fn take() -> Result<Option<Found>> {
        // SAFETY: The name ends with a zero.
        let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        let (bitmap, text) = (u32::from(CF_DIB.0), u32::from(CF_UNICODETEXT.0));
        let _open = Open::new()?;
        let mut formats = vec![];
        let mut format = 0;
        loop {
            // SAFETY: The clipboard is open.
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            formats.push(format);
        }
        let first = formats
            .iter()
            .copied()
            .find(|format| [png, bitmap, text].contains(format));
        let Some(first) = first else { return Ok(None) };
        if first == text {
            let bytes = data(text)?;
            let mut units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            let end = units.iter().position(|unit| *unit == 0);
            units.truncate(end.unwrap_or(units.len()));
            return Ok(Some(Found::Text(units)));
        }
        // PNG keeps transparency, which the bitmap loses.
        Ok(Some(if formats.contains(&png) {
            Found::Png(data(png)?)
        } else {
            Found::Bitmap(data(bitmap)?)
        }))
    }

    /// Copies the contents of one format. The clipboard must be open.
    fn data(format: u32) -> Result<Vec<u8>> {
        // SAFETY: The memory belongs to the clipboard and stays valid while it is open; it is
        // read within its size, between lock and unlock.
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format)?.0);
            let start = GlobalLock(memory).cast::<u8>();
            if start.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let bytes = std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Ok(bytes)
        }
    }

    /// Turns a `.bmp` file into a `.png` file. Runs on a shell thread.
    pub fn png(bitmap: &[u8]) -> Result<Vec<u8>> {
        // SAFETY: Ordinary COM calls; the buffers outlive them and are as long as they say.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let from = SHCreateMemStream(Some(bitmap)).ok_or(E_OUTOFMEMORY)?;
            let picture = factory
                .CreateDecoderFromStream(&from, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
                .GetFrame(0)?;
            let to = SHCreateMemStream(None).ok_or(E_OUTOFMEMORY)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&to, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or(E_OUTOFMEMORY)?;
            frame.Initialize(None)?;
            frame.WriteSource(&picture, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;
            let mut size = 0;
            to.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            to.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0; size as usize];
            let mut read = 0;
            to.Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
                .ok()?;
            bytes.truncate(read as usize);
            Ok(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Header of a picture without its pixels.
    fn header(info: u32, bits: u16, compression: u32, used: u32) -> Vec<u8> {
        let mut dib = vec![0; info as usize];
        dib[0..4].copy_from_slice(&info.to_le_bytes());
        dib[4..8].copy_from_slice(&2u32.to_le_bytes());
        dib[8..12].copy_from_slice(&1u32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&bits.to_le_bytes());
        dib[16..20].copy_from_slice(&compression.to_le_bytes());
        dib[32..36].copy_from_slice(&used.to_le_bytes());
        dib
    }

    #[test]
    fn the_pixels_are_found_in_every_kind_of_bitmap() {
        for (info, bits, compression, used, pixels) in [
            (40, 24, 0, 0, 54),
            (40, 32, 3, 0, 66),
            (124, 32, 3, 0, 138),
            (40, 8, 0, 0, 54 + 1024),
            (40, 4, 0, 3, 54 + 12),
        ] {
            let mut dib = header(info, bits, compression, used);
            dib.resize(5000, 7);
            let file = bitmap_file(&dib).unwrap();
            assert_eq!(file[..2], *b"BM");
            assert_eq!(file[2..6], 5014u32.to_le_bytes());
            assert_eq!(file[10..14], u32::to_le_bytes(pixels));
            assert_eq!(file[14..], dib);
        }
    }

    #[test]
    fn damaged_bitmaps_are_refused() {
        assert!(bitmap_file(&[]).is_none());
        assert!(bitmap_file(&header(36, 24, 0, 0)).is_none());
        // More colours than there is data.
        assert!(bitmap_file(&header(40, 8, 0, u32::MAX)).is_none());
        assert!(bitmap_file(&header(40, 8, 0, 0)).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_bitmap_becomes_a_png_file() {
        let mut dib = header(40, 24, 0, 0);
        dib.extend([255, 0, 0, 0, 0, 255, 0, 0]);
        let bitmap = bitmap_file(&dib).unwrap();
        let png =
            crate::com::run(move || windows_only::png(&bitmap).map_err(|e| crate::com::failed(&e)))
                .unwrap();
        assert_eq!(png[..8], *b"\x89PNG\r\n\x1a\n");
        // Width and height.
        assert_eq!(png[16..24], [0, 0, 0, 2, 0, 0, 0, 1]);
    }

    /// Replaces what is in the clipboard, so it runs in CI only.
    #[cfg(windows)]
    #[test]
    fn the_first_usable_format_of_the_clipboard_is_read() {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
        };
        const TEXT: u32 = 13;
        const BITMAP: u32 = 8;

        if std::env::var_os("CI").is_none() {
            return;
        }
        let set = |formats: &[(u32, &[u8])]| {
            // SAFETY: Each block is as long as its contents, and the clipboard owns it after.
            unsafe {
                OpenClipboard(None).unwrap();
                EmptyClipboard().unwrap();
                for (format, bytes) in formats {
                    let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
                    let start = GlobalLock(memory).cast::<u8>();
                    start.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                    let _ = GlobalUnlock(memory);
                    SetClipboardData(*format, Some(HANDLE(memory.0))).unwrap();
                }
                CloseClipboard().unwrap();
            }
        };
        let text: Vec<u8> = "第一行\r\n二\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut picture = header(40, 24, 0, 0);
        picture.extend([255, 0, 0, 0, 0, 255, 0, 0]);

        set(&[(TEXT, &text), (BITMAP, &picture)]);
        let content = read().unwrap().unwrap();
        assert_eq!(content.extension, "txt");
        assert_eq!(content.bytes, "第一行\r\n二".as_bytes());
        set(&[(BITMAP, &picture), (TEXT, &text)]);
        let content = read().unwrap().unwrap();
        assert_eq!(content.extension, "png");
        assert!(content.bytes.starts_with(b"\x89PNG"));
        set(&[]);
        assert!(read().unwrap().is_none());
    }
}
