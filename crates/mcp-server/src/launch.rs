//! Starts the application in the background when the user has turned the MCP server on.

use crate::installation::starter;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{fs, io};

const TURNED_OFF: &str = "The MCP server of GoodFiles is turned off. Ask the user to turn it on in \
    GoodFiles under Settings > MCP server, then try again.";

const NOT_RUNNING: &str = "GoodFiles is not running and could not be started from here. Ask the \
    user to open GoodFiles, then try again.";

/// Does not wait until the application is ready.
pub fn start() -> Result<(), String> {
    // Same folder as `gf_runtime::data_folder`, which is not used here because it would double
    // the size of this program.
    let own = std::env::var_os("GOODFILES_DATA").map(PathBuf::from);
    let special = own.is_some();
    let folder = own.or_else(|| Some(system::local_data()?.join("GoodFiles")));
    if !folder.is_some_and(|folder| turned_on(&folder)) {
        return Err(TURNED_OFF.into());
    }
    // The application would not learn about a special folder and would use that of the user.
    if special {
        return Err(NOT_RUNNING.into());
    }
    std::env::current_exe()
        .and_then(|own| system::launch(&program(&own)?, "--background"))
        .map_err(|error| format!("{NOT_RUNNING} ({error})"))
}

/// Fails when it is not there. Otherwise Windows would show a message about it.
fn program(own: &Path) -> io::Result<PathBuf> {
    let program = starter(own);
    fs::metadata(&program)?;
    Ok(program)
}

fn turned_on(folder: &Path) -> bool {
    fs::read(folder.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .is_some_and(|settings| settings["values"]["mcp.enabled"] == Value::Bool(true))
}

#[cfg(windows)]
mod system {
    use std::io::{self, ErrorKind};
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use windows::Win32::System::Com::{
        CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IDispatch, IServiceProvider,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        CSIDL_DESKTOP, FOLDERID_LocalAppData, IShellBrowser, IShellDispatch2, IShellFolderViewDual,
        IShellWindows, KF_FLAG_DEFAULT, SHGetKnownFolderPath, SID_STopLevelBrowser,
        SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{BSTR, Interface};

    /// The desktop may hang.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Not from the environment, of which MCP applications pass on only a part.
    pub fn local_data() -> Option<PathBuf> {
        // SAFETY: The text ends with a zero, is copied and then freed once.
        unsafe {
            let path = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
            let copy = std::ffi::OsString::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.0.cast()));
            Some(copy.into())
        }
    }

    /// Lets the desktop start the program, as if the user had opened it. A program that is
    /// started from here would end together with the MCP application when that keeps its
    /// programs in a job, in the middle of copying files; and it would inherit the environment,
    /// the open files and possibly the administrator rights of that application.
    pub fn launch(program: &Path, arguments: &str) -> io::Result<()> {
        let file = wide(program);
        let folder = program.parent().map(wide).unwrap_or_default();
        let arguments = arguments.to_owned();
        let (done, result) = channel();
        std::thread::Builder::new().spawn(move || {
            let file = BSTR::from_wide(&file);
            let folder = BSTR::from_wide(&folder);
            let _ = done.send(open_from_desktop(&file, arguments.as_str().into(), folder));
        })?;
        match result.recv_timeout(PATIENCE) {
            Ok(result) => Ok(result?),
            Err(_) => Err(ErrorKind::TimedOut.into()),
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).collect()
    }

    fn open_from_desktop(file: &BSTR, arguments: BSTR, folder: BSTR) -> windows::core::Result<()> {
        // SAFETY: This thread uses COM only here, and `shell` is gone before the end of it.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let result = desktop().and_then(|shell| {
                shell.ShellExecute(
                    file,
                    &arguments.into(),
                    &folder.into(),
                    &VARIANT::default(),
                    &SW_SHOWNORMAL.0.into(),
                )
            });
            CoUninitialize();
            result
        }
    }

    /// The object for scripts that lives in the process of the desktop.
    /// <https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643>
    ///
    /// # Safety
    /// COM must be ready on this thread.
    unsafe fn desktop() -> windows::core::Result<IShellDispatch2> {
        // SAFETY: COM is ready, see above, and all values live through the calls.
        unsafe {
            let windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let place = VARIANT::from(CSIDL_DESKTOP as i32);
            let mut window = 0;
            let desktop = windows.FindWindowSW(
                &place,
                &VARIANT::default(),
                SWC_DESKTOP,
                &mut window,
                SWFO_NEEDDISPATCH,
            )?;
            let browser: IShellBrowser = desktop
                .cast::<IServiceProvider>()?
                .QueryService(&SID_STopLevelBrowser)?;
            let view: IDispatch = browser
                .QueryActiveShellView()?
                .GetItemObject(SVGIO_BACKGROUND)?;
            view.cast::<IShellFolderViewDual>()?.Application()?.cast()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::fs;
        use std::io::Read;
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use std::process::{Command, Stdio};
        use std::time::Instant;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        const MARKER: &str = "GF_TEST_LAUNCH_MARKER";

        #[test]
        fn the_folder_of_the_user_is_found() {
            let expected = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
            assert_eq!(local_data(), expected);
        }

        /// A program that writes the file only after some seconds.
        fn stand_in(marker: &Path) -> io::Result<()> {
            let command = PathBuf::from(std::env::var_os("ComSpec").unwrap());
            let arguments = format!(
                "/c ping -n 6 127.0.0.1 >nul & echo 1 >\"{}\"",
                marker.display()
            );
            launch(&command, &arguments)
        }

        #[test]
        fn the_started_program_outlives_the_job_of_the_application() {
            // The same test in the process that takes the place of `goodfiles-mcp.exe`.
            if let Some(marker) = std::env::var_os(MARKER) {
                io::stdin().read_exact(&mut [0]).unwrap();
                return stand_in(marker.as_ref()).unwrap();
            }
            let marker = std::env::temp_dir().join(format!("gf-launch-{}", std::process::id()));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: The structure lives through the call and its size is given. The job has no
            // other owner.
            let job = unsafe {
                let job = CreateJobObjectW(None, None).unwrap();
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_val(&limits) as u32,
                )
                .unwrap();
                OwnedHandle::from_raw_handle(job.0)
            };
            let name =
                "launch::system::tests::the_started_program_outlives_the_job_of_the_application";
            let mut helper = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(MARKER, &marker)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            // SAFETY: Both handles are open.
            unsafe {
                AssignProcessToJobObject(
                    HANDLE(job.as_raw_handle()),
                    HANDLE(helper.as_raw_handle()),
                )
            }
            .unwrap();
            io::Write::write_all(&mut helper.stdin.take().unwrap(), b"1").unwrap();
            assert!(helper.wait().unwrap().success());
            assert!(!marker.exists());
            drop(job);

            let end = Instant::now() + Duration::from_secs(30);
            while !marker.exists() {
                assert!(Instant::now() < end, "it ended with the job");
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = fs::remove_file(&marker);
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::io;
    use std::path::{Path, PathBuf};

    pub fn local_data() -> Option<PathBuf> {
        None
    }

    pub fn launch(_program: &Path, _arguments: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation::tests::Files;

    #[test]
    fn the_launcher_starts_the_application() {
        let version = "versions/1.2.0/goodfiles-mcp.exe";
        let name = Files::new("name", &[]).app("");
        let name = name.file_name().unwrap().to_str().unwrap();
        let files = Files::new(
            "launch",
            &[name, version, &format!("versions/1.2.0/{name}")],
        );
        assert_eq!(program(&files.path(version)).unwrap(), files.app(""));
        let missing = Files::new("launch-missing", &[version]);
        assert!(program(&missing.path(version)).is_err());
    }

    #[test]
    fn only_a_stored_true_turns_it_on() {
        let folder = std::env::temp_dir().join(format!("gf-mcp-launch-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert!(!turned_on(&folder));
        for (text, expected) in [
            (r#"{"values":{"mcp.enabled":true}}"#, true),
            (r#"{"values":{"mcp.enabled":false}}"#, false),
            (r#"{"values":{"mcp.enabled":"true"}}"#, false),
            (r#"{"values":{}}"#, false),
            ("[]", false),
            ("{", false),
        ] {
            fs::write(folder.join("settings.json"), text).unwrap();
            assert_eq!(turned_on(&folder), expected, "{text}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
