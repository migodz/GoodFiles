//! Steps that wait when the user, or somebody else, can make them possible: when the drive is
//! full, or its connection is lost.

use super::stopped;
use crate::control::Control;
use crate::paths::shown;
use gf_contracts::ops::PauseReason;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Why the operation has to wait after this error, if waiting can help. `missing` bytes are
/// still to be written.
fn reason(error: &ErrorInfo, path: &Path, missing: u64) -> Option<PauseReason> {
    // The drive has no medium.
    const NOT_READY: u32 = 0x8007_0015;
    let drive = || shown(path.ancestors().last().unwrap_or(path));
    match error.code {
        ErrorCode::DiskFull => Some(PauseReason::DiskFull {
            path: drive(),
            missing_bytes: missing.max(1) as f64,
        }),
        ErrorCode::Offline if error.os_code == Some(NOT_READY) => {
            Some(PauseReason::DriveRemoved { path: drive() })
        }
        ErrorCode::Offline => Some(PauseReason::ConnectionLost { path: drive() }),
        _ => None,
    }
}

/// Waits until there is more space on the drive.
pub fn halt_for_space(control: &Control, path: &Path, missing: u64) -> Result<()> {
    match reason(&ErrorCode::DiskFull.into(), path, missing) {
        Some(reason) => control.halt(reason),
        None => Ok(()),
    }
}

/// Makes a step again, after waiting, as long as that can help.
pub fn patiently<T>(
    control: &Control,
    path: &Path,
    mut step: impl FnMut() -> Result<T>,
) -> Result<T> {
    loop {
        let error = match step() {
            Ok(done) => return Ok(done),
            Err(error) => error,
        };
        match reason(&error, path, 0) {
            Some(reason) => control.halt(reason)?,
            None => return Err(error),
        }
    }
}

/// Like [`patiently`], for a step of the system. When the operation is cancelled meanwhile, the
/// error is a [`stopped`] one, so [`Control::check`] tells more.
pub fn again<T>(
    control: &Control,
    path: &Path,
    mut step: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    loop {
        match step() {
            Ok(done) => return Ok(done),
            Err(e) => wait(control, path, e, 0)?,
        }
    }
}

/// Returns the error when waiting does not help.
fn wait(control: &Control, path: &Path, error: io::Error, missing: u64) -> io::Result<()> {
    match reason(&ErrorInfo::from_io(&error), path, missing) {
        Some(reason) => control.halt(reason).map_err(|_| stopped()),
        None => Err(error),
    }
}

/// A file that goes on where it was after the drive was full or its connection was lost.
pub struct Steady<'a> {
    file: File,
    path: PathBuf,
    control: &'a Control,
    /// `false` for a caller that has nobody to continue it: errors are errors then.
    patient: bool,
    writes: bool,
    position: u64,
    /// Length and date while it is only read.
    state: Option<(u64, std::time::SystemTime)>,
    /// Bytes that are still to be written here and elsewhere, as far as that is known.
    rest: Arc<AtomicU64>,
}

impl<'a> Steady<'a> {
    /// Opens a file for reading.
    pub fn open(path: &Path, control: &'a Control, patient: bool) -> io::Result<Self> {
        let open = || File::open(path);
        let file = if patient {
            again(control, path, open)?
        } else {
            open()?
        };
        Ok(Self {
            state: state(&file),
            path: path.to_owned(),
            file,
            control,
            patient,
            writes: false,
            position: 0,
            rest: Arc::default(),
        })
    }

    /// Creates a file that does not exist yet, for reading and writing.
    pub fn create(path: &Path, control: &'a Control, rest: Arc<AtomicU64>) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        Ok(Self {
            file: again(control, path, || options.open(path))?,
            path: path.to_owned(),
            control,
            patient: true,
            writes: true,
            position: 0,
            state: None,
            rest,
        })
    }

    /// For what does not have to wait.
    pub fn file(&self) -> &File {
        &self.file
    }

    fn steadily<T>(
        &mut self,
        bytes: u64,
        mut step: impl FnMut(&mut File) -> io::Result<T>,
    ) -> io::Result<T> {
        loop {
            let error = match step(&mut self.file) {
                Ok(done) => return Ok(done),
                Err(e) if self.patient => e,
                Err(e) => return Err(e),
            };
            let missing = bytes.max(self.rest.load(Ordering::Relaxed));
            let offline = ErrorInfo::from_io(&error).code == ErrorCode::Offline;
            wait(self.control, &self.path, error, missing)?;
            if offline {
                self.reopen()?;
            }
        }
    }

    /// What was open before the connection was lost cannot be used any more.
    fn reopen(&mut self) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.read(true).write(self.writes);
        let mut file = again(self.control, &self.path, || options.open(&self.path))?;
        let same = if self.writes {
            // What is not there any more was lost with the connection.
            file.metadata()?.len() >= self.position
        } else {
            state(&file) == self.state
        };
        if !same {
            return Err(io::Error::other("changed"));
        }
        file.seek(SeekFrom::Start(self.position))?;
        self.file = file;
        Ok(())
    }
}

fn state(file: &File) -> Option<(u64, std::time::SystemTime)> {
    let data = file.metadata().ok()?;
    Some((data.len(), data.modified().ok()?))
}

impl Read for Steady<'_> {
    /// Cancelling works even while a decoder reads without returning.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.control.check().map_err(|_| stopped())?;
        let length = self.steadily(0, |file| file.read(buffer))?;
        self.position += length as u64;
        Ok(length)
    }
}

impl Write for Steady<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let length = self.steadily(data.len() as u64, |file| file.write(data))?;
        self.position += length as u64;
        Ok(length)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Steady<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.position = self.steadily(0, |file| file.seek(position))?;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    /// A file with a control, and somebody who ends each pause.
    fn steadily(name: &str, end: fn(&Control), test: impl FnOnce(&Path, &Control)) -> usize {
        let name = format!("gf-steady-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let control = Control::new(Arc::default());
        let pauses = AtomicUsize::new(0);
        let over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    if control.is_paused() {
                        pauses.fetch_add(1, Ordering::Relaxed);
                        end(&control);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            // Lets the other thread end, also when the test fails.
            struct Over<'a>(&'a std::sync::atomic::AtomicBool);
            impl Drop for Over<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Relaxed);
                }
            }
            let _over = Over(&over);
            test(&path, &control);
        });
        let _ = std::fs::remove_file(path);
        pauses.into_inner()
    }

    const TROUBLE: [io::ErrorKind; 3] = [
        io::ErrorKind::StorageFull,
        io::ErrorKind::NetworkDown,
        io::ErrorKind::HostUnreachable,
    ];

    #[test]
    fn a_file_goes_on_where_it_was() {
        for (number, kind) in TROUBLE.into_iter().enumerate() {
            let name = format!("on{number}");
            let pauses = steadily(&name, Control::resume, |path, control| {
                let mut file = Steady::create(path, control, Arc::default()).unwrap();
                file.write_all(b"first ").unwrap();
                let mut failures = 2;
                let written = file.steadily(6, |file| {
                    if failures > 0 {
                        failures -= 1;
                        return Err(kind.into());
                    }
                    file.write(b"second")
                });
                file.position += written.unwrap() as u64;
                file.write_all(b" third").unwrap();
                assert_eq!(std::fs::read(path).unwrap(), b"first second third");

                let mut file = Steady::open(path, control, true).unwrap();
                let mut start = [0; 6];
                file.read_exact(&mut start).unwrap();
                let mut failed = false;
                let mut rest = [0; 12];
                let read = file.steadily(0, |file| {
                    if !failed {
                        failed = true;
                        return Err(kind.into());
                    }
                    file.read(&mut rest)
                });
                assert_eq!((read.unwrap(), &rest), (12, b"second third"));
            });
            assert_eq!(pauses, 3, "{kind:?}");
        }
    }

    #[test]
    fn another_file_is_not_continued() {
        steadily("other", Control::resume, |path, control| {
            std::fs::write(path, "archive").unwrap();
            let mut file = Steady::open(path, control, true).unwrap();
            file.read_exact(&mut [0; 3]).unwrap();
            std::fs::write(path, "another archive").unwrap();
            let mut failed = false;
            let result = file.steadily(0, |file| {
                if !std::mem::replace(&mut failed, true) {
                    return Err(io::ErrorKind::NetworkDown.into());
                }
                file.read(&mut [0; 9])
            });
            assert!(result.is_err());
        });
    }

    #[test]
    fn waiting_ends_when_the_operation_is_cancelled_and_does_not_begin_for_other_errors() {
        let pauses = steadily("cancel", Control::cancel, |path, control| {
            let result = again(control, path, || -> io::Result<()> {
                Err(io::ErrorKind::PermissionDenied.into())
            });
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert!(!control.is_paused());
            let full = || -> Result<()> { Err(ErrorCode::DiskFull.into()) };
            let error = patiently(control, path, full).unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled);
        });
        // It stays paused after it was cancelled.
        assert!(pauses >= 1);
        // Nobody could end the pause.
        let pauses = steadily("impatient", Control::cancel, |path, control| {
            std::fs::write(path, "x").unwrap();
            let mut file = Steady::open(path, control, false).unwrap();
            let lost = || io::Error::from(io::ErrorKind::NetworkDown);
            let result = file.steadily(0, |_| -> io::Result<()> { Err(lost()) });
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NetworkDown);
        });
        assert_eq!(pauses, 0);
    }

    #[test]
    fn the_reason_tells_the_drive_and_what_is_missing() {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        let root = shown(folder.ancestors().last().unwrap());
        let full = reason(&ErrorCode::DiskFull.into(), &folder, 70);
        let expected = PauseReason::DiskFull {
            path: root.clone(),
            missing_bytes: 70.0,
        };
        assert_eq!(full, Some(expected));
        let mut error = ErrorInfo::new(ErrorCode::Offline);
        let lost = PauseReason::ConnectionLost { path: root.clone() };
        assert_eq!(reason(&error, &folder, 0), Some(lost));
        error.os_code = Some(0x8007_0015);
        let gone = PauseReason::DriveRemoved { path: root };
        assert_eq!(reason(&error, &folder, 0), Some(gone));
    }
}
