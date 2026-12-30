//! Other systems only run the tests, but keep the same promises as far as they can.

use super::{Identity, Target};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub fn open_for_replacing(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(path)
}

pub fn open_for_reading(path: &Path) -> io::Result<File> {
    File::open(path)
}

pub fn look(path: &Path) -> io::Result<File> {
    File::open(path)
}

pub fn identity(file: &File) -> Option<Identity> {
    let metadata = file.metadata().ok()?;
    Some((metadata.dev(), metadata.ino().into()))
}

pub fn create_hidden(path: &Path) -> io::Result<File> {
    File::create_new(path)
}

pub fn unhide(_: &Path) -> io::Result<()> {
    Ok(())
}

pub fn exchange(target: Target, new: &Path, _: &Path) -> io::Result<()> {
    std::fs::set_permissions(new, target.metadata.permissions())?;
    std::fs::rename(new, &target.path)
}

pub fn rename_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::hard_link(from, to)?;
    std::fs::remove_file(from)
}

pub fn flush_folder(path: &Path) {
    if let Some(folder) = path.parent() {
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
    }
}

pub fn fill_with_random(bytes: &mut [u8]) -> io::Result<()> {
    File::open("/dev/urandom")?.read_exact(bytes)
}
