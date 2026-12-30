//! `media.preview` and what belongs to it, on the side of the application.
//!
//! Answers for documents, text, sheets, archives and fonts. For pictures, sound and video the
//! answer is `Preview::None` until their own module is asked first.

use super::desks::{Desks, Purpose};
use super::rich::web_link;
use super::{
    BlocksOf, CellsOf, EntriesOf, FindText, PageOf, ReadArchiveEntries, ReadPageText, ReadPreview,
    ReadRichText, ReadSheetCells, TextIn,
};
use crate::Media;
use crate::extract::of_file;
use gf_contracts::media::{
    Block, FindInPages, GetArchiveEntries, GetPageText, GetPreview, GetRichText, GetSheetCells,
    PICTURE_HOST, Preview, RichText, Span, VisualInfo,
};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef};
use gf_runtime::{Builder, CancelToken, Context, Result};
use gf_worker::{Answer, Call, FilePath};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What an address within a preview stands for.
pub enum Part {
    /// The file as it is, for a font.
    File,
    /// The pages of a PDF: `/<page>` is added to the address.
    Pages,
    /// A picture within the document, by the name of its part.
    Picture(String),
}

/// Gives out the addresses under which the interface loads pictures and files.
pub trait Addresses: Send + Sync {
    fn address(&self, path: &Path, part: Part) -> String;
}

/// Addresses that nobody answers, until the module for pictures gives out real ones.
pub struct Names;

impl Addresses for Names {
    fn address(&self, _: &Path, part: Part) -> String {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-');
        let name = match part {
            Part::File => "file".to_owned(),
            Part::Pages => "pages".to_owned(),
            Part::Picture(name) => format!("picture/{}", name.replace(|c| !plain(c), "_")),
        };
        format!("https://{PICTURE_HOST}/{name}")
    }
}

pub struct Previews {
    desks: Desks,
    addresses: Box<dyn Addresses>,
}

impl Default for Previews {
    fn default() -> Self {
        Self::new(None, Box::new(Names))
    }
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetPreview>(move |context, params| {
        this.requests.run(context, params.request, |cancel| {
            this.previews.show(context, &params.item, cancel)
        })
    });
    let this = media.clone();
    builder.command::<GetRichText>(move |context, params| {
        let from = params.from;
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            previews.more_text(context, &params.item, from, cancel)
        })
    });
    let this = media.clone();
    builder.command::<GetSheetCells>(move |context, params| {
        let part = |file| CellsOf {
            file,
            sheet: params.sheet,
            first_row: params.first_row,
            first_column: params.first_column,
            rows: params.rows,
            columns: params.columns,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            previews.read::<ReadSheetCells>(context, &params.item, cancel, part)
        })
    });
    let this = media.clone();
    builder.command::<GetArchiveEntries>(move |context, params| {
        let part = |file| EntriesOf {
            file,
            folder: params.folder.clone(),
            offset: params.offset,
            limit: params.limit,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            previews.read::<ReadArchiveEntries>(context, &params.item, cancel, part)
        })
    });
    let this = media.clone();
    builder.command::<GetPageText>(move |context, params| {
        let page = params.page;
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            let part = |file| PageOf { file, page };
            previews.read::<ReadPageText>(context, &params.item, cancel, part)
        })
    });
    let this = media.clone();
    builder.command::<FindInPages>(move |context, params| {
        let part = |file| TextIn {
            file,
            text: params.text.clone(),
            offset: params.offset,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            let purpose = Purpose::Search;
            let found = previews.call::<FindText>(context, &params.item, purpose, cancel, part);
            Ok(found?.1.result)
        })
    });
}

impl Previews {
    /// `program` is another one than `goodfiles-worker.exe` beside the application, for tests.
    pub fn new(program: Option<PathBuf>, addresses: Box<dyn Addresses>) -> Self {
        Self {
            desks: Desks::new(program),
            addresses,
        }
    }

    /// Calls a function in the process that has the document. The application itself does not
    /// touch the file, because its location may not answer.
    fn call<C: Call>(
        &self,
        context: &Context,
        item: &ItemRef,
        purpose: Purpose,
        cancel: &CancelToken,
        params: impl FnOnce(FilePath) -> C::Params,
    ) -> Result<(PathBuf, Answer<C::Result>)> {
        let path = context.path_of(item)?;
        let params = params(FilePath::from(path.as_path()));
        let answer = self.desks.call::<C>(&path, purpose, &params, cancel);
        match answer.map_err(of_file) {
            Ok(answer) => Ok((path, answer)),
            Err(error) => Err(error.at(path.to_string_lossy())),
        }
    }

    fn read<C: Call>(
        &self,
        context: &Context,
        item: &ItemRef,
        cancel: &CancelToken,
        params: impl FnOnce(FilePath) -> C::Params,
    ) -> Result<C::Result> {
        let answer = self.call::<C>(context, item, Purpose::Show, cancel, params);
        Ok(answer?.1.result)
    }

    fn show(&self, context: &Context, item: &ItemRef, cancel: &CancelToken) -> Result<Preview> {
        let purpose = Purpose::Show;
        let (path, answer) =
            self.call::<ReadPreview>(context, item, purpose, cancel, |file| file)?;
        let shown = finish(answer, &|part| self.addresses.address(&path, part));
        shown.ok_or_else(|| ErrorInfo::from(ErrorCode::Corrupt).at(path.to_string_lossy()))
    }

    fn more_text(
        &self,
        context: &Context,
        item: &ItemRef,
        from: u32,
        cancel: &CancelToken,
    ) -> Result<RichText> {
        let part = |file| BlocksOf { file, from };
        let purpose = Purpose::Show;
        let (path, answer) = self.call::<ReadRichText>(context, item, purpose, cancel, part)?;
        let mut text = answer.result;
        check(&mut text, &|part| self.addresses.address(&path, part));
        Ok(text)
    }
}

/// Puts addresses in the place of names. The answer comes from a process that may be under the
/// control of a malicious file, so links are checked again and no address of it stays.
fn finish(answer: Answer<Preview>, address: &dyn Fn(Part) -> String) -> Option<Preview> {
    let mut preview = answer.result;
    match &mut preview {
        Preview::Text {
            text, formatted, ..
        } => {
            *text = String::from_utf8(answer.bytes).ok()?;
            formatted.iter_mut().for_each(|text| check(text, address));
        }
        Preview::Document {
            contents, cover, ..
        } => {
            check(contents, address);
            cover.iter_mut().for_each(|cover| name(cover, address));
        }
        Preview::Pages { url, .. } => *url = address(Part::Pages),
        Preview::Font { url, .. } => *url = address(Part::File),
        // Never the answer of this process.
        Preview::Image { .. } | Preview::Media { .. } => return None,
        Preview::None | Preview::Sheets { .. } | Preview::Archive { .. } => {}
    }
    Some(preview)
}

fn name(visual: &mut VisualInfo, address: &dyn Fn(Part) -> String) {
    visual.url = visual.url.take().map(|part| address(Part::Picture(part)));
}

fn check(text: &mut RichText, address: &dyn Fn(Part) -> String) {
    let links = |spans: &mut Vec<Span>| {
        for span in spans {
            span.link = span.link.take().and_then(|link| web_link(&link));
        }
    };
    for block in &mut text.blocks {
        match block {
            Block::Heading { text, .. }
            | Block::Paragraph { text }
            | Block::ListItem { text, .. }
            | Block::Quote { text } => links(text),
            Block::TableRow { cells, .. } => cells.iter_mut().for_each(links),
            Block::Picture { visual, .. } => name(visual, address),
            Block::Code { .. } | Block::Rule | Block::Page { .. } => {}
        }
    }
}
