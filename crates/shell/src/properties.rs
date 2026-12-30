//! The property windows of Windows.

use crate::execute::owner;
use crate::stand::Stand;
use crate::{items, sta};
use gf_contracts::Empty;
use gf_contracts::shell::{ShowSystemProperties, SystemPage};
use gf_runtime::{Builder, NativeWindow, Result};
use std::path::{Path, PathBuf};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::UI::Shell::{SHMultiFileProperties, SHOP_FILEPATH, SHObjectProperties};
use windows::core::HSTRING;

pub fn register(builder: &mut Builder) {
    builder.command::<ShowSystemProperties>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        let page = match params.page {
            SystemPage::General => None,
            SystemPage::Security => Some(Page::Security),
        };
        show(owner(context), paths, page)?;
        Ok(Empty {})
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Security,
    Tools,
}

impl Page {
    /// Windows finds a page only by its title, which is in the language of Windows. In a
    /// language that is not here, the window opens with its first page.
    fn title(self, language: u16) -> &'static str {
        const CHINESE: u16 = 0x04;
        /// Taiwan, Hong Kong and Macau.
        const TRADITIONAL: [u16; 3] = [0x0404, 0x0C04, 0x1404];
        let chinese = language & 0x3FF == CHINESE;
        match self {
            Self::Security if TRADITIONAL.contains(&language) => "安全性",
            Self::Security if chinese => "安全",
            Self::Security => "Security",
            Self::Tools if chinese => "工具",
            Self::Tools => "Tools",
        }
    }
}

/// Answers when the window appears. A page can be chosen only for a single item; Windows shows
/// what several items have in common on one page. Extensions of other applications add pages, in
/// this process: only the isolated process can protect it from one that crashes. One that hangs
/// stops the thread of its window, but not the window at `owner`.
pub fn show(owner: NativeWindow, paths: Vec<PathBuf>, page: Option<Page>) -> Result<()> {
    if let [path] = paths.as_slice()
        && !items::is_long(path)
    {
        let path = path.clone();
        return sta::run_and_keep(move || match Stand::at(owner) {
            Ok(stand) => (show_one(&stand, &path, page), Some(stand)),
            Err(error) => (Err(error), None),
        });
    }
    // Also for a long path, which Windows takes only as an object.
    sta::run(move || {
        let data = items::data_object(&paths)?;
        // SAFETY: a plain call.
        unsafe { SHMultiFileProperties(&data, 0) }.map_err(|cause| match paths.as_slice() {
            [path] => items::error_at(&cause, path),
            _ => items::error(&cause),
        })
    })
}

fn show_one(stand: &Stand, path: &Path, page: Option<Page>) -> Result<()> {
    // Windows shows a message instead of an error when the item is gone.
    items::Place::of(path)?;
    // SAFETY: plain calls; the texts live until they return.
    unsafe {
        let title = page.map_or("", |page| page.title(GetUserDefaultUILanguage()));
        let file = HSTRING::from(path.as_os_str());
        let title = HSTRING::from(title);
        SHObjectProperties(Some(stand.0), SHOP_FILEPATH, &file, &title)
            .ok()
            .map_err(|cause| items::error_at(&cause, path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::ErrorCode;

    #[test]
    fn pages_are_named_in_the_language_of_windows() {
        for (language, security, tools) in [
            (0x0804, "安全", "工具"),
            (0x0404, "安全性", "工具"),
            (0x0409, "Security", "Tools"),
            (0x0407, "Security", "Tools"),
        ] {
            assert_eq!(Page::Security.title(language), security);
            assert_eq!(Page::Tools.title(language), tools);
        }
    }

    #[test]
    fn an_item_that_is_gone_is_reported() {
        let gone = vec![PathBuf::from("C:\\没有这个文件夹\\a")];
        let error = show(0, gone, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    }
}
