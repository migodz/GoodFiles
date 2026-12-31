//! Lists a folder with the kind of every link, which `std` does not tell.

use super::process::{Privilege, error, handle};
use crate::disk::since_1970;
use gf_contracts::ops::ProtectedEntry;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::mem::offset_of;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY, FileFullDirectoryInfo, GetFileInformationByHandleEx,
};

/// Folders of other users often do not even let administrators in. File Explorer then changes
/// their permissions for good; reading them as a backup program does leaves them as they are.
pub fn read(folder: &Path) -> io::Result<Vec<ProtectedEntry>> {
    let open = || {
        OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(folder)
    };
    let opened = match open() {
        Err(refused) if refused.kind() == ErrorKind::PermissionDenied => {
            let _allowed = Privilege::enable("SeBackupPrivilege").map_err(|_| refused)?;
            open()
        }
        opened => opened,
    }?;
    if !opened.metadata()?.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    entries(&opened)
}

fn entries(folder: &File) -> io::Result<Vec<ProtectedEntry>> {
    const NAME: usize = offset_of!(FILE_FULL_DIR_INFO, FileName);
    let mut found = vec![];
    // Aligned as Windows asks for.
    let mut buffer = vec![0_u64; 8 << 10];
    let size = size_of_val(&*buffer);
    loop {
        // SAFETY: The buffer is passed with its length.
        let filled = unsafe {
            GetFileInformationByHandleEx(
                handle(folder),
                FileFullDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                size as u32,
            )
        }
        .map_err(error);
        match filled {
            Ok(()) => {}
            Err(end) if end.raw_os_error() == Some(ERROR_NO_MORE_FILES.0.cast_signed()) => {
                return Ok(found);
            }
            Err(error) => return Err(error),
        }
        let mut at = 0;
        loop {
            if at + size_of::<FILE_FULL_DIR_INFO>() > size {
                return Err(ErrorKind::InvalidData.into());
            }
            // SAFETY: The structure lies within the buffer, as was just checked.
            let entry = unsafe {
                let start = buffer.as_ptr().cast::<u8>().add(at);
                start.cast::<FILE_FULL_DIR_INFO>().read_unaligned()
            };
            let units = entry.FileNameLength as usize / 2;
            if at + NAME + units * 2 > size {
                return Err(ErrorKind::InvalidData.into());
            }
            // SAFETY: The name follows the structure and ends within the buffer. Entries begin
            // at multiples of 8, so it is aligned.
            let name = unsafe {
                let start = buffer.as_ptr().cast::<u8>().add(at + NAME);
                std::slice::from_raw_parts(start.cast::<u16>(), units)
            };
            if name != [46] && name != [46, 46] {
                found.push(describe(name, &entry));
            }
            if entry.NextEntryOffset == 0 {
                break;
            }
            at += entry.NextEntryOffset as usize;
        }
    }
}

fn describe(name: &[u16], entry: &FILE_FULL_DIR_INFO) -> ProtectedEntry {
    let has = |attribute: u32| entry.FileAttributes & attribute != 0;
    ProtectedEntry {
        name: name.to_vec(),
        size: (!has(FILE_ATTRIBUTE_DIRECTORY.0)).then_some(entry.EndOfFile as f64),
        modified_ms: since_1970(entry.LastWriteTime),
        created_ms: since_1970(entry.CreationTime),
        attributes: entry.FileAttributes,
        // For links this field has another meaning than its name says.
        reparse_tag: if has(FILE_ATTRIBUTE_REPARSE_POINT.0) {
            entry.EaSize
        } else {
            0
        },
    }
}
