//! Edits pictures. Contract: `gf_contracts::media`, from `ImageEdit` on.
//!
//! This side decides which file an edit starts from, and it alone writes files. The pictures
//! are decoded, edited and encoded in the separate process:
//!
//! - `preview` answers the interface while the user edits.
//! - `tasks` runs what was asked for, `save` does it for one file, `disk` writes and exchanges
//!   files, and `originals` keeps what was replaced.
//! - `change` combines edits.
//! - `isolated`, `engine` and `metadata` run in the separate process. `engine` alone defines
//!   what an edit looks like.

mod change;
mod disk;
mod engine;
mod isolated;
mod metadata;
mod originals;
mod preview;
mod save;
mod tasks;

pub use isolated::{register as register_isolated, replaceable};
pub use originals::Usage;
pub use preview::Asked;

use crate::Media;
use crate::extract::of_file;
use change::{check, check_change};
use gf_contracts::media::{
    ApplyEdit, CancelEdit, Convert, EditFrame, EditTask, EditedImage, GetEditFrame, GetEditResults,
    GetHistogram, ImageEdit, RestoreOriginal, SuggestEdit, UndoEdit,
};
use gf_contracts::ops::{
    GetRecycled, ItemsChanged, ListOperations, OperationKind, OperationStep, RecycledItem,
    RecycledQuery,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ItemRef, TaskId, path_from_text};
use gf_runtime::{Builder, CancelToken, Context, Result};
use gf_worker::{Failure, Profile, Workers};
use isolated::{Look, Looked, Made, Make, Wanted};
use originals::{Originals, place_of};
use preview::Viewer;
pub use save::Seen;
use save::{Painter, Saver, Work};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tasks::{Item, Report, Request, Tasks, Todo};

/// Pictures that are made at the same time, each with all its pixels in memory.
const MOST_PROCESSES: usize = 4;
/// Pictures in one request.
const MOST_ITEMS: usize = 100_000;
/// Requests that change files begin in the order in which they were sent.
const LANE: &str = "media.edit";
/// How long the interface has asked for nothing before the originals are cleaned up.
const QUIET: Duration = Duration::from_secs(30);
/// Between two looks at whether it is quiet.
const LOOK: Duration = Duration::from_millis(500);

pub struct Edits {
    program: Option<PathBuf>,
    data: Option<PathBuf>,
    parts: OnceLock<Parts>,
    /// Cancelled when the application ends.
    ending: CancelToken,
}

/// See `Preview::Image::edited`.
pub struct Edited {
    pub image: EditedImage,
    /// The original that the next edit begins from, unless that is the file as it is.
    pub original: Option<i64>,
}

/// Made when they are first needed.
struct Parts {
    originals: Arc<Originals>,
    viewer: Viewer,
    tasks: Arc<Tasks<Process>>,
}

/// Makes pictures in the separate process.
struct Process(Workers);

impl Painter for Process {
    fn look(&self, file: &Path, cancel: &CancelToken) -> Result<Looked> {
        let looked = self.0.call::<Look>(&file.into(), cancel);
        looked.map(|answer| answer.result).map_err(of_file)
    }

    fn make(&self, wanted: &Wanted, cancel: &CancelToken) -> Result<(Made, Vec<u8>)> {
        match self.0.call::<Make>(wanted, cancel) {
            Ok(made) => Ok((made.result, made.bytes)),
            // Too much for the time that it has.
            Err(Failure::NoAnswer) => Err(ErrorCode::TooLarge.into()),
            Err(failure) => Err(of_file(failure)),
        }
    }
}

impl Edits {
    pub fn new(program: Option<PathBuf>, data: Option<PathBuf>) -> Self {
        Self {
            program,
            data,
            parts: OnceLock::new(),
            ending: CancelToken::new(),
        }
    }

    fn parts(&self) -> &Parts {
        self.parts.get_or_init(|| {
            let data = self.data.clone().unwrap_or_else(gf_runtime::data_folder);
            let originals = Arc::new(Originals::new(data.join("originals")));
            let processors = std::thread::available_parallelism().map_or(2, Into::into);
            let workers = Workers::new(Profile::Files, processors.min(MOST_PROCESSES));
            let workers = match self.program.clone() {
                Some(program) => workers.program(program),
                None => workers,
            };
            let saver = Saver::new(originals.clone(), Process(workers));
            Parts {
                viewer: Viewer::new(self.program.clone(), originals.clone()),
                tasks: Arc::new(Tasks::new(saver)),
                originals,
            }
        })
    }

    /// Finishes what a crash has interrupted, and later removes the originals that nobody needs
    /// any more.
    pub fn start(&self, context: &Context) {
        let (originals, ending) = (self.parts().originals.clone(), self.ending.clone());
        let context = context.downgrade();
        let work = move || {
            originals.recover();
            originals.look_at_new(&ending);
            while !ending.is_cancelled() {
                match context.upgrade() {
                    Some(context) if context.quiet_for() >= QUIET => {
                        return originals.clean(|| recycled(&context, &ending));
                    }
                    Some(_) => {}
                    None => return,
                }
                std::thread::sleep(LOOK);
            }
        };
        let thread = std::thread::Builder::new().name("recover edits".into());
        // Without the thread, the next start does it.
        let _ = thread.spawn(work);
    }

    /// Keeps the originals together with files that are moved, deleted or copied.
    fn follow(&self, context: &Context, changed: ItemsChanged) {
        let originals = &self.parts().originals;
        let ended = originals.follow(&changed);
        if !originals.exist() || changed.created.is_empty() && changed.removed.is_empty() {
            return;
        }
        let (originals, ending) = (originals.clone(), self.ending.clone());
        let context = context.downgrade();
        let work = move || {
            // First, because one of them may still need the original of a file that is gone.
            originals.look_at_new(&ending);
            if !changed.removed.is_empty()
                && context
                    .upgrade()
                    .is_some_and(|it| deletes(&it, changed.task))
            {
                originals.purge(&changed.removed, &ended);
            } else {
                originals.remove_purged();
            }
        };
        let thread = std::thread::Builder::new().name("follow files".into());
        let _ = thread.spawn(work);
    }

    /// Number and size of the originals, for the settings.
    pub fn originals(&self) -> Result<Usage> {
        self.parts().originals.usage()
    }

    /// Removes all originals, and with them the possibility to undo what was done to pictures.
    /// Pictures that are being saved are finished first, which can take a while. Returns what
    /// was removed. Afterwards the addresses and versions of pictures whose edit began from an
    /// original no longer count: such an edit must not be made of the picture that has it
    /// already.
    pub fn clear_originals(&self) -> Result<Usage> {
        self.parts().tasks.clear()
    }

    pub fn stop(&self, limit: Duration) {
        self.ending.cancel();
        if let Some(parts) = self.parts.get() {
            parts.tasks.stop(limit);
            parts.originals.close();
        }
    }

    /// See `Preview::Image::edited`. May read the whole file, but only when one of the same
    /// length was ever edited.
    pub fn edited(&self, path: &Path, cancel: &CancelToken) -> Option<Edited> {
        let kept = self.parts().originals.of_file(path, cancel).ok()??;
        Some(Edited {
            image: kept.described(),
            original: kept.start(),
        })
    }

    /// Notes which original the edits begin from that are shown at the addresses with this
    /// token. Returns whether that is what they have begun from until now; otherwise the
    /// picture needs another address.
    pub fn begin_from(&self, token: &str, original: Option<i64>) -> bool {
        self.parts().viewer.begin_from(token, original)
    }

    /// Media type and contents of a picture with an edit.
    pub fn show(&self, asked: &Asked, gone: &dyn Fn() -> bool) -> Result<(&'static str, Vec<u8>)> {
        self.parts().viewer.show(asked, gone)
    }
}

/// Whether an operation deletes files for good.
fn deletes(context: &Context, task: TaskId) -> bool {
    let Ok(all) = context.call::<ListOperations>(Empty {}) else {
        return false;
    };
    all.items.iter().any(|one| {
        one.task == task
            && one.operation.kind == OperationKind::DeletePermanently
            && one.step != OperationStep::Undo
    })
}

/// The places of everything in the recycle bin. `None` when that is not known.
fn recycled(context: &Context, ending: &CancelToken) -> Option<HashSet<String>> {
    let mut places = HashSet::new();
    let mut after = None;
    loop {
        ending.check().ok()?;
        let page = context.call::<GetRecycled>(RecycledQuery { limit: 200, after });
        let page = page.ok()?;
        let place = |item: &RecycledItem| place_of(&path_from_text(&item.original_path));
        places.extend(page.items.iter().map(place));
        after = page.next;
        if after.is_none() {
            return Some(places);
        }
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
            let viewer = &this.edits.parts().viewer;
            viewer.histogram(&path, params.edit, context.arrived_ms(), cancel)
        })
    });
    let this = media.clone();
    builder.command::<SuggestEdit>(move |context, params| {
        let path = context.path_of(&params.item)?;
        this.requests.run(context, params.request, |cancel| {
            let viewer = &this.edits.parts().viewer;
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
    register_tasks(media, builder);
}

fn register_tasks(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.on::<ItemsChanged>(move |context, changed| this.edits.follow(context, changed));
    let this = media.clone();
    builder.ordered::<ApplyEdit>(
        LANE,
        |_| 0,
        move |context, params| {
            check_change(&params.change)?;
            let work = |version| Work::Apply {
                change: params.change.clone(),
                mode: params.mode.clone(),
                version,
            };
            let items = params.items.iter();
            let items = items.map(|one| (&one.item, work(one.version.clone())));
            start(&this, context, items, true)
        },
    );
    let this = media.clone();
    builder.ordered::<Convert>(
        LANE,
        |_| 0,
        move |context, params| {
            if !(1..=100).contains(&params.quality) {
                return Err(ErrorCode::InvalidRequest.into());
            }
            let work = Work::Convert {
                format: params.format,
                quality: params.quality,
                keep_metadata: params.keep_metadata,
            };
            let items = params.items.iter().map(|item| (item, work.clone()));
            start(&this, context, items, false)
        },
    );
    let this = media.clone();
    builder.ordered::<RestoreOriginal>(
        LANE,
        |_| 0,
        move |context, params| {
            let work = Work::Restore {
                as_copy: params.as_copy,
                // The contract does not have it yet.
                version: None,
            };
            let items = params.items.iter().map(|item| (item, work.clone()));
            start(&this, context, items, true)
        },
    );
    let this = media.clone();
    builder.ordered::<UndoEdit>(
        LANE,
        |_| 0,
        move |context, params| {
            let tasks = &this.edits.parts().tasks;
            let task = tasks.undo(params.task, reporter(context))?;
            Ok(EditTask { task })
        },
    );
    let this = media.clone();
    builder.command::<CancelEdit>(move |_, params| {
        this.edits.parts().tasks.cancel(params.task);
        Ok(Empty {})
    });
    let this = media.clone();
    builder.command::<GetEditResults>(move |_, params| this.edits.parts().tasks.results(params));
}

/// Sends progress to the window that asked, as long as there is one.
fn reporter(context: &Context) -> Report {
    let (context, asked) = (context.downgrade(), context.downgrade());
    Report {
        send: Box::new(move |progress| {
            if let Some(context) = context.upgrade() {
                context.emit_to_window(progress);
            }
        }),
        // The runtime does not tell about a single request, but it is quiet only when all of
        // them have been answered, and this one had arrived before.
        answered: Box::new(move || {
            let context = asked.upgrade();
            context.is_none_or(|context| !context.quiet_for().is_zero())
        }),
    }
}

fn start<'a>(
    media: &Media,
    context: &Context,
    items: impl ExactSizeIterator<Item = (&'a ItemRef, Work)>,
    can_be_undone: bool,
) -> Result<EditTask> {
    if items.len() > MOST_ITEMS {
        return Err(ErrorInfo::from(ErrorCode::InvalidRequest));
    }
    // One that is gone fails on its own.
    let item = |(item, work)| Item {
        path: context.path_of(item).unwrap_or_default(),
        todo: Todo::Work(work),
    };
    let request = Request {
        items: items.map(item).collect(),
        can_be_undone,
        report: reporter(context),
    };
    let task: TaskId = media.edits.parts().tasks.start(request)?;
    Ok(EditTask { task })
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
