//! Starts applications the way File Explorer does.

use crate::items::{self, extension, units};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{Context, NativeWindow, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_NO_ASSOCIATION, HWND, MAX_PATH};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{
    SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

/// The window that asked, as owner of what Windows shows. Work without a window has none.
pub fn owner(context: &Context) -> NativeWindow {
    context.on_window_thread(|window| window).unwrap_or(0)
}

pub fn handle(owner: NativeWindow) -> HWND {
    HWND(owner as *mut std::ffi::c_void)
}

/// Files that run or lead somewhere; no application opens them.
pub fn starts_by_itself(extension: &str) -> bool {
    const LIST: [&str; 9] = [
        "exe",
        "com",
        "bat",
        "cmd",
        "scr",
        "lnk",
        "url",
        "msi",
        "appref-ms",
    ];
    LIST.contains(&extension)
}

/// One start of a program, or of what opens a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub owner: NativeWindow,
    pub file: PathBuf,
    /// The default one of the type when empty.
    pub verb: &'static str,
    /// The class that has the verb, when another application may open the type.
    pub class: Option<&'static str>,
    pub arguments: OsString,
    /// Where it starts, when that is not the folder of the file.
    pub folder: Option<PathBuf>,
}

impl Start {
    pub fn new(owner: NativeWindow, file: &Path, verb: &'static str) -> Self {
        Self {
            owner,
            file: file.to_owned(),
            verb,
            class: None,
            arguments: OsString::new(),
            folder: None,
        }
    }

    /// Runs on a thread with an apartment. Windows shows no message of its own when it fails;
    /// questions, such as the one for administrator rights, do appear.
    pub fn run(&self) -> Result<()> {
        // Never as text: Windows adds extensions to that, also when the file exists, and would
        // start `README.cmd` in place of `README`.
        let place = items::Place::of(&self.file)?;
        let verb = HSTRING::from(self.verb);
        let class = HSTRING::from(self.class.unwrap_or_default());
        let arguments = HSTRING::from(self.arguments.as_os_str());
        let folder = match &self.folder {
            Some(folder) if fits(folder) => folder.as_os_str().into(),
            Some(folder) => {
                let error = ErrorInfo::new(ErrorCode::PathTooLong);
                return Err(error.at(folder.to_string_lossy()));
            }
            None => working_folder(&self.file)?.unwrap_or_default(),
        };
        let mut mask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_IDLIST;
        if self.class.is_some() {
            mask |= SEE_MASK_CLASSNAME;
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: mask,
            hwnd: handle(self.owner),
            lpVerb: or_null(&verb),
            lpParameters: or_null(&arguments),
            lpDirectory: or_null(&folder),
            lpIDList: place.0.cast(),
            lpClass: or_null(&class),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        #[cfg(test)]
        let _alone = tests::alone();
        // SAFETY: the structure has its size set; the texts and the place live until the call
        // returns.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|cause| error(&cause, &self.file))
    }
}

/// Applications start in the folder of the file; a shortcut brings its own. Windows starts none
/// in a long path. It would use the folder of this process instead, where a relative path in a
/// program means another file, so programs do not start then.
fn working_folder(file: &Path) -> Result<Option<HSTRING>> {
    let extension = extension(file);
    let folder = file.parent().filter(|_| extension != "lnk");
    let Some(folder) = folder else {
        return Ok(None);
    };
    if fits(folder) {
        return Ok(Some(folder.as_os_str().into()));
    }
    if starts_by_itself(&extension) {
        return Err(ErrorInfo::new(ErrorCode::PathTooLong).at(file.to_string_lossy()));
    }
    Ok(Some(system_folder().as_os_str().into()))
}

/// Whether something can start in the folder.
pub fn fits(folder: &Path) -> bool {
    units(folder.as_os_str()) < MAX_PATH as usize - 2
}

/// Such as `C:\Windows\System32`, from Windows itself: the environment can be changed.
pub fn system_folder() -> PathBuf {
    let mut folder = [0; MAX_PATH as usize];
    // SAFETY: the buffer lives until the call returns. The folder is always shorter.
    unsafe { GetSystemDirectoryW(Some(&mut folder)) };
    items::text(&folder).into()
}

fn or_null(text: &HSTRING) -> PCWSTR {
    if text.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(text.as_ptr())
    }
}

/// `cancelled` when the person said no, `unsupported` when nothing opens the file.
pub fn error(cause: &windows::core::Error, file: &Path) -> ErrorInfo {
    let mut error = items::error_at(cause, file);
    if cause.code() == ERROR_CANCELLED.to_hresult() {
        error.code = ErrorCode::Cancelled;
    } else if cause.code() == ERROR_NO_ASSOCIATION.to_hresult() {
        error.code = ErrorCode::Unsupported;
    }
    error
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{registry, sta};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
    };

    #[test]
    fn applications_start_in_the_folder_of_the_file() {
        let folder = |path: &str| {
            let folder = working_folder(Path::new(path));
            folder.map(|folder| folder.map(|folder| folder.to_string()))
        };
        let in_folder = |name: &str| Ok(Some(name.to_owned()));
        assert_eq!(folder("D:\\工作\\a.txt"), in_folder("D:\\工作"));
        assert_eq!(folder("D:\\工作\\a.lnk"), Ok(None));
        assert_eq!(folder("D:\\"), Ok(None));
        let name = "长".repeat(240);
        assert_eq!(
            folder(&format!("D:\\{name}\\a.exe")),
            in_folder(&format!("D:\\{name}"))
        );
    }

    #[test]
    fn no_program_starts_in_the_folder_of_this_process() {
        let long = format!("D:\\{}", "长".repeat(260));
        let folder = |name: &str| working_folder(&Path::new(&long).join(name));
        let document = folder("a.txt").unwrap().unwrap().to_string();
        assert!(document.to_lowercase().ends_with("system32"), "{document}");
        for name in ["a.exe", "a.CMD", "a.msi"] {
            assert_eq!(folder(name).unwrap_err().code, ErrorCode::PathTooLong);
        }
    }

    #[test]
    fn a_missing_file_is_reported_with_its_path() {
        let path = Path::new("C:\\没有这个文件夹\\a.txt");
        let error = start(path.to_owned()).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path.as_deref(), path.to_str());
    }

    #[test]
    fn a_question_that_was_answered_with_no_is_no_failure() {
        let of = |code: windows::Win32::Foundation::WIN32_ERROR| {
            error(&code.to_hresult().into(), Path::new("a")).code
        };
        assert_eq!(of(ERROR_CANCELLED), ErrorCode::Cancelled);
        assert_eq!(of(ERROR_NO_ASSOCIATION), ErrorCode::Unsupported);
    }

    /// The tests run side by side, and Wine changes the folder of the whole process for a start.
    pub fn alone() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new folder, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                crate::items::tests::temp_dir().join(format!("gf-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// A batch file that leaves `ran.txt` in the folder it starts in.
        fn batch(&self, name: &str) -> PathBuf {
            let file = self.0.join(name);
            std::fs::write(&file, "@echo x> ran.txt\r\n").unwrap();
            file
        }

        fn ran(&self, limit: Duration) -> bool {
            let begin = Instant::now();
            while begin.elapsed() < limit {
                if self.0.join("ran.txt").exists() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // The command processor may still use it.
            let begin = Instant::now();
            while std::fs::remove_dir_all(&self.0).is_err() {
                if begin.elapsed() > Duration::from_secs(5) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn start(file: PathBuf) -> Result<()> {
        sta::run(move || Start::new(0, &file, "").run())
    }

    /// A class of this test, whose command copies the file. Nothing is registered for files
    /// without an extension, for which Windows would ask the person.
    struct Class(HSTRING);

    impl Class {
        const NAME: &str = "GoodFiles.Test.Open";

        fn register() -> Self {
            let key = HSTRING::from(format!("Software\\Classes\\{}", Self::NAME));
            let program = system_folder().join("cmd.exe");
            let command = format!("\"{}\" /D /C copy \"%1\" copied.txt", program.display());
            let command: Vec<_> = command.encode_utf16().chain([0]).collect();
            // SAFETY: the texts live until the call returns, and the size is in bytes.
            let written = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(format!("{key}\\shell\\open\\command")),
                    None,
                    REG_SZ.0,
                    Some(command.as_ptr().cast()),
                    size_of_val(&*command) as u32,
                )
            };
            written.ok().unwrap();
            Self(key)
        }
    }

    impl Drop for Class {
        fn drop(&mut self) {
            // SAFETY: a plain call on the key of this test.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &self.0) };
        }
    }

    /// Windows looks for `README.cmd` when it is asked for a text that ends with `README`.
    #[test]
    fn a_name_without_an_extension_starts_no_program_next_to_it() {
        let folder = Folder::new("beside");
        folder.batch("README.cmd");
        let file = folder.0.join("README");
        let error = start(file.clone()).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        std::fs::write(&file, "x").unwrap();
        let _class = Class::register();
        // Wine does not have the classes of one person.
        let command = format!("{}\\shell\\open\\command", Class::NAME);
        if registry::class_text(&command, "").is_none() {
            return;
        }
        let started = sta::run(move || {
            let class = Some(Class::NAME);
            let start = Start::new(0, &file, "open");
            Start { class, ..start }.run()
        });
        assert_eq!(started, Ok(()));
        let begin = Instant::now();
        while std::fs::read(folder.0.join("copied.txt")).unwrap_or_default() != b"x" {
            assert!(begin.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!folder.ran(Duration::from_secs(1)));
    }

    /// 100 of these characters are far from the limit of Windows, though they take 300 bytes.
    #[test]
    fn a_program_starts_in_its_folder_also_with_a_chinese_name() {
        let name = "长".repeat(50);
        let outer = Folder::new(&name);
        let folder = Folder(outer.0.join(name));
        std::fs::create_dir(&folder.0).unwrap();
        assert_eq!(start(folder.batch("a.cmd")), Ok(()));
        assert!(folder.ran(Duration::from_secs(20)));
    }
}
