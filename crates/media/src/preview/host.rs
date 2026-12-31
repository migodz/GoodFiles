//! `media.preview` and what belongs to it, on the side of the application.

use super::desks::{Desks, Purpose};
use super::rich::web_link;
use super::{
    BlocksOf, CellsOf, DrawPage, EntriesOf, FindText, PageOf, PictureOfPage, ReadArchiveEntries,
    ReadPageText, ReadPreview, ReadRichText, ReadSheetCells, Shown, TextIn, program,
};
use crate::Media;
use crate::edit::Seen;
use crate::extract::of_file;
use crate::pictures::isolated::Encoding;
use crate::pictures::{Address, Pictures, may_read, token_of};
use gf_contracts::media::{
    Block, FindInPages, GetArchiveEntries, GetPageText, GetPreview, GetRichText, GetSheetCells,
    Preview, Previewed, RichText, Span,
};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef};
use gf_runtime::{Builder, CancelToken, Context, Result};
use gf_worker::{Answer, Call, Failure, FilePath};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Previews {
    desks: Desks,
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetPreview>(move |context, params| {
        this.requests.run(context, params.request, |cancel| {
            show(&this, context, &params.item, cancel)
        })
    });
    let this = media.clone();
    builder.command::<GetRichText>(move |context, params| {
        let part = |file| BlocksOf {
            file,
            version: params.version.clone(),
            from: params.from,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            let (path, read) =
                previews.read::<ReadRichText>(context, &params.item, cancel, part)?;
            let mut text = read.contents;
            check(&mut text, &|| {
                this.pictures.address(&path, read.version, None)
            });
            Ok(text)
        })
    });
    let this = media.clone();
    builder.command::<GetSheetCells>(move |context, params| {
        let part = |file| CellsOf {
            file,
            version: params.version.clone(),
            sheet: params.sheet,
            first_row: params.first_row,
            first_column: params.first_column,
            rows: params.rows,
            columns: params.columns,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            let read = previews.read::<ReadSheetCells>(context, &params.item, cancel, part);
            Ok(read?.1)
        })
    });
    let this = media.clone();
    builder.command::<GetArchiveEntries>(move |context, params| {
        let part = |file| EntriesOf {
            file,
            version: params.version.clone(),
            folder: params.folder.clone(),
            offset: params.offset,
            limit: params.limit,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            let (path, read) =
                previews.read::<ReadArchiveEntries>(context, &params.item, cancel, part)?;
            let mut entries = read.contents;
            for entry in &mut entries.entries {
                locate(&mut entry.url, &|| {
                    this.pictures.address(&path, read.version, None)
                });
            }
            Ok(entries)
        })
    });
    let this = media.clone();
    builder.command::<GetPageText>(move |context, params| {
        let part = |file| PageOf {
            file,
            version: params.version.clone(),
            page: params.page,
        };
        this.requests.run(context, params.request, |cancel| {
            let previews = &this.previews;
            let read = previews.read::<ReadPageText>(context, &params.item, cancel, part);
            Ok(read?.1)
        })
    });
    let this = media.clone();
    builder.command::<FindInPages>(move |context, params| {
        let part = |file| TextIn {
            file,
            version: params.version.clone(),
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

fn show(
    media: &Media,
    context: &Context,
    item: &ItemRef,
    cancel: &CancelToken,
) -> Result<Previewed> {
    if !may_read(&context.path_of(item)?) {
        return Ok(Previewed {
            version: String::new(),
            preview: Preview::None,
        });
    }
    let previews = &media.previews;
    let purpose = Purpose::Show;
    let (path, answer) =
        previews.call::<ReadPreview>(context, item, purpose, cancel, |file| file)?;
    let failed = |error: ErrorInfo| error.at(path.to_string_lossy());
    let mut version = answer.result.stamp.clone();
    let preview = if answer.result.playable {
        match media.preview_playable(&path, cancel) {
            Err(error) if error.code == ErrorCode::Unsupported => shown_by_others(&path),
            shown => shown.map_err(failed)?,
        }
    } else {
        let shown = finish(answer, &media.pictures, &path);
        let mut shown = shown.ok_or_else(|| failed(ErrorCode::Corrupt.into()))?;
        if let Preview::Image { url, edited, .. } = &mut shown {
            let found = media.edits.edited(&path, cancel);
            cancel.check()?;
            let original = found.as_ref().and_then(|found| found.original);
            version = Seen::write(&version, original);
            if !media.edits.begin_from(token_of(url), original) {
                let another = media.pictures.another_address(url);
                *url = another.ok_or_else(|| failed(ErrorCode::Internal.into()))?;
                media.edits.begin_from(token_of(url), original);
            }
            *edited = found.map(|found| found.image);
        }
        shown
    };
    Ok(Previewed { version, preview })
}

/// Of a file that this module cannot show.
fn shown_by_others(path: &Path) -> Preview {
    if program::may_show(path) {
        Preview::Program
    } else {
        Preview::None
    }
}

impl Previews {
    /// `program` is another one than `goodfiles-worker.exe` beside the application, for tests.
    pub fn new(program: Option<PathBuf>) -> Self {
        Self {
            desks: Desks::new(program),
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
        if !may_read(&path) {
            return Err(ErrorCode::Unsupported.into());
        }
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
    ) -> Result<(PathBuf, C::Result)> {
        let (path, answer) = self.call::<C>(context, item, Purpose::Show, cancel, params)?;
        Ok((path, answer.result))
    }

    /// Draws a page of a PDF in the process that has it.
    pub fn draw(
        &self,
        path: &Path,
        page: u32,
        width: u32,
    ) -> std::result::Result<Answer<Encoding>, Failure> {
        let params = PictureOfPage {
            file: FilePath::from(path),
            page,
            width,
        };
        // To cancel it would end the process, and the next page would wait for the document.
        let cancel = CancelToken::new();
        self.desks
            .call::<DrawPage>(path, Purpose::Show, &params, &cancel)
    }
}

/// Puts addresses in the place of numbers. The answer comes from a process that may be under
/// the control of a malicious file, so links are checked again and no address of it stays.
/// `None` when it makes no sense, or when the picture is known to be damaged.
fn finish(answer: Answer<Shown>, pictures: &Pictures, path: &Path) -> Option<Preview> {
    let Shown {
        mut preview,
        version,
        facts,
        folder,
        ..
    } = answer.result;
    let address = || pictures.address(path, version, None);
    match &mut preview {
        Preview::Text {
            text, formatted, ..
        } => {
            *text = String::from_utf8(answer.bytes).ok()?;
            formatted.iter_mut().for_each(|text| check(text, &address));
        }
        Preview::Document {
            contents,
            cover,
            program,
            ..
        } => {
            check(contents, &address);
            cover
                .iter_mut()
                .for_each(|cover| locate(&mut cover.url, &address));
            *program = program::may_show(path);
        }
        Preview::Image {
            url, width, height, ..
        } => {
            let facts = facts?.checked();
            if !facts.state.can_be_shown() || pictures.is_damaged(path, version) {
                return None;
            }
            let address = pictures.address(path, version, Some(facts))?;
            (*url, *width, *height) = (address.picture(), facts.width, facts.height);
        }
        Preview::Pages { url, .. } => *url = address()?.pages(),
        Preview::Font { url, .. } => *url = address()?.file(),
        Preview::None if !folder => preview = shown_by_others(path),
        // Never the answer of this process.
        Preview::Media { .. } | Preview::Program => return None,
        Preview::None | Preview::Sheets { .. } | Preview::Archive { .. } => {}
    }
    Some(preview)
}

/// Makes an address of the number of a picture inside a file.
fn locate(url: &mut Option<String>, address: &dyn Fn() -> Option<Address>) {
    let number = url.take().and_then(|number| number.parse().ok());
    *url = number.and_then(|number| Some(address()?.inside(number)));
}

fn check(text: &mut RichText, address: &dyn Fn() -> Option<Address>) {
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
            Block::Picture { visual, .. } => locate(&mut visual.url, address),
            Block::Code { .. } | Block::Rule | Block::Page { .. } => {}
        }
    }
}
