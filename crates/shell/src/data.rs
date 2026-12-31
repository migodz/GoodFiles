//! Reading and writing the formats of a data object, which the clipboard and every drag carry.

use crate::items::{self, Place};
use gf_contracts::shell::{ClipboardContent, TransferEffect};
use gf_contracts::{ErrorCode, path_text};
use gf_runtime::Result;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::time::Duration;
use windows::Win32::Foundation::{
    CLIPBRD_E_CANT_OPEN, GlobalFree, HGLOBAL, RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER,
    S_OK,
};
use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_MOVE, DROPEFFECT_NONE, ReleaseStgMedium,
};
use windows::Win32::UI::Shell::{
    BHID_DataObject, CFSTR_FILEDESCRIPTORW, CFSTR_PREFERREDDROPEFFECT,
    SHCreateShellItemArrayFromIDLists,
};
use windows::core::{PCWSTR, w};

/// Pictures with transparency, as browsers and image editors offer them.
pub const PNG: PCWSTR = w!("PNG");

/// Places that are looked up before somebody can change their mind again.
const TOGETHER: usize = 500;

/// Number of a format that has a name.
pub fn format(name: PCWSTR) -> u16 {
    // SAFETY: the names are constants. The numbers of names are above 0xC000 and fit.
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

pub fn request(format: u16, index: i32, storage: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: storage as u32,
    }
}

/// Contents of one format, released when dropped.
pub struct Medium(pub STGMEDIUM);

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: received from a data object and not used after this.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

/// Somebody else has the clipboard open for a moment, or the other application has something
/// else to do.
fn is_busy(error: &windows::core::Error) -> bool {
    [
        CLIPBRD_E_CANT_OPEN,
        RPC_E_CALL_REJECTED,
        RPC_E_SERVERCALL_RETRYLATER,
    ]
    .contains(&error.code())
}

impl Medium {
    /// Asks the application that offers the data, which may take its time.
    pub fn get(data: &IDataObject, request: &FORMATETC) -> windows::core::Result<Self> {
        let mut left = 20;
        loop {
            // SAFETY: a plain call.
            match unsafe { data.GetData(request) } {
                Err(error) if is_busy(&error) && left > 0 => {
                    left -= 1;
                    std::thread::sleep(Duration::from_millis(15));
                }
                result => return result.map(Self),
            }
        }
    }

    pub fn memory(&self) -> Option<Memory<'_>> {
        if self.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        // SAFETY: the union holds this member, as `tymed` says.
        Memory::lock(unsafe { &self.0.u.hGlobal })
    }
}

/// Global memory that stays in place while this lives.
pub struct Memory<'a> {
    handle: &'a HGLOBAL,
    start: *const u8,
    size: usize,
}

impl<'a> Memory<'a> {
    pub fn lock(handle: &'a HGLOBAL) -> Option<Self> {
        // SAFETY: plain calls; an invalid handle gives a null pointer.
        let (start, size) = unsafe { (GlobalLock(*handle), GlobalSize(*handle)) };
        (!start.is_null()).then_some(Self {
            handle,
            start: start.cast(),
            size,
        })
    }
}

impl std::ops::Deref for Memory<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: locked until `drop`, and Windows said how long it is.
        unsafe { std::slice::from_raw_parts(self.start, self.size) }
    }
}

impl Drop for Memory<'_> {
    fn drop(&mut self) {
        // SAFETY: belongs to the call in `lock`. An error only says that no lock is left.
        let _ = unsafe { GlobalUnlock(*self.handle) };
    }
}

/// Movable memory with a copy of the bytes. Hand it to Windows or free it.
pub fn global(bytes: &[u8]) -> windows::core::Result<HGLOBAL> {
    // SAFETY: the new memory is at least as long as the bytes and is written before use.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let start = GlobalLock(handle);
        if start.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(handle));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), start.cast(), bytes.len());
        let _ = GlobalUnlock(handle);
        Ok(handle)
    }
}

pub fn has(data: &IDataObject, format: u16) -> bool {
    // SAFETY: a plain call. It does not make the other application produce the data.
    unsafe { data.QueryGetData(&request(format, -1, TYMED_HGLOBAL.0)) == S_OK }
}

pub fn number(data: &IDataObject, format: u16) -> Option<u32> {
    let medium = Medium::get(data, &request(format, -1, TYMED_HGLOBAL.0)).ok()?;
    first_number(&medium.memory()?)
}

fn first_number(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

pub fn set(data: &IDataObject, format: u16, bytes: &[u8]) -> windows::core::Result<()> {
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 {
            hGlobal: global(bytes)?,
        },
        ..Default::default()
    };
    // SAFETY: when the call succeeds, the data object owns the memory.
    unsafe {
        data.SetData(&request(format, -1, TYMED_HGLOBAL.0), &medium, true)
            .inspect_err(|_| {
                let _ = GlobalFree(Some(medium.u.hGlobal));
            })
    }
}

pub fn set_effect(
    data: &IDataObject,
    name: PCWSTR,
    effect: DROPEFFECT,
) -> windows::core::Result<()> {
    set(data, format(name), &effect.0.to_le_bytes())
}

/// `None` without such a format. Fails when somebody does not give it out now.
fn found(data: &IDataObject, format: u16) -> windows::core::Result<Option<Medium>> {
    match Medium::get(data, &request(format, -1, TYMED_HGLOBAL.0)) {
        Ok(medium) => Ok(Some(medium)),
        Err(error) if is_busy(&error) || has(data, format) => Err(error),
        Err(_) => Ok(None),
    }
}

/// Paths of files and folders. Empty when there are none.
pub fn paths(data: &IDataObject) -> windows::core::Result<Vec<String>> {
    let medium = found(data, CF_HDROP.0)?;
    let listed = medium.and_then(|medium| listed(&medium.memory()?));
    Ok(listed.unwrap_or_default())
}

/// Reads `DROPFILES`: a header, then the paths, each with a zero behind it, and one more zero.
/// `DragQueryFileW` begins at the first path for each one, which takes minutes for very many.
fn listed(bytes: &[u8]) -> Option<Vec<String>> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let list = bytes.get(number(0)? as usize..)?;
    let units = if number(16)? == 0 {
        wide(list)
    } else {
        units(list).collect()
    };
    let paths = units.split(|&unit| unit == 0);
    let paths = paths.take_while(|path| !path.is_empty());
    Some(
        paths
            .map(|path| path_text(OsString::from_wide(path)))
            .collect(),
    )
}

/// `CF_HDROP` with these paths.
pub fn list(paths: &[PathBuf]) -> Vec<u8> {
    let mut bytes = vec![0; 20];
    bytes[0] = 20;
    bytes[16] = 1;
    for path in paths {
        let units = path.as_os_str().encode_wide().chain([0]);
        bytes.extend(units.flat_map(u16::to_le_bytes));
    }
    bytes.extend([0, 0]);
    bytes
}

fn units(bytes: &[u8]) -> impl Iterator<Item = u16> {
    let units = bytes.as_chunks().0.iter();
    units.map(|unit| u16::from_le_bytes(*unit))
}

/// From the code page of Windows, which old applications use.
fn wide(list: &[u8]) -> Vec<u16> {
    let end = list.windows(2).position(|two| two == [0, 0]);
    let list = &list[..end.unwrap_or(list.len())];
    if list.is_empty() {
        return Vec::new();
    }
    // Never more units than bytes.
    let mut units = vec![0; list.len()];
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS::default();
    // SAFETY: a plain call; the slices say how long they are.
    let length = unsafe { MultiByteToWideChar(CP_ACP, flags, list, Some(&mut units)) };
    units.truncate(usize::try_from(length).unwrap_or_default());
    units
}

/// What the source wants to happen, which for a clipboard says "cut" or "copied".
pub fn preferred(data: &IDataObject) -> windows::core::Result<TransferEffect> {
    let medium = found(data, format(CFSTR_PREFERREDDROPEFFECT))?;
    let effect = medium.and_then(|medium| first_number(&medium.memory()?));
    Ok(preferred_of(DROPEFFECT(effect.unwrap_or_default())))
}

fn preferred_of(effect: DROPEFFECT) -> TransferEffect {
    if effect.contains(DROPEFFECT_COPY) {
        TransferEffect::Copy
    } else if effect.contains(DROPEFFECT_MOVE) {
        TransferEffect::Move
    } else if effect.contains(DROPEFFECT_LINK) {
        TransferEffect::Link
    } else {
        TransferEffect::Copy
    }
}

/// What there is besides paths. Text comes before a picture, because table programs offer a
/// picture of the cells as well.
pub fn content(data: &IDataObject) -> Option<ClipboardContent> {
    if has(data, format(CFSTR_FILEDESCRIPTORW)) {
        Some(ClipboardContent::Files)
    } else if has(data, CF_UNICODETEXT.0) {
        Some(ClipboardContent::Text)
    } else if has_picture(data) {
        Some(ClipboardContent::Image)
    } else {
        None
    }
}

/// Text that is not empty, where it goes before a picture; see [`content`].
pub fn text(data: &IDataObject) -> Option<String> {
    let medium = found(data, CF_UNICODETEXT.0).ok()??;
    let units: Vec<u16> = units(&medium.memory()?)
        .take_while(|&unit| unit != 0)
        .collect();
    (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
}

pub fn has_picture(data: &IDataObject) -> bool {
    has(data, format(PNG)) || has(data, CF_DIBV5.0) || has(data, CF_DIB.0)
}

pub fn effect_of(effect: TransferEffect) -> DROPEFFECT {
    match effect {
        TransferEffect::Copy => DROPEFFECT_COPY,
        TransferEffect::Move => DROPEFFECT_MOVE,
        TransferEffect::Link => DROPEFFECT_LINK,
    }
}

pub fn effects_of(effects: &[TransferEffect]) -> DROPEFFECT {
    effects
        .iter()
        .fold(DROPEFFECT_NONE, |all, &effect| all | effect_of(effect))
}

pub fn effects_in(effects: DROPEFFECT) -> Vec<TransferEffect> {
    [
        TransferEffect::Copy,
        TransferEffect::Move,
        TransferEffect::Link,
    ]
    .into_iter()
    .filter(|&effect| effects.contains(effect_of(effect)))
    .collect()
}

/// Places of items, found on one thread and used on another one: finding them reads the disk.
pub struct Places(Vec<Place>);

// SAFETY: plain memory from an allocator that all threads of the process share.
unsafe impl Send for Places {}

impl Places {
    /// Fails with `cancelled` when they are not `wanted` any more.
    pub fn find(paths: &[PathBuf], wanted: impl Fn() -> bool) -> Result<Self> {
        let mut places = Vec::with_capacity(paths.len());
        for part in paths.chunks(TOGETHER) {
            if !wanted() {
                return Err(ErrorCode::Cancelled.into());
            }
            places.extend(items::places(part)?);
        }
        Ok(Self(places))
    }

    /// The same object that File Explorer hands out, in the apartment of this thread.
    pub fn data_object(&self) -> Result<IDataObject> {
        let lists: Vec<_> = self.0.iter().map(|place| place.0.cast_const()).collect();
        // SAFETY: the lists live until the call returns; it copies them.
        unsafe {
            SHCreateShellItemArrayFromIDLists(&lists)
                .and_then(|items| items.BindToHandler(None, &BHID_DataObject))
        }
        .map_err(|cause| items::error(&cause))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use gf_contracts::path_from_text;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard};
    use windows::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DV_E_FORMATETC, E_NOTIMPL, OLE_E_ADVISENOTSUPPORTED,
    };
    use windows::Win32::System::Com::{
        DATADIR_GET, IAdviseSink, IBindCtx, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
        IStream, TYMED_ISTREAM,
    };
    use windows::Win32::UI::Shell::{
        IDataObjectAsyncCapability, IDataObjectAsyncCapability_Impl, SHCreateMemStream,
        SHCreateStdEnumFmtEtc,
    };
    use windows::core::{BOOL, HRESULT, Ref, implement};

    /// Offers bytes in memory, like another application would. May be asked on several threads
    /// at once, as Windows does during a drag.
    #[implement(IDataObject, IDataObjectAsyncCapability)]
    #[derive(Default)]
    pub struct Offer {
        /// Format, index and contents.
        pub formats: Mutex<Vec<(u16, i32, Vec<u8>)>>,
        /// Serves contents with an index as a stream.
        pub streams: bool,
        /// Blocks before contents with an index are given out.
        pub delay: std::time::Duration,
        /// The same for all others.
        pub wait: std::time::Duration,
        /// Gives the contents out after the drop as well, and counts how often that ended.
        pub after_drop: Option<Arc<AtomicU32>>,
    }

    impl Offer {
        fn formats(&self) -> MutexGuard<'_, Vec<(u16, i32, Vec<u8>)>> {
            self.formats.lock().unwrap()
        }

        pub fn with(formats: &[(u16, i32, &[u8])]) -> Self {
            let formats = formats
                .iter()
                .map(|&(format, index, bytes)| (format, index, bytes.to_vec()));
            Self {
                formats: Mutex::new(formats.collect()),
                ..Self::default()
            }
        }
    }

    impl IDataObjectAsyncCapability_Impl for Offer_Impl {
        fn SetAsyncMode(&self, _: BOOL) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn GetAsyncMode(&self) -> windows::core::Result<BOOL> {
            Ok(self.after_drop.is_some().into())
        }

        fn StartOperation(&self, _: Ref<IBindCtx>) -> windows::core::Result<()> {
            Ok(())
        }

        fn InOperation(&self) -> windows::core::Result<BOOL> {
            Err(E_NOTIMPL.into())
        }

        fn EndOperation(&self, _: HRESULT, _: Ref<IBindCtx>, _: u32) -> windows::core::Result<()> {
            if let Some(ended) = &self.after_drop {
                ended.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        }
    }

    impl IDataObject_Impl for Offer_Impl {
        fn GetData(&self, wanted: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            // SAFETY: the caller passes a live structure.
            let wanted = unsafe { &*wanted };
            let is_wanted = |(format, index, _): &&(u16, i32, _)| {
                *format == wanted.cfFormat && (*index == wanted.lindex || *index == -1)
            };
            let found = self.formats().iter().find(is_wanted).cloned();
            let (_, index, bytes) = found.ok_or(DV_E_FORMATETC)?;
            std::thread::sleep(if index >= 0 { self.delay } else { self.wait });
            if index >= 0 && self.streams {
                // SAFETY: a plain call.
                let stream: Option<IStream> = unsafe { SHCreateMemStream(Some(&bytes)) };
                return Ok(STGMEDIUM {
                    tymed: TYMED_ISTREAM.0 as u32,
                    u: STGMEDIUM_0 {
                        pstm: std::mem::ManuallyDrop::new(stream),
                    },
                    ..Default::default()
                });
            }
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 {
                    hGlobal: global(&bytes)?,
                },
                ..Default::default()
            })
        }

        fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn QueryGetData(&self, wanted: *const FORMATETC) -> HRESULT {
            // SAFETY: as above.
            let wanted = unsafe { &*wanted };
            let formats = self.formats();
            if formats
                .iter()
                .any(|(format, ..)| *format == wanted.cfFormat)
            {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
            DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            format: *const FORMATETC,
            medium: *const STGMEDIUM,
            release: BOOL,
        ) -> windows::core::Result<()> {
            // SAFETY: as above; with `release` the medium is ours.
            unsafe {
                let format = (*format).cfFormat;
                let medium = std::mem::ManuallyDrop::new(Medium((*medium).clone()));
                let bytes = medium.memory().ok_or(DV_E_FORMATETC)?.to_vec();
                if release.as_bool() {
                    drop(std::mem::ManuallyDrop::into_inner(medium));
                }
                let mut formats = self.formats();
                formats.retain(|(other, ..)| *other != format);
                formats.push((format, -1, bytes));
            }
            Ok(())
        }

        fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
            if direction != DATADIR_GET.0 as u32 {
                return Err(E_NOTIMPL.into());
            }
            let formats: Vec<_> = self
                .formats()
                .iter()
                .map(|(format, ..)| request(*format, -1, TYMED_HGLOBAL.0))
                .collect();
            // SAFETY: a plain call that copies the list.
            unsafe { SHCreateStdEnumFmtEtc(&formats) }
        }

        fn DAdvise(
            &self,
            _: *const FORMATETC,
            _: u32,
            _: Ref<IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }

        fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }

        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }
    }

    /// `CF_HDROP` with these paths.
    pub fn file_list(paths: &[&str]) -> Vec<u8> {
        let mut bytes = vec![0; 20];
        bytes[0] = 20;
        bytes[16] = 1;
        for path in paths {
            bytes.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        bytes.extend([0, 0]);
        bytes
    }

    #[test]
    fn the_wish_of_the_source_is_understood_like_in_file_explorer() {
        let of = |bits| preferred_of(DROPEFFECT(bits));
        // Copying offers a link too, cutting only the move.
        assert_eq!(of(5), TransferEffect::Copy);
        assert_eq!(of(2), TransferEffect::Move);
        assert_eq!(of(4), TransferEffect::Link);
        assert_eq!(of(0), TransferEffect::Copy);
    }

    #[test]
    fn allowed_effects_survive_the_way_through_windows() {
        let effects = [TransferEffect::Copy, TransferEffect::Link];
        assert_eq!(effects_in(effects_of(&effects)), effects);
        assert!(effects_in(DROPEFFECT(0x8000_0000)).is_empty());
    }

    #[test]
    fn paths_of_any_length_are_read_and_other_contents_are_named() {
        let long = format!("D:\\{}\\说明.txt", "资料\\".repeat(200));
        let list = file_list(&["C:\\a b.txt", &long]);
        let data: IDataObject = Offer::with(&[(CF_HDROP.0, -1, &list)]).into();
        assert_eq!(paths(&data).unwrap(), ["C:\\a b.txt", &long]);

        let of = |formats: &[u16]| {
            let formats: Vec<_> = formats.iter().map(|&f| (f, -1, &b"x"[..])).collect();
            content(&IDataObject::from(Offer::with(&formats)))
        };
        let files = format(CFSTR_FILEDESCRIPTORW);
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[CF_DIB.0]), Some(ClipboardContent::Image));
        assert_eq!(of(&[format(PNG)]), Some(ClipboardContent::Image));
        assert_eq!(
            of(&[CF_DIB.0, CF_UNICODETEXT.0]),
            Some(ClipboardContent::Text)
        );
        assert_eq!(
            of(&[CF_UNICODETEXT.0, files]),
            Some(ClipboardContent::Files)
        );
        let none: IDataObject = Offer::default().into();
        assert!(paths(&none).unwrap().is_empty());
    }

    #[test]
    fn a_list_in_the_code_page_of_windows_is_read_as_well() {
        let mut bytes = file_list(&[]);
        bytes.truncate(20);
        bytes[16] = 0;
        bytes.extend(b"C:\\a b.txt\0D:\\b\0\0left over");
        assert_eq!(listed(&bytes).unwrap(), ["C:\\a b.txt", "D:\\b"]);
        assert!(listed(&bytes[..20]).unwrap().is_empty());
    }

    #[test]
    fn a_damaged_list_gives_what_it_holds() {
        let list = file_list(&["C:\\a", "D:\\b"]);
        assert_eq!(listed(&list[..list.len() - 4]).unwrap(), ["C:\\a", "D:\\b"]);
        assert_eq!(listed(&list[..29]).unwrap(), ["C:\\a"[..4].to_owned()]);
        assert_eq!(listed(&list[..19]), None);
        let mut beyond = list.clone();
        beyond[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(listed(&beyond), None);
        // A name that is not valid Unicode leads to its file, too.
        let mut broken = file_list(&["C:\\a?"]);
        broken[28..30].copy_from_slice(&0xD83D_u16.to_le_bytes());
        let paths = listed(&broken).unwrap();
        assert_eq!(paths, ["C:\\a<D83D>"]);
        assert_eq!(super::list(&[path_from_text(&paths[0])]), broken);
    }

    /// One pass per path would take a hundred times longer here for ten times as many.
    #[test]
    fn the_time_grows_with_the_number_of_paths() {
        let time = |count: usize| {
            let paths: Vec<_> = (0..count)
                .map(|number| {
                    format!("D:\\资料\\2026\\照片与视频\\一个较长的文件名称 {number:06}.jpeg")
                })
                .collect();
            let list = file_list(&paths.iter().map(String::as_str).collect::<Vec<_>>());
            let data: IDataObject = Offer::with(&[(CF_HDROP.0, -1, &list)]).into();
            let start = std::time::Instant::now();
            let read = super::paths(&data).unwrap();
            let time = start.elapsed();
            assert_eq!(read, paths);
            time
        };
        let times = [1_000, 10_000, 100_000].map(time);
        println!("reading 1,000, 10,000 and 100,000 paths: {times:?}");
        assert!(
            times[2] < times[1] * 40 + Duration::from_millis(100),
            "{times:?}"
        );
    }

    #[test]
    fn looking_up_places_ends_when_nobody_wants_them() {
        let asked = std::cell::Cell::new(0);
        let paths = vec![PathBuf::from("C:\\没有这个文件夹\\a"); 2];
        let found = Places::find(&paths, || {
            asked.set(asked.get() + 1);
            false
        });
        assert_eq!(found.err().unwrap().code, ErrorCode::Cancelled);
        assert_eq!(asked.get(), 1);
    }
}
