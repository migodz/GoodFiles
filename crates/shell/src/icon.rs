//! Icons of Windows and of applications as addresses that a page can show.

use crate::items::{extension, text};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICBitmapSource, IWICImagingFactory, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHCreateMemStream, SHDefExtractIconW, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHGetImageList, SHIL_EXTRALARGE, SHLoadIndirectString,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{HSTRING, Interface, Result};

/// Drawn at 16 to 20 pixels, on screens with up to 200% scaling.
const SIZE: u32 = 40;
/// Longer files are no icons.
const MAX_BYTES: u64 = 256 * 1024;
/// About 1 MB.
const MAX_KEPT: usize = 400;

/// The icon at a location of Windows: a file with the number of the icon in it, or, for
/// packaged applications, the reference to a picture. `None` when there is none. An icon that
/// was found is kept, because the same few applications open most types.
pub fn at(location: &str, index: i32) -> Option<String> {
    static KEPT: Mutex<BTreeMap<(String, i32), String>> = Mutex::new(BTreeMap::new());
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let key = (location.to_owned(), index);
    if let Some(icon) = kept().get(&key) {
        return Some(icon.clone());
    }
    let icon = found(location, index)?;
    let mut kept = kept();
    if kept.len() >= MAX_KEPT {
        kept.clear();
    }
    kept.insert(key, icon.clone());
    Some(icon)
}

fn found(location: &str, index: i32) -> Option<String> {
    if location.starts_with('@') {
        let mut file = [0; 1024];
        // SAFETY: the buffer lives until the call returns.
        unsafe { SHLoadIndirectString(&HSTRING::from(location), &mut file, None) }.ok()?;
        return picture(Path::new(&text(&file)));
    }
    let mut icon = HICON::default();
    // SAFETY: the text and `icon` live until the call returns.
    let found = unsafe {
        SHDefExtractIconW(
            &HSTRING::from(location),
            index,
            0,
            Some(&mut icon),
            None,
            SIZE,
        )
    };
    if found.is_err() || icon.is_invalid() {
        return None;
    }
    let png = png(icon);
    // SAFETY: our own icon, which nothing uses after this.
    let _ = unsafe { DestroyIcon(icon) };
    Some(address(&png.ok()?))
}

/// A picture of blue, green, red and opacity for each pixel, from the top. Needs an apartment.
pub fn of_pixels(width: u32, height: u32, pixels: &[u8]) -> Option<String> {
    let encode = || {
        let factory = factory()?;
        // SAFETY: a plain call, which checks the size of the buffer and copies it.
        let picture = unsafe {
            factory.CreateBitmapFromMemory(
                width,
                height,
                &GUID_WICPixelFormat32bppBGRA,
                width * 4,
                pixels,
            )
        }?;
        small(&factory, &picture.cast()?)
    };
    Some(address(&encode().ok()?))
}

/// The icon of a type of file. Needs an apartment.
pub fn of_type(extension: &str) -> Option<String> {
    let mut info = SHFILEINFOW::default();
    let name = HSTRING::from(format!("a.{extension}"));
    // SAFETY: the text and `info` live until the calls return; the icon is our own and
    // destroyed once.
    unsafe {
        let found = SHGetFileInfoW(
            &name,
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX,
        );
        if found == 0 {
            return None;
        }
        // 48 pixels; the next size is smaller than `SIZE`.
        let icons: IImageList = SHGetImageList(SHIL_EXTRALARGE.cast_signed()).ok()?;
        let icon = icons.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()?;
        let png = png(icon);
        let _ = DestroyIcon(icon);
        Some(address(&png.ok()?))
    }
}

/// Packages may bring much larger pictures than what is drawn.
fn picture(file: &Path) -> Option<String> {
    let small = std::fs::metadata(file).ok()?.len() <= MAX_BYTES;
    if !small || extension(file) != "png" {
        return None;
    }
    Some(address(&smaller(file).ok()?))
}

fn smaller(file: &Path) -> Result<Vec<u8>> {
    // SAFETY: plain calls on live objects of this thread; the text lives until they return.
    unsafe {
        let factory = factory()?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(file.as_os_str()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        small(&factory, &decoder.GetFrame(0)?.cast()?)
    }
}

/// Encodes a picture no larger than it is drawn.
fn small(factory: &IWICImagingFactory, picture: &IWICBitmapSource) -> Result<Vec<u8>> {
    // SAFETY: plain calls on live objects of this thread.
    unsafe {
        let (mut width, mut height) = (0, 0);
        picture.GetSize(&mut width, &mut height)?;
        let longest = width.max(height);
        if longest <= SIZE {
            return encoded(factory, picture);
        }
        let scaler = factory.CreateBitmapScaler()?;
        let side = |side: u32| (side * SIZE / longest).max(1);
        let (width, height) = (side(width), side(height));
        scaler.Initialize(picture, width, height, WICBitmapInterpolationModeFant)?;
        encoded(factory, &scaler.cast()?)
    }
}

/// Needs an apartment.
pub fn png(icon: HICON) -> Result<Vec<u8>> {
    let factory = factory()?;
    // SAFETY: a plain call with a live icon.
    let bitmap = unsafe { factory.CreateBitmapFromHICON(icon) }?;
    encoded(&factory, &bitmap.cast()?)
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: a plain call.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn encoded(factory: &IWICImagingFactory, picture: &IWICBitmapSource) -> Result<Vec<u8>> {
    // SAFETY: plain calls on live objects of this thread; all results are owned.
    unsafe {
        let stream = SHCreateMemStream(None).ok_or_else(windows::core::Error::from_thread)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        let (mut width, mut height) = (0, 0);
        picture.GetSize(&mut width, &mut height)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(picture, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        contents(&stream)
    }
}

fn contents(stream: &IStream) -> Result<Vec<u8>> {
    let mut about = STATSTG::default();
    // SAFETY: plain calls; the buffer has the size that is passed.
    unsafe {
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0; about.cbSize as usize];
        let mut read = 0;
        let size = bytes.len() as u32;
        stream
            .Read(bytes.as_mut_ptr().cast(), size, Some(&mut read))
            .ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}

fn address(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64(png))
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let at = |index: usize| u32::from(part.get(index).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for sign in 0..4 {
            if sign <= part.len() {
                let index = bits >> (18 - 6 * sign) & 63;
                text.push(char::from(SIGNS[index as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sta;
    use windows::Win32::Graphics::Imaging::WICBitmapCacheOnLoad;

    #[test]
    fn bytes_become_text_in_groups_of_four() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        assert_eq!(base64(&[0xFB, 0xFF, 0xFE]), "+//+");
    }

    #[test]
    fn an_icon_of_windows_becomes_a_picture() {
        let address = sta::run(|| Ok(at("shell32.dll", 0))).unwrap().unwrap();
        // The first bytes of every PNG file.
        assert!(address.starts_with("data:image/png;base64,iVBORw0KGgo"));
        let address = sta::run(|| Ok(of_type("txt"))).unwrap().unwrap();
        assert!(address.starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert_eq!(sta::run(|| Ok(at("C:\\没有.dll", 0))), Ok(None));
    }

    #[test]
    fn a_large_picture_is_kept_as_small_as_it_is_drawn() {
        let file =
            crate::items::tests::temp_dir().join(format!("gf-icon-{}.png", std::process::id()));
        let sent = file.clone();
        let size = sta::run(move || {
            // SAFETY: plain calls on live objects of this thread.
            let size = unsafe {
                let factory = factory().unwrap();
                let large = factory
                    .CreateBitmap(
                        200,
                        100,
                        &GUID_WICPixelFormat32bppBGRA,
                        WICBitmapCacheOnLoad,
                    )
                    .unwrap();
                std::fs::write(&sent, encoded(&factory, &large.cast().unwrap()).unwrap()).unwrap();
                std::fs::write(&sent, smaller(&sent).unwrap()).unwrap();
                let name = HSTRING::from(sent.as_os_str());
                let read = factory
                    .CreateDecoderFromFilename(
                        &name,
                        None,
                        GENERIC_READ,
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .unwrap();
                let (mut width, mut height) = (0, 0);
                let frame = read.GetFrame(0).unwrap();
                frame.GetSize(&mut width, &mut height).unwrap();
                (width, height)
            };
            Ok(size)
        });
        std::fs::remove_file(file).unwrap();
        assert_eq!(size, Ok((40, 20)));
    }
}
