//! Shortcuts, the `.lnk` files of Windows.

use gf_runtime::Result;
use std::path::Path;

/// Contents of a shortcut to `target`, which is an exact path. The caller writes the file, so
/// that it appears complete and never replaces another one.
#[cfg(windows)]
pub fn contents(target: &Path) -> Result<Vec<u8>> {
    use crate::com;
    use windows::Win32::Foundation::E_OUTOFMEMORY;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream, STREAM_SEEK_END,
        STREAM_SEEK_SET,
    };
    use windows::Win32::UI::Shell::{
        IShellLinkW, SHCreateMemStream, SHGetIDListFromObject, ShellLink,
    };
    use windows::core::{Interface, PCWSTR};

    let shown = crate::paths::shown(target);
    let parent = target
        .parent()
        .filter(|_| target.is_file())
        .map(crate::paths::shown);
    let make = move || -> windows::core::Result<Vec<u8>> {
        let item = com::item(&shown)?;
        let path = com::wide(&shown);
        // SAFETY: All texts end with a zero and outlive the calls; the list of identifiers is
        // freed once, after the link made its copy.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            // The identifiers also reach targets whose path is too long for `SetPath`.
            let list = SHGetIDListFromObject(&item)?;
            let set = link.SetIDList(list);
            CoTaskMemFree(Some(list.cast()));
            if set.is_err() {
                link.SetPath(PCWSTR(path.as_ptr()))?;
            }
            if let Some(parent) = parent {
                let parent = com::wide(&parent);
                // Fails when the path is too long; the shortcut works all the same.
                let _ = link.SetWorkingDirectory(PCWSTR(parent.as_ptr()));
            }
            let stream = SHCreateMemStream(None).ok_or(E_OUTOFMEMORY)?;
            link.cast::<IPersistStream>()?.Save(&stream, true)?;
            let mut size = 0;
            stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0; size as usize];
            let mut read = 0;
            stream
                .Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
                .ok()?;
            bytes.truncate(read as usize);
            Ok(bytes)
        }
    };
    let shown = crate::paths::shown(target);
    com::run(move || make().map_err(|e| com::failed(&e).at(shown)))
}

#[cfg(not(windows))]
pub fn contents(_target: &Path) -> Result<Vec<u8>> {
    Err(gf_contracts::ErrorCode::Unsupported.into())
}

/// Creates a shortcut under a name that does not exist yet.
pub fn create(target: &Path, link: &Path) -> Result<()> {
    write_new(link, &contents(target)?)
}

/// Writes a small file under a name that does not exist yet.
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let failed = |e: std::io::Error| crate::paths::failed(&e, path);
    let mut file = std::fs::File::create_new(path).map_err(failed)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.map_err(|error| {
        // Ours: `create_new` succeeded.
        let _ = std::fs::remove_file(path);
        failed(error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_never_replaces_another_one() {
        let path = std::env::temp_dir().join(format!("gf-ops-new-{}", std::process::id()));
        write_new(&path, b"one").unwrap();
        let error = write_new(&path, b"two").unwrap_err();
        assert_eq!(error.code, gf_contracts::ErrorCode::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_shortcut_leads_to_its_target() {
        use crate::com;
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
        use windows::core::{Interface, PCWSTR};

        let folder = std::env::temp_dir().join(format!("gf-ops-link-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let folder = std::fs::canonicalize(&folder).unwrap();
        let target = folder.join("报告.txt");
        std::fs::write(&target, "").unwrap();
        let link = folder.join("报告.lnk");
        create(&target, &link).unwrap();
        let shown = com::wide(&crate::paths::shown(&link));
        let found = com::run(move || {
            // SAFETY: The buffers outlive the calls.
            let read = || unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.cast::<IPersistFile>()?
                    .Load(PCWSTR(shown.as_ptr()), STGM_READ)?;
                let mut path = [0; 260];
                link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
                windows::core::Result::Ok(String::from_utf16_lossy(&path))
            };
            read().map_err(|e| com::failed(&e))
        })
        .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        // The path may use short names of folders above.
        assert!(
            found.trim_end_matches('\0').ends_with("报告.txt"),
            "{found}"
        );
    }
}
