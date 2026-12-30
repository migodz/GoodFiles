//! Puts the icon, the manifest and the version into a program for Windows. Build scripts
//! include this file with `#[path]`.
//!
//! It writes a compiled resource file itself, because the resource compiler is part of the
//! Windows SDK, which is not on the path, and not on other systems at all.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const ICON: u16 = 3;
const GROUP_ICON: u16 = 14;
const VERSION: u16 = 16;
const MANIFEST: u16 = 24;

const NEUTRAL: u16 = 0;
const ENGLISH: u16 = 0x0409;
const CHINESE: u16 = 0x0804;

/// Two letters for each byte: UTF-16.
const CODE_PAGE: u16 = 1200;

pub struct Program<'a> {
    /// Name of the file, as the person sees it.
    pub file: &'a str,
    /// What Windows calls it, such as in the Task Manager: in English and in Chinese.
    pub description: [&'a str; 2],
    /// Uses the controls of current versions of Windows.
    pub modern_controls: bool,
}

/// Does nothing for other systems.
pub fn embed(program: &Program) -> io::Result<()> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer");
    let icon = folder.join("icon/goodfiles.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!(
        "cargo:rerun-if-changed={}",
        folder.join("windows/resources.rs").display()
    );
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return Ok(());
    }

    // Every resource file begins with an empty one.
    let mut file = Vec::new();
    add(&mut file, 0, 0, NEUTRAL, &[]);
    add_icon(&mut file, &fs::read(icon)?)?;
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    for (language, description) in [ENGLISH, CHINESE].into_iter().zip(program.description) {
        let version = version_info(language, program.file, description, &version);
        add(&mut file, VERSION, 1, language, &version);
    }
    let manifest = manifest(program.modern_controls);
    add(&mut file, MANIFEST, 1, NEUTRAL, manifest.as_bytes());

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    let compiled = out.join("program.res");
    fs::write(&compiled, file)?;
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // The linker reads it as it is, and must not add a manifest of its own.
        println!("cargo:rustc-link-arg={}", compiled.display());
        println!("cargo:rustc-link-arg=/MANIFEST:NO");
        return Ok(());
    }
    let object = out.join("program.o");
    match to_object(&compiled, &object) {
        Ok(()) => println!("cargo:rustc-link-arg={}", object.display()),
        // Enough for checking the code on a system without these tools.
        Err(error) => println!("cargo:warning=no icon and manifest, windres: {error}"),
    }
    Ok(())
}

fn to_object(compiled: &Path, object: &Path) -> io::Result<()> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let tools = [format!("{arch}-w64-mingw32-windres"), "windres".to_owned()];
    let mut result = Err(io::ErrorKind::NotFound.into());
    for tool in tools {
        let mut args = vec![OsString::from("--input-format=res")];
        args.extend([compiled.into(), object.into()]);
        result = Command::new(tool).args(args).status().and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(status.to_string()))
            }
        });
        if result.is_ok() {
            break;
        }
    }
    result
}

fn add(file: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    const HEADER: u32 = 32;
    const NUMBER: u16 = 0xFFFF;
    const MOVEABLE_PURE: u16 = 0x0030;
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(HEADER.to_le_bytes());
    for word in [NUMBER, kind, NUMBER, name] {
        file.extend(word.to_le_bytes());
    }
    file.extend(0_u32.to_le_bytes());
    let flags = if kind == 0 { 0 } else { MOVEABLE_PURE };
    file.extend(flags.to_le_bytes());
    file.extend(language.to_le_bytes());
    file.extend([0; 8]);
    file.extend(data);
    align(file);
}

/// Every picture becomes a resource, and the list of them another one.
fn add_icon(file: &mut Vec<u8>, icon: &[u8]) -> io::Result<()> {
    const ENTRY: usize = 16;
    let damaged = || io::Error::new(io::ErrorKind::InvalidData, "the icon is damaged");
    let (head, rest) = icon.split_at_checked(6).ok_or_else(damaged)?;
    let count = usize::from(u16::from_le_bytes([head[4], head[5]]));
    let mut group = head.to_vec();
    let entries = rest.get(..count * ENTRY).ok_or_else(damaged)?;
    for (entry, name) in entries.as_chunks::<ENTRY>().0.iter().zip(1_u16..) {
        let number = |at: usize| {
            let bytes = [entry[at], entry[at + 1], entry[at + 2], entry[at + 3]];
            u32::from_le_bytes(bytes) as usize
        };
        let (size, offset) = (number(8), number(12));
        let picture = icon.get(offset..offset + size).ok_or_else(damaged)?;
        add(file, ICON, name, NEUTRAL, picture);
        group.extend(&entry[..12]);
        group.extend(name.to_le_bytes());
    }
    add(file, GROUP_ICON, 1, NEUTRAL, &group);
    Ok(())
}

fn manifest(modern_controls: bool) -> String {
    let controls = if modern_controls {
        r#"<dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>"#
    } else {
        ""
    };
    // The number of Windows 10, which 11 has too.
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
  </windowsSettings></application>
  {controls}
</assembly>
"#
    )
}

/// `VS_VERSIONINFO`.
fn version_info(language: u16, file: &str, description: &str, version: &str) -> Vec<u8> {
    let mut numbers = version
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u16>().unwrap_or_default())
        .chain([0; 4]);
    let [major, minor, patch] = [(); 3].map(|()| numbers.next().unwrap_or_default());
    let mut fixed = Vec::new();
    for word in [
        0xFEEF_04BD,
        0x0001_0000,
        u32::from(major) << 16 | u32::from(minor),
        u32::from(patch) << 16,
        u32::from(major) << 16 | u32::from(minor),
        u32::from(patch) << 16,
        0x3F,
        0,
        // A program for Windows NT.
        0x0004_0004,
        1,
        0,
        0,
        0,
    ] {
        fixed.extend(word.to_le_bytes());
    }
    let texts = [
        ("CompanyName", "GoodFiles"),
        ("FileDescription", description),
        ("FileVersion", version),
        ("InternalName", file),
        ("OriginalFilename", file),
        ("ProductName", "GoodFiles"),
        ("ProductVersion", version),
    ]
    .map(|(name, value)| {
        let letters: Vec<u8> = wide(value).collect();
        block(name, Value::Text(&letters), &[])
    });
    let table = block(
        &format!("{language:04X}{CODE_PAGE:04X}"),
        Value::Text(&[]),
        &texts,
    );
    let strings = block("StringFileInfo", Value::Text(&[]), &[table]);
    let translation = [language.to_le_bytes(), CODE_PAGE.to_le_bytes()].concat();
    let translation = block("Translation", Value::Binary(&translation), &[]);
    let files = block("VarFileInfo", Value::Text(&[]), &[translation]);
    block("VS_VERSION_INFO", Value::Binary(&fixed), &[strings, files])
}

enum Value<'a> {
    Binary(&'a [u8]),
    /// UTF-16, whose length counts letters.
    Text(&'a [u8]),
}

fn block(name: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let (data, length, kind) = match value {
        Value::Binary(data) => (data, data.len(), 0_u16),
        Value::Text(data) => (data, data.len() / 2, 1),
    };
    let mut block = vec![0; 2];
    block.extend((length as u16).to_le_bytes());
    block.extend(kind.to_le_bytes());
    block.extend(wide(name));
    align(&mut block);
    block.extend(data);
    for child in children {
        align(&mut block);
        block.extend(child);
    }
    let length = (block.len() as u16).to_le_bytes();
    block[..2].copy_from_slice(&length);
    block
}

/// With a zero at the end.
fn wide(text: &str) -> impl Iterator<Item = u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)
}

fn align(data: &mut Vec<u8>) {
    data.resize(data.len().next_multiple_of(4), 0);
}
