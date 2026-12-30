//! Files for the tests, only in temporary folders of their own.

use gf_runtime::{EventData, Sink, WindowId, WindowTask};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Removed with everything inside at the end of the test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        loop {
            let number = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("gf-{name}-{}-{number}", std::process::id());
            let path = crate::items::tests::temp_dir().join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                // Left behind by a process that was ended and had the same number.
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => panic!("{}: {error}", path.display()),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn file(&self, name: &str, contents: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        path
    }

    /// Its path has more than 260 characters.
    pub fn long_file(&self) -> PathBuf {
        let folder = "很长的文件夹名称".repeat(8);
        self.file(
            &[&folder, &folder, &folder, &folder, "a.txt"].join("\\"),
            b"",
        )
    }
}

/// An application without windows and events.
pub struct NoWindow;

impl Sink for NoWindow {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// Wine runs these tests where Windows is not at hand. It lacks some parts of the shell.
pub fn on_wine() -> bool {
    Path::new("C:\\windows\\system32\\winecfg.exe").exists()
}

/// Whether a test that needs Windows itself goes on. Where it does not, it says so past the
/// harness, which hides what successful tests print. The continuous integration always has it.
pub fn windows_only(what: &str) -> bool {
    if on_wine() {
        use std::io::Write;
        let test = std::thread::current();
        let test = test.name().unwrap_or_default();
        let _ = writeln!(
            std::io::stderr(),
            "NOT TESTED without Windows: {what} ({test})"
        );
    }
    !on_wine()
}

/// A link to a folder, for which nobody needs special rights.
pub fn junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
