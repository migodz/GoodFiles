//! Reaching for drives and shares, which may take long to answer or never do.

/// The drive or the share of a path. When it does not answer, nothing on it does.
pub fn place(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    let end = match path.strip_prefix("\\\\") {
        Some(share) => share.match_indices('\\').nth(1).map(|(at, _)| at + 2),
        None => path.find('\\'),
    };
    path[..end.unwrap_or(path.len())].to_owned()
}

/// Runs `work` on a thread of its own. When none can be started, `work` is dropped.
pub fn start(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    let thread = std::thread::Builder::new().name(name.into());
    let work = move || {
        #[cfg(windows)]
        crate::win::never_ask_for_a_disk();
        work();
    };
    thread.spawn(work).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_a_drive_or_a_share() {
        for (path, expected) in [
            ("C:\\a\\b", "c:"),
            ("c:/", "c:"),
            ("C:", "c:"),
            ("\\\\NAS\\studio\\a", "\\\\nas\\studio"),
            ("//nas/studio", "\\\\nas\\studio"),
            ("\\\\nas\\", "\\\\nas\\"),
            ("/home/a", ""),
        ] {
            assert_eq!(place(path), expected, "{path}");
        }
    }

    /// Otherwise reading an empty card reader opens a dialog of Windows.
    #[cfg(windows)]
    #[test]
    fn a_drive_without_a_disk_opens_no_dialog() {
        use windows::Win32::System::Diagnostics::Debug::{
            GetThreadErrorMode, SEM_FAILCRITICALERRORS,
        };
        let (send, mode) = std::sync::mpsc::channel();
        assert!(start("test", move || {
            // SAFETY: no arguments.
            let _ = send.send(unsafe { GetThreadErrorMode() });
        }));
        assert_ne!(mode.recv().unwrap() & SEM_FAILCRITICALERRORS.0, 0);
    }
}
