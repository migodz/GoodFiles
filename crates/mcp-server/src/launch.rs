//! Starts the application in the background when the user has turned the MCP server on.

use serde_json::Value;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TURNED_OFF: &str = "The MCP server of GoodFiles is turned off. Ask the user to turn it on in \
    GoodFiles under Settings > MCP server, then try again.";

pub fn program() -> io::Result<PathBuf> {
    let name = if cfg!(windows) {
        "goodfiles.exe"
    } else {
        "goodfiles"
    };
    Ok(std::env::current_exe()?.with_file_name(name))
}

/// Does not wait until the application is ready.
pub fn start() -> Result<(), String> {
    let mut variables = system::variables();
    // Same folder as `gf_runtime::data_folder`, which is not used here because it would double
    // the size of this program.
    let data = std::env::var_os("GOODFILES_DATA");
    let folder = data.clone().map(PathBuf::from).or_else(|| {
        let (_, local) = variables
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("LOCALAPPDATA"))?;
        Some(Path::new(local).join("GoodFiles"))
    });
    if !folder.is_some_and(|folder| turned_on(&folder)) {
        return Err(TURNED_OFF.into());
    }
    variables.extend(data.map(|data| ("GOODFILES_DATA".into(), data)));
    program()
        .and_then(|program| system::launch(|| command(&program, &variables)))
        .map_err(|error| format!("GoodFiles could not be started: {error}"))
}

fn turned_on(folder: &Path) -> bool {
    std::fs::read(folder.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .is_some_and(|settings| settings["values"]["mcp.enabled"] == Value::Bool(true))
}

fn command(program: &Path, variables: &[(OsString, OsString)]) -> Command {
    let mut command = Command::new(program);
    command
        .arg("--background")
        .env_clear()
        .envs(variables.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // The current folder of the MCP application would stay in use.
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    command
}

#[cfg(windows)]
mod system {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };
    use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
    use windows::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, GetCurrentProcess, OpenProcessToken,
    };

    /// Those of a program that the user starts. The MCP application passes on only a part of
    /// them, or additional ones that would change how WebView2 works.
    pub fn variables() -> Vec<(OsString, OsString)> {
        user_variables().unwrap_or_else(|_| std::env::vars_os().collect())
    }

    fn user_variables() -> io::Result<Vec<(OsString, OsString)>> {
        let mut variables = vec![];
        let mut block = std::ptr::null_mut();
        // SAFETY: The token has no other owner. The block is a list of texts that end with a
        // zero, and ends with an empty one; it is freed once, after its last use.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )?;
            let token = OwnedHandle::from_raw_handle(token.0);
            CreateEnvironmentBlock(&mut block, Some(HANDLE(token.as_raw_handle())), false)?;
            let mut next = block.cast::<u16>().cast_const();
            while *next != 0 {
                let length = (0..).take_while(|&n| *next.add(n) != 0).count();
                let text = std::slice::from_raw_parts(next, length);
                // The names of some internal ones begin with the sign.
                if let Some(sign) = text.iter().skip(1).position(|&c| c == u16::from(b'=')) {
                    let (name, value) = text.split_at(sign + 1);
                    variables.push((OsString::from_wide(name), OsString::from_wide(&value[1..])));
                }
                next = next.add(length + 1);
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        Ok(variables)
    }

    pub fn launch(command: impl Fn() -> Command) -> io::Result<()> {
        for name in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // Otherwise the application would inherit them, and the MCP application would never
            // see them end.
            // SAFETY: These handles are open as long as the process.
            unsafe {
                if let Ok(handle) = GetStdHandle(name) {
                    let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
                }
            }
        }
        // MCP applications often end all processes that they have started, together with those
        // that these have started.
        let apart = command()
            .creation_flags(CREATE_BREAKAWAY_FROM_JOB.0)
            .spawn();
        match apart {
            Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) => {
                command().spawn().map(drop)
            }
            result => result.map(drop),
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_variables_of_the_user_are_found() {
            let variables = super::user_variables().unwrap();
            let find = |name: &str| {
                let found = variables
                    .iter()
                    .find(|(other, _)| other.eq_ignore_ascii_case(name));
                found.map(|(_, value)| value.clone())
            };
            assert_eq!(find("LOCALAPPDATA"), std::env::var_os("LOCALAPPDATA"));
            assert!(find("SystemRoot").is_some());
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::ffi::OsString;
    use std::io;
    use std::process::Command;

    pub fn variables() -> Vec<(OsString, OsString)> {
        std::env::vars_os().collect()
    }

    pub fn launch(command: impl Fn() -> Command) -> io::Result<()> {
        command().spawn().map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stored_true_turns_it_on() {
        let folder = std::env::temp_dir().join(format!("gf-mcp-launch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!turned_on(&folder));
        for (text, expected) in [
            (r#"{"values":{"mcp.enabled":true}}"#, true),
            (r#"{"values":{"mcp.enabled":false}}"#, false),
            (r#"{"values":{"mcp.enabled":"true"}}"#, false),
            (r#"{"values":{}}"#, false),
            ("[]", false),
            ("{", false),
        ] {
            std::fs::write(folder.join("settings.json"), text).unwrap();
            assert_eq!(turned_on(&folder), expected, "{text}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
