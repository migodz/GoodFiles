//! `media.preview` and what belongs to it, on the side of the application.
//!
//! Answers for documents, text, sheets, archives, fonts and folders. For pictures, sound and
//! video the answer is `Preview::None` until their own module is asked first.

use super::rich::web_link;
use super::{FindText, PageOf, ReadPageText, ReadPreview, ReadSheetRows, RowsOf, TextIn};
use crate::Media;
use crate::extract::{of_file, only_in_cloud};
use gf_contracts::media::{
    Block, CancelPreview, FindInPages, FindParams, GetPageText, GetPreview, GetSheetRows, Matches,
    PICTURE_HOST, PageParams, PageText, Preview, PreviewParams, SheetQuery, SheetRows, Span,
    VisualInfo,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ItemRef};
use gf_runtime::{Builder, CancelToken, Context, Result, WindowId};
use gf_worker::{Answer, Call, FilePath, Profile, Workers};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The preview of one file, and that of the next, when the user moves on quickly.
const AT_ONCE: usize = 2;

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

type Key = (WindowId, u32);

pub struct Previews {
    workers: Workers,
    running: Mutex<HashMap<Key, CancelToken>>,
    addresses: Box<dyn Addresses>,
}

impl Default for Previews {
    fn default() -> Self {
        Self::new(None, Box::new(Names))
    }
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetPreview>(move |context, params| this.previews.show(context, &params));
    let this = media.clone();
    builder.command::<CancelPreview>(move |context, params| {
        let key = (context.window(), params.request);
        if let Some(cancel) = this.previews.lock().get(&key) {
            cancel.cancel();
        }
        Ok(Empty {})
    });
    let this = media.clone();
    builder.command::<GetSheetRows>(move |context, params| this.previews.rows(context, &params));
    let this = media.clone();
    builder.command::<GetPageText>(move |context, params| this.previews.text(context, &params));
    let this = media.clone();
    builder.command::<FindInPages>(move |context, params| this.previews.find(context, &params));
}

impl Previews {
    /// `program` is another one than `goodfiles-worker.exe` beside the application, for tests.
    pub fn new(program: Option<PathBuf>, addresses: Box<dyn Addresses>) -> Self {
        let workers = Workers::new(Profile::Files, AT_ONCE);
        Self {
            workers: match program {
                Some(program) => workers.program(program),
                None => workers,
            },
            running: Mutex::default(),
            addresses,
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Key, CancelToken>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `work` so that `media.cancelPreview` with this request ends it.
    fn cancellable<T>(
        &self,
        context: &Context,
        request: u32,
        work: impl FnOnce(&CancelToken) -> Result<T>,
    ) -> Result<T> {
        let key = (context.window(), request);
        let cancel = CancelToken::new();
        match self.lock().entry(key) {
            Entry::Occupied(_) => return Err(ErrorCode::InvalidRequest.into()),
            Entry::Vacant(place) => place.insert(cancel.clone()),
        };
        let result = work(&cancel);
        self.lock().remove(&key);
        result
    }

    /// Calls a function in the separate process for a file that can be read without
    /// downloading it.
    fn call<C: Call>(
        &self,
        context: &Context,
        item: &ItemRef,
        cancel: &CancelToken,
        params: impl FnOnce(FilePath) -> C::Params,
    ) -> Result<(PathBuf, Answer<C::Result>)> {
        let path = context.path_of(item)?;
        let answer = std::fs::metadata(&path)
            .map_err(|error| ErrorInfo::from_io(&error))
            .and_then(|metadata| match only_in_cloud(&metadata) {
                true => Err(ErrorCode::OnlyInCloud.into()),
                false => {
                    let params = params(FilePath::from(path.as_path()));
                    self.workers.call::<C>(&params, cancel).map_err(of_file)
                }
            });
        match answer {
            Ok(answer) => Ok((path, answer)),
            Err(error) => Err(error.at(path.to_string_lossy())),
        }
    }

    fn show(&self, context: &Context, params: &PreviewParams) -> Result<Preview> {
        self.cancellable(context, params.request, |cancel| {
            let (path, answer) =
                self.call::<ReadPreview>(context, &params.item, cancel, |file| file)?;
            let shown = finish(answer, &|part| self.addresses.address(&path, part));
            shown.ok_or_else(|| ErrorInfo::from(ErrorCode::Corrupt).at(path.to_string_lossy()))
        })
    }

    fn rows(&self, context: &Context, params: &SheetQuery) -> Result<SheetRows> {
        let call =
            self.call::<ReadSheetRows>(context, &params.item, &CancelToken::new(), |file| RowsOf {
                file,
                sheet: params.sheet,
                offset: params.offset,
                limit: params.limit,
            });
        Ok(call?.1.result)
    }

    fn text(&self, context: &Context, params: &PageParams) -> Result<PageText> {
        let page = params.page;
        let read = |file| PageOf { file, page };
        let call = self.call::<ReadPageText>(context, &params.item, &CancelToken::new(), read);
        Ok(call?.1.result)
    }

    fn find(&self, context: &Context, params: &FindParams) -> Result<Matches> {
        self.cancellable(context, params.request, |cancel| {
            let text = params.text.clone();
            let read = |file| TextIn { file, text };
            Ok(self
                .call::<FindText>(context, &params.item, cancel, read)?
                .1
                .result)
        })
    }
}

/// Puts addresses in the place of names. The answer comes from a process that may be under the
/// control of a malicious file, so links are checked again and no address of it stays.
fn finish(answer: Answer<Preview>, address: &dyn Fn(Part) -> String) -> Option<Preview> {
    let mut preview = answer.result;
    let picture = |visual: &mut VisualInfo| {
        visual.url = visual.url.take().map(|part| address(Part::Picture(part)));
    };
    match &mut preview {
        Preview::Text {
            text, formatted, ..
        } => {
            *text = String::from_utf8(answer.bytes).ok()?;
            if let Some(contents) = formatted {
                contents
                    .blocks
                    .iter_mut()
                    .for_each(|block| check(block, &picture));
            }
        }
        Preview::Document { contents, cover } => {
            contents
                .blocks
                .iter_mut()
                .for_each(|block| check(block, &picture));
            cover.iter_mut().for_each(picture);
        }
        Preview::Pages { url, .. } => *url = address(Part::Pages),
        Preview::Font { url, .. } => *url = address(Part::File),
        // Never the answer of this process.
        Preview::Image { .. } | Preview::Media { .. } => return None,
        Preview::None
        | Preview::Sheets { .. }
        | Preview::Archive { .. }
        | Preview::Folder { .. } => {}
    }
    Some(preview)
}

fn check(block: &mut Block, picture: &dyn Fn(&mut VisualInfo)) {
    let links = |spans: &mut Vec<Span>| {
        for span in spans {
            span.link = span.link.take().and_then(|link| web_link(&link));
        }
    };
    match block {
        Block::Heading { text, .. }
        | Block::Paragraph { text }
        | Block::ListItem { text, .. }
        | Block::Quote { text } => links(text),
        Block::Table { rows, .. } => rows.iter_mut().flatten().for_each(links),
        Block::Picture { visual, .. } => picture(visual),
        Block::Code { .. } | Block::Rule | Block::Page { .. } => {}
    }
}
