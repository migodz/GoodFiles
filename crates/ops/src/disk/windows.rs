//! [`Disk`] on Windows.

use super::{Disk, Facts, FileId, ItemKind};
use crate::paths::failed;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::ffi::{OsString, c_void};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{
    FileTypeExt, MetadataExt, OpenOptionsExt, symlink_dir as create_folder_link,
    symlink_file as create_file_link,
};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CALL_NOT_IMPLEMENTED, ERROR_FILE_EXISTS,
    ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL,
    ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED, ERROR_PRIVILEGE_NOT_HELD,
    ERROR_SHARING_VIOLATION, GENERIC_WRITE, HANDLE, NTSTATUS, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, COPY_FILE_COPY_SYMLINK, COPY_FILE_FAIL_IF_EXISTS,
    COPY_FILE_NO_BUFFERING, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW, CreateDirectoryExW, DELETE,
    FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_PINNED,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    FILE_ATTRIBUTE_TAG_INFO, FILE_ATTRIBUTE_TEMPORARY, FILE_ATTRIBUTE_UNPINNED, FILE_BASIC_INFO,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_DISPOSITION_INFO_EX_FLAGS, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_NO_BUFFERING,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FULL_DIR_INFO, FILE_ID_BOTH_DIR_INFO, FILE_ID_EXTD_DIR_INFO,
    FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_REMOTE_PROTOCOL_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
    FileAttributeTagInfo, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx,
    FileFullDirectoryInfo, FileFullDirectoryRestartInfo, FileIdBothDirectoryInfo,
    FileIdBothDirectoryRestartInfo, FileIdExtdDirectoryInfo, FileIdExtdDirectoryRestartInfo,
    FileIdInfo, FileRemoteProtocolInfo, FindClose, FindFirstStreamW, FindNextStreamW,
    FindStreamInfoStandard, FlushFileBuffers, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MoveFileExW,
    PROGRESS_CANCEL, PROGRESS_CONTINUE, SetFileInformationByHandle, WIN32_FIND_STREAM_DATA,
};
use windows::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};
use windows::Win32::System::Ioctl::{FSCTL_GET_REPARSE_POINT, FSCTL_SET_REPARSE_POINT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{PCWSTR, s, w};

pub struct WindowsDisk;

/// From this size on the system's memory for files is passed by: it would only push out what
/// other applications need, and the final flush would take long.
const LARGE: u64 = 256 << 20;

/// Attributes that a user can change.
const CHANGEABLE: u32 = FILE_ATTRIBUTE_READONLY.0
    | FILE_ATTRIBUTE_HIDDEN.0
    | FILE_ATTRIBUTE_SYSTEM.0
    | FILE_ATTRIBUTE_ARCHIVE.0
    | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0;

/// Attributes that Windows would clear if a change did not repeat them.
const KEPT: u32 = FILE_ATTRIBUTE_TEMPORARY.0
    | FILE_ATTRIBUTE_OFFLINE.0
    | FILE_ATTRIBUTE_PINNED.0
    | FILE_ATTRIBUTE_UNPINNED.0;

impl Disk for WindowsDisk {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        match open(path, FILE_READ_ATTRIBUTES.0) {
            Ok(file) => facts_of(&file),
            // Files of the system itself cannot be opened; the folder still knows them.
            Err(error)
                if error.kind() == ErrorKind::PermissionDenied
                    || is(&error, ERROR_SHARING_VIOLATION) =>
            {
                Ok(facts(&std::fs::symlink_metadata(path)?, None))
            }
            Err(error) => Err(error),
        }
    }

    fn volume(&self, path: &Path) -> Option<u64> {
        let file = open(path, FILE_READ_ATTRIBUTES.0).ok()?;
        serial_of(handle(&file))
    }

    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        entries(&open_folder(folder)?, false)
    }

    fn list_followed(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        let file = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(folder)?;
        entries(&file, false)
    }

    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Vec<(OsString, Facts)>> {
        let file = open_folder(folder).map_err(|e| super::unlisted(&e, folder))?;
        let failed = |e: io::Error| failed(&e, folder);
        facts_of(&file).map_err(failed)?.must_be(judged, folder)?;
        entries(&file, true).map_err(failed)
    }

    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        if let Some(like) = like {
            let (like, new) = (wide(like), wide(path));
            // SAFETY: both texts end with 0 and live until the call returns.
            let created =
                unsafe { CreateDirectoryExW(PCWSTR(like.as_ptr()), PCWSTR(new.as_ptr()), None) };
            if created.is_ok() {
                return Ok(());
            }
        }
        // Tells the reason when it is the new folder that is impossible.
        std::fs::create_dir(path)?;
        // Otherwise it was the other one, for example because the new drive cannot store the
        // alternate data. Nothing is left out unless that is so.
        let copied = like.map_or(Ok(()), |like| copy_streams(like, path));
        copied.inspect_err(|_| {
            let _ = std::fs::remove_dir(path);
        })
    }

    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        // Without the number of the file, which nobody needs here.
        let metadata = std::fs::symlink_metadata(from).map_err(|e| failed(&e, from))?;
        let facts = facts(&metadata, None);
        match facts.kind {
            ItemKind::Folder => Err(ErrorInfo::new(ErrorCode::InvalidRequest)),
            ItemKind::Link { folder } => copy_link(from, to, folder, &facts).map_err(|e| {
                let mut info = failed(&e, to);
                if is(&e, ERROR_PRIVILEGE_NOT_HELD) {
                    info.code = ErrorCode::AccessDenied;
                }
                info
            }),
            ItemKind::File => copy_file(from, to, facts.size, step),
        }
    }

    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        // All contents are written out first. Then the notes about all files go into the journal
        // of the drive in few pieces instead of one for each file. In the end each drive has to
        // empty its own memory only once. Together this takes a tenth of the time that flushing
        // one after another does. Only the drives of this computer that write a journal can.
        let own = |file: &File| {
            let known = volume_of(handle(file)).filter(|(_, volume)| volume.journal);
            known.filter(|_| !is_remote(file)).map(|(drive, _)| drive)
        };
        let mut together: Vec<(u64, File)> = vec![];
        for path in files {
            let file = open_to_flush(path)?;
            match own(&file) {
                Some(drive) if write_out(&file, WriteOut::Contents) => together.push((drive, file)),
                _ => sync(&file)?,
            }
        }
        let mut drives: Vec<(u64, &File)> = vec![];
        for (drive, file) in &together {
            if !write_out(file, WriteOut::All) {
                sync(file)?;
            } else if drives.iter().all(|(known, _)| known != drive) {
                drives.push((*drive, file));
            }
        }
        drives.iter().try_for_each(|(_, file)| sync(file))
    }

    fn keeps_all(&self, original: &Path, copy: &Path) -> io::Result<bool> {
        let copy = open(copy, FILE_READ_ATTRIBUTES.0)?;
        keeps_streams(ask_volume(handle(&copy)), original)
    }

    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        let kind = |path: &Path| match std::fs::symlink_metadata(path) {
            Ok(metadata) => Ok(facts(&metadata, None).kind),
            Err(error) => Err(failed(&error, path)),
        };
        let (a_kind, b_kind) = (kind(a)?, kind(b)?);
        if a_kind != b_kind {
            return Ok(false);
        }
        if let ItemKind::Link { .. } = a_kind {
            let link = |path: &Path| leads_to(path).map_err(|e| failed(&e, path));
            return Ok(link(a)? == link(b)?);
        }
        let open = |path: &Path| {
            let read = |flags| OpenOptions::new().read(true).custom_flags(flags).open(path);
            read(FILE_FLAG_NO_BUFFERING.0)
                .or_else(|error| {
                    if is(&error, ERROR_INVALID_PARAMETER) {
                        read(0)
                    } else {
                        Err(error)
                    }
                })
                .and_then(|file| Ok((file.metadata()?.len(), file)))
                .map_err(|e| failed(&e, path))
        };
        let ((a_size, mut a_file), (b_size, mut b_file)) = (open(a)?, open(b)?);
        if a_size != b_size {
            return Ok(false);
        }
        let (mut a_block, mut b_block) = (Block::new(), Block::new());
        let mut left = a_size;
        loop {
            let a_part = a_block.fill(&mut a_file, left).map_err(|e| failed(&e, a))?;
            let b_part = b_block.fill(&mut b_file, left).map_err(|e| failed(&e, b))?;
            if a_part != b_part {
                return Ok(false);
            }
            if a_part.is_empty() {
                return Ok(true);
            }
            left = left.saturating_sub(a_part.len() as u64);
            step(a_part.len() as u64)?;
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        move_file(from, to, MOVE_FILE_FLAGS(0))
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        let result = move_file(from, to, MOVEFILE_REPLACE_EXISTING);
        let Err(refused) = &result else { return result };
        if refused.kind() != ErrorKind::PermissionDenied {
            return result;
        }
        let facts = self.facts(to)?;
        if facts.is_folder() || facts.attributes & FILE_ATTRIBUTE_READONLY.0 == 0 {
            return result;
        }
        self.set_attributes(to, facts.attributes & !FILE_ATTRIBUTE_READONLY.0)?;
        move_file(from, to, MOVEFILE_REPLACE_EXISTING).inspect_err(|_| {
            let _ = self.set_attributes(to, facts.attributes);
        })
    }

    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        let file = open(path, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0)?;
        set_basic(&file, like.modified, like.attributes)
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        let file = open(path, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0)?;
        set_basic(&file, 0, attributes)
    }

    fn set_attributes_judged(&self, path: &Path, judged: &Facts, attributes: u32) -> Result<()> {
        let failed = |e: io::Error| failed(&e, path);
        let access = FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0;
        let file = open(path, access).map_err(failed)?;
        facts_of(&file).map_err(failed)?.must_be(judged, path)?;
        set_basic(&file, 0, attributes).map_err(failed)
    }

    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        let error = |e: io::Error| failed(&e, path);
        // While this is open nobody can write, so nothing changes after the comparison.
        let file = options(DELETE.0 | FILE_READ_ATTRIBUTES.0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
            .open(path)
            .map_err(error)?;
        let facts = facts_of(&file).map_err(error)?;
        if facts.is_folder() || !facts.is_still(expected) {
            return Err(ErrorInfo::new(ErrorCode::Changed).at(crate::paths::shown(path)));
        }
        self.remove(file, path, &facts).map_err(error)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        let file = open(path, DELETE.0 | FILE_READ_ATTRIBUTES.0)?;
        let facts = facts_of(&file)?;
        if !facts.is_folder() {
            return Err(ErrorKind::NotADirectory.into());
        }
        self.remove(file, path, &facts)
    }

    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        let failed = |e: io::Error| failed(&e, path);
        let file = open(path, DELETE.0 | FILE_READ_ATTRIBUTES.0).map_err(failed)?;
        let facts = facts_of(&file).map_err(failed)?;
        facts.must_be(judged, path)?;
        if !facts.is_folder() {
            return Err(failed(ErrorKind::NotADirectory.into()));
        }
        self.remove(file, path, &facts).map_err(failed)
    }

    fn bin_limit(&self, path: &Path) -> Option<u64> {
        crate::recycle::limit(path)
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        crate::recycle::recycle(path)
    }

    fn recycled(&self, path: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        crate::recycle::latest(path, since)
    }

    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        crate::recycle::unrecycle(recycled, to)
    }
}

impl WindowsDisk {
    /// Deletes what `file` has open. The name is free at once, even while others still read it.
    fn remove(&self, file: File, path: &Path, facts: &Facts) -> io::Result<()> {
        let now = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
                FILE_DISPOSITION_FLAG_DELETE.0
                    | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                    | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
            ),
        };
        match set(&file, FileDispositionInfoEx, &now) {
            Err(error) if is_unknown(&error) => {}
            result => return result,
        }
        // Drives other than NTFS delete when the file is closed, and only what is not read-only.
        let read_only = facts.attributes & FILE_ATTRIBUTE_READONLY.0 != 0;
        if read_only {
            self.set_attributes(path, facts.attributes & !FILE_ATTRIBUTE_READONLY.0)?;
        }
        let on_close = FILE_DISPOSITION_INFO { DeleteFile: true };
        set(&file, FileDispositionInfo, &on_close).inspect_err(|_| {
            if read_only {
                let _ = self.set_attributes(path, facts.attributes);
            }
        })
    }
}

/// How exactly FAT32 and exFAT store when a file was created, in units of 100 ns: twice their
/// steps of 10 ms.
const COARSE: u64 = 20 * 10_000;

fn copy_file(
    from: &Path,
    to: &Path,
    size: u64,
    step: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<()> {
    let mut progress = Progress {
        step,
        size,
        seen: 0,
        started: false,
        copy: None,
        created: None,
        stopped: None,
    };
    let (source, target) = (wide(from), wide(to));
    let mut flags = COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK;
    if size >= LARGE {
        flags |= COPY_FILE_NO_BUFFERING;
    }
    // SAFETY: the texts end with 0; they and `progress` live until the call returns, and only
    // the callback uses `progress` until then.
    let copied = unsafe {
        CopyFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(target.as_ptr()),
            Some(on_progress),
            Some((&raw mut progress).cast_const().cast()),
            None,
            flags,
        )
    };
    let copied_whole = copied.is_ok();
    let result = match (progress.stopped.take(), copied.map_err(error)) {
        (Some(stopped), _) => Err(stopped),
        (None, Err(error)) => {
            // Windows calls it denied when a folder has the name.
            let folder = || error.kind() == ErrorKind::PermissionDenied && to.is_dir();
            if is(&error, ERROR_FILE_EXISTS) || is(&error, ERROR_ALREADY_EXISTS) || folder() {
                let taken = ErrorInfo::new(ErrorCode::AlreadyExists);
                return Err(taken.at(crate::paths::shown(to)));
            }
            // Windows does not say on which side it failed. Most causes, such as a file in use,
            // are on the side of the original; space and protection belong to the copy.
            let copy = match error.kind() {
                ErrorKind::StorageFull | ErrorKind::ReadOnlyFilesystem => true,
                ErrorKind::NotFound | ErrorKind::PermissionDenied => File::open(from).is_ok(),
                _ => false,
            };
            Err(failed(&error, if copy { to } else { from }))
        }
        // Small and cloned files may end without a report.
        (None, Ok(())) => {
            progress.started = true;
            (progress.step)(size - progress.seen)
        }
    };
    if result.is_err() && progress.started {
        // Windows does this itself in most cases, and then somebody else can have the name.
        let own = |facts: &Facts| match (progress.copy, progress.created) {
            (Some(copy), _) => facts.id == Some(copy),
            // Drives without numbers. The date is as coarse as the drive stores it.
            (None, Some(created)) => facts.created.abs_diff(created) <= COARSE,
            // The copy was complete before Windows told anything about it.
            (None, None) => copied_whole,
        };
        if let Some(facts) = WindowsDisk.facts(to).ok().filter(own) {
            let _ = WindowsDisk.remove_file(to, &facts);
        }
    }
    result
}

struct Progress<'a> {
    step: &'a mut dyn FnMut(u64) -> Result<()>,
    size: u64,
    seen: u64,
    /// The copy exists.
    started: bool,
    copy: Option<FileId>,
    /// When the copy was created, which tells it from others on drives that do not number files.
    created: Option<i64>,
    stopped: Option<ErrorInfo>,
}

/// Called when the copy was created, and then after every piece of about a megabyte.
unsafe extern "system" fn on_progress(
    _size: i64,
    done: i64,
    _stream_size: i64,
    _stream_done: i64,
    _stream: u32,
    _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _from: HANDLE,
    to: HANDLE,
    progress: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: `copy_file` passes its `Progress` and does not touch it while the copy runs.
    let progress = unsafe { &mut *progress.cast_mut().cast::<Progress<'_>>() };
    if !std::mem::replace(&mut progress.started, true) {
        progress.copy = id_of(to);
        let mut dates = FILE_BASIC_INFO::default();
        let known = ask(to, FileBasicInfo, &mut dates);
        progress.created = known.is_ok().then_some(dates.CreationTime);
    }
    // Alternate data is not part of the size that the user sees.
    let done = done
        .cast_unsigned()
        .clamp(progress.seen, progress.size.max(progress.seen));
    let step = done - progress.seen;
    progress.seen = done;
    match (progress.step)(step) {
        Ok(()) => PROGRESS_CONTINUE,
        Err(error) => {
            progress.stopped = Some(error);
            PROGRESS_CANCEL
        }
    }
}

/// Creates a link to the same place. Nothing of what it points to is read.
fn copy_link(from: &Path, to: &Path, folder: bool, facts: &Facts) -> io::Result<()> {
    let source = open(from, FILE_READ_ATTRIBUTES.0)?;
    if tag_of(&source)? == SYMLINK {
        // Unlike the general way, this works without administrator rights in developer mode.
        let target = std::fs::read_link(from)?;
        if folder {
            create_folder_link(target, to)?;
        } else {
            create_file_link(target, to)?;
        }
    } else {
        let data = link_data(&source)?;
        if folder {
            std::fs::create_dir(to)?;
        } else {
            File::create_new(to)?;
        }
        let linked = open(to, GENERIC_WRITE.0).and_then(|target| {
            // SAFETY: the buffer has the length given, and Windows only reads it.
            unsafe {
                DeviceIoControl(
                    handle(&target),
                    FSCTL_SET_REPARSE_POINT,
                    Some(data.as_ptr().cast()),
                    data.len() as u32,
                    None,
                    0,
                    Some(&mut 0),
                    None,
                )
            }
            .map_err(error)
        });
        if linked.is_err() {
            let _ = if folder {
                std::fs::remove_dir(to)
            } else {
                std::fs::remove_file(to)
            };
        }
        linked?;
    }
    // A link without its date is still a complete link.
    let _ = open(to, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0)
        .and_then(|file| set_basic(&file, facts.modified, facts.attributes));
    Ok(())
}

const SYMLINK: u32 = 0xA000_000C;
const FILE_NAMED_STREAMS: u32 = 0x0004_0000;

/// Kind of a link.
fn tag_of(link: &File) -> io::Result<u32> {
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    get(link, FileAttributeTagInfo, &mut tag)?;
    Ok(tag.ReparseTag)
}

/// Everything that is stored about a link, as it is stored.
fn link_data(link: &File) -> io::Result<Vec<u8>> {
    let mut data = vec![0_u8; 16 << 10];
    let mut length = 0;
    // SAFETY: the buffer has the length given and `length` receives how much was filled.
    unsafe {
        DeviceIoControl(
            handle(link),
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(data.as_mut_ptr().cast()),
            data.len() as u32,
            Some(&mut length),
            None,
        )
    }
    .map_err(error)?;
    data.truncate(length as usize);
    Ok(data)
}

/// Kind and target of a link, for comparing it with another one.
fn leads_to(path: &Path) -> io::Result<(u32, OsString)> {
    let link = open(path, FILE_READ_ATTRIBUTES.0)?;
    let tag = tag_of(&link)?;
    let target = if tag == SYMLINK {
        // The stored data also has the form in which the target was typed.
        std::fs::read_link(path)?.into_os_string()
    } else {
        let units: Vec<u16> = link_data(&link)?.into_iter().map(u16::from).collect();
        OsString::from_wide(&units)
    };
    Ok((tag, target))
}

/// Whether nothing but the note about the origin gets lost when an item is copied to such a drive.
/// Where nobody says what the drive can do, only an item without alternate data is safe.
fn keeps_streams(copy: Option<Volume>, original: &Path) -> io::Result<bool> {
    if copy.is_some_and(|volume| volume.streams) {
        return Ok(true);
    }
    let origin = |name: &OsString| name.eq_ignore_ascii_case(":Zone.Identifier:$DATA");
    Ok(streams(original)?.iter().all(origin))
}

/// Copies the alternate data of a folder, where the drive of the new one can store any.
fn copy_streams(from: &Path, to: &Path) -> io::Result<()> {
    let new = open(to, FILE_READ_ATTRIBUTES.0)?;
    if ask_volume(handle(&new)).is_some_and(|volume| !volume.streams) {
        return Ok(());
    }
    for name in streams(from)? {
        let within = |folder: &Path| {
            let mut path = folder.as_os_str().to_owned();
            path.push(&name);
            path
        };
        let mut old = File::open(within(from))?;
        io::copy(&mut old, &mut File::create(within(to))?)?;
    }
    Ok(())
}

/// Names of the alternate data of an item, such as `:note:$DATA`.
fn streams(path: &Path) -> io::Result<Vec<OsString>> {
    let path = wide(path);
    let mut data = WIN32_FIND_STREAM_DATA::default();
    let mut found = vec![];
    // SAFETY: the text ends with 0, `data` is the structure of this level, and the search is
    // closed after its last use.
    unsafe {
        let to = (&raw mut data).cast();
        let first = FindFirstStreamW(PCWSTR(path.as_ptr()), FindStreamInfoStandard, to, None);
        let search = match first.map_err(error) {
            Ok(search) => search,
            // There are none, or there cannot be any.
            Err(error) if is(&error, ERROR_HANDLE_EOF) || is_unknown(&error) => return Ok(found),
            Err(error) => return Err(error),
        };
        let result = loop {
            let name = &data.cStreamName;
            let end = name.iter().position(|unit| *unit == 0);
            let name = OsString::from_wide(&name[..end.unwrap_or(name.len())]);
            // The contents of a file.
            if name != "::$DATA" {
                found.push(name);
            }
            if let Err(e) = FindNextStreamW(search, (&raw mut data).cast()).map_err(error) {
                break if is(&e, ERROR_HANDLE_EOF) {
                    Ok(())
                } else {
                    Err(e)
                };
            }
        };
        let _ = FindClose(search);
        result.map(|()| found)
    }
}

/// Opens a folder for [`entries`], and no link that has its name.
fn open_folder(path: &Path) -> io::Result<File> {
    /// The server or the system leads on from there; the user sees an ordinary folder.
    const DFS: [u32; 2] = [0x8000_000A, 0x8000_0012];
    let access = FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0;
    let file = open(path, access)?;
    let own = facts_of(&file)?;
    if !own.is_folder() {
        return Err(ErrorKind::NotADirectory.into());
    }
    if own.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
        return Ok(file);
    }
    // A sync service fills its folders when they are opened in the ordinary way.
    let tag = tag_of(&file)?;
    let file = OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)?;
    if !DFS.contains(&tag) && !facts_of(&file)?.is_same_item(&own) {
        return Err(ErrorKind::NotADirectory.into());
    }
    Ok(file)
}

/// Everything in an open folder. The names come with the facts, without another call for each.
fn entries(folder: &File, numbered: bool) -> io::Result<Vec<(OsString, Facts)>> {
    // The numbers of the items as `number_of` gets them; only as wide as the drive has them.
    let volume = numbered
        .then(|| volume_of(handle(folder)))
        .flatten()
        .filter(|(_, volume)| volume.numbers)
        .map(|(number, _)| number);
    let mut buffer = vec![0_u64; ENTRIES / 8];
    let first = [
        (FileIdExtdDirectoryRestartInfo, FileIdExtdDirectoryInfo),
        (FileIdBothDirectoryRestartInfo, FileIdBothDirectoryInfo),
        (FileFullDirectoryRestartInfo, FileFullDirectoryInfo),
    ];
    // Without numbers the one that every drive knows is as good.
    let kinds = if volume.is_some() {
        &first[..]
    } else {
        &first[1..]
    };
    for (number, (restart, next)) in kinds.iter().enumerate() {
        let mut found = vec![];
        let mut class = *restart;
        loop {
            // SAFETY: the buffer is passed with its length.
            let read = unsafe {
                let to = buffer.as_mut_ptr().cast();
                GetFileInformationByHandleEx(handle(folder), class, to, ENTRIES as u32)
            };
            match read.map_err(error) {
                Ok(()) => {}
                Err(e) if is(&e, ERROR_NO_MORE_FILES) => return Ok(found),
                // The root of an empty drive does not even have itself.
                Err(e) if is(&e, ERROR_FILE_NOT_FOUND) && class == *restart => return Ok(found),
                Err(e)
                    if class == *restart
                        && number + 1 < kinds.len()
                        && (is_unknown(&e) || is(&e, ERROR_INVALID_LEVEL)) =>
                {
                    break;
                }
                Err(e) => return Err(e),
            }
            class = *next;
            // SAFETY: Windows filled the buffer with structures of the kind that was asked for.
            unsafe {
                let start = buffer.as_ptr().cast::<u8>();
                if *next == FileIdExtdDirectoryInfo {
                    read_entries::<FILE_ID_EXTD_DIR_INFO>(start, volume, &mut found);
                } else if *next == FileIdBothDirectoryInfo {
                    read_entries::<FILE_ID_BOTH_DIR_INFO>(start, volume, &mut found);
                } else {
                    read_entries::<FILE_FULL_DIR_INFO>(start, volume, &mut found);
                }
            }
        }
    }
    Err(ErrorKind::Unsupported.into())
}

/// Bytes that are asked for at once. Servers accept no more.
const ENTRIES: usize = 64 << 10;

/// The kinds of structures that tell about an item in a folder.
trait Entry {
    const NAME: usize;
    /// Offset of the next one, attributes, bytes of the name, and the tag of a link.
    fn head(&self) -> (u32, u32, u32, u32);
    /// Dates of creation and of the last change, and the size.
    fn state(&self) -> (i64, i64, i64);
    fn number(&self) -> u128;
}

macro_rules! entry {
    ($kind:ident, $tag:ident, $number:expr) => {
        impl Entry for $kind {
            const NAME: usize = std::mem::offset_of!($kind, FileName);
            fn head(&self) -> (u32, u32, u32, u32) {
                let next = self.NextEntryOffset;
                (next, self.FileAttributes, self.FileNameLength, self.$tag)
            }
            fn state(&self) -> (i64, i64, i64) {
                (self.CreationTime, self.LastWriteTime, self.EndOfFile)
            }
            fn number(&self) -> u128 {
                let number: fn(&Self) -> u128 = $number;
                number(self)
            }
        }
    };
}

entry!(FILE_ID_EXTD_DIR_INFO, ReparsePointTag, |entry| {
    u128::from_le_bytes(entry.FileId.Identifier)
});
// Of a link, the size of the extended attributes is its tag.
entry!(FILE_ID_BOTH_DIR_INFO, EaSize, |entry| {
    entry.FileId.cast_unsigned().into()
});
entry!(FILE_FULL_DIR_INFO, EaSize, |_| 0);

/// # Safety
///
/// `at` leads to a list of such structures as Windows writes it.
unsafe fn read_entries<T: Entry>(
    mut at: *const u8,
    volume: Option<u64>,
    found: &mut Vec<(OsString, Facts)>,
) {
    /// Such a tag says that the item stands for another name, as `std` tells links.
    const LINK: u32 = 0x2000_0000;
    loop {
        // SAFETY: each structure is aligned, and is followed by its name.
        let (entry, name) = unsafe {
            let entry = &*at.cast::<T>();
            let length = entry.head().2 as usize / 2;
            let name = at.add(T::NAME).cast::<u16>();
            (entry, std::slice::from_raw_parts(name, length))
        };
        let (next, attributes, _, tag) = entry.head();
        let (created, modified, size) = entry.state();
        if name != [DOT] && name != [DOT, DOT] {
            let folder = attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            let link = attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && tag & LINK != 0;
            let kind = match (link, folder) {
                (true, folder) => ItemKind::Link { folder },
                (false, true) => ItemKind::Folder,
                (false, false) => ItemKind::File,
            };
            let number = |volume| FileId {
                volume,
                file: entry.number(),
            };
            let facts = Facts {
                kind,
                size: if kind == ItemKind::File {
                    size.cast_unsigned()
                } else {
                    0
                },
                modified,
                created,
                attributes,
                id: volume.map(number).filter(|id| id.file != 0),
            };
            found.push((OsString::from_wide(name), facts));
        }
        if next == 0 {
            return;
        }
        // SAFETY: the next structure is that far away.
        at = unsafe { at.add(next as usize) };
    }
}

const DOT: u16 = b'.' as u16;

/// Opens the item itself, also a folder or link, while others may use it in any way.
fn open(path: &Path, access: u32) -> io::Result<File> {
    options(access).open(path)
}

fn options(access: u32) -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0);
    options
}

/// Flushing needs the right to write, which nobody has on a read-only file. The attribute is
/// back before the file is flushed.
fn open_to_flush(path: &Path) -> io::Result<File> {
    let result = open(path, GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0);
    let Err(refused) = &result else { return result };
    if refused.kind() != ErrorKind::PermissionDenied {
        return result;
    }
    let attributes = WindowsDisk.facts(path)?.attributes;
    if attributes & FILE_ATTRIBUTE_READONLY.0 == 0 {
        return result;
    }
    WindowsDisk.set_attributes(path, attributes & !FILE_ATTRIBUTE_READONLY.0)?;
    let opened = open(path, GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0);
    WindowsDisk.set_attributes(path, attributes)?;
    opened
}

#[derive(Clone, Copy)]
enum WriteOut {
    Contents = 1,
    /// Also what the drive has to note about the file.
    All = 2,
}

/// Hands a file to the drive without waiting until it is safe there. Returns whether that
/// worked.
fn write_out(file: &File, what: WriteOut) -> bool {
    type Flush = unsafe extern "system" fn(
        HANDLE,
        u32,
        *const c_void,
        u32,
        *mut IO_STATUS_BLOCK,
    ) -> NTSTATUS;
    // Looked up while running, because Wine, on which the tests run as well, does not have it.
    static FLUSH: LazyLock<Option<Flush>> = LazyLock::new(|| {
        // SAFETY: the library is part of every process, and this is the type of its function
        // `NtFlushBuffersFileEx`.
        unsafe {
            let library = GetModuleHandleW(w!("ntdll.dll")).ok()?;
            let function = GetProcAddress(library, s!("NtFlushBuffersFileEx"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                Flush,
            >(function))
        }
    });
    let Some(flush) = *FLUSH else { return false };
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the handle is open for writing; there are no parameters.
    unsafe { flush(handle(file), what as u32, std::ptr::null(), 0, &mut status) }.is_ok()
}

fn sync(file: &File) -> io::Result<()> {
    // SAFETY: the handle is open for writing.
    unsafe { FlushFileBuffers(handle(file)) }.map_err(error)
}

fn move_file(from: &Path, to: &Path, flags: MOVE_FILE_FLAGS) -> io::Result<()> {
    let (old, new) = (wide(from), wide(to));
    // SAFETY: both texts end with 0 and live until the call returns.
    let moved = unsafe { MoveFileExW(PCWSTR(old.as_ptr()), PCWSTR(new.as_ptr()), flags) };
    moved.map_err(|e| {
        let e = error(e);
        // Windows says this, too, when somebody deletes the item at this moment.
        let gone = |found: io::Result<Metadata>| {
            found.is_err_and(|found| found.kind() == ErrorKind::NotFound)
        };
        if is(&e, ERROR_ACCESS_DENIED) && gone(fs::symlink_metadata(from)) {
            ErrorKind::NotFound.into()
        } else {
            e
        }
    })
}

fn facts_of(file: &File) -> io::Result<Facts> {
    Ok(facts(&file.metadata()?, id_of(handle(file))))
}

fn facts(metadata: &Metadata, id: Option<FileId>) -> Facts {
    let kind = metadata.file_type();
    Facts {
        // Rust calls exactly those items links whose tag says that they stand for another name.
        kind: if kind.is_symlink() {
            ItemKind::Link {
                folder: kind.is_symlink_dir(),
            }
        } else if kind.is_dir() {
            ItemKind::Folder
        } else {
            ItemKind::File
        },
        size: if kind.is_file() { metadata.len() } else { 0 },
        modified: metadata.last_write_time().cast_signed(),
        created: metadata.creation_time().cast_signed(),
        attributes: metadata.file_attributes(),
        id,
    }
}

/// `None` on drives that do not number their files, or only by their place in the folder.
fn id_of(file: HANDLE) -> Option<FileId> {
    let number = number_of(file)?;
    volume(file, number.volume)?.numbers.then_some(number)
}

/// `None` also when the answer is the same for every file, as on some network drives: different
/// files would be taken for one.
fn number_of(file: HANDLE) -> Option<FileId> {
    Some(numbers_of(file)?).filter(|id| id.volume != 0 && !matches!(id.file, 0 | u128::MAX))
}

/// The number of a drive, also where that of the file is not known.
fn serial_of(file: HANDLE) -> Option<u64> {
    Some(numbers_of(file)?.volume).filter(|serial| *serial != 0)
}

/// What Windows says, which can be 0.
fn numbers_of(file: HANDLE) -> Option<FileId> {
    let mut id = FILE_ID_INFO::default();
    if ask(file, FileIdInfo, &mut id).is_ok() {
        return Some(FileId {
            volume: id.VolumeSerialNumber,
            file: u128::from_le_bytes(id.FileId.Identifier),
        });
    }
    // Older kinds of drives and some network servers.
    let mut all = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and `all` receives the answer.
    unsafe { GetFileInformationByHandle(file, &mut all) }.ok()?;
    Some(FileId {
        volume: all.dwVolumeSerialNumber.into(),
        file: u128::from(all.nFileIndexHigh) << 32 | u128::from(all.nFileIndexLow),
    })
}

/// What the file system of a drive can do.
#[derive(Clone, Copy)]
struct Volume {
    /// The number of a file stays the same when it is renamed.
    numbers: bool,
    /// Its own changes and the memory of the drive are written by one flush.
    journal: bool,
    streams: bool,
}

/// The drive of a file with its number. `None` where that is unknown.
fn volume_of(file: HANDLE) -> Option<(u64, Volume)> {
    let number = number_of(file)?.volume;
    Some((number, volume(file, number)?))
}

/// Remembers the answer, because this is asked for every file. Drives with the same number are
/// copies of each other and can do the same; those without one do not come here.
fn volume(file: HANDLE, number: u64) -> Option<Volume> {
    static KNOWN: Mutex<Vec<(u64, Volume)>> = Mutex::new(vec![]);
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, found)) = known().iter().find(|(other, _)| *other == number) {
        return Some(*found);
    }
    let volume = ask_volume(file)?;
    known().push((number, volume));
    Some(volume)
}

/// What the drive of a file can do, whether or not it has a number.
fn ask_volume(file: HANDLE) -> Option<Volume> {
    let mut name = [0; 32];
    let mut flags = 0;
    // SAFETY: the handle is open, and the buffers live until the call returns.
    unsafe {
        GetVolumeInformationByHandleW(file, None, None, None, Some(&mut flags), Some(&mut name))
    }
    .ok()?;
    let end = name.iter().position(|unit| *unit == 0)?;
    let name = String::from_utf16_lossy(&name[..end]).to_ascii_uppercase();
    Some(Volume {
        // FAT32 and exFAT make them up from the position of the entry in its folder.
        numbers: !name.contains("FAT"),
        journal: name == "NTFS" || name == "REFS",
        streams: flags & FILE_NAMED_STREAMS != 0,
    })
}

/// A server reports the file system of its drive, and flushes only the file that it is told.
fn is_remote(file: &File) -> bool {
    get(
        file,
        FileRemoteProtocolInfo,
        &mut FILE_REMOTE_PROTOCOL_INFO::default(),
    )
    .is_ok()
}

/// `modified` 0 leaves the date as it is.
fn set_basic(file: &File, modified: i64, attributes: u32) -> io::Result<()> {
    let kept = file.metadata()?.file_attributes() & KEPT;
    let wanted = attributes & CHANGEABLE | kept;
    let info = FILE_BASIC_INFO {
        LastWriteTime: modified,
        // 0 would mean no change.
        FileAttributes: if wanted == 0 {
            FILE_ATTRIBUTE_NORMAL.0
        } else {
            wanted
        },
        ..Default::default()
    };
    set(file, FileBasicInfo, &info)
}

fn get<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, info: &mut T) -> io::Result<()> {
    ask(handle(file), class, info)
}

fn ask<T>(file: HANDLE, class: FILE_INFO_BY_HANDLE_CLASS, info: &mut T) -> io::Result<()> {
    let size = size_of::<T>() as u32;
    // SAFETY: the callers pair each class with its structure, whose size is given.
    unsafe { GetFileInformationByHandleEx(file, class, (&raw mut *info).cast(), size) }
        .map_err(error)
}

fn set<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, info: &T) -> io::Result<()> {
    let size = size_of::<T>() as u32;
    // SAFETY: as in `get`; Windows only reads the structure.
    unsafe { SetFileInformationByHandle(handle(file), class, (&raw const *info).cast(), size) }
        .map_err(error)
}

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// The plain number of a Win32 error, which `std` can classify.
fn error(error: windows::core::Error) -> io::Error {
    let code =
        WIN32_ERROR::from_error(&error).map_or(error.code().0, |win32| win32.0.cast_signed());
    io::Error::from_raw_os_error(code)
}

fn is(error: &io::Error, code: WIN32_ERROR) -> bool {
    error.raw_os_error() == Some(code.0.cast_signed())
}

/// The drive does not know this kind of request.
fn is_unknown(error: &io::Error) -> bool {
    [
        ERROR_INVALID_PARAMETER,
        ERROR_INVALID_FUNCTION,
        ERROR_NOT_SUPPORTED,
        ERROR_CALL_NOT_IMPLEMENTED,
    ]
    .into_iter()
    .any(|code| is(error, code))
}

/// Memory at an address that unbuffered reading accepts.
struct Block {
    memory: Vec<u8>,
    start: usize,
}

impl Block {
    const SIZE: usize = 1 << 20;
    const ALIGNMENT: usize = 4096;

    fn new() -> Self {
        let memory = vec![0; Self::SIZE + Self::ALIGNMENT];
        let start = memory.as_ptr().align_offset(Self::ALIGNMENT);
        Self { memory, start }
    }

    /// The next part of a file that should have `left` more bytes; empty at its end. It is as
    /// large as possible, because servers can answer with less than was asked for.
    fn fill(&mut self, file: &mut impl Read, left: u64) -> io::Result<&[u8]> {
        let block = &mut self.memory[self.start..self.start + Self::SIZE];
        let mut length = 0;
        loop {
            let read = file.read(&mut block[length..])?;
            length += read;
            if read == 0 || length == Self::SIZE || length as u64 >= left {
                return Ok(&block[..length]);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::paths::exact;
    use std::fs;
    use std::process::Command;

    /// A new folder, deleted at the end with everything inside.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            // The time as well, because process numbers come back.
            let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
            let name = format!("gf-disk-{name}-{}-{now}", std::process::id());
            let path = exact(&std::env::temp_dir().join(name)).unwrap();
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, contents).unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = WindowsDisk
                .list(&self.0)
                .unwrap()
                .into_iter()
                .map(|(name, _)| name.to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            clear(&self.0);
        }
    }

    /// Unlike the standard library, also deletes read-only items.
    fn clear(folder: &Path) {
        for (name, facts) in WindowsDisk.list(folder).unwrap() {
            let path = folder.join(name);
            if facts.is_folder() {
                clear(&path);
            } else {
                WindowsDisk.remove_file(&path, &facts).unwrap();
            }
        }
        WindowsDisk.remove_folder(folder).unwrap();
    }

    fn go(_: u64) -> Result<()> {
        Ok(())
    }

    fn stream(path: &Path, name: &str) -> PathBuf {
        let mut path = path.as_os_str().to_owned();
        path.push(format!(":{name}"));
        path.into()
    }

    fn junction(link: &Path, target: &Path) {
        let done = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([crate::paths::shown(link), crate::paths::shown(target)])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    const READ_ONLY: u32 = FILE_ATTRIBUTE_READONLY.0;
    const HIDDEN: u32 = FILE_ATTRIBUTE_HIDDEN.0;

    #[test]
    fn a_copy_has_the_contents_date_attributes_and_alternate_data() {
        let folder = Folder::new("copy");
        let from = folder.file("a.txt", "内容");
        fs::write(stream(&from, "Zone.Identifier"), "ZoneId=3").unwrap();
        let file = open(&from, FILE_WRITE_ATTRIBUTES.0 | FILE_READ_ATTRIBUTES.0).unwrap();
        set_basic(&file, 130_000_000_000_000_000, READ_ONLY | HIDDEN).unwrap();
        drop(file);
        let before = WindowsDisk.facts(&from).unwrap();

        let to = folder.0.join("b.txt");
        let mut bytes = 0;
        WindowsDisk
            .copy(&from, &to, &mut |step| {
                bytes += step;
                Ok(())
            })
            .unwrap();
        assert_eq!(bytes, 6);
        WindowsDisk.flush(&[&to]).unwrap();

        let after = WindowsDisk.facts(&to).unwrap();
        assert!(after.same_state(&before));
        assert_eq!(after.modified, 130_000_000_000_000_000);
        // Windows marks every new file for archiving.
        assert_eq!(after.attributes & (READ_ONLY | HIDDEN), READ_ONLY | HIDDEN);
        assert_ne!(after.id.unwrap(), before.id.unwrap());
        assert_eq!(fs::read(&to).unwrap(), "内容".as_bytes());
        let zone = fs::read(stream(&to, "Zone.Identifier")).unwrap();
        assert_eq!(zone, b"ZoneId=3");
    }

    #[test]
    fn a_copy_never_takes_the_place_of_a_file() {
        let folder = Folder::new("taken");
        let (from, to) = (folder.file("a", "new"), folder.file("b", "old"));
        let error = WindowsDisk.copy(&from, &to, &mut go).unwrap_err();
        assert_eq!(error.code, ErrorCode::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"old");
        // Also when the original cannot be read.
        let missing = folder.0.join("missing");
        let error = WindowsDisk.copy(&missing, &to, &mut go).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(fs::read(&to).unwrap(), b"old");
    }

    #[test]
    fn a_cancelled_copy_leaves_nothing() {
        let folder = Folder::new("cancel");
        let from = folder.file("a", vec![7; 64 << 20]);
        let to = folder.0.join("b");
        for calls in [1, 2, 4] {
            let mut left = calls;
            let error = WindowsDisk
                .copy(&from, &to, &mut |_| {
                    left -= 1;
                    if left == 0 {
                        Err(ErrorCode::Cancelled.into())
                    } else {
                        Ok(())
                    }
                })
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled);
            assert_eq!(folder.names(), ["a"], "stopped at report {calls}");
        }
    }

    #[test]
    fn progress_adds_up_to_the_size() {
        let folder = Folder::new("progress");
        let size = 40_000_001;
        let from = folder.file("a", vec![1; size]);
        let to = folder.0.join("b");
        let mut steps = vec![];
        WindowsDisk
            .copy(&from, &to, &mut |step| {
                steps.push(step);
                Ok(())
            })
            .unwrap();
        assert_eq!(steps.iter().sum::<u64>(), size as u64);
        // Fine enough to pause and cancel in between.
        assert!(steps.iter().filter(|step| **step > 0).count() > 1);
    }

    #[test]
    fn renaming_never_replaces_and_can_change_the_letter_case() {
        let folder = Folder::new("rename");
        let (a, b) = (folder.file("a", "1"), folder.file("b", "2"));
        let error = WindowsDisk.rename(&a, &b).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(folder.names(), ["a", "b"]);

        let id = WindowsDisk.facts(&a).unwrap().id;
        assert!(id.is_some());
        WindowsDisk.rename(&a, &folder.0.join("A")).unwrap();
        assert_eq!(folder.names(), ["A", "b"]);
        assert_eq!(WindowsDisk.facts(&folder.0.join("A")).unwrap().id, id);

        let (one, two) = (folder.0.join("one"), folder.0.join("two"));
        WindowsDisk.create_folder(&one, None).unwrap();
        WindowsDisk.create_folder(&two, None).unwrap();
        let taken = WindowsDisk.create_folder(&two, Some(&one)).unwrap_err();
        assert_eq!(taken.kind(), ErrorKind::AlreadyExists);
        let taken = WindowsDisk.rename(&one, &two).unwrap_err();
        assert_eq!(taken.kind(), ErrorKind::AlreadyExists);
    }

    #[test]
    fn replacing_takes_the_place_of_a_read_only_file_but_not_of_a_folder() {
        let folder = Folder::new("replace");
        let (a, b) = (folder.file("a", "new"), folder.file("b", "old"));
        WindowsDisk.set_attributes(&b, READ_ONLY).unwrap();
        WindowsDisk.replace(&a, &b).unwrap();
        assert_eq!(folder.names(), ["b"]);
        assert_eq!(fs::read(&b).unwrap(), b"new");

        let taken = folder.0.join("c");
        WindowsDisk.create_folder(&taken, None).unwrap();
        assert!(WindowsDisk.replace(&b, &taken).is_err());
        assert_eq!(folder.names(), ["b", "c"]);
    }

    #[test]
    fn only_a_file_that_is_unchanged_and_not_being_written_is_deleted() {
        let folder = Folder::new("remove");
        let path = folder.file("a", "1");
        let known = WindowsDisk.facts(&path).unwrap();
        fs::write(&path, "12").unwrap();
        let error = WindowsDisk.remove_file(&path, &known).unwrap_err();
        assert_eq!(error.code, ErrorCode::Changed);

        let known = WindowsDisk.facts(&path).unwrap();
        let writer = OpenOptions::new().append(true).open(&path).unwrap();
        let error = WindowsDisk.remove_file(&path, &known).unwrap_err();
        assert_eq!(error.code, ErrorCode::InUse);
        drop(writer);

        WindowsDisk.set_attributes(&path, READ_ONLY).unwrap();
        WindowsDisk.remove_file(&path, &known).unwrap();
        assert_eq!(folder.names(), [""; 0]);
    }

    #[test]
    fn only_an_empty_folder_is_deleted() {
        let folder = Folder::new("empty");
        let inner = folder.0.join("inner");
        WindowsDisk.create_folder(&inner, None).unwrap();
        let file = inner.join("a");
        fs::write(&file, "").unwrap();
        let error = WindowsDisk.remove_folder(&inner).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::DirectoryNotEmpty);
        assert!(WindowsDisk.remove_folder(&file).is_err());
        let facts = WindowsDisk.facts(&file).unwrap();
        WindowsDisk.remove_file(&file, &facts).unwrap();
        WindowsDisk.set_attributes(&inner, READ_ONLY).unwrap();
        WindowsDisk.remove_folder(&inner).unwrap();
        assert_eq!(folder.names(), [""; 0]);
    }

    #[test]
    fn a_file_that_is_in_use_is_reported() {
        let folder = Folder::new("in-use");
        let from = folder.file("a", "1");
        let _alone = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&from)
            .unwrap();
        // Its facts are known all the same.
        assert_eq!(WindowsDisk.facts(&from).unwrap().size, 1);
        let to = folder.0.join("b");
        let error = WindowsDisk.copy(&from, &to, &mut go).unwrap_err();
        assert_eq!(error.code, ErrorCode::InUse);
        assert_eq!(error.path, Some(crate::paths::shown(&from)));
        assert_eq!(folder.names(), ["a"]);
        let error = WindowsDisk.rename(&from, &to).unwrap_err();
        assert_eq!(ErrorInfo::from_io(&error).code, ErrorCode::InUse);
    }

    #[test]
    fn unusual_names_and_long_paths_work() {
        let folder = Folder::new("names");
        let mut deep = folder.0.clone();
        for _ in 0..5 {
            deep.push("长".repeat(60));
            WindowsDisk.create_folder(&deep, None).unwrap();
        }
        // A lone half of a character pair, which is not valid Unicode.
        let broken = OsString::from_wide(&[0xD800, b'a'.into()]);
        for name in ["a ".into(), "a.".into(), "NUL".into(), broken] {
            let from = deep.join(&name);
            fs::write(&from, "1").unwrap();
            let to = folder.0.join(&name);
            WindowsDisk.copy(&from, &to, &mut go).unwrap();
            WindowsDisk.flush(&[&to]).unwrap();
            assert!(WindowsDisk.same_contents(&from, &to, &mut go).unwrap());
            let facts = WindowsDisk.facts(&to).unwrap();
            let listed = WindowsDisk.list(&folder.0).unwrap();
            assert!(listed.iter().any(|(listed, _)| *listed == name));
            WindowsDisk.remove_file(&to, &facts).unwrap();
            let moved = folder.0.join("moved");
            WindowsDisk.rename(&from, &moved).unwrap();
            // The original has the same size and date, but it is another file.
            let error = WindowsDisk.remove_file(&moved, &facts).unwrap_err();
            assert_eq!(error.code, ErrorCode::Changed);
            let facts = WindowsDisk.facts(&moved).unwrap();
            WindowsDisk.remove_file(&moved, &facts).unwrap();
        }
    }

    #[test]
    fn a_link_is_copied_and_deleted_without_what_it_points_to() {
        let folder = Folder::new("links");
        let target = folder.0.join("target");
        WindowsDisk.create_folder(&target, None).unwrap();
        fs::write(target.join("kept"), "1").unwrap();
        let link = folder.0.join("link");
        junction(&link, &target);
        let facts = WindowsDisk.facts(&link).unwrap();
        assert_eq!(facts.kind, ItemKind::Link { folder: true });

        let copy = folder.0.join("copy");
        WindowsDisk.copy(&link, &copy, &mut go).unwrap();
        assert!(WindowsDisk.facts(&copy).unwrap().same_state(&facts));
        assert_eq!(fs::read(copy.join("kept")).unwrap(), b"1");
        WindowsDisk.flush(&[&copy]).unwrap();

        for link in [&link, &copy] {
            assert!(WindowsDisk.remove_folder(link).is_err());
            let facts = WindowsDisk.facts(link).unwrap();
            WindowsDisk.remove_file(link, &facts).unwrap();
        }
        assert_eq!(folder.names(), ["target"]);
        assert_eq!(fs::read(target.join("kept")).unwrap(), b"1");
    }

    #[test]
    fn contents_are_compared_to_the_end() {
        let folder = Folder::new("compare");
        let mut data = vec![3; (2 << 20) + 5];
        let a = folder.file("a", &data);
        let same = folder.file("same", &data);
        *data.last_mut().unwrap() = 4;
        let last = folder.file("last", &data);
        let longer = folder.file("longer", vec![3; (2 << 20) + 6]);
        let mut bytes = 0;
        let mut compare = |b| {
            WindowsDisk.same_contents(&a, b, &mut |step| {
                bytes += step;
                Ok(())
            })
        };
        assert!(compare(&same).unwrap());
        assert!(!compare(&last).unwrap());
        assert!(!compare(&longer).unwrap());
        assert!(bytes >= (2 << 20) + 5);
    }

    #[test]
    fn a_block_is_filled_also_by_short_answers() {
        struct Slow(Vec<u8>);
        impl Read for Slow {
            fn read(&mut self, block: &mut [u8]) -> io::Result<usize> {
                let length = self.0.len().min(block.len()).min(1000);
                block[..length].copy_from_slice(&self.0[..length]);
                self.0.drain(..length);
                Ok(length)
            }
        }
        let mut file = Slow((0..Block::SIZE + 5000).map(|n| n as u8).collect());
        let all = file.0.clone();
        let mut block = Block::new();
        let first = block.fill(&mut file, all.len() as u64).unwrap();
        assert!(first == &all[..Block::SIZE]);
        let rest = block.fill(&mut file, 5000).unwrap();
        assert!(rest == &all[Block::SIZE..]);
        assert!(block.fill(&mut file, 0).unwrap().is_empty());
        // One that grew meanwhile.
        file.0 = vec![1];
        assert_eq!(block.fill(&mut file, 0).unwrap(), [1]);
    }

    /// Network drives such as WebDAV may not say what they can do.
    #[test]
    fn alternate_data_is_not_given_up_where_nothing_is_known_about_the_drive() {
        let folder = Folder::new("unknown");
        let file = folder.file("a", "1");
        assert!(keeps_streams(None, &file).unwrap());
        // Wine does not list alternate data.
        if std::env::var_os("CI").is_none() {
            return;
        }
        assert!(keeps_streams(None, &folder.0.join("missing")).is_err());
        fs::write(stream(&file, "Zone.Identifier"), "[ZoneTransfer]").unwrap();
        assert!(keeps_streams(None, &file).unwrap());
        fs::write(stream(&file, "note"), "keep").unwrap();
        assert!(!keeps_streams(None, &file).unwrap());
        assert!(WindowsDisk.keeps_all(&file, &file).unwrap());
    }

    #[test]
    fn a_new_folder_takes_over_attributes_streams_and_date() {
        let folder = Folder::new("folder");
        let like = folder.0.join("like");
        WindowsDisk.create_folder(&like, None).unwrap();
        fs::write(stream(&like, "note"), "说明").unwrap();
        let facts = Facts {
            modified: 130_000_000_000_000_000,
            attributes: HIDDEN | READ_ONLY,
            ..WindowsDisk.facts(&like).unwrap()
        };
        WindowsDisk.finish_folder(&like, &facts).unwrap();

        let new = folder.0.join("new");
        WindowsDisk.create_folder(&new, Some(&like)).unwrap();
        fs::write(new.join("a"), "").unwrap();
        let facts = WindowsDisk.facts(&like).unwrap();
        WindowsDisk.finish_folder(&new, &facts).unwrap();
        let found = WindowsDisk.facts(&new).unwrap();
        assert_eq!(found.modified, facts.modified);
        assert_eq!(found.attributes, facts.attributes);
        let note = fs::read(stream(&new, "note")).unwrap();
        assert_eq!(note, "说明".as_bytes());
    }

    /// Copies the same items with File Explorer's own engine and with ours.
    #[test]
    fn explorer_parity() {
        let folder = Folder::new("parity");
        let source = folder.0.join("source");
        WindowsDisk.create_folder(&source, None).unwrap();
        fs::write(stream(&source, "note"), "folder").unwrap();
        let inner = source.join("inner");
        WindowsDisk.create_folder(&inner, None).unwrap();
        for (path, attributes) in [
            (source.join("plain.txt"), 0),
            (source.join("marked.txt"), READ_ONLY | HIDDEN),
            (inner.join("deep.txt"), FILE_ATTRIBUTE_SYSTEM.0),
        ] {
            fs::write(&path, "contents").unwrap();
            fs::write(stream(&path, "Zone.Identifier"), "ZoneId=3").unwrap();
            grant_everyone(&path);
            let old = Facts {
                modified: 131_000_000_000_000_000,
                attributes,
                ..WindowsDisk.facts(&path).unwrap()
            };
            WindowsDisk.finish_folder(&path, &old).unwrap();
        }
        for (path, attributes) in [(&inner, HIDDEN), (&source, 0)] {
            grant_everyone(path);
            let old = Facts {
                modified: 132_000_000_000_000_000,
                attributes,
                ..WindowsDisk.facts(path).unwrap()
            };
            WindowsDisk.finish_folder(path, &old).unwrap();
        }

        let (theirs, ours) = (folder.0.join("theirs"), folder.0.join("ours"));
        for target in [&theirs, &ours] {
            WindowsDisk.create_folder(target, None).unwrap();
        }
        copy_with_explorer(&source, &theirs);
        copy_tree(&source, &ours.join("source"));

        for item in [
            "source",
            r"source\plain.txt",
            r"source\marked.txt",
            r"source\inner",
            r"source\inner\deep.txt",
        ] {
            let of = |root: &Path| {
                let path = root.join(item);
                let facts = WindowsDisk.facts(&path).unwrap();
                // Copied dates are years old, so this tells whether a date is new.
                let new = |date: i64| date > 133_000_000_000_000_000;
                (
                    (facts.size, facts.attributes),
                    (new(facts.created), new(facts.modified)),
                    if new(facts.modified) {
                        0
                    } else {
                        facts.modified
                    },
                    permissions(&path),
                )
            };
            assert_eq!(of(&ours), of(&theirs), "{item}");
            // The original has rights of its own, which neither copy takes along.
            let everyone = |root: &Path| permissions(&root.join(item)).contains(";;;WD)");
            assert!(everyone(&folder.0) && !everyone(&ours), "{item}");
            // File Explorer drops the alternate data of folders. It is kept here, because the
            // original may be deleted after this.
            let expected = match item {
                "source" => ([(":note:$DATA".into(), 6)].into(), vec![]),
                r"source\inner" => (vec![], vec![]),
                _ => {
                    let zone = (":Zone.Identifier:$DATA".into(), 8);
                    let all = vec![("::$DATA".into(), 8), zone];
                    (all.clone(), all)
                }
            };
            let found = [&ours, &theirs].map(|root| all_streams(&root.join(item)));
            assert_eq!(found, <[_; 2]>::from(expected), "{item}");
        }
    }

    /// Rights that a copy would not inherit.
    fn grant_everyone(path: &Path) {
        let done = Command::new("icacls")
            .arg(crate::paths::shown(path))
            .args(["/grant", "*S-1-1-0:(R)"])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    fn copy_tree(from: &Path, to: &Path) {
        let facts = WindowsDisk.facts(from).unwrap();
        if !facts.is_folder() {
            return WindowsDisk.copy(from, to, &mut go).unwrap();
        }
        WindowsDisk.create_folder(to, Some(from)).unwrap();
        for (name, _) in WindowsDisk.list(from).unwrap() {
            copy_tree(&from.join(&name), &to.join(&name));
        }
        let like = Facts {
            modified: 0,
            ..facts
        };
        WindowsDisk.finish_folder(to, &like).unwrap();
    }

    fn copy_with_explorer(from: &Path, to: &Path) {
        use windows::Win32::System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        };
        use windows::Win32::UI::Shell::{
            FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT, FileOperation,
            IFileOperation, IShellItem, SHCreateItemFromParsingName,
        };
        let item = |path: &Path| {
            let path = wide(Path::new(&crate::paths::shown(path)));
            // SAFETY: the text ends with 0 and lives until the call returns.
            unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(path.as_ptr()), None) }
                .unwrap()
        };
        // SAFETY: COM is initialised on this thread before it is used and ends after it.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            {
                let operation: IFileOperation =
                    CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
                operation
                    .SetOperationFlags(
                        FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR,
                    )
                    .unwrap();
                let (from, to) = (item(from), item(to));
                operation
                    .CopyItem(&from, &to, PCWSTR::null(), None)
                    .unwrap();
                operation.PerformOperations().unwrap();
                assert!(!operation.GetAnyOperationsAborted().unwrap().as_bool());
            }
            CoUninitialize();
        }
    }

    /// Names and sizes of the alternate data.
    fn all_streams(path: &Path) -> Vec<(String, i64)> {
        use windows::Win32::Storage::FileSystem::{
            FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
            WIN32_FIND_STREAM_DATA,
        };
        let path = wide(path);
        let mut data = WIN32_FIND_STREAM_DATA::default();
        let mut found = vec![];
        // SAFETY: the text ends with 0, `data` is the structure of this level, and the search
        // is closed after its last use.
        unsafe {
            let to = (&raw mut data).cast();
            let first = FindFirstStreamW(PCWSTR(path.as_ptr()), FindStreamInfoStandard, to, None);
            // A folder without alternate data has no streams at all.
            let Ok(search) = first else { return found };
            loop {
                let name = &data.cStreamName;
                let end = name.iter().position(|unit| *unit == 0).unwrap();
                found.push((String::from_utf16_lossy(&name[..end]), data.StreamSize));
                if FindNextStreamW(search, (&raw mut data).cast()).is_err() {
                    break;
                }
            }
            FindClose(search).unwrap();
        }
        found.sort();
        found
    }

    /// Owner and rights in the text form of Windows.
    pub fn permissions(path: &Path) -> String {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW,
            SDDL_REVISION_1, SE_FILE_OBJECT,
        };
        use windows::Win32::Security::{
            DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        };
        let path = wide(path);
        let parts = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let mut text = windows::core::PWSTR::null();
        // SAFETY: Windows fills both pointers with memory that is freed after its last use.
        unsafe {
            GetNamedSecurityInfoW(
                PCWSTR(path.as_ptr()),
                SE_FILE_OBJECT,
                parts,
                None,
                None,
                None,
                None,
                &mut descriptor,
            )
            .ok()
            .unwrap();
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                parts,
                &mut text,
                None,
            )
            .unwrap();
            let result = text.to_string().unwrap();
            LocalFree(Some(HLOCAL(text.0.cast())));
            LocalFree(Some(HLOCAL(descriptor.0)));
            result
        }
    }
}
