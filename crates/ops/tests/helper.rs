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

/// Puts a file that is no library beside a copy of the program for every library that Windows
/// has. Whichever is looked at, the program does not start.
fn beside_planted(program: &Path, folder: &Path) -> Option<i32> {
    for entry in fs::read_dir(r"C:\Windows\System32").unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap_or_default();
        if name.to_ascii_lowercase().ends_with(".dll") {
            fs::write(folder.join(name), "not a library").unwrap();
        }
    }
    fs::write(folder.join("vcruntime140.dll"), "not a library").unwrap();
    let copy = folder.join("program.exe");
    fs::copy(program, &copy).unwrap();
    let mut command = Command::new(copy);
    // Neither the helper nor a test has anything to do with this argument.
    command.arg("nothing-of-this-name").current_dir(folder);
    command.output().ok()?.status.code()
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
