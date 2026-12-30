//! Image files that Windows can show as a drive, and the window for formatting a drive.

use crate::drives::{self, Drive};
use crate::execute::Start;
use crate::items::extension;
use crate::stand::Stand;
use crate::system::System;
use crate::{registry, sta};
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::{NativeWindow, Result};
use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::UI::Shell::{SHFMT_ID_DEFAULT, SHFMT_OPT_NONE, SHFormatDrive};

/// For a disc to be mounted.
const DISC_LIMIT: Duration = Duration::from_secs(15);
/// The same for a disk, after the question for administrator rights was answered.
const DISK_LIMIT: Duration = Duration::from_secs(30);
/// For a mounted image to get its letter. Some never do.
const LETTER_LIMIT: Duration = Duration::from_secs(3);

pub const DISC_IMAGES: [&str; 2] = ["iso", "img"];
pub const DISK_IMAGES: [&str; 2] = ["vhd", "vhdx"];
const DISC_CLASS: &str = "Windows.IsoFile";
const DISK_CLASS: &str = "Windows.VhdFile";

/// What this Windows offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offers {
    pub mount_disc: bool,
    pub mount_disk: bool,
    pub burn: bool,
}

pub fn offers() -> Offers {
    let class_has =
        |class: &str, verb: &str| registry::class_exists(&format!("{class}\\shell\\{verb}"));
    Offers {
        mount_disc: class_has(DISC_CLASS, "mount"),
        mount_disk: class_has(DISK_CLASS, "mount"),
        burn: class_has(DISC_CLASS, "burn"),
    }
}

/// Windows asks for administrator rights for the image of a disk. What is damaged fails before
/// that, and is not taken for a refusal.
pub fn mount(
    system: &impl System,
    owner: NativeWindow,
    path: &Path,
    gone: impl Fn() -> bool,
) -> Result<Option<String>> {
    let disc = DISC_IMAGES.contains(&extension(path).as_str());
    let (class, limit, failure) = if disc {
        (DISC_CLASS, DISC_LIMIT, ErrorCode::Corrupt)
    } else {
        // Windows does not say that the person refused; about anything else it shows a message.
        (DISK_CLASS, DISK_LIMIT, ErrorCode::Cancelled)
    };
    if drives::is_damaged(path) {
        return Err(ErrorInfo::new(ErrorCode::Corrupt).at(path_text(path)));
    }
    system.start(&Start {
        class: Some(class),
        ..Start::new(owner, path, "mount")
    })?;
    let mounted = until_mounted(|| drives::of_image(path), gone, limit, LETTER_LIMIT);
    let letter = mounted.ok_or_else(|| ErrorInfo::new(failure).at(path_text(path)))?;
    Ok(letter.map(|letter| format!("{letter}:\\")))
}

/// Asks for the `state` of an image, as from `drives::of_image`, until it has a letter.
fn until_mounted(
    state: impl Fn() -> Option<Option<char>>,
    gone: impl Fn() -> bool,
    limit: Duration,
    letter_limit: Duration,
) -> Option<Option<char>> {
    let begin = Instant::now();
    let mut mounted: Option<Instant> = None;
    loop {
        let state = state();
        let over = match state {
            Some(Some(_)) => true,
            Some(None) => mounted.get_or_insert_with(Instant::now).elapsed() >= letter_limit,
            None => begin.elapsed() >= limit,
        };
        if over || gone() {
            return state;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn burn(system: &impl System, owner: NativeWindow, path: &Path) -> Result<()> {
    system.start(&Start {
        class: Some(DISC_CLASS),
        ..Start::new(owner, path, "burn")
    })
}

/// Opens the window of Windows, in which the person starts the formatting. It works on this
/// thread until it closes, so it gets one of its own, and an owner of its own: the window that
/// asked stays usable. Call through `unfinished`, which keeps the process.
pub fn format(owner: NativeWindow, path: &Path) -> Result<()> {
    let drive = Drive::of(path).ok_or(ErrorCode::InvalidRequest)?;
    let number = u32::from(drive.letter) - u32::from('A');
    let open = Formatting::begin(&FORMATS);
    std::thread::spawn(move || {
        let _open = open;
        let Ok(_apartment) = sta::Apartment::enter() else {
            return;
        };
        let Ok(stand) = Stand::at(owner) else { return };
        // SAFETY: a plain call. The person has seen its result in the window.
        unsafe { SHFormatDrive(stand.0, number, SHFMT_ID_DEFAULT, SHFMT_OPT_NONE) };
    });
    Ok(())
}

/// Windows for formatting that are open.
struct Formats {
    open: Mutex<usize>,
    closed: Condvar,
}

static FORMATS: Formats = Formats::new();

impl Formats {
    const fn new() -> Self {
        Self {
            open: Mutex::new(0),
            closed: Condvar::new(),
        }
    }

    fn open(&self) -> MutexGuard<'_, usize> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait(&self) {
        drop(self.closed.wait_while(self.open(), |open| *open > 0));
    }
}

struct Formatting(&'static Formats);

impl Formatting {
    fn begin(formats: &'static Formats) -> Self {
        *formats.open() += 1;
        Self(formats)
    }
}

impl Drop for Formatting {
    fn drop(&mut self) {
        *self.0.open() -= 1;
        self.0.closed.notify_all();
    }
}

/// Returns when no window for formatting is open. The process must not end before: the drive
/// would be left without a file system. The application takes care of that, because the end of a
/// module is limited in time; see `crate::watch_unfinished`.
pub fn wait_for_formats() {
    FORMATS.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::tests::{Call, Notes};

    #[test]
    fn an_image_gets_time_to_be_mounted() {
        const LONG: Duration = Duration::from_secs(20);
        const NOW: Duration = Duration::ZERO;
        let stay = || false;
        let asked = std::cell::Cell::new(0);
        let later = || {
            asked.set(asked.get() + 1);
            [None, Some(None), Some(Some('E'))][asked.get() - 1]
        };
        assert_eq!(until_mounted(later, stay, LONG, LONG), Some(Some('E')));
        // Mounted, but Windows gives it no letter.
        assert_eq!(until_mounted(|| Some(None), stay, LONG, NOW), Some(None));
        assert_eq!(until_mounted(|| None, stay, NOW, LONG), None);
        // The window that asked has closed.
        assert_eq!(until_mounted(|| None, || true, LONG, LONG), None);

        let notes = Notes::failing(&[ErrorCode::Cancelled]);
        let refused = mount(&notes, 0, Path::new("a.vhdx"), stay);
        assert_eq!(refused, Err(ErrorCode::Cancelled.into()));
        assert!(matches!(
            &*notes.calls.take(),
            [Call::Start(start)] if start.verb == "mount" && start.class == Some(DISK_CLASS)
        ));
    }

    #[test]
    fn nobody_waits_when_the_window_that_asked_has_closed() {
        let begin = Instant::now();
        let notes = Notes::default();
        let gone = mount(&notes, 0, Path::new("a.vhdx"), || true);
        assert_eq!(gone.unwrap_err().code, ErrorCode::Cancelled);
        assert_eq!(notes.calls.take().len(), 1);
        assert!(begin.elapsed() < LETTER_LIMIT);
    }

    #[test]
    fn the_process_stays_while_a_drive_may_be_formatted() {
        static FORMATS: Formats = Formats::new();
        FORMATS.wait();
        let (first, second) = (Formatting::begin(&FORMATS), Formatting::begin(&FORMATS));
        let end = std::thread::spawn(|| FORMATS.wait());
        drop(first);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!end.is_finished());
        drop(second);
        end.join().unwrap();
    }

    #[test]
    fn images_are_burned_by_windows() {
        let notes = Notes::default();
        assert_eq!(burn(&notes, 0, Path::new("a.iso")), Ok(()));
        assert!(matches!(
            &*notes.calls.take(),
            [Call::Start(start)] if start.verb == "burn" && start.class == Some(DISC_CLASS)
        ));
    }
}
