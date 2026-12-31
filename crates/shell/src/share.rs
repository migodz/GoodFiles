//! The sharing window of Windows.

use crate::execute::handle;
use crate::items;
use gf_contracts::shell::Share;
use gf_contracts::{Empty, ErrorCode, ErrorInfo, path_text};
use gf_runtime::{Builder, NativeWindow, Result};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile, StorageFolder};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::{AgileReference, HSTRING, Interface, factory};

pub fn register(builder: &mut Builder) {
    builder.command::<Share>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        // Applications take files, not folders.
        if let Some(folder) = paths.iter().find(|path| path.is_dir()) {
            let error = ErrorInfo::new(ErrorCode::Unsupported);
            return Err(error.at(path_text(folder)));
        }
        let files = files(paths)?;
        context
            .on_window_thread(move |window| show(window, files))?
            .map_err(|cause| items::error(&cause))?;
        Ok(Empty {})
    });
}

struct Files {
    title: HSTRING,
    files: Vec<AgileReference<StorageFile>>,
}

/// Opens the files for the applications, on a thread that may wait for that.
fn files(paths: Vec<PathBuf>) -> Result<Files> {
    let open = move || {
        let items = paths.iter().map(|path| {
            let file = HSTRING::from(path.as_os_str());
            StorageFile::GetFileFromPathAsync(&file)
                .and_then(|file| file.join())
                .and_then(|file| AgileReference::new(&file))
                .map_err(|cause| items::error_at(&cause, path))
        });
        Ok(Files {
            title: title(&paths).into(),
            files: items.collect::<Result<_>>()?,
        })
    };
    let thread = std::thread::spawn(move || {
        // SAFETY: a pair of plain calls on this thread. The files belong to no thread.
        unsafe {
            let entered = CoInitializeEx(None, COINIT_MULTITHREADED);
            let files = open();
            if entered.is_ok() {
                CoUninitialize();
            }
            files
        }
    });
    thread
        .join()
        .unwrap_or_else(|_| Err(ErrorCode::Internal.into()))
}

/// The names, as far as a title has space for them.
fn title(paths: &[PathBuf]) -> String {
    const NAMES: usize = 3;
    let names = paths.iter().filter_map(|path| path.file_name());
    let mut names: Vec<_> = names
        .take(NAMES)
        .map(|name| name.to_string_lossy())
        .collect();
    if paths.len() > NAMES {
        names.push("…".into());
    }
    names.join(", ")
}

/// Turns `items` into the list type that a function of Windows answers with. The crate with that
/// type is no dependency of this one, so it cannot be named here.
fn as_result_of<F, A: IntoFuture<Output = windows::core::Result<L>>, L>(
    _: fn(&F) -> windows::core::Result<A>,
    items: impl Into<L>,
) -> L {
    items.into()
}

thread_local! {
    /// What asks for the files, until it has them.
    static ASKED: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

/// No longer answers when Windows asks. Call on the window thread.
fn stop_answering() {
    if let Some((manager, asked)) = ASKED.take() {
        let _ = manager.RemoveDataRequested(asked);
    }
}

/// Call on the window thread. Windows then asks for the files and shows its window.
fn show(window: NativeWindow, files: Files) -> windows::core::Result<()> {
    let window = handle(window);
    stop_answering();
    let files = Mutex::new(Some(files));
    // SAFETY: plain calls with a live window of this thread.
    unsafe {
        let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let manager: DataTransferManager = interop.GetForWindow(window)?;
        let asked = manager.DataRequested(&TypedEventHandler::<_, DataRequestedEventArgs>::new(
            move |_, asked| {
                // Asked once for each window; the files are not needed after that.
                let files = files.lock().unwrap_or_else(|e| e.into_inner()).take();
                stop_answering();
                let Some(files) = files else { return Ok(()) };
                let data = asked.ok()?.Request()?.Data()?;
                data.Properties()?.SetTitle(&files.title)?;
                let items = files
                    .files
                    .iter()
                    .map(|file| file.resolve()?.cast().map(Some));
                let items = items.collect::<windows::core::Result<Vec<Option<IStorageItem>>>>()?;
                let items = as_result_of(
                    StorageFolder::GetItemsAsyncOverloadDefaultStartAndCount,
                    items,
                );
                data.SetStorageItems(&items, true)
            },
        ))?;
        ASKED.set(Some((manager, asked)));
        interop
            .ShowShareUIForWindow(window)
            .inspect_err(|_| stop_answering())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_names_the_first_files() {
        let of = |names: &[&str]| title(&names.iter().map(PathBuf::from).collect::<Vec<_>>());
        assert_eq!(of(&["C:\\说明.txt"]), "说明.txt");
        assert_eq!(of(&["1", "2", "3"]), "1, 2, 3");
        assert_eq!(of(&["1", "2", "3", "4", "5"]), "1, 2, 3, …");
    }
}
