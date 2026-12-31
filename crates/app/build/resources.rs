//! Writes the resources of a Windows program, for the linker to add. Build scripts of other
//! programs can use this file too. The formats are described at
//! <https://learn.microsoft.com/windows/win32/menurc/resourceheader> and next to it.

use std::path::{Path, PathBuf};
use std::process::Command;

const ICON: u16 = 3;
const ICON_GROUP: u16 = 14;
const VERSION: u16 = 16;
const MANIFEST: u16 = 24;

/// The first one of its kind: the icon of the program, its version and its manifest.
const FIRST: u16 = 1;
/// For what is the same in every language.
const ENGLISH: u16 = 0x0409;
/// Text is UTF-16.
const UNICODE: u16 = 1200;

/// What the properties of the program say in one language.
pub struct Text {
    pub language: u16,
    pub description: &'static str,
    pub comments: &'static str,
    pub copyright: &'static str,
}

/// The content of a `.res` file.
pub struct Resources(Vec<u8>);

impl Default for Resources {
    fn default() -> Self {
        let mut empty = Self(Vec::new());
        // Every file begins with an empty resource.
        empty.add(0, 0, 0, &[]);
        empty
    }
}

impl Resources {
    fn add(&mut self, kind: u16, id: u16, language: u16, data: &[u8]) {
        let out = &mut self.0;
        put32(out, data.len() as u32);
        put32(out, 32); // Size of this header.
        for number in [0xFFFF, kind, 0xFFFF, id] {
            put16(out, number);
        }
        put32(out, 0);
        put16(out, 0);
        put16(out, language);
        put32(out, 0);
        put32(out, 0);
        out.extend_from_slice(data);
        align(out);
    }

    /// `file` is the content of an `.ico` file.
    pub fn icon(&mut self, file: &[u8]) {
        let number = |at: usize, length: usize| {
            let bytes = &file[at..at + length];
            bytes
                .iter()
                .rev()
                .fold(0, |all, byte| all << 8 | usize::from(*byte))
        };
        let count = number(4, 2);
        let mut group = file[..6].to_vec();
        for index in 0..count {
            let entry = 6 + 16 * index;
            let (length, offset) = (number(entry + 8, 4), number(entry + 12, 4));
            let id = index as u16 + 1;
            self.add(ICON, id, ENGLISH, &file[offset..offset + length]);
            // The entry of the file, but with the number of the picture instead of its place.
            group.extend_from_slice(&file[entry..entry + 12]);
            put16(&mut group, id);
        }
        self.add(ICON_GROUP, FIRST, ENGLISH, &group);
    }

    pub fn manifest(&mut self, text: &str) {
        self.add(MANIFEST, FIRST, ENGLISH, text.as_bytes());
    }

    /// `name` is the name of the program without `.exe`.
    pub fn version(&mut self, version: &str, name: &str, texts: &[Text]) {
        let core = version.split(['-', '+']).next().unwrap_or_default();
        let mut numbers = core.split('.').map(|part| part.parse().unwrap_or(0));
        let mut number = || numbers.next().unwrap_or(0_u16);
        let (major, minor, patch) = (number(), number(), number());
        let numbers = [
            u32::from(major) << 16 | u32::from(minor),
            u32::from(patch) << 16,
        ];
        let mut fixed = Vec::new();
        for value in [0xFEEF_04BD, 0x0001_0000] {
            put32(&mut fixed, value);
        }
        // Of the file and of the product.
        for value in numbers.into_iter().chain(numbers) {
            put32(&mut fixed, value);
        }
        // Flags, then: an application for Windows NT, without a date.
        for value in [0x3F, 0, 0x0004_0004, 1, 0, 0, 0] {
            put32(&mut fixed, value);
        }
        for text in texts {
            let strings: Vec<_> = [
                ("Comments", text.comments),
                ("CompanyName", "GoodFiles"),
                ("FileDescription", text.description),
                ("FileVersion", version),
                ("InternalName", name),
                ("LegalCopyright", text.copyright),
                ("OriginalFilename", &format!("{name}.exe")),
                ("ProductName", "GoodFiles"),
                ("ProductVersion", version),
            ]
            .into_iter()
            .map(|(key, value)| {
                let value = wide(value);
                block(key, true, value.len() / 2, &value, &[])
            })
            .collect();
            let language = format!("{:04X}{UNICODE:04X}", text.language);
            let table = block(&language, true, 0, &[], &strings);
            let mut translation = Vec::new();
            put16(&mut translation, text.language);
            put16(&mut translation, UNICODE);
            let translation = block("Translation", false, 4, &translation, &[]);
            let info = block(
                "VS_VERSION_INFO",
                false,
                fixed.len(),
                &fixed,
                &[
                    block("StringFileInfo", true, 0, &[], &[table]),
                    block("VarFileInfo", true, 0, &[], &[translation]),
                ],
            );
            self.add(VERSION, FIRST, text.language, &info);
        }
    }

    /// Adds the resources to the programs of this package, their unit tests included.
    pub fn link(&self) -> std::io::Result<()> {
        let variable = |name| std::env::var(name).unwrap_or_default();
        let folder = PathBuf::from(variable("OUT_DIR"));
        let file = folder.join("resources.res");
        std::fs::write(&file, &self.0)?;
        let linked = if variable("CARGO_CFG_TARGET_ENV") == "msvc" {
            file
        } else {
            let tool = format!("{}-w64-mingw32-windres", variable("CARGO_CFG_TARGET_ARCH"));
            match object(&file, &tool) {
                Ok(object) => object,
                // Checking the code needs no resources, and not every computer has the tool.
                Err(error) => {
                    wait_for(&tool);
                    println!("cargo::warning=The program has no icon or manifest: {error}");
                    return Ok(());
                }
            }
        };
        println!("cargo::rustc-link-arg-bins={}", linked.display());
        Ok(())
    }
}

/// Only the linker of Microsoft reads `.res` files.
fn object(file: &Path, tool: &str) -> Result<PathBuf, String> {
    let object = file.with_extension("o");
    let status = Command::new(tool)
        .args(["-J", "res", "-O", "coff", "-i"])
        .arg(file)
        .arg("-o")
        .arg(&object)
        .status()
        .map_err(|error| format!("{tool}: {error}"))?;
    if status.success() {
        Ok(object)
    } else {
        Err(format!("{tool} failed"))
    }
}

/// Runs the build script again once the tool is there. Cargo does so for a file that is missing
/// too, but then at every build, so it watches the folders where the tool would appear.
fn wait_for(tool: &str) {
    println!("cargo::rerun-if-env-changed=PATH");
    let path = std::env::var_os("PATH").unwrap_or_default();
    for folder in std::env::split_paths(&path).filter(|folder| folder.is_dir()) {
        let file = folder.join(tool);
        let watched = if file.exists() { file } else { folder };
        println!("cargo::rerun-if-changed={}", watched.display());
    }
}

/// One node of the version information. `length` counts characters when the value is text.
fn block(key: &str, text: bool, length: usize, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, 0); // The size follows below.
    put16(&mut out, length as u16);
    put16(&mut out, text.into());
    out.extend_from_slice(&wide(key));
    align(&mut out);
    out.extend_from_slice(value);
    for child in children {
        align(&mut out);
        out.extend_from_slice(child);
    }
    let size = out.len() as u16;
    out[..2].copy_from_slice(&size.to_le_bytes());
    out
}

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}
