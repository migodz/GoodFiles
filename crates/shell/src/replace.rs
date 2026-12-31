//! Changes the contents of a file so that it is either changed completely or stays as it was.
//!
//! The change is made to a copy in the same folder. When the copy is whole and on the disk, it is
//! renamed to the file. That is a single step of the file system: at every moment the name leads
//! to the old or to the new contents. The file is never moved away first, as `ReplaceFileW` does
//! it, which can stop half way and then leaves the file under another name.
//!
//! A rename keeps nothing of the old file, so the copy gets it before: attributes, time of
//! creation, named streams, compression and permissions, and the owner where Windows allows it.
//! An owner who is somebody else can only be set with administrator rights; without them the file
//! belongs to the person who changed it, as after saving in most applications. The short name,
//! the audit rules and the number by which Windows finds a moved target of a shortcut are lost.
//! Other hard links to the file keep the earlier contents, also as with most applications.
//!
//! For an encrypted file the copy is encrypted while it is still empty, and again when an
//! application has written it anew. When that is not possible, or when others can read the file
//! as well, it is left as it is.
//!
//! Symbolic links are refused. The change takes effect at once and without undo, and it would
//! concern a file in another place than the one the person sees.
//!
//! Every change is on record while it runs. After a sudden end the next start removes the copy,
//! or puts it in the place of the file where a file system without such a step stopped between
//! the two. Only files that carry the recorded number are touched.

use crate::encrypted;
use crate::items::{self, is_long};
use crate::native::{Handle, Identity, verbatim};
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::Result;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{File, FileTimes, Metadata, OpenOptions};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Read, Write as _};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CALL_NOT_IMPLEMENTED, ERROR_FILE_EXISTS,
    ERROR_HANDLE_EOF, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetFileSecurityW, GetSecurityDescriptorControl,
    LABEL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED, SECURITY_ATTRIBUTES,
    SetFileSecurityW, SetSecurityDescriptorControl,
};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, DELETE, FILE_ADD_FILE, FILE_ATTRIBUTE_ARCHIVE,
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES, FILE_INFO_BY_HANDLE_CLASS,
    FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileRenameInfo,
    FileRenameInfoEx, FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileAttributesW, SetFileInformationByHandle,
    WIN32_FIND_STREAM_DATA,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_SET_COMPRESSION;
use windows::core::{HSTRING, w};

/// Where the copy lies until it takes the place of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workplace {
    /// In a hidden folder that only the current user can open. There is room for files that the
    /// code of other applications may put beside the copy.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used by the change that follows")
    )]
    Apart,
    /// In the folder of the file, for contents that say where other files are from there.
    Beside,
}

/// Moments at which a change can end, in their order. The tests let it fail and die at each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Created,
    Recorded,
    Copied,
    Edited,
    Carried,
    Ready,
    Exchanged,
}

#[cfg(not(test))]
fn reached(_: Step) -> io::Result<()> {
    Ok(())
}
#[cfg(test)]
use tests::reached;

#[derive(Clone)]
pub struct Replacer {
    /// Folder with a record of each change that runs.
    records: PathBuf,
}

impl Default for Replacer {
    fn default() -> Self {
        Self::new(&gf_runtime::data_folder())
    }
}

impl Replacer {
    pub fn new(data: &Path) -> Self {
        Self {
            records: data.join("replacing"),
        }
    }

    /// Runs `edit` with the path of the copy, which has the extension of the file. When it fails,
    /// or somebody else changes the file meanwhile, the file stays as it was. A failure names
    /// `path`, except when the contents had to stay under another name: then it names that one.
    pub fn rewrite(
        &self,
        path: &Path,
        workplace: Workplace,
        edit: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        let done = self.change(path, workplace, edit);
        done.map_err(|failure| match failure {
            Failure::Unchanged(error) => error.at(path_text(path)),
            Failure::Kept(error, place) => error.at(path_text(place)),
        })
    }

    fn change(
        &self,
        path: &Path,
        workplace: Workplace,
        edit: impl FnOnce(&Path) -> Result<()>,
    ) -> std::result::Result<(), Failure> {
        let before = Original::of(path)?;
        let folder = path.parent().ok_or(ErrorCode::Unsupported)?;
        // Finds out early what would stop the exchange at the end.
        Handle::open(
            &verbatim(folder),
            FILE_ADD_FILE.0,
            FILE_FLAG_BACKUP_SEMANTICS,
        )?;
        let encrypted = before.is_encrypted();
        if encrypted && encrypted::is_shared(path)? {
            return Err(ErrorCode::Unsupported.into());
        }
        let copy = Copy::create(path, folder, workplace, encrypted)?;
        let mut record = match self.record(path, &before, &copy) {
            Ok(record) => record,
            Err(error) => {
                copy.remove();
                return Err(error.into());
            }
        };
        let prepared = prepare(path, &before, &copy, edit).and_then(|file| {
            record.ready(&file)?;
            let guard = before.still_there(path)?;
            Ok((file, guard))
        });
        let (file, guard) = match prepared {
            Ok(prepared) => prepared,
            Err(mut error) => {
                if error.code == ErrorCode::NotFound && !before.is_at(path) {
                    error = ErrorCode::Changed.into();
                }
                record.close(copy.remove());
                return Err(Failure::Unchanged(error));
            }
        };
        let exchanged = exchange(&file, guard, path, &before);
        if exchanged.is_ok() {
            // From here on nothing can fail any more, only be left over.
            let _ = reached(Step::Exchanged);
            let _ = flush(&file);
        }
        drop(file);
        let cause = match exchanged {
            Ok(()) => {
                record.close(copy.remove_folder());
                return Ok(());
            }
            Err(cause) => ErrorInfo::from_io(&cause),
        };
        if before.is_at(path) {
            record.close(copy.remove());
            return Err(Failure::Unchanged(cause));
        }
        // A file system without a single step has stopped between the two.
        match settle(&record.text) {
            Settled::Done => {
                record.close(true);
                Ok(())
            }
            Settled::Left => {
                record.close(false);
                Ok(())
            }
            Settled::Removed => {
                record.close(true);
                Err(Failure::Unchanged(cause))
            }
            Settled::Open => Err(Failure::Kept(cause, copy.path)),
        }
    }

    /// Ends what a sudden end of the application left. Records of changes that run, also those
    /// of another process, cannot be opened. What cannot be decided now, for example because the
    /// drive is not there, waits for the next start.
    pub fn recover(&self) {
        let Ok(records) = std::fs::read_dir(&self.records) else {
            return;
        };
        for record in records.flatten() {
            let mut open = OpenOptions::new();
            let Ok(mut file) = open.read(true).share_mode(0).open(record.path()) else {
                continue;
            };
            let mut text = String::new();
            let settled = match file.read_to_string(&mut text) {
                Ok(_) => Known::read(&text)
                    .filter(Known::is_certain)
                    .map(|known| settle(&known)),
                Err(_) => None,
            };
            drop(file);
            // A record that ends too early was never followed by a change, and without numbers
            // nothing can ever be decided.
            if !matches!(settled, Some(Settled::Open | Settled::Left)) {
                let _ = std::fs::remove_file(record.path());
            }
        }
    }

    fn record(&self, path: &Path, before: &Original, copy: &Copy) -> io::Result<Record> {
        std::fs::create_dir_all(&self.records)?;
        let known = Known {
            place: path.to_owned(),
            original: before.identity,
            copy: copy.path.clone(),
            created: copy.identity,
            folder: copy.folder.as_ref().map(|(_, identity)| *identity),
            ready: None,
        };
        let (file, path) = create_unique(|name| {
            let path = self.records.join(name);
            let mut new = OpenOptions::new();
            let file = new.write(true).create_new(true).share_mode(0).open(&path)?;
            Ok((file, path))
        })?;
        let mut record = Record {
            file,
            path,
            text: known,
        };
        let written = record.write(&record.text.write());
        if let Err(error) = written.and_then(|()| reached(Step::Recorded)) {
            record.close(true);
            return Err(error);
        }
        Ok(record)
    }
}

enum Failure {
    /// The file is as it was.
    Unchanged(ErrorInfo),
    /// The name of the file leads nowhere or to a file of somebody else. The whole contents,
    /// with the change, are here.
    Kept(ErrorInfo, PathBuf),
}

impl From<ErrorInfo> for Failure {
    fn from(error: ErrorInfo) -> Self {
        Self::Unchanged(error)
    }
}

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self::Unchanged(code.into())
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Unchanged(ErrorInfo::from_io(&error))
    }
}

impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        Self::Unchanged(items::error(&error))
    }
}

/// Failures of the storage functions carry the codes of DOS. Those of Windows are the same in
/// another place.
pub fn plain_cause(cause: &windows::core::Error) -> windows::core::Error {
    const STORAGE: u32 = 0x8003_0000;
    let code = cause.code().0.cast_unsigned();
    match code & 0xffff {
        dos if code & 0xffff_0000 == STORAGE && dos < 0x100 => WIN32_ERROR(dos).to_hresult(),
        _ => cause.code(),
    }
    .into()
}

pub fn storage_error(cause: &windows::core::Error) -> ErrorInfo {
    items::error(&plain_cause(cause))
}

/// The file before the change.
struct Original {
    identity: Identity,
    metadata: Metadata,
}

impl Original {
    fn of(path: &Path) -> std::result::Result<Self, Failure> {
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(ErrorCode::Unsupported.into());
        }
        if metadata.permissions().readonly() {
            return Err(ErrorCode::ReadOnly.into());
        }
        let access = GENERIC_READ | GENERIC_WRITE;
        let file = open(path, access.0 | DELETE.0, SHARED)?;
        Ok(Self {
            identity: Identity::of(&file),
            metadata: file.metadata()?,
        })
    }

    fn is_encrypted(&self) -> bool {
        encrypted::is(self.metadata.file_attributes())
    }

    /// Fails with `changed` when the file is another one now or has other contents. Nobody can
    /// write into it for as long as the answer lives.
    fn still_there(&self, path: &Path) -> Result<File> {
        let share = FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0;
        let file = open(path, GENERIC_READ.0 | DELETE.0, share).map_err(|cause| {
            let error = ErrorInfo::from_io(&cause);
            match error.code {
                ErrorCode::NotFound => ErrorCode::Changed.into(),
                _ => error,
            }
        })?;
        if self.is(&file) {
            Ok(file)
        } else {
            Err(ErrorCode::Changed.into())
        }
    }

    fn is_at(&self, path: &Path) -> bool {
        open(path, 0, SHARED).is_ok_and(|file| self.is(&file))
    }

    fn is(&self, file: &File) -> bool {
        let state = |metadata: &Metadata| (metadata.last_write_time(), metadata.file_size());
        let now = file.metadata();
        Identity::of(file) == self.identity
            && now.is_ok_and(|now| state(&now) == state(&self.metadata))
    }
}

const SHARED: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;

/// Opens an item, and a link itself instead of its target.
fn open(path: &Path, access: u32, share: u32) -> io::Result<File> {
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
    OpenOptions::new()
        .access_mode(access)
        .share_mode(share)
        .custom_flags(flags.0)
        .open(long(path))
}

fn long(path: &Path) -> PathBuf {
    PathBuf::from(verbatim(path).to_os_string())
}

/// Files that this process has made for a change. Nothing else ever lies under these names, so
/// removing them cannot concern the original.
struct Copy {
    path: PathBuf,
    identity: Identity,
    folder: Option<(PathBuf, Identity)>,
}

impl Copy {
    fn create(
        file: &Path,
        parent: &Path,
        workplace: Workplace,
        encrypted: bool,
    ) -> std::result::Result<Self, Failure> {
        let named = |folder: &Path, stem: &str| {
            let mut name = OsString::from(stem);
            if let Some(extension) = file.extension() {
                name.push(".");
                name.push(extension);
            }
            folder.join(name)
        };
        // The code of other applications gets the path, and few of them take a long one.
        let short = |copy: PathBuf| {
            if is_long(&copy) {
                Err(Failure::from(ErrorCode::PathTooLong))
            } else {
                Ok(copy)
            }
        };
        let security = Private::new()?;
        let folder = match workplace {
            Workplace::Beside => {
                short(named(parent, SAMPLE))?;
                None
            }
            Workplace::Apart => {
                short(named(&parent.join(SAMPLE), "a"))?;
                Some(create_unique(|name| {
                    let folder = parent.join(name);
                    security.create_folder(&folder)?;
                    let identity = open(&folder, 0, SHARED).map(|folder| Identity::of(&folder));
                    Ok((folder, identity.unwrap_or_default()))
                })?)
            }
        };
        // Then every file that an application makes in it is as well.
        if encrypted
            && let Some((folder, _)) = &folder
            && let Err(error) = encrypted::encrypt(folder)
        {
            let _ = std::fs::remove_dir(folder);
            return Err(error.into());
        }
        let created = match &folder {
            Some((folder, _)) => {
                let path = named(folder, "a");
                security.create_file(&path).map(|file| (file, path))
            }
            None => create_unique(|name| {
                let path = named(parent, name);
                security.create_file(&path).map(|file| (file, path))
            }),
        };
        match created {
            Ok((file, path)) => {
                let copy = Self {
                    path,
                    identity: Identity::of(&file),
                    folder,
                };
                drop(file);
                let created = reached(Step::Created).map_err(Failure::from);
                let ready = created.and_then(|()| match encrypted {
                    true => encrypted::encrypt(&copy.path).map_err(Failure::from),
                    false => Ok(()),
                });
                if let Err(error) = ready {
                    copy.remove();
                    return Err(error);
                }
                Ok(copy)
            }
            Err(error) => {
                if let Some((folder, _)) = folder {
                    let _ = std::fs::remove_dir(folder);
                }
                Err(error.into())
            }
        }
    }

    /// Whether nothing is left.
    fn remove(&self) -> bool {
        let removed = match std::fs::remove_file(long(&self.path)) {
            Ok(()) => true,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        };
        removed && self.remove_folder()
    }

    /// With what other applications have put beside the copy.
    fn remove_folder(&self) -> bool {
        match &self.folder {
            Some((folder, _)) => std::fs::remove_dir_all(long(folder)).is_ok(),
            None => true,
        }
    }
}

/// As long as the names of `create_unique`.
const SAMPLE: &str = "~gf-00000000";

/// Tries names until `create` finds one that is free. It must not take one that exists.
fn create_unique<T>(create: impl Fn(&str) -> io::Result<T>) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match create(&unique_name()) {
            Err(error)
                if tries < 100 && is_any(&error, &[ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS]) =>
            {
                tries += 1;
            }
            result => return result,
        }
    }
}

#[cfg(not(test))]
use random_name as unique_name;
#[cfg(test)]
use tests::unique_name;

fn random_name() -> String {
    let number = RandomState::new().build_hasher().finish();
    format!("~gf-{:08x}", number as u32)
}

/// Fills the copy, and gives it everything that the file has beside its contents.
fn prepare(
    path: &Path,
    before: &Original,
    copy: &Copy,
    edit: impl FnOnce(&Path) -> Result<()>,
) -> Result<File> {
    let failed = |error: io::Error| ErrorInfo::from_io(&error);
    let (from, to) = (long(path), long(&copy.path));
    let name = HSTRING::from(to.as_os_str());
    std::fs::copy(&from, &to).map_err(failed)?;
    // Applications cannot write over a hidden file.
    // SAFETY: the text lives until the call returns.
    unsafe { SetFileAttributesW(&name, FILE_ATTRIBUTE_NORMAL) }
        .map_err(|cause| items::error(&cause))?;
    reached(Step::Copied).map_err(failed)?;
    let keep_encrypted = || match before.is_encrypted() {
        true => encrypted::encrypt(&copy.path),
        false => Ok(()),
    };
    keep_encrypted()?;
    edit(&copy.path)?;
    keep_encrypted()?;
    reached(Step::Edited).map_err(failed)?;
    let access = GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE.0;
    let file = open(&copy.path, access, SHARED).map_err(failed)?;
    let now = file.metadata().map_err(failed)?;
    // An application may have replaced the copy after it was looked at.
    let lost = before.is_encrypted() && !encrypted::is(now.file_attributes());
    if !now.is_file() || lost {
        return Err(ErrorCode::Unsupported.into());
    }
    carry(&from, before, &to, &file).map_err(failed)?;
    reached(Step::Carried).map_err(failed)?;
    // Otherwise the file could be empty after a power failure.
    flush(&file).map_err(failed)?;
    Ok(file)
}

fn flush(file: &File) -> io::Result<()> {
    #[cfg(test)]
    tests::log("flush");
    file.sync_all()
}

fn carry(from: &Path, before: &Original, to: &Path, copy: &File) -> io::Result<()> {
    let kept = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
    let attributes = before.metadata.file_attributes();
    carry_streams(from, to)?;
    if attributes & FILE_ATTRIBUTE_COMPRESSED.0 != 0 {
        compress(copy);
    }
    if let Ok(created) = before.metadata.created() {
        copy.set_times(FileTimes::new().set_created(created))?;
    }
    let attributes = FILE_FLAGS_AND_ATTRIBUTES(attributes) & kept | FILE_ATTRIBUTE_ARCHIVE;
    // SAFETY: the text lives until the call returns.
    unsafe { SetFileAttributesW(&HSTRING::from(to.as_os_str()), attributes) }?;
    carry_security(from, to)
}

/// Copying brings named streams along, such as the mark of files from the internet. An
/// application that writes the copy anew loses them.
fn carry_streams(from: &Path, to: &Path) -> io::Result<()> {
    let there = streams(to)?;
    for name in streams(from)? {
        if there.contains(&name) {
            continue;
        }
        let of = |file: &Path| {
            let mut path = file.as_os_str().to_owned();
            path.push(&name);
            path
        };
        let mut source = File::open(of(from))?;
        let mut target = File::create(of(to))?;
        io::copy(&mut source, &mut target)?;
        // Flushing the file does not reach its other streams everywhere.
        target.sync_all()?;
    }
    Ok(())
}

/// Such as `:Zone.Identifier:$DATA`, without the contents themselves.
fn streams(file: &Path) -> io::Result<Vec<OsString>> {
    let mut found = Vec::new();
    let mut stream = WIN32_FIND_STREAM_DATA::default();
    let name = HSTRING::from(file.as_os_str());
    let next = &raw mut stream;
    // SAFETY: the text and `stream` live until the calls return; the handle is closed once.
    unsafe {
        let search = match FindFirstStreamW(&name, FindStreamInfoStandard, next.cast(), None) {
            Ok(search) => search,
            // None, or a file system without them.
            Err(error)
                if is_any(
                    &error.clone().into(),
                    &[
                        ERROR_HANDLE_EOF,
                        ERROR_INVALID_PARAMETER,
                        ERROR_INVALID_FUNCTION,
                        ERROR_NOT_SUPPORTED,
                        ERROR_CALL_NOT_IMPLEMENTED,
                    ],
                ) =>
            {
                return Ok(found);
            }
            Err(error) => return Err(error.into()),
        };
        loop {
            let name = (*next).cStreamName;
            let end = name.iter().position(|&unit| unit == 0);
            let name = OsString::from_wide(&name[..end.unwrap_or(name.len())]);
            if name != "::$DATA" {
                found.push(name);
            }
            if let Err(end) = FindNextStreamW(search, next.cast()) {
                let _ = FindClose(search);
                return if end.code() == ERROR_HANDLE_EOF.to_hresult() {
                    Ok(found)
                } else {
                    Err(end.into())
                };
            }
        }
    }
}

/// Saves space and changes nothing else, so a failure does not matter.
fn compress(file: &File) {
    let format = 1_u16;
    // SAFETY: `format` lives until the call returns, and its size is passed.
    let _ = unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_COMPRESSION,
            Some((&raw const format).cast()),
            size_of_val(&format) as u32,
            None,
            0,
            Some(&mut 0),
            None,
        )
    };
}

/// Exactly the same list, with what it took over from the folder. The functions that know
/// about inheritance would take the rights of the folder in which the copy lies now.
fn carry_security(from: &Path, to: &Path) -> io::Result<()> {
    let [from, to] = [from, to].map(|path| HSTRING::from(path.as_os_str()));
    let set = |what: OBJECT_SECURITY_INFORMATION| -> io::Result<()> {
        let mut size = 0;
        // SAFETY: the texts, the buffer and `size` live until the calls return. The buffer has
        // the size that the first call asks for, and is aligned.
        unsafe {
            let _ = GetFileSecurityW(&from, what.0, None, 0, &mut size);
            let mut buffer = vec![0_u64; (size as usize).div_ceil(8).max(1)];
            let descriptor = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast());
            GetFileSecurityW(&from, what.0, Some(descriptor), size, &mut size).ok()?;
            let (mut control, mut revision) = (0, 0);
            GetSecurityDescriptorControl(descriptor, &mut control, &mut revision)?;
            if control & SE_DACL_AUTO_INHERITED.0 != 0 {
                // Without it Windows forgets that the entries came from the folder.
                let keep = SE_DACL_AUTO_INHERIT_REQ;
                SetSecurityDescriptorControl(descriptor, keep, keep)?;
            }
            SetFileSecurityW(&to, what, descriptor).ok()?;
        }
        Ok(())
    };
    set(DACL_SECURITY_INFORMATION)?;
    let _ = set(LABEL_SECURITY_INFORMATION);
    let _ = set(OWNER_SECURITY_INFORMATION);
    Ok(())
}

/// Gives the copy the name of the file, which is gone by that. `guard` keeps everybody from
/// writing into the file until then.
fn exchange(copy: &File, guard: File, place: &Path, before: &Original) -> io::Result<()> {
    #[cfg(test)]
    if let Some(exchange) = tests::exchange() {
        drop(guard);
        return exchange(place);
    }
    /// Replaces a file that is open, and does it in one step also for those who look.
    const POSIX: u32 = 1 | 2;
    match rename(copy, place, FileRenameInfoEx, POSIX) {
        Err(error)
            if is_any(
                &error,
                &[
                    ERROR_INVALID_PARAMETER,
                    ERROR_NOT_SUPPORTED,
                    ERROR_INVALID_FUNCTION,
                ],
            ) => {}
        result => return result,
    }
    // Drives with FAT and most servers. They replace only a file that nobody has open, also
    // not the guard: whoever writes in the moment after it is noticed only by an open file.
    // Scanners look at new files for a moment.
    drop(guard);
    const TRIES: u32 = 5;
    const PAUSE: Duration = Duration::from_millis(50);
    for _ in 1..TRIES {
        match rename(copy, place, FileRenameInfo, 1) {
            Err(error) if is_any(&error, &[ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION]) => {}
            result => return result,
        }
        std::thread::sleep(PAUSE);
        if !before.is_at(place) {
            return Err(io::Error::from_raw_os_error(
                ERROR_SHARING_VIOLATION.0 as i32,
            ));
        }
    }
    rename(copy, place, FileRenameInfo, 1)
}

/// A single call, which leaves both files where they are when it fails.
fn rename(file: &File, to: &Path, class: FILE_INFO_BY_HANDLE_CLASS, flags: u32) -> io::Result<()> {
    #[cfg(test)]
    tests::rename(class)?;
    const NAME: usize = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let name: Vec<u16> = long(to).as_os_str().encode_wide().collect();
    // With a zero at the end.
    let size = NAME + (name.len() + 1) * 2;
    let mut buffer = vec![0_u64; size.div_ceil(8)];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the buffer is aligned, zero, and large enough for the structure with the name
    // behind it. It lives until the call returns, and its size is passed.
    unsafe {
        (*info).Anonymous.Flags = flags;
        (*info).FileNameLength = (name.len() * 2) as u32;
        let target = info.cast::<u8>().add(NAME).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), target, name.len());
        let handle = HANDLE(file.as_raw_handle());
        SetFileInformationByHandle(handle, class, info.cast(), size as u32)?;
    }
    Ok(())
}

fn is_any(error: &io::Error, codes: &[WIN32_ERROR]) -> bool {
    let code = error.raw_os_error();
    let same =
        |known: &WIN32_ERROR| code == Some(known.0 as i32) || code == Some(known.to_hresult().0);
    codes.iter().any(same)
}

/// Lets nobody but the current user and Windows itself in. The file may be readable for fewer
/// people than the folder it is in.
struct Private(PSECURITY_DESCRIPTOR);

impl Private {
    fn new() -> windows::core::Result<Self> {
        let list = w!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)");
        // Wine does not know the owner in a list.
        #[cfg(test)]
        let list = if crate::testing::on_wine() {
            w!("D:P(A;OICI;FA;;;WD)")
        } else {
            list
        };
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the target lives until the call returns.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                list,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }?;
        Ok(Self(descriptor))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        let name = verbatim(path);
        // SAFETY: the text and the attributes live until the calls return.
        unsafe {
            CreateDirectoryW(&name, Some(&self.attributes()))?;
            let _ = SetFileAttributesW(&name, FILE_ATTRIBUTE_HIDDEN);
        }
        Ok(())
    }

    /// Fails when there is a file.
    fn create_file(&self, path: &Path) -> io::Result<File> {
        let access = GENERIC_READ | GENERIC_WRITE;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        // SAFETY: the text and the attributes live until the call returns. The handle is owned
        // by the file alone.
        unsafe {
            let file = CreateFileW(
                &verbatim(path),
                access.0,
                share,
                Some(&self.attributes()),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )?;
            Ok(File::from_raw_handle(file.0))
        }
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        // SAFETY: allocated by Windows for the caller, freed once.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// The record of a change that runs. Nobody else can open it meanwhile.
struct Record {
    file: File,
    path: PathBuf,
    text: Known,
}

impl Record {
    fn write(&mut self, text: &str) -> io::Result<()> {
        self.file.write_all(text.as_bytes())?;
        self.file.sync_all()
    }

    /// The copy is whole and may take the place of the file. Applications may have written it
    /// under another number.
    fn ready(&mut self, copy: &File) -> Result<()> {
        let identity = Identity::of(copy);
        let line = format!("ready {}\n", identity.write());
        self.write(&line)
            .and_then(|()| reached(Step::Ready))
            .map_err(|error| ErrorInfo::from_io(&error))?;
        self.text.ready = Some(identity);
        Ok(())
    }

    /// Stays for the next start when something is left.
    fn close(self, clean: bool) {
        let Self { file, path, .. } = self;
        drop(file);
        if clean {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// What a record says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    place: PathBuf,
    original: Identity,
    copy: PathBuf,
    created: Identity,
    folder: Option<Identity>,
    /// Number of the copy when it was whole.
    ready: Option<Identity>,
}

impl Known {
    /// Whether the files can be told from others at all.
    fn is_certain(&self) -> bool {
        let copy = self.ready.unwrap_or(self.created);
        copy.is_known() && self.original.is_known()
    }

    fn write(&self) -> String {
        // Names do not have to be valid text, so every unit is written as a number.
        let path = |path: &Path| {
            let units = path.as_os_str().encode_wide();
            units.fold(String::new(), |mut text, unit| {
                let _ = write!(text, "{unit:04x}");
                text
            })
        };
        let folder = self.folder.unwrap_or_default();
        format!(
            "1\n{}\n{}\n{}\n{}\n{}\nend\n",
            path(&self.place),
            self.original.write(),
            path(&self.copy),
            self.created.write(),
            folder.write(),
        )
    }

    /// Lines without an end were not written completely.
    fn read(text: &str) -> Option<Self> {
        let mut lines = text
            .split_inclusive('\n')
            .map(|line| line.strip_suffix('\n'));
        let mut line = || lines.next().flatten();
        let path = |line: &str| {
            let units = line.as_bytes().as_chunks::<4>().0.iter();
            let units = units.map(|unit| u16::from_str_radix(str::from_utf8(unit).ok()?, 16).ok());
            Some(PathBuf::from(OsString::from_wide(
                &units.collect::<Option<Vec<_>>>()?,
            )))
        };
        if line()? != "1" {
            return None;
        }
        let known = Self {
            place: path(line()?)?,
            original: Identity::read(line()?)?,
            copy: path(line()?)?,
            created: Identity::read(line()?)?,
            folder: Some(Identity::read(line()?)?).filter(Identity::is_known),
            ready: None,
        };
        if line()? != "end" {
            return None;
        }
        let ready = line().and_then(|line| Identity::read(line.strip_prefix("ready ")?));
        Some(Self { ready, ..known })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Settled {
    /// The change was made, or is made now.
    Done,
    /// The same, but the folder of the copy could not be removed.
    Left,
    /// The file is as it was, or is gone without our doing. The copy is gone too.
    Removed,
    /// Nothing was touched: it is not certain what is right.
    Open,
}

/// Brings a change that ended in the middle to an end.
fn settle(known: &Known) -> Settled {
    let ours = known.ready.unwrap_or(known.created);
    if !known.is_certain() {
        return Settled::Open;
    }
    // The drive may be away, or another one may have its letter. The folder can be a link to
    // another drive.
    let folder = known.place.parent().map_or(Found::Unclear, find_target);
    if !matches!(folder, Found::Is(folder) if folder.volume == known.original.volume) {
        return Settled::Open;
    }
    // Nobody else puts anything into this folder: it is hidden, closed to others, and made for
    // this change. Applications may have written the copy anew in it, under another number.
    let remove_folder = |with_contents: bool| match (known.folder, known.copy.parent()) {
        (Some(folder), Some(path)) if find(path) == Found::Is(folder) => {
            if with_contents {
                std::fs::remove_dir_all(long(path)).is_ok()
            } else {
                std::fs::remove_dir(long(path)).is_ok()
            }
        }
        _ => true,
    };
    match find(&known.copy) {
        Found::Is(copy) if copy == ours => {}
        Found::Unclear => return Settled::Open,
        found @ (Found::Gone | Found::Is(_)) => {
            // Once the copy was whole, a file in its place may be all that is left of it, with
            // another number: some drives give a new one.
            let nothing_needed = known.ready.is_none() || found == Found::Gone;
            return if remove_folder(nothing_needed) || !nothing_needed {
                Settled::Done
            } else {
                Settled::Left
            };
        }
    }
    match find(&known.place) {
        Found::Unclear => return Settled::Open,
        // Somebody has put a file where ours was taken away.
        Found::Is(other) if known.ready.is_some() && other != known.original => {
            return Settled::Open;
        }
        Found::Gone if known.ready.is_some() => {
            let [copy, place] = [&known.copy, &known.place].map(|path| verbatim(path));
            // SAFETY: the texts live until the call returns. A file that has appeared
            // meanwhile is not replaced.
            let moved = unsafe { MoveFileExW(&copy, &place, MOVEFILE_WRITE_THROUGH) };
            if moved.is_err() {
                return Settled::Open;
            }
            remove_folder(true);
            return Settled::Done;
        }
        Found::Is(_) | Found::Gone => {}
    }
    if std::fs::remove_file(long(&known.copy)).is_err() {
        return Settled::Open;
    }
    remove_folder(true);
    Settled::Removed
}

#[derive(Debug, PartialEq, Eq)]
enum Found {
    Is(Identity),
    Gone,
    Unclear,
}

/// The item itself, also when it is a link.
fn find(path: &Path) -> Found {
    identify(open(path, 0, SHARED))
}

/// The folder that a link leads to.
fn find_target(folder: &Path) -> Found {
    let mut open = OpenOptions::new();
    let open = open.access_mode(0).share_mode(SHARED);
    let open = open.custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0);
    identify(open.open(long(folder)))
}

fn identify(opened: io::Result<File>) -> Found {
    match opened {
        Ok(file) => match Identity::of(&file) {
            identity if identity.is_known() => Found::Is(identity),
            _ => Found::Unclear,
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Found::Gone,
        Err(_) => Found::Unclear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, junction, on_wine, windows_only};
    use std::cell::RefCell;

    const BOTH: [Workplace; 2] = [Workplace::Apart, Workplace::Beside];
    const STEPS: [Step; 7] = [
        Step::Created,
        Step::Recorded,
        Step::Copied,
        Step::Edited,
        Step::Carried,
        Step::Ready,
        Step::Exchanged,
    ];

    type Exchange = Box<dyn Fn(&Path) -> io::Result<()>>;

    /// What goes wrong in this thread.
    #[derive(Default)]
    struct Fault {
        at: Option<(Step, WIN32_ERROR)>,
        /// Instead of the exchange.
        exchange: Option<Exchange>,
        /// The file system does not know the single step.
        old_drive: bool,
        /// The next names, the last one first.
        names: Vec<String>,
        log: Vec<String>,
    }

    thread_local! {
        static FAULT: RefCell<Fault> = RefCell::default();
    }

    fn with(fault: Fault) {
        FAULT.set(fault);
    }

    pub fn log(text: &str) {
        FAULT.with_borrow_mut(|fault| fault.log.push(text.into()));
    }

    pub fn reached(step: Step) -> io::Result<()> {
        // In a process of its own: ends it without any cleaning up.
        if std::env::var("GF_DIE_AT").is_ok_and(|at| at == format!("{step:?}")) {
            std::process::exit(DIED);
        }
        log(&format!("{step:?}"));
        match FAULT.with_borrow(|fault| fault.at) {
            Some((at, error)) if at == step => Err(io::Error::from_raw_os_error(error.0 as i32)),
            _ => Ok(()),
        }
    }

    pub fn exchange() -> Option<Exchange> {
        if std::env::var("GF_DIE_AT").is_ok_and(|at| at == "Half") {
            return Some(Box::new(|place| {
                std::fs::remove_file(place).unwrap();
                std::process::exit(DIED)
            }));
        }
        FAULT.with_borrow_mut(|fault| fault.exchange.take())
    }

    pub fn rename(class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<()> {
        if class == FileRenameInfoEx && FAULT.with_borrow(|fault| fault.old_drive) {
            return Err(io::Error::from_raw_os_error(
                ERROR_INVALID_PARAMETER.0 as i32,
            ));
        }
        log(if class == FileRenameInfoEx {
            "posix"
        } else {
            "old"
        });
        Ok(())
    }

    pub fn unique_name() -> String {
        let name = FAULT.with_borrow_mut(|fault| fault.names.pop());
        name.unwrap_or_else(random_name)
    }

    /// A folder with a file, and another one for the records.
    struct Place {
        folder: Folder,
        data: Folder,
        file: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            with(Fault::default());
            let folder = Folder::new("replace");
            let file = folder.file("说明.txt", b"old");
            let data = Folder::new("replace-data");
            Self { folder, data, file }
        }

        fn replacer(&self) -> Replacer {
            Replacer::new(self.data.path())
        }

        fn change(&self, workplace: Workplace) -> Result<()> {
            self.replacer().rewrite(&self.file, workplace, append)
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.file).unwrap()
        }

        fn names(&self) -> Vec<String> {
            names(self.folder.path())
        }

        fn records(&self) -> Vec<String> {
            names(&self.data.path().join("replacing"))
        }

        /// The file alone, without anything left.
        fn assert_clean(&self, text: &str, about: &str) {
            assert_eq!(self.names(), ["说明.txt"], "{about}");
            assert_eq!(self.records(), [""; 0], "{about}");
            assert_eq!(self.text(), text, "{about}");
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        let names = entries.map(|entry| entry.unwrap().file_name());
        names.map(|name| name.into_string().unwrap()).collect()
    }

    fn append(copy: &Path) -> Result<()> {
        assert_eq!(copy.extension().unwrap(), "txt");
        let mut text = std::fs::read(copy).unwrap();
        text.extend(b" new");
        std::fs::write(copy, text).unwrap();
        Ok(())
    }

    /// As applications save that write a new file and leave something of their own.
    fn write_anew(copy: &Path) -> Result<()> {
        let new = copy.with_file_name("new.tmp");
        std::fs::write(&new, "old new").unwrap();
        std::fs::write(copy.with_file_name("own.tmp"), "").unwrap();
        std::fs::remove_file(copy).unwrap();
        std::fs::rename(&new, copy).unwrap();
        Ok(())
    }

    fn attributes(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().file_attributes()
    }

    #[test]
    fn a_file_is_replaced_by_its_changed_copy() {
        for old_drive in [false, true] {
            for workplace in BOTH {
                let place = Place::new();
                with(Fault {
                    old_drive,
                    ..Fault::default()
                });
                let created = std::fs::metadata(&place.file).unwrap().creation_time();
                std::thread::sleep(Duration::from_millis(20));
                place.change(workplace).unwrap();
                place.assert_clean("old new", "");
                if !on_wine() {
                    let now = std::fs::metadata(&place.file).unwrap();
                    assert_eq!(now.creation_time(), created);
                }
                // The contents are on the disk before the record says so, and that before the
                // file goes.
                let log = FAULT.take().log;
                let rename = if old_drive { "old" } else { "posix" };
                let mut end = vec!["Edited", "Carried", "flush", "Ready", rename];
                if on_wine() && !old_drive {
                    // It does not know the single step either.
                    end.push("old");
                }
                end.extend(["Exchanged", "flush"]);
                assert_eq!(log[log.len() - end.len()..], end);
            }
        }
    }

    #[test]
    fn a_file_stays_as_it_was_when_the_change_fails() {
        for workplace in BOTH {
            let place = Place::new();
            let replacer = place.replacer();
            let failed = replacer.rewrite(&place.file, workplace, |copy| {
                append(copy)?;
                // Where the code of another application has left something.
                if workplace == Workplace::Apart {
                    std::fs::write(copy.with_file_name("b.tmp"), "").unwrap();
                }
                Err(ErrorInfo::new(ErrorCode::Corrupt).at(path_text(copy)))
            });
            let error = failed.unwrap_err();
            assert_eq!(error.code, ErrorCode::Corrupt);
            assert_eq!(error.path.as_deref(), place.file.to_str());
            place.assert_clean("old", "");
        }
    }

    #[test]
    fn a_change_by_somebody_else_wins() {
        let theirs: [fn(&Path); 3] = [
            |file| std::fs::write(file, "theirs").unwrap(),
            // As applications save that replace the file: with the time of the old one.
            |file| {
                let time = std::fs::metadata(file).unwrap().modified().unwrap();
                std::fs::remove_file(file).unwrap();
                std::fs::write(file, "new").unwrap();
                let open = OpenOptions::new().write(true).open(file).unwrap();
                open.set_modified(time).unwrap();
            },
            |file| std::fs::remove_file(file).unwrap(),
        ];
        for (number, theirs) in theirs.iter().enumerate() {
            let place = Place::new();
            let replacer = place.replacer();
            // Holds the number of the old file, so that the new one gets another.
            let other = Folder::new("replace-other");
            std::fs::hard_link(&place.file, other.path().join("a")).unwrap();
            let changed = replacer.rewrite(&place.file, Workplace::Beside, |copy| {
                theirs(&place.file);
                append(copy)
            });
            assert_eq!(changed.unwrap_err().code, ErrorCode::Changed, "{number}");
            assert_eq!(place.records(), [""; 0]);
            match number {
                0 => place.assert_clean("theirs", ""),
                1 => place.assert_clean("new", ""),
                _ => assert_eq!(place.names(), [""; 0]),
            }
        }
    }

    #[test]
    fn nobody_can_write_into_the_file_from_the_last_look_on() {
        let place = Place::new();
        let before = Original::of(&place.file).unwrap_or_else(|_| panic!());
        let guard = before.still_there(&place.file).unwrap();
        let write = || OpenOptions::new().write(true).open(&place.file);
        let refused = write().unwrap_err();
        assert!(is_any(&refused, &[ERROR_SHARING_VIOLATION]), "{refused}");
        assert_eq!(place.text(), "old");
        drop(guard);
        // Somebody who writes already.
        let writing = write().unwrap();
        let refused = before.still_there(&place.file).unwrap_err();
        assert_eq!(refused.code, ErrorCode::InUse);
        drop(writing);
    }

    #[test]
    fn a_failure_at_any_step_leaves_the_file_and_nothing_else() {
        for workplace in BOTH {
            for step in STEPS {
                for (error, expected) in [
                    (
                        windows::Win32::Foundation::ERROR_DISK_FULL,
                        ErrorCode::DiskFull,
                    ),
                    (ERROR_ACCESS_DENIED, ErrorCode::AccessDenied),
                    (ERROR_SHARING_VIOLATION, ErrorCode::InUse),
                ] {
                    let place = Place::new();
                    with(Fault {
                        at: Some((step, error)),
                        ..Fault::default()
                    });
                    let result = place.change(workplace);
                    let about = format!("{workplace:?} {step:?} {error:?}");
                    if step == Step::Exchanged {
                        // The change is made by then.
                        assert_eq!(result, Ok(()));
                        place.assert_clean("old new", &about);
                        continue;
                    }
                    let failed = result.unwrap_err();
                    assert_eq!(failed.code, expected, "{about}");
                    assert_eq!(failed.path.as_deref(), place.file.to_str(), "{about}");
                    place.assert_clean("old", &about);
                }
            }
        }
    }

    #[test]
    fn an_exchange_that_does_not_happen_leaves_the_file() {
        for workplace in BOTH {
            let place = Place::new();
            with(Fault {
                exchange: Some(Box::new(|_| {
                    Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED.0 as i32))
                })),
                ..Fault::default()
            });
            let failed = place.change(workplace).unwrap_err();
            assert_eq!(failed.code, ErrorCode::AccessDenied);
            assert_eq!(failed.path.as_deref(), place.file.to_str());
            place.assert_clean("old", "");
        }
    }

    /// Takes the file away as FAT does, and fails.
    fn half(then: impl Fn(&Path) + 'static) -> Fault {
        Fault {
            exchange: Some(Box::new(move |file| {
                std::fs::remove_file(file).unwrap();
                then(file);
                Err(io::Error::from_raw_os_error(
                    windows::Win32::Foundation::ERROR_DISK_FULL.0 as i32,
                ))
            })),
            ..Fault::default()
        }
    }

    #[test]
    fn an_exchange_that_stops_half_way_is_finished() {
        for workplace in BOTH {
            let place = Place::new();
            with(half(|_| ()));
            place.change(workplace).unwrap();
            place.assert_clean("old new", "");
        }
    }

    /// The case in which everything was lost before.
    #[test]
    fn contents_that_cannot_go_back_are_kept_and_named() {
        for workplace in BOTH {
            let place = Place::new();
            // A number for the old file that the new one cannot get.
            let other = Folder::new("replace-other");
            std::fs::hard_link(&place.file, other.path().join("a")).unwrap();
            with(half(|file| std::fs::write(file, "theirs").unwrap()));
            let failed = place.change(workplace).unwrap_err();
            assert_eq!(failed.code, ErrorCode::DiskFull);
            let kept = PathBuf::from(failed.path.unwrap());
            assert_eq!(std::fs::read_to_string(&kept).unwrap(), "old new");
            assert_eq!(place.text(), "theirs");
            // The next starts do not guess either.
            place.replacer().recover();
            place.replacer().recover();
            assert_eq!(std::fs::read_to_string(&kept).unwrap(), "old new");
            assert_eq!(place.text(), "theirs");
            // Once its place is free, it goes there.
            std::fs::remove_file(&place.file).unwrap();
            place.replacer().recover();
            place.assert_clean("old new", "");
        }
    }

    const DIED: i32 = 77;

    /// Runs in the processes that the next test starts.
    #[test]
    fn dies() {
        let Ok(at) = std::env::var("GF_DIE_AT") else {
            return;
        };
        let [file, data] = ["GF_FILE", "GF_DATA"].map(|name| std::env::var_os(name).unwrap());
        let workplace = BOTH[usize::from(std::env::var_os("GF_BESIDE").is_some())];
        let edit = match std::env::var_os("GF_ANEW") {
            Some(_) => write_anew,
            None => append,
        };
        let done = Replacer::new(Path::new(&data)).rewrite(Path::new(&file), workplace, edit);
        panic!("did not die at {at}: {done:?}");
    }

    #[test]
    fn a_sudden_end_at_any_step_loses_nothing() {
        let steps = STEPS.map(|step| format!("{step:?}"));
        for workplace in BOTH {
            for at in steps.iter().map(String::as_str).chain(["Half"]) {
                let about = format!("{workplace:?} {at}");
                let place = Place::new();
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child
                    .args(["--exact", "replace::tests::dies"])
                    .env("GF_DIE_AT", at)
                    .env("GF_FILE", &place.file)
                    .env("GF_DATA", place.data.path());
                if workplace == Workplace::Beside {
                    child.env("GF_BESIDE", "1");
                }
                let end = child.output().unwrap();
                assert_eq!(end.status.code(), Some(DIED), "{about}: {end:?}");
                match at {
                    // Without a single step the new contents are all that is left.
                    "Half" => assert!(!place.file.exists()),
                    "Exchanged" => assert_eq!(place.text(), "old new", "{about}"),
                    _ => assert_eq!(place.text(), "old", "{about}"),
                }
                place.replacer().recover();
                match at {
                    "Half" | "Exchanged" => place.assert_clean("old new", &about),
                    // Before the record there is only an empty file, which nobody can prove to
                    // be ours.
                    "Created" => {
                        assert_eq!((place.text().as_str(), place.names().len()), ("old", 2));
                    }
                    _ => place.assert_clean("old", &about),
                }
            }
        }
    }

    #[test]
    fn a_sudden_end_leaves_nothing_of_a_copy_that_was_written_anew() {
        for at in ["Edited", "Carried", "Ready", "Exchanged"] {
            let place = Place::new();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "replace::tests::dies"])
                .env("GF_DIE_AT", at)
                .env("GF_ANEW", "1")
                .env("GF_FILE", &place.file)
                .env("GF_DATA", place.data.path());
            let end = child.output().unwrap();
            assert_eq!(end.status.code(), Some(DIED), "{at}: {end:?}");
            place.replacer().recover();
            let text = if at == "Exchanged" { "old new" } else { "old" };
            place.assert_clean(text, at);
        }
    }

    /// Not even with its folder: on drives that give new numbers it may be all there is.
    #[test]
    fn a_whole_copy_under_another_number_is_never_removed() {
        let place = Place::new();
        let copy = place.folder.file("~gf-1\\a.txt", b"whole");
        let known = left(&place, &copy, false);
        let number = |path: &Path| Identity::of(&open(path, 0, SHARED).unwrap());
        let known = Known {
            folder: Some(number(copy.parent().unwrap())),
            ..known
        };
        let other = Identity {
            file: known.created.file + 1,
            ..known.created
        };
        let text = known.write() + &format!("ready {}\n", other.write());
        place.data.file("replacing\\a", text.as_bytes());
        place.replacer().recover();
        assert_eq!(std::fs::read(&copy).unwrap(), b"whole");
        assert_eq!(place.text(), "old");
    }

    #[test]
    fn a_folder_that_is_a_link_is_followed() {
        if !windows_only("links to folders") {
            return;
        }
        let place = Place::new();
        let links = Folder::new("replace-link");
        let link = links.path().join("链接");
        junction(&link, place.folder.path());
        let folder = Identity::of(&open(place.folder.path(), 0, SHARED).unwrap());
        assert_eq!(find_target(&link), Found::Is(folder));
        assert_ne!(find(&link), Found::Is(folder));
    }

    #[test]
    fn encrypted_files_stay_encrypted() {
        if !windows_only("encrypted files") {
            return;
        }
        let is_encrypted = |path: &Path| encrypted::is(attributes(path));
        for workplace in BOTH {
            for anew in [false, true] {
                let place = Place::new();
                if let Err(error) = encrypted::encrypt(&place.file) {
                    eprintln!("NOT TESTED: this computer encrypts no files ({error:?})");
                    return;
                }
                let replacer = place.replacer();
                let changed = replacer.rewrite(&place.file, workplace, |copy| {
                    // Before anything of the contents is in it.
                    assert!(is_encrypted(copy));
                    if !anew {
                        return append(copy);
                    }
                    if workplace == Workplace::Apart {
                        return write_anew(copy);
                    }
                    std::fs::remove_file(copy).unwrap();
                    std::fs::write(copy, "old new").unwrap();
                    assert!(!is_encrypted(copy));
                    Ok(())
                });
                changed.unwrap();
                place.assert_clean("old new", "");
                assert!(is_encrypted(&place.file), "{workplace:?} {anew}");
                assert!(!is_encrypted(place.folder.path()));
            }
        }
    }

    /// A record as a sudden end leaves it, about these files.
    fn left(place: &Place, copy: &Path, ready: bool) -> Known {
        let number = |path: &Path| Identity::of(&open(path, 0, SHARED).unwrap());
        let known = Known {
            place: place.file.clone(),
            original: number(&place.file),
            copy: copy.to_owned(),
            created: number(copy),
            folder: None,
            ready: None,
        };
        let mut text = known.write();
        if ready {
            text.push_str(&format!("ready {}\n", known.created.write()));
        }
        place.data.file("replacing\\a", text.as_bytes());
        known
    }

    #[test]
    fn only_files_that_are_surely_ours_are_touched() {
        for ready in [false, true] {
            // Another file has the name of the copy.
            let place = Place::new();
            let copy = place.folder.file("~gf-1.txt", b"ours");
            left(&place, &copy, ready);
            let other = Folder::new("replace-other");
            std::fs::rename(&copy, other.path().join("a")).unwrap();
            std::fs::write(&copy, "theirs").unwrap();
            place.replacer().recover();
            assert_eq!(std::fs::read(&copy).unwrap(), b"theirs");
            assert_eq!((place.text().as_str(), place.records().len()), ("old", 0));

            // The file was deleted while its copy was not whole.
            let place = Place::new();
            let copy = place.folder.file("~gf-1.txt", b"ours");
            left(&place, &copy, false);
            std::fs::remove_file(&place.file).unwrap();
            place.replacer().recover();
            assert_eq!(place.names(), [""; 0]);
        }
    }

    #[test]
    fn a_change_that_runs_is_left_alone() {
        let place = Place::new();
        let replacer = place.replacer();
        let done = replacer.rewrite(&place.file, Workplace::Beside, |copy| {
            place.replacer().recover();
            append(copy)
        });
        done.unwrap();
        place.assert_clean("old new", "");
    }

    #[test]
    fn a_record_waits_for_its_drive_and_a_broken_one_goes() {
        let place = Place::new();
        let copy = place.folder.file("~gf-1.txt", b"ours");
        let known = left(&place, &copy, true);
        let other = Identity {
            volume: known.original.volume + 1,
            ..known.original
        };
        for away in [
            Known {
                original: other,
                ..known.clone()
            },
            Known {
                place: "Q:\\没有\\a.txt".into(),
                ..known.clone()
            },
        ] {
            place.data.file("replacing\\a", away.write().as_bytes());
            place.replacer().recover();
            assert_eq!(place.records(), ["a"]);
            assert!(copy.exists());
        }
        let text = known.write();
        for broken in ["", "1\n", &text[..text.len() - 1], "2\n"] {
            place.data.file("replacing\\a", broken.as_bytes());
            place.replacer().recover();
            assert_eq!(place.records(), [""; 0]);
            assert!(copy.exists() && place.file.exists());
        }
    }

    #[test]
    fn records_keep_every_name() {
        let identity = |number| Identity {
            volume: 0xfedc_ba98_7654_3210,
            file: number,
        };
        let known = Known {
            place: OsString::from_wide(&[0xD800, 0x61, 0x10]).into(),
            original: identity(u128::MAX),
            copy: "D:\\工作\\a b.lnk".into(),
            created: identity(1),
            folder: Some(identity(2)),
            ready: None,
        };
        assert_eq!(Known::read(&known.write()), Some(known.clone()));
        let ready = Some(identity(3));
        let line = format!("ready {}", identity(3).write());
        let text = known.write() + &line;
        // The end of the line is missing.
        assert_eq!(Known::read(&text), Some(known.clone()));
        assert_eq!(Known::read(&(text + "\n")), Some(Known { ready, ..known }));
    }

    #[test]
    fn a_name_that_exists_is_not_taken() {
        for workplace in BOTH {
            let place = Place::new();
            let name = match workplace {
                Workplace::Apart => "~gf-1",
                Workplace::Beside => "~gf-1.txt",
            };
            let theirs = place.folder.file(name, b"theirs");
            // The name of the record comes after that of the copy.
            let names = ["~gf-3", "~gf-2", "~gf-1"].map(String::from).to_vec();
            with(Fault {
                names,
                ..Fault::default()
            });
            place.change(workplace).unwrap();
            assert_eq!(std::fs::read(theirs).unwrap(), b"theirs");
            assert_eq!(place.names().len(), 2);
            assert_eq!(place.text(), "old new");
        }
        assert_eq!(random_name().len(), SAMPLE.len());
        assert_ne!(random_name(), random_name());
    }

    #[test]
    fn files_that_cannot_be_changed_are_not_copied() {
        let place = Place::new();
        let file = &place.file;
        let refused = |path: &Path| {
            let result = place
                .replacer()
                .rewrite(path, Workplace::Apart, |_| unreachable!());
            let error = result.unwrap_err();
            assert_eq!(error.path.as_deref(), path.to_str());
            error.code
        };
        // Someone reads it and lets nobody else write.
        let mut reading = OpenOptions::new();
        let open = reading.read(true).share_mode(1).open(file).unwrap();
        assert_eq!(refused(file), ErrorCode::InUse);
        drop(open);
        let mut permissions = std::fs::metadata(file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(file, permissions.clone()).unwrap();
        assert_eq!(refused(file), ErrorCode::ReadOnly);
        #[expect(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(file, permissions).unwrap();
        assert_eq!(refused(place.folder.path()), ErrorCode::Unsupported);
        let missing = place.folder.path().join("b");
        assert_eq!(refused(&missing), ErrorCode::NotFound);
        place.assert_clean("old", "");
    }

    #[test]
    fn a_file_opened_during_the_change_stays() {
        let place = Place::new();
        let mut open = None;
        let replacer = place.replacer();
        let failed = replacer.rewrite(&place.file, Workplace::Apart, |copy| {
            let mut reading = OpenOptions::new();
            open = Some(reading.read(true).share_mode(1).open(&place.file).unwrap());
            append(copy)
        });
        assert_eq!(failed.unwrap_err().code, ErrorCode::InUse);
        drop(open);
        place.assert_clean("old", "");
    }

    /// As a scanner does it that lets nobody take the copy away.
    #[test]
    fn a_copy_that_is_held_goes_at_the_next_start() {
        for workplace in BOTH {
            let place = Place::new();
            let mut held = None;
            let replacer = place.replacer();
            let failed = replacer.rewrite(&place.file, workplace, |copy| {
                append(copy)?;
                let mut reading = OpenOptions::new();
                held = Some(reading.read(true).share_mode(3).open(copy).unwrap());
                Ok(())
            });
            let error = failed.unwrap_err();
            assert_eq!(error.code, ErrorCode::InUse);
            assert_eq!(error.path.as_deref(), place.file.to_str());
            assert_eq!((place.text().as_str(), place.records().len()), ("old", 1));
            place.replacer().recover();
            assert_eq!(place.records().len(), 1);
            drop(held);
            place.replacer().recover();
            place.assert_clean("old", "");
        }
    }

    #[test]
    fn those_who_read_the_file_keep_what_they_read() {
        if !windows_only("a file that is open while it is replaced") {
            return;
        }
        let place = Place::new();
        let mut reading = File::open(&place.file).unwrap();
        place.change(Workplace::Beside).unwrap();
        let mut text = String::new();
        reading.read_to_string(&mut text).unwrap();
        assert_eq!(text, "old");
        place.assert_clean("old new", "");
        // The other way has to wait for them, and usually gives up.
        with(Fault {
            old_drive: true,
            ..Fault::default()
        });
        let reading = File::open(&place.file).unwrap();
        match place.change(Workplace::Beside) {
            Ok(()) => place.assert_clean("old new new", ""),
            Err(error) => {
                let expected = [ErrorCode::InUse, ErrorCode::AccessDenied];
                assert!(expected.contains(&error.code), "{error:?}");
                place.assert_clean("old new", "");
            }
        }
        drop(reading);
    }

    #[test]
    fn a_path_without_room_for_the_copy_is_too_long() {
        for (workplace, room) in [(Workplace::Apart, 18), (Workplace::Beside, 16)] {
            let place = Place::new();
            let start = items::units(place.folder.path().as_os_str());
            // Folder, backslash and the longest copy have 259 characters together.
            for (length, fits) in [
                (259 - start - room - 2, true),
                (260 - start - room - 2, false),
            ] {
                let folder = [
                    &*"长".repeat(length / 2),
                    &*"夹".repeat(length - length / 2),
                ];
                let file = folder[0].to_owned() + folder[1];
                let file = place.folder.file(&format!("{file}\\b.txt"), b"old");
                assert!(!is_long(&file));
                let result = place.replacer().rewrite(&file, workplace, append);
                let expected = if fits { b"old new" as &[u8] } else { b"old" };
                assert_eq!(std::fs::read(&file).unwrap(), expected, "{result:?}");
                if !fits {
                    let error = result.unwrap_err();
                    assert_eq!(error.code, ErrorCode::PathTooLong);
                    assert_eq!(error.path.as_deref(), file.to_str());
                }
                assert_eq!(names(file.parent().unwrap()), ["b.txt"]);
            }
        }
    }

    #[test]
    fn hidden_files_stay_hidden_and_can_be_written_meanwhile() {
        for workplace in BOTH {
            let place = Place::new();
            let hidden = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
            let name = HSTRING::from(place.file.as_os_str());
            // SAFETY: the text lives until the call returns.
            unsafe { SetFileAttributesW(&name, hidden) }.unwrap();
            place.change(workplace).unwrap();
            assert_eq!(attributes(&place.file) & hidden.0, hidden.0);
        }
    }

    #[test]
    fn other_names_of_the_file_keep_the_earlier_contents() {
        let place = Place::new();
        let other = place.folder.path().join("b.txt");
        std::fs::hard_link(&place.file, &other).unwrap();
        place.change(Workplace::Beside).unwrap();
        assert_eq!(place.text(), "old new");
        assert_eq!(std::fs::read(&other).unwrap(), b"old");
    }

    fn icacls(path: &Path, arguments: &[&str]) {
        let icacls = std::process::Command::new("icacls")
            .arg(path)
            .args(arguments)
            .output();
        let done = icacls.unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    /// The list of permissions, as text.
    fn permissions(path: &Path) -> String {
        let script = format!(
            "(Get-Acl -LiteralPath '{}').GetSecurityDescriptorSddlForm('Access')",
            path.display()
        );
        let mut shell = std::process::Command::new("powershell");
        let read = shell
            .args(["-NoProfile", "-Command", &script])
            // One of a newer PowerShell around the tests names modules that this one cannot load.
            .env_remove("PSModulePath")
            .output()
            .unwrap();
        assert!(read.status.success(), "{read:?}");
        String::from_utf8(read.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn permissions_and_named_streams_stay() {
        if !windows_only("permissions and named streams") {
            return;
        }
        for (workplace, own_list) in [
            (Workplace::Apart, false),
            (Workplace::Apart, true),
            (Workplace::Beside, false),
            (Workplace::Beside, true),
        ] {
            let place = Place::new();
            if own_list {
                icacls(
                    &place.file,
                    &["/inheritance:d", "/grant", "*S-1-5-32-546:(R)"],
                );
            }
            let mut stream = place.file.clone().into_os_string();
            stream.push(":Zone.Identifier");
            std::fs::write(&stream, "[ZoneTransfer]").unwrap();
            let before = permissions(&place.file);
            assert_eq!(before.contains(";BG)"), own_list, "{before}");
            let replacer = place.replacer();
            replacer
                .rewrite(&place.file, workplace, |copy| {
                    // Nobody else can read the copy meanwhile.
                    let private = permissions(copy);
                    assert!(private.starts_with("D:P"), "{private}");
                    assert_eq!(private.matches("(A;").count(), 2, "{private}");
                    assert!(private.contains(";;;OW)") && private.contains(";;;SY)"));
                    if workplace == Workplace::Apart {
                        let folder = copy.parent().unwrap();
                        assert_eq!(attributes(folder) & FILE_ATTRIBUTE_HIDDEN.0, 2);
                        assert!(permissions(folder).starts_with("D:P"));
                    }
                    // As applications save that write a new file. The streams go by that.
                    std::fs::remove_file(copy).unwrap();
                    std::fs::write(copy, "new").unwrap();
                    Ok(())
                })
                .unwrap();
            assert_eq!(permissions(&place.file), before);
            assert_eq!(std::fs::read(&stream).unwrap(), b"[ZoneTransfer]");
            place.assert_clean("new", "");
        }
    }

    #[test]
    fn a_folder_that_takes_no_new_files_is_found_out_first() {
        if !windows_only("a folder that takes folders and no files") {
            return;
        }
        let place = Place::new();
        // "Create files" alone; folders can still be made.
        icacls(place.folder.path(), &["/deny", "*S-1-1-0:(WD)"]);
        for workplace in BOTH {
            let result = place
                .replacer()
                .rewrite(&place.file, workplace, |_| unreachable!());
            assert_eq!(result.unwrap_err().code, ErrorCode::AccessDenied);
            place.assert_clean("old", "");
        }
        icacls(place.folder.path(), &["/remove:d", "*S-1-1-0"]);
    }

    #[test]
    fn symbolic_links_are_refused() {
        if !windows_only("symbolic links") {
            return;
        }
        let place = Place::new();
        let target = place.folder.file("资料\\a.txt", b"target");
        let link = place.folder.path().join("b.txt");
        std::os::windows::fs::symlink_file(&target, &link)
            .expect("needs the developer mode of Windows or administrator rights");
        let far = place.folder.path().join("链接");
        junction(&far, target.parent().unwrap());
        for link in [&link, &far] {
            let result = place
                .replacer()
                .rewrite(link, Workplace::Beside, |_| unreachable!());
            assert_eq!(result.unwrap_err().code, ErrorCode::Unsupported);
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"target");
        // A folder on the way does not matter: the file is where it seems.
        let inside = far.join("a.txt");
        let replacer = place.replacer();
        replacer
            .rewrite(&inside, Workplace::Beside, append)
            .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"target new");
    }

    #[test]
    fn failures_of_the_storage_functions_are_understood() {
        for (code, expected) in [
            (0x8003_0005_u32, ErrorCode::AccessDenied),
            (0x8003_0020, ErrorCode::InUse),
            (0x8003_0070, ErrorCode::DiskFull),
            (0x8007_0020, ErrorCode::InUse),
        ] {
            let error = windows::core::Error::from_hresult(windows::core::HRESULT(code as i32));
            assert_eq!(storage_error(&error).code, expected, "{code:x}");
        }
    }
}
