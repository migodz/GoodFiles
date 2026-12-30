//! The recycle bin.
//!
//! Windows keeps a deleted item in a folder of its drive, `$Recycle.Bin\<user>`: the item
//! itself as `$R…`, and a small file `$I…` with the same ending that says where it came from.
//! An item is put there by the shell, because only the shell knows the settings and limits of
//! the bin. The `$R…` path identifies it from then on.

use gf_contracts::ErrorCode;
use gf_runtime::Result;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recycled {
    /// Exact path of the item in the recycle bin.
    pub place: PathBuf,
    pub original: PathBuf,
    pub folder: bool,
    /// Of everything inside, for a folder.
    pub size: u64,
    /// Units of 100 ns since 1601.
    pub deleted: i64,
}

#[cfg(windows)]
pub use windows_only::{
    empty, forget, latest, list, original, place, purge, recycle, unrecycle, user,
};

#[cfg(not(windows))]
pub use elsewhere::{empty, forget, list, original, place, purge};

/// Contents of an `$I…` file: size, time of deletion and original path. `None` when it is
/// damaged or of an unknown version.
fn origin(bytes: &[u8]) -> Option<(u64, i64, Vec<u16>)> {
    let number = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    let name = match number(0)? {
        // Up to Windows 8.1: a field of fixed length.
        1 => bytes.get(24..24 + 520)?,
        // Since Windows 10: the length, with the zero at the end, and the text.
        2 => {
            let length = u32::from_le_bytes(bytes.get(24..28)?.try_into().ok()?);
            let end = usize::try_from(length)
                .ok()?
                .checked_mul(2)?
                .checked_add(28)?;
            bytes.get(28..end)?
        }
        _ => return None,
    };
    let (units, _) = name.as_chunks::<2>();
    let mut units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    units.truncate(units.iter().position(|unit| *unit == 0)?);
    let deleted = i64::try_from(number(16)?).ok()?;
    (!units.is_empty()).then_some((number(8)?, deleted, units))
}

/// Root of the drive when the exact path names an item that lies directly in the recycle bin
/// of this user. Drives without users, such as memory sticks, have no folder for each.
fn root_of_place<'a>(path: &'a str, user: &str) -> Option<&'a str> {
    let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let (folder, name) = path.rsplit_once('\\')?;
    if name.len() < 3 || !name.get(..2).is_some_and(|start| is(start, "$R")) || name.contains(':') {
        return None;
    }
    let (above, last) = folder.rsplit_once('\\')?;
    let (root, bin) = if is(last, user) {
        above.rsplit_once('\\')?
    } else {
        (above, last)
    };
    is(bin, "$Recycle.Bin").then_some(root)
}

/// `$I…` that belongs to `$R…`.
fn record_of(place: &Path) -> Option<PathBuf> {
    // The rest is made of random letters and the original extension.
    let name = place.file_name()?.to_str()?;
    Some(place.with_file_name(format!("$I{}", name.get(2..)?)))
}

#[cfg(not(windows))]
mod elsewhere {
    use super::*;

    fn absent<T>() -> Result<T> {
        Err(ErrorCode::NoRecycleBin.into())
    }

    pub fn recycle(_path: &Path) -> Result<PathBuf> {
        absent()
    }

    pub fn unrecycle(_place: &Path, _to: &Path) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub fn place(_id: &str) -> Result<PathBuf> {
        absent()
    }

    pub fn original(_place: &Path) -> Result<PathBuf> {
        absent()
    }

    pub fn forget(_place: &Path) {}

    pub fn list(_check: &(dyn Fn() -> Result<()> + Sync)) -> Result<Vec<Recycled>> {
        Ok(vec![])
    }

    pub fn purge(_place: &Path, _step: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        absent()
    }

    pub fn empty() -> Result<()> {
        absent()
    }
}

#[cfg(windows)]
mod windows_only {
    use super::*;
    use crate::com;
    use crate::disk::since_1601;
    use crate::paths::{exact, failed, from_text, shown};
    use gf_contracts::ErrorInfo;
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::fs::{Metadata, ReadDir};
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::{FileTypeExt, MetadataExt};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Win32::Foundation::{
        CloseHandle, E_UNEXPECTED, HANDLE, HLOCAL, LocalFree, MAX_PATH,
    };
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::Storage::FileSystem::{
        FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetVolumePathNameW,
        GetVolumePathNamesForVolumeNameW, MOVE_FILE_FLAGS, MoveFileExW,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::UI::Shell::{
        BHID_Transfer, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_ACCESSDENIED_READONLY,
        COPYENGINE_E_PATH_NOT_FOUND_SRC, COPYENGINE_E_PATH_TOO_DEEP_SRC,
        COPYENGINE_E_RECYCLE_BIN_NOT_FOUND, COPYENGINE_E_RECYCLE_FORCE_NUKE,
        COPYENGINE_E_RECYCLE_PATH_TOO_LONG, COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
        COPYENGINE_E_REQUIRES_ELEVATION, COPYENGINE_E_SHARING_VIOLATION_SRC,
        FOLDERID_RecycleBinFolder, IShellItem, ITransferSource, KF_FLAG_DEFAULT, SHCNE_CREATE,
        SHCNE_MKDIR, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHChangeNotify, SHERB_NOCONFIRMATION,
        SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHGetKnownFolderItem,
        SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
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
        latest_in(&root, original, since)
    }

    fn latest_in(root: &Path, original: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        /// The clock from which Windows takes the time of deletion goes in steps.
        const STEP: i64 = 20 * 10_000;
        /// Dates of files are that coarse on FAT.
        const COARSE: i64 = 2 * 10_000_000;
        let _quiet = com::Quiet::new();
        if let Some(user) = user()
            && let Err(e) = std::fs::read_dir(root.join("$Recycle.Bin").join(user))
            // It is created when the first item is deleted.
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
        let mut records = records(root, &|| Ok(())).map_err(|_| io::Error::other("cancelled"))?;
        records.sort_by_key(|record| std::cmp::Reverse(record.written));
        let wanted = crate::names::key(original.as_os_str());
        Ok(records
            .into_iter()
            // A record is written once, when the item is deleted.
            .take_while(|record| record.written.saturating_add(COARSE) >= since)
            .filter_map(|record| record.read())
            .find(|item| {
                item.deleted.saturating_add(STEP) >= since
                    && crate::names::key(item.original.as_os_str()) == wanted
            })
            .map(|item| item.place))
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

    /// Where an item of the recycle bin came from.
    pub fn original(place: &Path) -> Result<PathBuf> {
        let record = record_of(place).ok_or(ErrorCode::InvalidRequest)?;
        std::fs::symlink_metadata(place).map_err(|e| failed(&e, place))?;
        let bytes = std::fs::read(&record).map_err(|e| failed(&e, place))?;
        let (_, _, original) =
            origin(&bytes).ok_or_else(|| ErrorInfo::new(ErrorCode::Corrupt).at(shown(place)))?;
        exact(Path::new(&OsString::from_wide(&original)))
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

    /// Everything in the recycle bins of this user on all drives, most recently deleted first.
    /// `check` runs before each item and can end the work.
    pub fn list(check: &(dyn Fn() -> Result<()> + Sync)) -> Result<Vec<Recycled>> {
        let _quiet = com::Quiet::new();
        let mut found = vec![];
        for root in drives() {
            found.extend(records(&root, check)?);
        }
        let mut items = read_all(&found, check)?;
        items.sort_by(|a, b| (b.deleted, &b.place).cmp(&(a.deleted, &a.place)));
        Ok(items)
    }

    /// Opening a file takes most of the time, and several can be opened at once.
    fn read_all(
        records: &[Record],
        check: &(dyn Fn() -> Result<()> + Sync),
    ) -> Result<Vec<Recycled>> {
        const THREADS: usize = 8;
        /// Fewer are not worth a thread.
        const SHARE: usize = 32;
        let next = AtomicUsize::new(0);
        let work = || -> Result<Vec<Recycled>> {
            let _quiet = com::Quiet::new();
            let mut items = vec![];
            while let Some(record) = records.get(next.fetch_add(1, Relaxed)) {
                check()?;
                items.extend(record.read());
            }
            Ok(items)
        };
        std::thread::scope(|scope| {
            let more = 1..THREADS.min(records.len().div_ceil(SHARE));
            let start = |_| std::thread::Builder::new().spawn_scoped(scope, work).ok();
            let helpers: Vec<_> = more.filter_map(start).collect();
            let mut items = work()?;
            for helper in helpers {
                items.extend(helper.join().map_err(|_| ErrorCode::Internal)??);
            }
            Ok(items)
        })
    }

    /// An `$I…` file whose item is there.
    struct Record {
        path: PathBuf,
        place: PathBuf,
        folder: bool,
        /// Units of 100 ns since 1601.
        written: i64,
    }

    impl Record {
        fn read(&self) -> Option<Recycled> {
            let (size, deleted, original) = origin(&std::fs::read(&self.path).ok()?)?;
            let original = PathBuf::from(OsString::from_wide(&original));
            Some(Recycled {
                place: self.place.clone(),
                original: exact(&original).ok()?,
                folder: self.folder,
                size,
                deleted,
            })
        }
    }

    /// Finds the records of a drive. What the folder says about its items is enough for that,
    /// none of them is opened.
    fn records(root: &Path, check: &(dyn Fn() -> Result<()> + Sync)) -> Result<Vec<Record>> {
        const FOLDER: u32 = 0x10;
        /// A record is small; anything else is not one.
        const LONGEST: u64 = 0x2_0000;
        let bin = root.join("$Recycle.Bin");
        let own = user().map(|user| bin.join(user));
        let mut found = vec![];
        for folder in own.into_iter().chain([bin]) {
            let mut items = HashMap::new();
            let mut records = vec![];
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                check()?;
                let (Ok(name), Ok(facts)) = (entry.file_name().into_string(), entry.metadata())
                else {
                    continue;
                };
                let Some((start, ending)) = name.split_at_checked(2) else {
                    continue;
                };
                let ending = ending.to_ascii_uppercase();
                if start.eq_ignore_ascii_case("$R") {
                    let folder = facts.file_attributes() & FOLDER != 0;
                    items.insert(ending, (entry.path(), folder));
                } else if start.eq_ignore_ascii_case("$I") && facts.len() <= LONGEST {
                    let written = facts.last_write_time().cast_signed();
                    records.push((ending, entry.path(), written));
                }
            }
            found.extend(records.into_iter().filter_map(|(ending, path, written)| {
                let (place, folder) = items.remove(&ending)?;
                Some(Record {
                    path,
                    place,
                    folder,
                    written,
                })
            }));
        }
        Ok(found)
    }

    /// Deletes one item of the recycle bin for good. `step` runs before each file and can end
    /// the work; what is left then stays in the bin.
    pub fn purge(place: &Path, step: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        if !is_place(place) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(place)));
        }
        remove(place, step)?;
        if let Some(record) = record_of(place) {
            let _ = std::fs::remove_file(record);
        }
        Ok(())
    }

    /// Never follows links: only the link itself is deleted. Folders can lie in each other many
    /// thousand times, too deep for a function that calls itself.
    fn remove(path: &Path, step: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        let mut open: Vec<(PathBuf, Metadata, ReadDir)> = vec![];
        let mut next = Some(path.to_owned());
        loop {
            if let Some(path) = next.take() {
                step()?;
                let facts = std::fs::symlink_metadata(&path).map_err(|e| failed(&e, &path))?;
                if facts.is_dir() {
                    let entries = std::fs::read_dir(&path).map_err(|e| failed(&e, &path))?;
                    open.push((path, facts, entries));
                } else {
                    delete(&path, &facts).map_err(|e| failed(&e, &path))?;
                }
            }
            let Some((folder, _, entries)) = open.last_mut() else {
                return Ok(());
            };
            if let Some(entry) = entries.next() {
                next = Some(entry.map_err(|e| failed(&e, folder))?.path());
            } else if let Some((folder, facts, entries)) = open.pop() {
                // Windows keeps a folder until nobody reads it any more.
                drop(entries);
                delete(&folder, &facts).map_err(|e| failed(&e, &folder))?;
            }
        }
    }

    /// Deletes a file, a link or an empty folder, also when it is read-only.
    fn delete(path: &Path, facts: &Metadata) -> io::Result<()> {
        let folder = facts.is_dir() || facts.file_type().is_symlink_dir();
        let delete = || {
            if folder {
                std::fs::remove_dir(path)
            } else {
                std::fs::remove_file(path)
            }
        };
        delete().or_else(|error| {
            let mut permissions = facts.permissions();
            if !permissions.readonly() || facts.file_type().is_symlink() {
                return Err(error);
            }
            #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
            permissions.set_readonly(false);
            std::fs::set_permissions(path, permissions)?;
            delete()
        })
    }

    /// Empties the recycle bins of all drives.
    pub fn empty() -> Result<()> {
        com::run(|| {
            let quiet = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
            // SAFETY: No path means all drives.
            match unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), quiet) } {
                // Windows reports a bin that was empty before as unexpected.
                Err(error) if error.code() != E_UNEXPECTED => Err(com::failed(&error)),
                _ => Ok(()),
            }
        })
    }

    /// Root folders of the local drives, also of those without a letter.
    fn drives() -> Vec<PathBuf> {
        let mut found = vec![];
        let mut name = [0; 64];
        // SAFETY: All buffers are passed with their length; the handle is closed once.
        unsafe {
            let Ok(search) = FindFirstVolumeW(&mut name) else {
                return found;
            };
            loop {
                let mut paths = vec![0; 1024];
                let mut length = 0;
                let volume = PCWSTR(name.as_ptr());
                if GetVolumePathNamesForVolumeNameW(volume, Some(&mut paths), &mut length).is_ok() {
                    // One bin, however many paths lead to it.
                    let first = paths.split(|unit| *unit == 0).next().unwrap_or(&[]);
                    found.extend(exact(Path::new(&OsString::from_wide(first))).ok());
                }
                if FindNextVolumeW(search, &mut name).is_err() {
                    break;
                }
            }
            let _ = FindVolumeClose(search);
        }
        found
    }

    /// Root folder of the drive that holds a path.
    fn root_of(path: &Path) -> Option<PathBuf> {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(version: u64, length: Option<u32>, name: &str, field: usize) -> Vec<u8> {
        let mut bytes = version.to_le_bytes().to_vec();
        bytes.extend(12345u64.to_le_bytes());
        bytes.extend(133_800_000_000_000_000u64.to_le_bytes());
        bytes.extend(length.into_iter().flat_map(u32::to_le_bytes));
        bytes.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        bytes.resize(bytes.len() + field, 0);
        bytes
    }

    #[test]
    fn records_of_all_windows_versions_are_read() {
        let name = r"C:\工作\报告.docx";
        let units: Vec<u16> = name.encode_utf16().collect();
        let wanted = Some((12345, 133_800_000_000_000_000, units.clone()));
        let old = record(1, None, name, 520 - units.len() * 2);
        assert_eq!(old.len(), 544);
        assert_eq!(origin(&old), wanted);
        let length = units.len() as u32 + 1;
        assert_eq!(origin(&record(2, Some(length), name, 2)), wanted);
    }

    #[test]
    fn damaged_records_are_passed_over() {
        let good = record(2, Some(5), r"C:\a", 2);
        assert!(origin(&good).is_some());
        for end in 0..good.len() {
            assert_eq!(origin(&good[..end]), None, "{end}");
        }
        assert_eq!(origin(&record(3, Some(5), r"C:\a", 2)), None);
        assert_eq!(origin(&record(2, Some(u32::MAX), r"C:\a", 2)), None);
        assert_eq!(origin(&record(2, Some(1), "", 2)), None);
        // Without the zero at the end.
        assert_eq!(origin(&record(2, Some(4), r"C:\a", 0)), None);
    }

    #[test]
    fn only_items_directly_in_the_own_bin_are_recognised() {
        let user = "S-1-5-21-1-2-3-1001";
        for (path, root) in [
            (
                r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$RABC.txt",
                r"\\?\C:",
            ),
            (r"\\?\e:\$RECYCLE.BIN\$R1", r"\\?\e:"),
        ] {
            assert_eq!(root_of_place(path, user), Some(root), "{path}");
        }
        for path in [
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1002\$RABC.txt",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$IABC.txt",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$R",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$RABC\inside.txt",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$RABC:stream",
            r"\\?\C:\Users\$RABC.txt",
            r"\\?\C:\$RABC.txt",
            "",
        ] {
            assert_eq!(root_of_place(path, user), None, "{path}");
        }
    }

    #[test]
    fn an_item_and_its_record_have_the_same_ending() {
        let place = Path::new("/bin/$RAB12.txt");
        assert_eq!(record_of(place).unwrap(), Path::new("/bin/$IAB12.txt"));
    }
}
