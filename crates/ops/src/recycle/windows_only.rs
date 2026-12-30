//! What only Windows can do: the shell puts items into the recycle bin.

use super::*;
use crate::com;
use crate::disk::since_1601;
use crate::paths::{exact, failed, from_text, shown};
use gf_contracts::{ErrorCode, ErrorInfo};
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, MAX_PATH};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{GetVolumePathNameW, MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{
    BHID_Transfer, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_ACCESSDENIED_READONLY,
    COPYENGINE_E_PATH_NOT_FOUND_SRC, COPYENGINE_E_PATH_TOO_DEEP_SRC,
    COPYENGINE_E_RECYCLE_BIN_NOT_FOUND, COPYENGINE_E_RECYCLE_FORCE_NUKE,
    COPYENGINE_E_RECYCLE_PATH_TOO_LONG, COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
    COPYENGINE_E_REQUIRES_ELEVATION, COPYENGINE_E_SHARING_VIOLATION_SRC, FOLDERID_RecycleBinFolder,
    IShellItem, ITransferSource, KF_FLAG_DEFAULT, SHCNE_CREATE, SHCNE_MKDIR, SHCNF_FLUSHNOWAIT,
    SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderItem, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::core::{PCWSTR, PWSTR};

/// Moves an item to the recycle bin and returns its place there.
///
/// `IFileOperation`, the usual way, deletes an item for good when it does not fit into the
/// bin, and reports success; neither its flags nor its events prevent that. `RecycleItem`,
/// on which it is built, recycles or fails.
pub fn recycle(path: &Path) -> Result<PathBuf> {
    if path.parent().is_none() {
        // A drive.
        return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(path)));
    }
    std::fs::symlink_metadata(path).map_err(|e| failed(&e, path))?;
    let refused = || ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(path));
    // The shell takes ordinary paths only. When the ordinary path means something else,
    // such as `a` instead of `a `, the item cannot be recycled.
    let plain = shown(path);
    let means_the_same = std::path::absolute(&plain).is_ok_and(|p| p.as_os_str() == &*plain)
        && exact(Path::new(&plain)).is_ok_and(|p| p == path);
    if !means_the_same {
        return Err(refused());
    }
    let name = plain.clone();
    let since = now();
    let place = com::run(move || {
        let item = com::item(&name).map_err(|error| {
            // The item is there, so the shell cannot handle its path.
            let long = name.encode_utf16().count() >= MAX_PATH as usize;
            let cannot = long.then(|| ErrorCode::NoRecycleBin.into());
            cannot.unwrap_or_else(|| com::failed(&error))
        })?;
        transfer(&item).map_err(|e| ErrorInfo {
            os_code: Some(e.code().0.cast_unsigned()),
            ..reason(&e)
        })
    })
    .map_err(|e| e.at(&*plain))?;
    // Success may also mean that the shell did nothing.
    if std::fs::symlink_metadata(path).is_ok() && place.is_none() {
        return Err(refused());
    }
    place
        .and_then(|place| exact(Path::new(&place)).ok())
        .filter(|place| is_place(place) && std::fs::symlink_metadata(place).is_ok())
        .or_else(|| latest(path, since).ok().flatten())
        .ok_or_else(|| ErrorInfo::new(ErrorCode::Internal).at(plain))
}

/// Units of 100 ns since 1601.
fn now() -> i64 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    since_1601(since_1970.map_or(0, |time| time.as_millis() as i64))
}

/// Returns the new path as the shell writes it, if it says so.
fn transfer(item: &IShellItem) -> windows::core::Result<Option<String>> {
    // SAFETY: Ordinary COM calls on the thread that owns the objects.
    let recycled = unsafe {
        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let source: ITransferSource = item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
        source.RecycleItem(item, &bin, TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32)
    };
    match recycled {
        Ok(item) => Ok(com::display_name(&item, SIGDN_FILESYSPATH)
            .or_else(|| com::display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING))),
        // Success without an item.
        Err(error) if error.code().is_ok() => Ok(None),
        Err(error) => Err(error),
    }
}

fn reason(error: &windows::core::Error) -> ErrorInfo {
    let code = match error.code() {
        COPYENGINE_E_RECYCLE_FORCE_NUKE
        | COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
        | COPYENGINE_E_RECYCLE_PATH_TOO_LONG
        | COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
        | COPYENGINE_E_PATH_TOO_DEEP_SRC => ErrorCode::NoRecycleBin,
        COPYENGINE_E_ACCESS_DENIED_SRC
        | COPYENGINE_E_ACCESSDENIED_READONLY
        | COPYENGINE_E_REQUIRES_ELEVATION => ErrorCode::AccessDenied,
        COPYENGINE_E_SHARING_VIOLATION_SRC => ErrorCode::InUse,
        COPYENGINE_E_PATH_NOT_FOUND_SRC => ErrorCode::NotFound,
        _ => return com::failed(error),
    };
    code.into()
}

/// The item that came from `original` and was recycled last, but not before `since` (units
/// of 100 ns since 1601). Something older of that name is another item.
pub fn latest(original: &Path, since: i64) -> io::Result<Option<PathBuf>> {
    let Some(root) = root_of(original) else {
        return Ok(None);
    };
    // The recycle bin of a drive that does not answer cannot be read either.
    std::fs::symlink_metadata(&root)?;
    records::latest(&root, original, since)
}

/// Moves an item from its place in the recycle bin to a name that does not exist yet.
pub fn unrecycle(place: &Path, to: &Path) -> io::Result<()> {
    if !is_place(place) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let folder = std::fs::symlink_metadata(place)?.is_dir();
    let (from, target) = (com::wide_path(place), com::wide_path(to));
    // SAFETY: Both paths end with a zero and outlive the call. Without flags it neither
    // replaces a file nor copies to another drive.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(target.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|e| io::Error::from_raw_os_error(com::failed(&e).os_code.map_or(0, win32)))?;
    forget(place);
    let shown = com::wide(&shown(to));
    let event = if folder { SHCNE_MKDIR } else { SHCNE_CREATE };
    // SAFETY: With `SHCNF_PATHW` the first value is a text that ends with a zero.
    unsafe {
        SHChangeNotify(
            event,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(shown.as_ptr().cast()),
            None,
        );
    }
    Ok(())
}

fn win32(hresult: u32) -> i32 {
    let low = if hresult >> 16 == 0x8007 {
        hresult & 0xFFFF
    } else {
        hresult
    };
    low.cast_signed()
}

/// Checks an identifier that the interface sent back. It names an item in the recycle bin
/// of this user and nothing else.
pub fn place(id: &str) -> Result<PathBuf> {
    let path = from_text(id)?;
    if is_place(&path) {
        Ok(path)
    } else {
        Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(id))
    }
}

/// Where an item of the recycle bin came from, and when it was deleted, in units of 100 ns
/// since 1601.
pub fn original(place: &Path) -> Result<(PathBuf, i64)> {
    let record = record_of(place).ok_or(ErrorCode::InvalidRequest)?;
    std::fs::symlink_metadata(place).map_err(|e| failed(&e, place))?;
    let bytes = std::fs::read(&record).map_err(|e| failed(&e, place))?;
    let (_, deleted, original) =
        origin(&bytes).ok_or_else(|| ErrorInfo::new(ErrorCode::Corrupt).at(shown(place)))?;
    Ok((exact(Path::new(&OsString::from_wide(&original)))?, deleted))
}

/// Deletes what the recycle bin knows about an item that is no longer in it. Windows
/// ignores a record without its item, so a failure changes nothing.
pub fn forget(place: &Path) {
    let gone = std::fs::symlink_metadata(place)
        .is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
    if let Some(record) = record_of(place).filter(|_| gone && is_place(place)) {
        let _ = std::fs::remove_file(record);
    }
}

fn is_place(path: &Path) -> bool {
    let found = path
        .to_str()
        .zip(user())
        .and_then(|(path, user)| root_of_place(path, user));
    found.is_some_and(|root| {
        let root = format!(r"{root}\");
        root_of(Path::new(&root))
            .is_some_and(|found| shown(&found).eq_ignore_ascii_case(&shown(Path::new(&root))))
    })
}

/// The size of the largest file that the recycle bin for this path takes, as far as its settings
/// tell. `None` where there is no bin, or where it is switched off.
pub fn limit(path: &Path) -> Option<u64> {
    let root = root_of(path)?;
    if !drives::has_bin(&root) {
        return None;
    }
    let settings = drives::settings(&root);
    let limit = settings.capacity.or_else(|| drives::usual_capacity(&root));
    limit.filter(|_| settings.enabled)
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    /// Missing in the `windows` crate.
    fn SHUpdateRecycleBinIcon();
}

/// Lets the icon on the desktop show whether the bins are empty.
pub fn refresh() {
    let _ = com::run(|| {
        // SAFETY: No conditions.
        unsafe { SHUpdateRecycleBinIcon() };
        Ok(())
    });
}

/// Root folder of the drive that holds a path.
pub fn root_of(path: &Path) -> Option<PathBuf> {
    let path = com::wide_path(path);
    let mut root = vec![0; path.len() + 8];
    // SAFETY: The path ends with a zero; the buffer is passed with its length.
    unsafe { GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut root) }.ok()?;
    let end = root.iter().position(|unit| *unit == 0)?;
    Some(OsString::from_wide(&root[..end]).into())
}

/// Identifier of the user in the form in which folders are named after it.
pub fn user() -> Option<&'static str> {
    static USER: OnceLock<Option<String>> = OnceLock::new();
    USER.get_or_init(read_user).as_deref()
}

fn read_user() -> Option<String> {
    // SAFETY: The buffer is aligned and passed with its length. The token is closed and
    // the text freed once, after its last use.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut buffer = [0u64; 32];
        let mut length = 0;
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        read.ok()?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let user = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.as_ptr().cast())));
        user
    }
}

#[cfg(test)]
pub mod tests;
