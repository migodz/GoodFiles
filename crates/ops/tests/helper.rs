//! The built helper must load nothing from its own folder, which every program of the user can
//! write to while the helper runs with administrator rights.
#![cfg(all(windows, target_env = "msvc"))]
#![allow(clippy::unwrap_used, reason = "a failure ends the test")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};

const HELPER: &str = env!("CARGO_BIN_EXE_goodfiles-elevated");

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("gf-helper-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Puts a file that is no library into a folder for every library that Windows has. Whichever is
/// looked at, the program does not start.
fn plant(folder: &Path) {
    for entry in fs::read_dir(r"C:\Windows\System32").unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap_or_default();
        if name.to_ascii_lowercase().ends_with(".dll") {
            fs::write(folder.join(name), "not a library").unwrap();
        }
    }
    fs::write(folder.join("vcruntime140.dll"), "not a library").unwrap();
}

/// Tells how the program ends, and `None` when it does not start.
fn start(program: &Path) -> Option<i32> {
    let mut command = Command::new(program);
    // Neither the helper nor a test has anything to do with this argument.
    command.arg("nothing-of-this-name");
    command.current_dir(program.parent()?);
    command.output().ok()?.status.code()
}

fn beside_planted(program: &Path, folder: &Path) -> Option<i32> {
    plant(folder);
    let copy = folder.join("program.exe");
    fs::copy(program, &copy).unwrap();
    start(&copy)
}

#[test]
fn libraries_beside_the_helper_are_not_loaded() {
    // Otherwise a failure waits for somebody to close a message. Programs that are started
    // inherit this.
    // SAFETY: Concerns this process only.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let place = Place::new("planted");
    assert_eq!(beside_planted(Path::new(HELPER), &place.0), Some(1));

    // The same files do stop a program without that protection.
    std::hint::black_box(gf_ops::run_helper as fn() -> std::process::ExitCode);
    let other = Place::new("control");
    let own = std::env::current_exe().unwrap();
    assert_ne!(beside_planted(&own, &other.0), Some(0));
}

/// Starts a copy of the program with a manifest beside it that is none. Windows starts no program
/// whose manifest it cannot read.
fn beside_bad_manifest(program: &Path, folder: &Path) -> Option<i32> {
    let copy = folder.join("program.exe");
    fs::copy(program, &copy).unwrap();
    fs::write(folder.join("program.exe.manifest"), "not a manifest").unwrap();
    start(&copy)
}

/// Such a file can name libraries that are taken from its folder before any other place.
#[test]
fn a_manifest_beside_the_helper_is_not_read() {
    // SAFETY: Concerns this process only.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let place = Place::new("manifest");
    assert_eq!(beside_bad_manifest(Path::new(HELPER), &place.0), Some(1));

    // A program without one inside reads it.
    let other = Place::new("manifest-control");
    let own = std::env::current_exe().unwrap();
    assert_eq!(beside_bad_manifest(&own, &other.0), None);
}

/// Windows can take libraries from a folder of this name, too, whatever the program asks for.
#[test]
fn a_local_folder_beside_the_helper_is_not_used() {
    // SAFETY: Concerns this process only.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let place = Place::new("local");
    let copy = place.0.join("program.exe");
    fs::copy(HELPER, &copy).unwrap();
    let local = place.0.join("program.exe.local");
    fs::create_dir(&local).unwrap();
    plant(&local);
    assert_eq!(start(&copy), Some(1));
}

#[test]
fn the_helper_says_so_itself_and_needs_no_runtime_library() {
    let program = Program(fs::read(HELPER).unwrap());
    // `LOAD_LIBRARY_SEARCH_SYSTEM32`.
    assert_eq!(program.dependent_load_flags(), 0x800);
    let imports = program.imports();
    assert!(
        imports.iter().any(|name| name == "kernel32.dll"),
        "{imports:?}"
    );
    let runtime = |name: &&String| name.starts_with("vcruntime") || name.starts_with("msvc");
    assert_eq!(imports.iter().find(runtime), None);
    assert!(program.has_manifest());
}

/// The parts of a 64-bit program file that matter here.
struct Program(Vec<u8>);

impl Program {
    fn number(&self, at: usize, bytes: usize) -> usize {
        let digits = self.0[at..at + bytes].iter().rev();
        digits.fold(0, |number, byte| number << 8 | usize::from(*byte))
    }

    fn header(&self) -> usize {
        self.number(0x3C, 4)
    }

    /// Where in the file something is that is at `address` in memory.
    fn place(&self, address: usize) -> usize {
        let header = self.header();
        let sections = self.number(header + 6, 2);
        let first = header + 24 + self.number(header + 20, 2);
        (0..sections)
            .map(|index| first + index * 40)
            .find_map(|section| {
                let offset = address.checked_sub(self.number(section + 12, 4))?;
                (offset < self.number(section + 16, 4))
                    .then(|| self.number(section + 20, 4) + offset)
            })
            .unwrap()
    }

    fn directory(&self, index: usize) -> usize {
        let optional = self.header() + 24;
        assert_eq!(self.number(optional, 2), 0x20B);
        self.place(self.number(optional + 112 + index * 8, 4))
    }

    fn dependent_load_flags(&self) -> usize {
        self.number(self.directory(10) + 0x4E, 2)
    }

    /// Whether there is a manifest among the resources, so that none beside the program counts.
    fn has_manifest(&self) -> bool {
        /// `RT_MANIFEST`.
        const MANIFEST: usize = 24;
        let entry = self.header() + 24 + 112 + 2 * 8;
        if self.number(entry, 4) == 0 {
            return false;
        }
        let table = self.directory(2);
        // Kinds with a name come first, then those with a number.
        let kinds = self.number(table + 12, 2) + self.number(table + 14, 2);
        (0..kinds).any(|index| self.number(table + 16 + index * 8, 4) == MANIFEST)
    }

    fn imports(&self) -> Vec<String> {
        let table = self.directory(1);
        (0..)
            .map(|index| self.number(table + index * 20 + 12, 4))
            .take_while(|name| *name != 0)
            .map(|name| {
                let text = &self.0[self.place(name)..];
                let end = text.iter().position(|byte| *byte == 0).unwrap();
                String::from_utf8_lossy(&text[..end]).to_ascii_lowercase()
            })
            .collect()
    }
}
