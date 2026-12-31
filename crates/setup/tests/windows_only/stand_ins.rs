//! What this program does under the names of the installed programs.

use gf_install::{Installation, PROGRAM};
use gf_setup::system::*;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::System::Console::FreeConsole;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, WINDOW_EX_STYLE, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, PWSTR, w};

/// Of the installed programs; written into the folder of the installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behaviour {
    Closes,
    /// Does not close when asked.
    Refuses,
    /// Does not end when it should take back its entries in Windows.
    Hangs,
    /// The copy of the uninstaller cannot move the original.
    CannotMove,
}

/// Names the file where the installed programs write down what starts. Only then do they act as
/// real ones.
pub const LOG: &str = "GF_LOG";
/// In the folder of a version: what its program does.
pub const WHAT: &str = "what";
pub const WORKS: &str = "works";
pub const FAILS: &str = "fails";
/// Works until Windows asks it to close.
pub const STAYS: &str = "stays";

const FILES: [(Behaviour, &str); 3] = [
    (Behaviour::Refuses, "refuses"),
    (Behaviour::Hangs, "hangs"),
    (Behaviour::CannotMove, "cannot-move"),
];

impl Behaviour {
    /// Beside the installation, which has to be empty in the end.
    pub fn write(self, installation: &Installation) {
        for (behaviour, name) in FILES {
            let file = installation.root().parent().unwrap().join(name);
            if self == behaviour {
                fs::write(file, "").unwrap();
            } else {
                let _ = fs::remove_file(file);
            }
        }
    }

    fn is_set(self, folder: &Path) -> bool {
        FILES
            .iter()
            .any(|(behaviour, name)| self == *behaviour && folder.join(name).exists())
    }
}

/// Stand in for the folders of the user.
pub fn shortcuts(folder: &Path) -> Shortcuts {
    Shortcuts {
        start_menu: folder.join("start-menu"),
        desktop: folder.join("desktop"),
        pinned: Some(folder.join("pinned")),
    }
}

/// `None` under its own name.
pub fn run() -> Option<ExitCode> {
    let program = std::env::current_exe().unwrap();
    let name = program.file_name()?.to_str()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if name == PROGRAM
        && let Some(log) = std::env::var_os(LOG)
    {
        return Some(installed(&program, args, log.as_ref()));
    }
    if name == UNINSTALLER {
        return Some(uninstaller(args));
    }
    if name == PROGRAM {
        let version = program.parent()?;
        // The folder of the test: beside the installation, with its versions in it.
        let folder = version.ancestors().nth(3)?;
        if args
            .first()
            .is_some_and(|first| first == REMOVE_INTEGRATION)
        {
            if Behaviour::Hangs.is_set(folder) {
                std::thread::sleep(Duration::from_secs(60));
            }
            let version = version.file_name()?.as_encoded_bytes();
            fs::write(folder.join("integration"), version).unwrap();
            return Some(ExitCode::SUCCESS);
        }
        application(Behaviour::Refuses.is_set(folder));
        return Some(ExitCode::SUCCESS);
    }
    if name.starts_with("goodfiles-") {
        ready();
        std::thread::sleep(Duration::from_secs(60));
        return Some(ExitCode::SUCCESS);
    }
    None
}

/// The launcher in the folder of the installation, and the application in that of a version,
/// which adds a line to the log and then does what its file says.
fn installed(program: &Path, args: Vec<OsString>, log: &Path) -> ExitCode {
    let folder = program.parent().unwrap();
    let Ok(what) = fs::read_to_string(folder.join(WHAT)) else {
        let installation = Installation::current().unwrap();
        let patience = gf_launcher::Patience {
            first_start: Duration::from_secs(30),
            exit: Duration::from_secs(10),
        };
        gf_launcher::start(&installation, args, patience).unwrap();
        return ExitCode::SUCCESS;
    };
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    let version = folder.file_name().unwrap().display();
    let args: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
    log.write_all(format!("{version} {}\n", args.join("|")).as_bytes())
        .unwrap();
    if args
        .first()
        .is_some_and(|first| *first == REMOVE_INTEGRATION)
    {
        return ExitCode::SUCCESS;
    }
    if what == FAILS {
        return ExitCode::FAILURE;
    }
    assert!(gf_install::confirm_start().unwrap());
    if what == STAYS {
        // Windows would close it by pressing Ctrl+C there, which reaches the tests as well.
        // SAFETY: Nothing here uses the console any more.
        unsafe { FreeConsole() }.unwrap();
        application(false);
    }
    ExitCode::SUCCESS
}

fn ready() {
    if let Some(file) = std::env::var_os("GF_READY") {
        fs::write(file, "").unwrap();
    }
}

/// Shows a window, as the application does, and closes it when Windows asks.
fn application(refuses: bool) {
    unsafe extern "system" fn handle<const REFUSES: bool>(
        window: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> LRESULT {
        match message {
            WM_QUERYENDSESSION => return LRESULT((!REFUSES).into()),
            WM_ENDSESSION if w.0 != 0 => {
                // SAFETY: Ends the loop below, on its own thread.
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            WM_CLOSE if REFUSES => return LRESULT(0),
            _ => {}
        }
        // SAFETY: Hands on what Windows has passed.
        unsafe { DefWindowProcW(window, message, w, l) }
    }
    // SAFETY: The class and the texts live until the end of the program.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(if refuses {
                handle::<true>
            } else {
                handle::<false>
            }),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            lpszClassName: w!("gf-setup-test"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("gf-setup test"),
            style,
            0,
            0,
            200,
            100,
            None,
            None,
            None,
            None,
        );
        if window.is_err() {
            // Without a desktop, as on Wine here. It still runs.
            ready();
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        ready();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

/// The part of the real one that has no interface.
fn uninstaller(mut args: Vec<OsString>) -> ExitCode {
    let Some(original) = Original::take(&mut args) else {
        let installation = Installation::current().unwrap();
        let code = run_copy(&installation, args).unwrap();
        return ExitCode::from(code as u8);
    };
    let installation = original.installation();
    let folder = installation.root().parent().unwrap();
    let own = std::env::current_exe().unwrap();
    let args: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
    let own_folder = own.parent().unwrap();
    let line = format!("{}\n{}", args.join("|"), own_folder.display());
    fs::write(folder.join("args"), line).unwrap();
    if Behaviour::CannotMove.is_set(folder) {
        fs::create_dir(own_folder.join("moved.exe")).unwrap();
    }
    // Only some tests put it there.
    let data = UserData::inside(folder, "test-uninstaller/");
    let data = data.folder().exists().then_some(&data);
    let removal = Uninstall {
        installation,
        registration: &Registration::under(&std::env::var("GF_KEY").unwrap()),
        shortcuts: &shortcuts(folder),
        entries: &Entries::under(&format!(r"{}\user", std::env::var("GF_KEY").unwrap())),
        data,
        original: Some(&original),
        integration_time: Duration::from_secs(10),
    }
    .run()
    .unwrap();
    assert!(removal.is_complete, "{removal:?}");
    ExitCode::from(7)
}

pub fn save_credential(name: &str) {
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut secret = *b"test";
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlob: secret.as_mut_ptr(),
        CredentialBlobSize: 4,
        Persist: CRED_PERSIST_SESSION,
        ..Default::default()
    };
    // SAFETY: Everything lives until the call returns.
    unsafe { CredWriteW(&credential, 0) }.unwrap();
}

pub fn has_credential(name: &str) -> bool {
    let mut found = std::ptr::null_mut();
    // SAFETY: The result is freed and not used.
    unsafe {
        let read = CredReadW(&HSTRING::from(name), CRED_TYPE_GENERIC, None, &mut found);
        if read.is_ok() {
            CredFree(found.cast());
        }
        read.is_ok()
    }
}

/// Whether it was there.
pub fn remove_credential(name: &str) -> bool {
    // SAFETY: The name lives until the call returns.
    unsafe { CredDeleteW(&HSTRING::from(name), CRED_TYPE_GENERIC, None) }.is_ok()
}
