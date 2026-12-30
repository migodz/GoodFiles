//! Which applications have a file open, as Windows Update and installers find out.

use gf_contracts::ops::BlockingApp;
use std::path::{Path, PathBuf};

/// Files that are looked at inside of folders. More would take noticeable time, and a folder
/// that is in use usually shows with the first files.
const LIMIT: usize = 1000;

/// Empty when Windows cannot tell, for example for files that another computer has open.
pub fn find(paths: &[PathBuf]) -> Vec<BlockingApp> {
    let mut files = vec![];
    for path in paths {
        collect(path, &mut files);
    }
    let mut apps = if files.is_empty() {
        vec![]
    } else {
        ask(&files)
    };
    apps.retain(|app| app.process_id != std::process::id());
    apps.sort_by(|a, b| (&a.name, a.process_id).cmp(&(&b.name, b.process_id)));
    apps.dedup_by_key(|app| app.process_id);
    apps
}

/// Windows answers for files only.
fn collect(path: &Path, files: &mut Vec<PathBuf>) {
    let mut open = vec![path.to_owned()];
    while let Some(path) = open.pop() {
        if files.len() >= LIMIT {
            return;
        }
        // Does not follow links: what they lead to is not part of the folder.
        match std::fs::symlink_metadata(&path) {
            Ok(facts) if facts.is_dir() => {
                let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
                open.extend(inside.take(LIMIT).map(|entry| entry.path()));
            }
            Ok(facts) if facts.is_file() => files.push(path),
            _ => {}
        }
    }
}

#[cfg(not(windows))]
fn ask(_files: &[PathBuf]) -> Vec<BlockingApp> {
    vec![]
}

#[cfg(windows)]
fn ask(files: &[PathBuf]) -> Vec<BlockingApp> {
    use crate::com::wide;
    use windows::Win32::Foundation::{ERROR_MORE_DATA, NO_ERROR};
    use windows::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    };
    use windows::core::{PCWSTR, PWSTR};

    struct Session(u32);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: The session was started and is ended once.
            let _ = unsafe { RmEndSession(self.0) };
        }
    }

    let mut handle = 0;
    let mut key = [0; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: `key` has the length that Windows documents.
    let started = unsafe { RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr())) };
    if started != NO_ERROR {
        return vec![];
    }
    let session = Session(handle);
    let names: Vec<Vec<u16>> = files
        .iter()
        .map(|file| wide(&crate::paths::shown(file)))
        .collect();
    let names: Vec<PCWSTR> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
    // SAFETY: The names end with a zero and outlive the call.
    if unsafe { RmRegisterResources(session.0, Some(&names), None, None) } != NO_ERROR {
        return vec![];
    }
    let mut apps: Vec<RM_PROCESS_INFO> = vec![];
    // Applications can start between two calls; do not chase them for ever.
    for _ in 0..5 {
        let (mut needed, mut count, mut reasons) = (0, apps.len() as u32, 0);
        let buffer = (count > 0).then_some(apps.as_mut_ptr());
        // SAFETY: `count` is the length of the buffer.
        let result = unsafe { RmGetList(session.0, &mut needed, &mut count, buffer, &mut reasons) };
        if result == NO_ERROR {
            apps.truncate(count as usize);
            return apps.iter().map(app).collect();
        }
        if result != ERROR_MORE_DATA {
            break;
        }
        apps = vec![RM_PROCESS_INFO::default(); needed as usize + 4];
    }
    vec![]
}

#[cfg(windows)]
fn app(info: &windows::Win32::System::RestartManager::RM_PROCESS_INFO) -> BlockingApp {
    let name = &info.strAppName;
    let end = name.iter().position(|unit| *unit == 0);
    BlockingApp {
        name: String::from_utf16_lossy(&name[..end.unwrap_or(name.len())]),
        process_id: info.Process.dwProcessId,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_searched_up_to_the_limit() {
        let folder = std::env::temp_dir().join(format!("gf-ops-blockers-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("a/b")).unwrap();
        for name in ["1", "a/2", "a/b/3"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let mut files = vec![];
        collect(&folder, &mut files);
        assert_eq!(files.len(), 3);
        let mut full = vec![PathBuf::new(); LIMIT];
        collect(&folder, &mut full);
        assert_eq!(full.len(), LIMIT);
        assert!(find(&[folder.join("gone")]).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_application_that_has_a_file_open_is_named() {
        use std::process::{Command, Stdio};
        let folder = std::env::temp_dir().join(format!("gf-ops-in-use-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("报告.txt");
        std::fs::write(&file, "").unwrap();
        // Our own use of the file does not count.
        let own = std::fs::File::open(&file).unwrap();
        assert!(find(std::slice::from_ref(&file)).is_empty());
        // `cmd` keeps the output file open until its input ends.
        let mut other = Command::new("cmd")
            .args(["/d", "/c", "set /p gf= > 报告.txt"])
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut found = vec![];
        for _ in 0..100 {
            found = find(std::slice::from_ref(&folder));
            if !found.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        drop(other.stdin.take());
        let _ = other.wait();
        drop(own);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].process_id, other.id());
        assert!(!found[0].name.is_empty());
    }
}
