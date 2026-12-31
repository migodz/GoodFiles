//! Preview programs that are installed on this computer, such as those of Office.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Longer than any mark that Windows or a browser writes.
const LONGEST_MARK: u64 = 64 << 10;

/// Whether one may show this file: a program is registered for it, and the file does not come
/// from the internet. Such programs were made for files that can be trusted.
///
/// This process looks itself. The one that reads the file cannot be believed here, because the
/// file may have taken control of it.
pub fn may_show(path: &Path) -> bool {
    shows(path) && !is_from_internet(open_mark(path))
}

/// Browsers and mail programs note in a stream of the file where it comes from.
fn open_mark(path: &Path) -> io::Result<File> {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    File::open(mark)
}

/// Whether the mark says that the file is from the internet, or cannot be understood.
fn is_from_internet(mark: io::Result<impl Read>) -> bool {
    use io::ErrorKind::{InvalidFilename, NotFound, Unsupported};
    let mut contents = vec![];
    let read = mark.and_then(|mark| mark.take(LONGEST_MARK).read_to_end(&mut contents));
    match read {
        Ok(_) => zone_of(&contents).is_none_or(|zone| !TRUSTED.contains(&zone)),
        // Without a mark, or on a drive that has no streams.
        Err(error) => !matches!(error.kind(), NotFound | InvalidFilename | Unsupported),
    }
}

/// This computer, the local network and the sites that the user trusts.
const TRUSTED: std::ops::RangeInclusive<u32> = 0..=2;

fn zone_of(mark: &[u8]) -> Option<u32> {
    let mark = String::from_utf8_lossy(mark);
    let zones = mark.lines().filter_map(|line| {
        let (name, value) = line.split_once('=')?;
        let is_zone = name.trim().eq_ignore_ascii_case("ZoneId");
        is_zone.then(|| value.trim().parse().ok())
    });
    // The least trusted one counts, and one that is not a number counts as such.
    zones.map(|zone| zone.unwrap_or(u32::MAX)).max()
}

/// Whether one is registered for files with this extension.
#[cfg(windows)]
fn shows(path: &Path) -> bool {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW};
    use windows::core::{HSTRING, PWSTR, w};
    /// The class of a preview handler, in braces, with a zero at its end.
    const LENGTH: usize = 64;
    let Some(extension) = path.extension() else {
        return false;
    };
    let mut name = std::ffi::OsString::from(".");
    name.push(extension);
    let name = HSTRING::from(name.as_os_str());
    // The interface of preview handlers.
    let kind = w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
    let mut class = [0; LENGTH];
    let mut length = LENGTH as u32;
    let into = PWSTR(class.as_mut_ptr());
    // SAFETY: The names end with a zero. The answer goes to a buffer of the stated length,
    // which is alive during the call.
    let answer = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_SHELLEXTENSION,
            &name,
            kind,
            Some(into),
            &mut length,
        )
    };
    answer.is_ok()
}

/// Other systems only run the tests.
#[cfg(not(windows))]
fn shows(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_from_the_internet_is_recognised_by_its_mark() {
        for (mark, from_internet) in [
            ("[ZoneTransfer]\r\nZoneId=3\r\n", true),
            (
                "[ZoneTransfer]\r\nZoneId=4\r\nHostUrl=about:internet\r\n",
                true,
            ),
            ("[ZoneTransfer]\nzoneid = 3", true),
            ("[ZoneTransfer]\r\nZoneId=0\r\n", false),
            ("[ZoneTransfer]\r\nZoneId=1\r\n", false),
            ("[ZoneTransfer]\r\nZoneId=2\r\n", false),
            // The least trusted one counts, and so does what makes no sense.
            ("ZoneId=0\r\nZoneId=3", true),
            ("ZoneId=0\r\nZoneId=x", true),
            ("ZoneId=-1", true),
            ("[ZoneTransfer]", true),
            ("", true),
        ] {
            assert_eq!(
                is_from_internet(Ok(mark.as_bytes())),
                from_internet,
                "{mark}"
            );
        }
        for (kind, from_internet) in [
            (io::ErrorKind::NotFound, false),
            (io::ErrorKind::InvalidFilename, false),
            (io::ErrorKind::PermissionDenied, true),
            (io::ErrorKind::TimedOut, true),
        ] {
            let mark: io::Result<&[u8]> = Err(kind.into());
            assert_eq!(is_from_internet(mark), from_internet, "{kind}");
        }
    }

    #[test]
    fn the_mark_is_read_from_the_file() {
        let path = std::env::temp_dir().join(format!("gf-mark-{}.rtf", std::process::id()));
        std::fs::write(&path, "{\\rtf1 }").unwrap();
        assert!(!is_from_internet(open_mark(&path)));
        // On Windows a stream of the file, elsewhere a file beside it.
        let mut mark = path.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        std::fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(is_from_internet(open_mark(&path)));
        assert!(!may_show(&path));
        let _ = std::fs::remove_file(&mark);
        std::fs::remove_file(&path).unwrap();
    }
}
