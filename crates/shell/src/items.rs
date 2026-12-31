//! From the items of a request to the objects of Windows.

use crate::native::only_online;
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef, path_text};
use gf_runtime::{Context, Result};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HWND, MAX_PATH};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILCombine, IShellFolder, IShellItem, IShellItemArray, SHBindToObject,
    SHCreateItemFromIDList, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};
use windows::core::{HSTRING, PWSTR};

/// Paths of the items, in their order. Fails with `notFound` when one is gone from its listing
/// and with `invalidRequest` when there is none.
pub fn paths(context: &Context, items: &[ItemRef]) -> Result<Vec<PathBuf>> {
    if items.is_empty() {
        return Err(ErrorCode::InvalidRequest.into());
    }
    items.iter().map(|item| context.path_of(item)).collect()
}

pub fn error(error: &windows::core::Error) -> ErrorInfo {
    ErrorInfo::from_io(&std::io::Error::from_raw_os_error(error.code().0))
}

/// The same with the path that the failure is about. The shell also says "not found" about a
/// path that is too long for it.
pub fn error_at(cause: &windows::core::Error, path: &Path) -> ErrorInfo {
    let mut error = error(cause);
    if is_long(path) && error.code == ErrorCode::NotFound && path.symlink_metadata().is_ok() {
        error.code = ErrorCode::PathTooLong;
    }
    error.at(path_text(path))
}

/// Length for Windows. That of an `OsStr` is another one: three for a Chinese character.
pub fn units(text: &OsStr) -> usize {
    text.encode_wide().count()
}

/// Whether many functions of Windows cannot take the path as text.
pub fn is_long(path: &Path) -> bool {
    units(path.as_os_str()) >= MAX_PATH as usize
}

pub fn shell_item(path: &Path) -> Result<IShellItem> {
    let place = Place::of(path)?;
    // SAFETY: the place lives until the call returns; it copies it.
    unsafe { SHCreateItemFromIDList(place.0) }.map_err(|cause| error_at(&cause, path))
}

/// The items may come from several folders.
pub fn shell_items(paths: &[PathBuf]) -> Result<IShellItemArray> {
    let places = places(paths)?;
    let pointers: Vec<_> = places.iter().map(|place| place.0.cast_const()).collect();
    // SAFETY: the places live until the call returns; it copies them.
    unsafe { SHCreateShellItemArrayFromIDLists(&pointers) }.map_err(|cause| error(&cause))
}

/// What the clipboard and a drag carry, with all formats that File Explorer offers.
pub fn data_object(paths: &[PathBuf]) -> Result<IDataObject> {
    let items = shell_items(paths)?;
    // SAFETY: a plain call.
    unsafe { items.BindToHandler(None, &BHID_DataObject) }.map_err(|cause| error(&cause))
}

/// Place of an item in the tree of the shell, owned.
pub struct Place(pub *mut ITEMIDLIST);

impl Place {
    pub fn of(path: &Path) -> Result<Self> {
        Folders::default().place(path)
    }

    fn parsed(path: &Path) -> Result<Self> {
        let mut list = std::ptr::null_mut();
        // SAFETY: the text and `list` live until the call returns.
        unsafe { SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut list, 0, None) }
            .map_err(|cause| error_at(&cause, path))?;
        Ok(Self(list))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: allocated by the shell for the caller, freed once.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}

/// The places of all paths. A folder that has several of them is looked up once.
pub fn places(paths: &[PathBuf]) -> Result<Vec<Place>> {
    let mut items: HashMap<_, usize> = HashMap::new();
    let parent = |path: &PathBuf| path.parent().map(|parent| parent.as_os_str().to_owned());
    for path in paths {
        *items.entry(parent(path)).or_default() += 1;
    }
    let mut folders = Folders::default();
    let place = |path: &PathBuf| match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) if items.get(&parent(path)).is_some_and(|&items| items > 1) => {
            folders.child(folder, name, path)
        }
        _ => folders.place(path),
    };
    paths.iter().map(place).collect()
}

/// Folders of the shell that are open while places are looked up.
#[derive(Default)]
struct Folders(HashMap<PathBuf, (Place, IShellFolder)>);

impl Folders {
    /// The shell takes a long path only step by step.
    fn place(&mut self, path: &Path) -> Result<Place> {
        match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) if is_long(path) => self.child(folder, name, path),
            _ => Place::parsed(path),
        }
    }

    fn child(&mut self, folder: &Path, name: &OsStr, path: &Path) -> Result<Place> {
        let at = |cause| error_at(&cause, path);
        if !self.0.contains_key(folder) {
            let place = self
                .place(folder)
                .map_err(|error| error.at(path_text(path)))?;
            // SAFETY: a plain call; the place lives until it returns.
            let opened = unsafe { SHBindToObject(None, place.0, None::<&IBindCtx>) }.map_err(at)?;
            self.0.insert(folder.to_owned(), (place, opened));
        }
        let (parent, opened) = self.0.get(folder).ok_or(ErrorCode::Internal)?;
        let mut child = std::ptr::null_mut();
        // SAFETY: everything that is passed lives until the calls return, and `child` belongs
        // to the caller.
        unsafe {
            opened
                .ParseDisplayName(
                    HWND::default(),
                    None,
                    &HSTRING::from(name),
                    None,
                    &mut child,
                    std::ptr::null_mut(),
                )
                .map_err(at)?;
            let child = Place(child);
            let whole = ILCombine(Some(parent.0), Some(child.0));
            if whole.is_null() {
                return Err(ErrorCode::Internal.into());
            }
            Ok(Place(whole))
        }
    }
}

/// Goes on after a failure and answers with the first one. That the person said no to one item
/// does not hide that another one failed.
pub fn each<T>(items: impl IntoIterator<Item = T>, act: impl FnMut(T) -> Result<()>) -> Result<()> {
    let failures = items.into_iter().map(act).filter_map(Result::err);
    let worst = failures.reduce(|worst, next| {
        let refused = worst.code == ErrorCode::Cancelled && next.code != ErrorCode::Cancelled;
        if refused { next } else { worst }
    });
    worst.map_or(Ok(()), Err)
}

/// `text` up to its end mark.
pub fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

/// Fails with `onlyInCloud` for a file that would be downloaded first.
pub fn is_here(path: &Path) -> Result<()> {
    let item = std::fs::symlink_metadata(path)
        .map_err(|cause| ErrorInfo::from_io(&cause).at(path_text(path)))?;
    if only_online(item.file_attributes()) {
        return Err(ErrorInfo::new(ErrorCode::OnlyInCloud).at(path_text(path)));
    }
    Ok(())
}

/// In lower case and without the dot; empty when there is none.
pub fn extension(file: &Path) -> String {
    let extension = file.extension().unwrap_or_default();
    extension.to_string_lossy().to_lowercase()
}

/// Reads and frees a text that the shell allocated for the caller.
///
/// # Safety
/// `text` must be null or such a text, and not be used after this.
pub unsafe fn taken(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: as the caller promises.
    unsafe {
        let read = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        read
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::sta;
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    use windows::Win32::UI::Shell::SHGetPathFromIDListW;

    /// With long names. That is how the shell answers, while a build server may name the folder
    /// in the short form.
    pub fn temp_dir() -> PathBuf {
        let short = HSTRING::from(std::env::temp_dir().as_os_str());
        let mut long = [0; MAX_PATH as usize];
        // SAFETY: both strings live until the call returns.
        let length = unsafe { GetLongPathNameW(&short, Some(&mut long)) } as usize;
        String::from_utf16_lossy(&long[..length]).into()
    }

    fn path_of(place: &Place) -> PathBuf {
        let mut path = [0; MAX_PATH as usize];
        // SAFETY: the buffer has the size that the function expects.
        assert!(unsafe { SHGetPathFromIDListW(place.0, &mut path) }.as_bool());
        let path = String::from_utf16_lossy(&path);
        path.trim_end_matches('\0').into()
    }

    #[test]
    fn a_path_is_as_long_as_windows_counts() {
        assert!(!is_long(Path::new(&"长".repeat(259))));
        assert!(is_long(Path::new(&"长".repeat(260))));
        assert!(!is_long(Path::new(&"a".repeat(259))));
    }

    #[test]
    fn items_of_several_folders_become_one_array() {
        let folder = temp_dir().join(format!("gf-items-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("资料")).unwrap();
        let paths = [folder.join("说明.txt"), folder.join("资料").join("b.txt")];
        for path in &paths {
            std::fs::write(path, "x").unwrap();
        }
        let sent = paths.to_vec();
        let count = sta::run(move || {
            // SAFETY: a plain call.
            Ok(unsafe { shell_items(&sent)?.GetCount() }.unwrap())
        });
        assert_eq!(count, Ok(2));
        let sent = paths.to_vec();
        // Of a folder that several items share, and of one that they do not.
        let read = sta::run(move || {
            let mut sent = vec![sent[0].clone(), sent[0].clone(), sent[1].clone()];
            let places = places(&sent)?;
            sent.dedup();
            let read = places.iter().map(path_of).collect::<Vec<_>>();
            Ok((sent, read))
        });
        let (sent, read) = read.unwrap();
        assert_eq!(read, [&*sent[0], &*sent[0], &*sent[1]]);
        let missing = sta::run(|| shell_item(Path::new("C:\\没有这个文件夹\\a")).map(drop));
        assert_eq!(missing.unwrap_err().code, ErrorCode::NotFound);
        for path in &paths {
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(folder.join("资料")).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    /// The shell does not take the whole path as text.
    #[test]
    fn a_long_path_is_looked_up_step_by_step() {
        let folder = temp_dir().join(format!("gf-steps-{}", std::process::id()));
        let deep = folder.join("长".repeat(75)).join("长".repeat(75));
        std::fs::create_dir_all(&deep).unwrap();
        let file = deep.join(format!("{}.txt", "说明".repeat(40)));
        assert!(!is_long(&deep) && is_long(&file));
        std::fs::write(&file, "x").unwrap();
        let (sent, parent) = (file.clone(), deep.clone());
        let found = sta::run(move || {
            let mut folders = Folders::default();
            let place = folders.place(&sent);
            Ok((place.map(drop), folders.0.contains_key(&parent)))
        });
        std::fs::remove_dir_all(folder).unwrap();
        let (place, stepped) = found.unwrap();
        assert!(stepped);
        // Where the shell cannot do that either, it must not say that the file is gone.
        if let Err(error) = place {
            assert_eq!(error.code, ErrorCode::PathTooLong);
            assert_eq!(error.path.as_deref(), file.to_str());
        }
    }

    #[test]
    fn a_refusal_does_not_hide_a_failure() {
        let codes = [
            ErrorCode::Cancelled,
            ErrorCode::InUse,
            ErrorCode::NotFound,
            ErrorCode::Cancelled,
        ];
        let mut seen = 0;
        let mut of = |codes: &[ErrorCode]| {
            each(codes, |&code| {
                seen += 1;
                Err(code.into())
            })
        };
        assert_eq!(of(&codes), Err(ErrorCode::InUse.into()));
        assert_eq!(of(&codes[..1]), Err(ErrorCode::Cancelled.into()));
        assert_eq!(of(&[]), Ok(()));
        // The others had their turn.
        assert_eq!(seen, 5);
    }
}
