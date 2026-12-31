//! What the separate process asks about a path before it opens the file.

use crate::pictures::Version;
use crate::source::{PATIENCE, only_in_cloud, wait};
use gf_contracts::{ErrorCode, ErrorInfo};
use std::fs::Metadata;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::mpsc::sync_channel;

/// A file or folder that exists.
pub struct Found {
    pub metadata: Metadata,
    pub version: Version,
    /// Volume and number, by which the system tells files apart whatever their names are.
    identity: Option<(u64, u128)>,
}

impl Found {
    pub fn is_dir(&self) -> bool {
        self.metadata.is_dir()
    }

    /// Stands for the contents, see `Previewed::version`. Another file that took the place of
    /// this one has another, even with the same length and time.
    pub fn stamp(&self) -> String {
        let part = |seed: u8| {
            let mut hasher = DefaultHasher::new();
            let version = (self.version.size, self.version.modified);
            (seed, version, self.identity).hash(&mut hasher);
            hasher.finish()
        };
        format!("{:016x}{:016x}", part(1), part(2))
    }
}

/// Fails with `offline` when the location does not answer, and with `onlyInCloud` for a file
/// that would be downloaded. Asks on a thread of its own, because nothing can interrupt it;
/// meanwhile the process says that it is alive.
pub fn look(path: &Path, alive: &dyn Fn()) -> Result<Found, ErrorInfo> {
    let path = path.to_owned();
    let (send, answer) = sync_channel(1);
    let thread = std::thread::Builder::new().name("look".into());
    let started = thread.spawn(move || {
        // Nobody listens any more when the answer comes too late.
        let _ = send.send(ask(&path));
    });
    started.map_err(|error| ErrorInfo::from_io(&error))?;
    let found = wait(&answer, PATIENCE, alive).and_then(|found| found);
    let found = found.map_err(|error| ErrorInfo::from_io(&error))?;
    match only_in_cloud(&found.metadata) {
        true => Err(ErrorCode::OnlyInCloud.into()),
        false => Ok(found),
    }
}

fn ask(path: &Path) -> io::Result<Found> {
    let metadata = std::fs::metadata(path)?;
    // Some locations bring the contents as soon as a file is opened.
    let is_here = !only_in_cloud(&metadata);
    Ok(Found {
        version: Version::of(&metadata),
        identity: is_here.then(|| identity_of(path, &metadata)).flatten(),
        metadata,
    })
}

/// `None` when the location has no such numbers or does not let the file be opened.
#[cfg(windows)]
fn identity_of(path: &Path, _: &Metadata) -> Option<(u64, u128)> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FileIdInfo,
        GetFileInformationByHandleEx,
    };
    // Reads nothing of the contents, so a file in the cloud stays there, and one that another
    // program has open does not matter. A folder needs the flag.
    let mut options = std::fs::OpenOptions::new();
    options.access_mode(FILE_READ_ATTRIBUTES.0);
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0);
    let file = options.open(path).ok()?;
    let mut about = FILE_ID_INFO::default();
    let size = size_of::<FILE_ID_INFO>() as u32;
    let into = std::ptr::from_mut(&mut about).cast();
    // SAFETY: The buffer is the structure that belongs to the class, and as long as stated;
    // the file is open through the call.
    unsafe { GetFileInformationByHandleEx(HANDLE(file.as_raw_handle()), FileIdInfo, into, size) }
        .ok()?;
    let number = u128::from_le_bytes(about.FileId.Identifier);
    Some((about.VolumeSerialNumber, number))
}

/// Other systems only run the tests.
#[cfg(not(windows))]
fn identity_of(_: &Path, metadata: &Metadata) -> Option<(u64, u128)> {
    use std::os::unix::fs::MetadataExt;
    Some((metadata.dev(), metadata.ino().into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, FileTimes};
    use std::time::{Duration, SystemTime};

    #[test]
    fn another_file_in_the_same_place_has_another_stamp() {
        let folder = std::env::temp_dir().join(format!("gf-location-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, other) = (folder.join("a.txt"), folder.join("b.txt"));
        let write = |path: &Path, contents: &str, seconds| {
            std::fs::write(path, contents).unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
            let file = File::options().write(true).open(path).unwrap();
            file.set_times(FileTimes::new().set_modified(time)).unwrap();
        };
        let stamp = || look(&path, &|| {}).unwrap().stamp();
        write(&path, "one", 5);
        let first = stamp();
        assert_eq!(stamp(), first);
        assert_eq!(first.len(), 32);
        // Longer, then later, then one that was moved here.
        write(&path, "three", 5);
        let longer = stamp();
        write(&path, "three", 6);
        let later = stamp();
        write(&other, "three", 6);
        std::fs::rename(&other, &path).unwrap();
        let mut all = vec![first, longer, later, stamp()];
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 4);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(look(&path, &|| {}).err().unwrap().code, ErrorCode::NotFound);
    }
}
