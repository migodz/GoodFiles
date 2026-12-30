//! Dialogs in which the person chooses a file or a folder. Windows loads extensions of other
//! applications into them, as in every application that has such a dialog.

use crate::execute::handle;
use crate::items::{self, taken};
use crate::sta;
use gf_contracts::ErrorCode;
use gf_contracts::shell::{Pick, PickKind, PickParams, Picked};
use gf_runtime::{Builder, NativeWindow, Result};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog,
    IFileDialog, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR};

pub fn register(builder: &mut Builder) {
    builder.command::<Pick>(|context, params| {
        let types = types(&params.extensions)?;
        // The dialog blocks its window, so there must be one.
        let owner = context.on_window_thread(|window| window)?;
        let path = sta::run(move || pick(owner, &params, &types))?;
        Ok(Picked { path })
    });
}

/// `*.jpg;*.png`, or nothing when every file will do. The extensions may have their dot.
fn types(extensions: &[String]) -> Result<String> {
    let types = extensions.iter().map(|extension| {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        let valid = !extension.is_empty()
            && !extension.contains(|sign: char| sign.is_control() || "\\/:*?\"<>|;".contains(sign));
        valid.then(|| format!("*.{extension}"))
    });
    let types: Option<Vec<_>> = types.collect();
    Ok(types.ok_or(ErrorCode::InvalidRequest)?.join(";"))
}

fn pick(owner: NativeWindow, params: &PickParams, types: &str) -> Result<Option<String>> {
    ask(owner, params, types).map_err(|cause| items::error(&cause))
}

fn ask(
    owner: NativeWindow,
    params: &PickParams,
    types: &str,
) -> windows::core::Result<Option<String>> {
    let class = match params.kind {
        PickKind::SaveFile => &FileSaveDialog,
        PickKind::File | PickKind::Folder => &FileOpenDialog,
    };
    // SAFETY: plain calls on objects of this thread; the texts live until the calls return.
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        if params.kind == PickKind::Folder {
            options |= FOS_PICKFOLDERS;
        } else if !types.is_empty() {
            // Shown as it is, which needs no translation.
            let text = HSTRING::from(types);
            let text = PCWSTR(text.as_ptr());
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: text,
                pszSpec: text,
            }])?;
            // Added to a name without one.
            let first = types.split(';').next().unwrap_or(types);
            dialog.SetDefaultExtension(&HSTRING::from(first.trim_start_matches("*.")))?;
        }
        dialog.SetOptions(options)?;
        if let Some(name) = &params.suggested_name {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        if !chosen(dialog.Show(Some(handle(owner))))? {
            return Ok(None);
        }
        Ok(Some(taken(
            dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?,
        )))
    }
}

/// Closing the dialog is an answer, not a failure.
fn chosen(shown: windows::core::Result<()>) -> windows::core::Result<bool> {
    match shown {
        Err(cause) if cause.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
        result => result.map(|()| true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_become_one_filter() {
        let of = |extensions: &[&str]| {
            types(&extensions.iter().map(|&e| e.to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(of(&[]), Ok(String::new()));
        assert_eq!(of(&["jpg", ".PNG"]), Ok("*.jpg;*.PNG".to_owned()));
        for wrong in ["", ".", "*", "a;b", "a/b"] {
            assert_eq!(of(&["jpg", wrong]), Err(ErrorCode::InvalidRequest.into()));
        }
    }

    #[test]
    fn closing_the_dialog_chooses_nothing() {
        assert_eq!(chosen(Ok(())), Ok(true));
        assert_eq!(chosen(Err(ERROR_CANCELLED.to_hresult().into())), Ok(false));
        assert!(chosen(Err(windows::Win32::Foundation::E_FAIL.into())).is_err());
    }
}
