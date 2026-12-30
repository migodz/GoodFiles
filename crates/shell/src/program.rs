//! Starts programs with the rights of an administrator or of another person.

use crate::execute::{Start, system_folder};
use crate::items::{self, extension};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{NativeWindow, Result};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Shell::{
    IShellLinkDataList, IShellLinkW, SLDF_HAS_DARWINID, SLGP_RAWPATH, ShellLink,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, s, w};

/// What a shortcut starts. Nothing is looked for when it has moved.
#[derive(Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub target: PathBuf,
    arguments: OsString,
    folder: Option<PathBuf>,
}

impl Shortcut {
    /// Needs an apartment. Fails with `unsupported` when it leads to something else than a path.
    pub fn read(file: &Path) -> Result<Self> {
        let (texts, advertised) =
            Self::texts(file).map_err(|cause| items::error_at(&cause, file))?;
        let [mut target, arguments, folder] = texts;
        if advertised {
            target = installed(file).unwrap_or_default();
        }
        if target.is_empty() {
            return Err(ErrorInfo::new(ErrorCode::Unsupported).at(file.to_string_lossy()));
        }
        Ok(Self {
            target: expanded(&target).into(),
            arguments,
            folder: (!folder.is_empty()).then(|| expanded(&folder).into()),
        })
    }

    /// Target, arguments and folder. True when it is a shortcut that Windows Installer has made:
    /// its target is then only a picture.
    fn texts(file: &Path) -> windows::core::Result<([OsString; 3], bool)> {
        // Longer than each of them can be.
        let mut text = vec![0; 1 << 15];
        let taken = |read: windows::core::Result<()>, text: &mut [u16]| {
            let end = text.iter().position(|&unit| unit == 0).unwrap_or(0);
            let found = OsString::from_wide(&text[..end]);
            text.fill(0);
            read.map(|()| found)
        };
        // SAFETY: plain calls on objects of this thread; the texts live until they return.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file = HSTRING::from(file.as_os_str());
            link.cast::<IPersistFile>()?.Load(&file, STGM_READ)?;
            let mut about = WIN32_FIND_DATAW::default();
            let read = link.GetPath(&mut text, &mut about, SLGP_RAWPATH.0 as u32);
            let target = taken(read, &mut text)?;
            let read = link.GetArguments(&mut text);
            let arguments = taken(read, &mut text)?;
            let read = link.GetWorkingDirectory(&mut text);
            let texts = [target, arguments, taken(read, &mut text)?];
            let flags = link.cast::<IShellLinkDataList>()?.GetFlags()?;
            Ok((texts, flags & SLDF_HAS_DARWINID.0 as u32 != 0))
        }
    }
}

/// The program that a shortcut of Windows Installer starts. `None` when it is not on this
/// computer yet: only opening the shortcut installs it.
fn installed(shortcut: &Path) -> Option<OsString> {
    type GetShortcutTarget = unsafe extern "system" fn(PCWSTR, PWSTR, PWSTR, PWSTR) -> u32;
    type GetComponentPath = unsafe extern "system" fn(PCWSTR, PCWSTR, PWSTR, *mut u32) -> i32;
    const LOCAL: i32 = 3;
    const SOURCE: i32 = 4;
    /// Of a product, a feature and a component.
    type Name = [u16; 39];

    let shortcut = HSTRING::from(shortcut.as_os_str());
    let (mut product, mut feature, mut component): (Name, Name, Name) = ([0; 39], [0; 39], [0; 39]);
    let mut path = vec![0; 1 << 15];
    let mut length = path.len() as u32;
    // Loaded here, because the application starts faster without it.
    // SAFETY: the functions have these types, and the library is never unloaded. All buffers
    // live until the calls return and have the sizes that Windows expects.
    unsafe {
        let library = LoadLibraryExW(w!("msi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let target = GetProcAddress(library, s!("MsiGetShortcutTargetW"))?;
        let target: GetShortcutTarget = std::mem::transmute(target);
        let place = GetProcAddress(library, s!("MsiGetComponentPathW"))?;
        let place: GetComponentPath = std::mem::transmute(place);
        let found = target(
            PCWSTR(shortcut.as_ptr()),
            PWSTR(product.as_mut_ptr()),
            PWSTR(feature.as_mut_ptr()),
            PWSTR(component.as_mut_ptr()),
        );
        if found != 0 {
            return None;
        }
        let state = place(
            PCWSTR(product.as_ptr()),
            PCWSTR(component.as_ptr()),
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        if ![LOCAL, SOURCE].contains(&state) {
            return None;
        }
        let path = path.get(..length as usize).map(OsString::from_wide);
        // A component can also be a value of the registry.
        path.filter(|path| Path::new(path).is_absolute())
    }
}

fn expanded(text: &OsStr) -> OsString {
    let text = HSTRING::from(text);
    let mut found = vec![0; 1 << 15];
    // SAFETY: the texts live until the call returns.
    let size = unsafe { ExpandEnvironmentStringsW(&text, Some(&mut found)) } as usize;
    // With the end mark. Zero, or more than there is space for, is a failure.
    match found.get(..size.wrapping_sub(1)) {
        Some(found) => OsString::from_wide(found),
        None => text.to_os_string(),
    }
}

/// The start of a program, or of what a shortcut leads to, with another verb such as `runas`.
pub fn start(owner: NativeWindow, path: &Path, verb: &'static str) -> Result<Start> {
    let shortcut = match extension(path).as_str() {
        "lnk" => Shortcut::read(path)?,
        _ => Shortcut {
            target: path.to_owned(),
            arguments: OsString::new(),
            folder: None,
        },
    };
    let Shortcut {
        target,
        arguments,
        folder,
    } = shortcut;
    if !["bat", "cmd"].contains(&extension(&target).as_str()) {
        return Ok(Start {
            arguments,
            folder,
            ..Start::new(owner, &target, verb)
        });
    }
    // Windows would only say that the command processor is there.
    items::Place::of(&target)?;
    if items::is_long(&target) {
        return Err(ErrorInfo::new(ErrorCode::PathTooLong).at(target.to_string_lossy()));
    }
    let command = batch_command(target.as_os_str(), &arguments)
        .ok_or_else(|| ErrorInfo::new(ErrorCode::Unsupported).at(target.to_string_lossy()))?;
    Ok(Start {
        arguments: command,
        folder: folder.or_else(|| target.parent().map(Path::to_owned)),
        ..Start::new(owner, &system_folder().join("cmd.exe"), verb)
    })
}

/// False for a batch file that `start` refuses.
pub fn can_start(target: &Path) -> bool {
    let batch = ["bat", "cmd"].contains(&extension(target).as_str());
    !batch || !target.to_string_lossy().contains(['%', '"'])
}

/// Windows registers `cmd /C "%1" %*` for batch files. With signs such as `&` or `(` in the
/// name, `cmd` then drops the quotation marks and runs another command, here with more rights.
///
/// `/S` drops exactly the outer pair, and within the inner one all signs stand for themselves
/// except `%`, which may begin the name of a variable and cannot be written in another way:
/// `None` for such a path. `/V:OFF` does the same for `!`, and `/D` leaves out commands that the
/// person has registered for every start of `cmd`.
fn batch_command(file: &OsStr, arguments: &OsStr) -> Option<OsString> {
    if !can_start(Path::new(file)) {
        return None;
    }
    let mut command = OsString::from("/D /V:OFF /S /C \"\"");
    command.push(file);
    command.push("\"");
    if !arguments.is_empty() {
        command.push(" ");
        command.push(arguments);
    }
    command.push("\"");
    Some(command)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::sta;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::Shell::EXP_DARWIN_ID_SIG;

    fn folder(name: &str) -> PathBuf {
        let folder =
            crate::items::tests::temp_dir().join(format!("gf-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_path_of_a_batch_file_stays_one_text() {
        let of = |file: &str, arguments: &str| {
            let command = batch_command(file.as_ref(), arguments.as_ref())?;
            Some(command.into_string().unwrap())
        };
        assert_eq!(
            of("C:\\R&D\\setup (1).cmd", "").as_deref(),
            Some("/D /V:OFF /S /C \"\"C:\\R&D\\setup (1).cmd\"\"")
        );
        assert_eq!(
            of("C:\\a.cmd", "\"b c\" d").as_deref(),
            Some("/D /V:OFF /S /C \"\"C:\\a.cmd\" \"b c\" d\"")
        );
        assert_eq!(of("C:\\%PATH%.cmd", ""), None);
        assert_eq!(of("C:\\100%.cmd", ""), None);
        assert!(of("C:\\a.cmd", "%TEMP%").is_some());
        assert_eq!(of("a\" & calc \".cmd", ""), None);
    }

    /// Without other rights, for which Windows would ask. The command line is the same.
    #[test]
    fn signs_in_a_name_run_no_other_command() {
        let names = ["setup (1)", "a&setup&b", "a^b", "a!b", "a,b;c=d"];
        for (number, name) in names.into_iter().enumerate() {
            // The command processor may still use the folder of the one before.
            let folder = folder(&format!("signs-{number}"));
            let file = folder.join(format!("{name}.cmd"));
            std::fs::write(folder.join("setup.cmd"), "@echo x> bad.txt\r\n").unwrap();
            std::fs::write(&file, "@echo x> ran.txt\r\n").unwrap();
            let sent = file.clone();
            sta::run(move || start(0, &sent, "")?.run()).unwrap();
            let begin = Instant::now();
            while !folder.join("ran.txt").exists() {
                assert!(begin.elapsed() < Duration::from_secs(20), "{name}");
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!folder.join("bad.txt").exists(), "{name}");
            while std::fs::remove_dir_all(&folder).is_err() {
                assert!(begin.elapsed() < Duration::from_secs(30), "{name}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn other_programs_start_as_they_are() {
        let program = Path::new("C:\\Windows\\regedit.exe");
        let expected = Start::new(3, program, "runas");
        assert_eq!(start(3, program, "runas"), Ok(expected));
        let gone = Path::new("C:\\没有这个文件夹\\a.cmd");
        let error = sta::run(|| start(0, gone, "runas")).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    }

    /// A shortcut as Windows Installer makes it, for a product that is not installed. Its
    /// target is a picture with the name of a program.
    pub fn advertised(folder: &Path) -> PathBuf {
        const HAS_ID_OF_INSTALLER: u32 = 1 << 12;
        const UNICODE: u32 = 1 << 7;
        const BLOCK: u32 = 0x314;
        let mut bytes = vec![0x4C, 0, 0, 0, 0x01, 0x14, 0x02, 0, 0, 0, 0, 0];
        bytes.extend([0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        bytes.extend((HAS_ID_OF_INSTALLER | UNICODE).to_le_bytes());
        bytes.resize(0x4C, 0);
        bytes.extend(BLOCK.to_le_bytes());
        bytes.extend(EXP_DARWIN_ID_SIG.to_le_bytes());
        let id = "w_1^VX!!!!!!!!!MKKSkEXCELFiles>tW{~$4Q]c@II=l2xaTO5Z";
        let mut text = id.as_bytes().to_vec();
        text.resize(260, 0);
        text.extend(id.encode_utf16().flat_map(u16::to_le_bytes));
        text.resize(BLOCK as usize - 8, 0);
        bytes.extend(text);
        bytes.extend([0; 4]);
        let link = folder.join("WINWORD.lnk");
        std::fs::write(&link, bytes).unwrap();
        link
    }

    #[test]
    fn a_shortcut_of_windows_installer_does_not_start_its_picture() {
        let folder = folder("advertised");
        let link = advertised(&folder);
        let sent = link.clone();
        let found = sta::run(move || {
            let (_, advertised) = Shortcut::texts(&sent).unwrap();
            Ok((advertised, Shortcut::read(&sent).map(drop)))
        });
        std::fs::remove_dir_all(&folder).unwrap();
        let (advertised, read) = found.unwrap();
        assert!(advertised);
        assert_eq!(read.unwrap_err().code, ErrorCode::Unsupported);
    }

    /// Makes a shortcut, on a thread with an apartment.
    pub fn save_link(file: &Path, target: &Path) {
        // SAFETY: plain calls on objects of this thread.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
            link.SetArguments(&HSTRING::from("/quiet")).unwrap();
            link.SetWorkingDirectory(&HSTRING::from("%SystemRoot%"))
                .unwrap();
            let saved: IPersistFile = link.cast().unwrap();
            saved.Save(&HSTRING::from(file.as_os_str()), true).unwrap();
        }
    }

    #[test]
    fn a_shortcut_is_followed_with_its_arguments() {
        let folder = folder("shortcut");
        let batch = folder.join("a (1).cmd");
        std::fs::write(&batch, "x").unwrap();
        let link = folder.join("a.lnk");
        let (sent, target) = (link.clone(), batch.clone());
        let found = sta::run(move || {
            save_link(&sent, &target);
            Ok((Shortcut::read(&sent)?, start(0, &sent, "runas")?))
        });
        std::fs::remove_dir_all(&folder).unwrap();
        let (shortcut, start) = found.unwrap();
        assert_eq!(shortcut.target, batch);
        assert_eq!(start.file, system_folder().join("cmd.exe"));
        assert_eq!(start.verb, "runas");
        let arguments = start.arguments.into_string().unwrap();
        assert!(arguments.ends_with("a (1).cmd\" /quiet\""), "{arguments}");
        let folder = start.folder.unwrap().to_string_lossy().to_lowercase();
        assert_eq!(folder, "c:\\windows");
    }
}
