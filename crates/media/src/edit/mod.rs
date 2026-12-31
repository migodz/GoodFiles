//! Edits pictures. Contract: `gf_contracts::media`, from `ImageEdit` on.
//!
//! The pictures are decoded, edited and encoded in the separate process:
//!
//! - `preview` answers the interface while the user edits.
//! - `change` combines edits.
//! - `isolated`, `engine` and `metadata` run in the separate process. `engine` alone defines
//!   what an edit looks like.
//!
//! Nothing here writes a file.

mod change;
mod engine;
mod isolated;
mod metadata;
mod preview;

pub use isolated::{register as register_isolated, replaceable};
pub use preview::Asked;

use crate::Media;
use change::check;
use gf_contracts::ErrorCode;
use gf_contracts::media::{EditFrame, GetEditFrame, GetHistogram, ImageEdit, SuggestEdit};
use gf_runtime::{Builder, Result};
use preview::Viewer;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub struct Edits {
    program: Option<PathBuf>,
    /// Made when it is first needed.
    viewer: OnceLock<Viewer>,
}

impl Edits {
    pub fn new(program: Option<PathBuf>) -> Self {
        Self {
            program,
            viewer: OnceLock::new(),
        }
    }

    fn viewer(&self) -> &Viewer {
        self.viewer
            .get_or_init(|| Viewer::new(self.program.clone()))
    }

    /// Media type and contents of a picture with an edit.
    pub fn show(&self, asked: &Asked, gone: &dyn Fn() -> bool) -> Result<(&'static str, Vec<u8>)> {
        self.viewer().show(asked, gone)
    }
}

/// The part of an address after `edit=`. `None` when it is not a valid edit.
pub fn edit_in_address(text: &str) -> Option<ImageEdit> {
    let edit = serde_json::from_slice(&decoded(text)?).ok()?;
    check(&edit).is_ok().then_some(edit)
}

fn decoded(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let digit = |digit: Option<u8>| char::from(digit?).to_digit(16);
                let (high, low) = (digit(rest.next())?, digit(rest.next())?);
                (high << 4 | low) as u8
            }
            other => other,
        });
    }
    Some(bytes)
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetHistogram>(move |context, params| {
        let path = context.path_of(&params.item)?;
        this.requests.run(context, params.request, |cancel| {
            let viewer = this.edits.viewer();
            viewer.histogram(&path, params.edit, context.arrived_ms(), cancel)
        })
    });
    let this = media.clone();
    builder.command::<SuggestEdit>(move |context, params| {
        let path = context.path_of(&params.item)?;
        this.requests.run(context, params.request, |cancel| {
            let viewer = this.edits.viewer();
            viewer.suggest(&path, params.edit, context.arrived_ms(), cancel)
        })
    });
    builder.command::<GetEditFrame>(|_, params| {
        check(&params.edit)?;
        if params.width == 0 || params.height == 0 {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let size = engine::size_before_crop(params.width, params.height, &params.edit);
        Ok(EditFrame {
            width: size.0,
            height: size.1,
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_in_an_address_is_read_and_checked() {
        assert_eq!(edit_in_address("%7B%7D"), Some(ImageEdit::default()));
        let turned = edit_in_address("%7b%22quarterTurns%22%3A3%7D");
        assert_eq!(turned.map(|edit| edit.quarter_turns), Some(3));
        for wrong in [
            "",
            "%",
            "%7",
            "%7B%7",
            "%7B%+7",
            "{\"quarterTurns\":4}",
            "{\"straighten\":46}",
            "{\"adjust\":{\"exposure\":1.5}}",
        ] {
            assert_eq!(edit_in_address(wrong), None, "{wrong}");
        }
    }
}
