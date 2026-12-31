use super::Folder;
use crate::{Bundle, Source, write_bundle};
use std::fs;
use std::io::Read;
use std::path::PathBuf;

/// Offset of the entry for the signature in the header of [`program`].
const SIGNATURE: usize = 0x80 + 24 + 112 + 32;
const CHECKSUM: usize = 0x80 + 24 + 64;

/// Just enough of a program for x64.
fn program(length: usize) -> Vec<u8> {
    let mut program = vec![0x90; length];
    program[..2].copy_from_slice(b"MZ");
    program[0x3c..0x40].copy_from_slice(&0x80_u32.to_le_bytes());
    program[0x80..0x84].copy_from_slice(b"PE\0\0");
    program[0x98..0x9a].copy_from_slice(&0x20b_u16.to_le_bytes());
    program[0x98 + 108..0x98 + 112].copy_from_slice(&16_u32.to_le_bytes());
    program[SIGNATURE..SIGNATURE + 8].fill(0);
    program[CHECKSUM..CHECKSUM + 4].copy_from_slice(&[1, 2, 3, 4]);
    program
}

/// What signing does to a file whose length is a multiple of eight.
fn sign(file: &mut Vec<u8>) {
    assert_eq!(file.len() % 8, 0);
    let at = (file.len() as u32).to_le_bytes();
    let signature = b"signature by Windows    ";
    file[SIGNATURE..SIGNATURE + 4].copy_from_slice(&at);
    file[SIGNATURE + 4..SIGNATURE + 8].copy_from_slice(&(signature.len() as u32).to_le_bytes());
    file[CHECKSUM..CHECKSUM + 4].copy_from_slice(&[9; 4]);
    file.extend(signature);
}

fn bundle(program: &[u8], package: &[u8]) -> Vec<u8> {
    let mut bundle = Vec::new();
    write_bundle(program, b"release", &mut &*package, &mut bundle).unwrap();
    bundle
}

struct Stored(Folder);

impl Stored {
    fn new(test: &str) -> Self {
        Self(Folder::new(test, &[]))
    }

    fn open(&self, content: &[u8]) -> std::io::Result<Option<Bundle>> {
        fs::write(self.path(), content).unwrap();
        Bundle::open(&self.path())
    }

    fn path(&self) -> PathBuf {
        self.0.0.root().join("setup.exe")
    }
}

#[test]
fn a_bundle_gives_back_its_parts_with_and_without_signatures() {
    let folder = Stored::new("bundle");
    let mut signed = program(1024);
    sign(&mut signed);
    // The lengths need different padding.
    for (program, package) in [(program(1001), &b"package"[..]), (signed, b"another one")] {
        let mut file = bundle(&program, package);
        // Windows must take the file for one without a signature until it gets its own.
        assert_eq!(file[SIGNATURE..SIGNATURE + 8], [0; 8]);
        for signs in [true, false] {
            let mut opened = folder.open(&file).unwrap().unwrap();
            assert!(opened.program().unwrap() == program);
            assert_eq!(opened.program_size(), program.len() as u64);
            assert_eq!(opened.release().unwrap(), b"release");
            assert_eq!(opened.package_size(), package.len() as u64);
            let mut rest = Vec::new();
            let mut source = opened.read(3, 1).unwrap();
            source.read_to_end(&mut rest).unwrap();
            drop(source);
            assert_eq!(rest, package[3..]);
            assert!(opened.read(package.len() as u64 + 1, 1).is_err());
            if signs {
                sign(&mut file);
            }
        }
    }
}

#[test]
fn a_program_without_a_complete_bundle_has_none() {
    let folder = Stored::new("no-bundle");
    let file = bundle(&program(1000), b"package");
    let none = |content: &[u8]| folder.open(content).unwrap().is_none();
    assert!(none(&program(1000)));
    assert!(none(b"MZ"));
    assert!(none(b""));
    // The download has stopped early, with and without a signature that is missing then.
    assert!(none(&file[..file.len() - 8]));
    let mut signed = file.clone();
    sign(&mut signed);
    assert!(none(&signed[..file.len() - 100]));
    // Lengths that do not fit are not followed.
    let mut wrong = file.clone();
    let program_length = file.len() - 40;
    wrong[program_length] ^= 16;
    assert!(folder.open(&wrong).is_err());
    wrong[program_length..program_length + 8].fill(0xff);
    assert!(folder.open(&wrong).is_err());
}

#[test]
fn only_programs_for_x64_are_bundled() {
    let mut other = program(1000);
    other[0x98] = 0;
    for wrong in [&other[..], b"MZ", b""] {
        assert!(write_bundle(wrong, b"", &mut &b""[..], &mut Vec::new()).is_err());
    }
}
