//! Puts a text on the clipboard.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::Result;

pub fn copy(window: HWND, text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory has room for the text, and belongs to Windows once the clipboard has
    // taken it. The clipboard is closed again on every way out.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&text[..]))?;
        let place = GlobalLock(memory).cast::<u16>();
        if !place.is_null() {
            place.copy_from_nonoverlapping(text.as_ptr(), text.len());
            let _ = GlobalUnlock(memory);
        }
        let put = OpenClipboard(Some(window)).and_then(|()| {
            let put = EmptyClipboard()
                .and_then(|()| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))));
            let _ = CloseClipboard();
            put
        });
        if put.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        put.map(drop)
    }
}
