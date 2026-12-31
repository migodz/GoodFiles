//! Pictures while they are edited: every step of a slider asks for another one.

use super::change::check;
use super::engine::size_before_crop;
use super::isolated::{Count, KIND, Show, Suggest, View};
use super::originals::{Kept, Originals};
use crate::extract::of_file;
use crate::pictures::turns::Turns;
use gf_contracts::media::{EditSuggestion, Histogram, ImageEdit};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::CancelToken;
use gf_worker::{Answer, Call, FilePath, Profile, Workers};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Sizes of the reduced pictures, so that a slightly wider window can use the same one.
const STEP: u32 = 64;
/// With straightening or perspective, on which the size depends, so that not every degree
/// needs another one.
const WIDE_STEP: u32 = 256;
const LARGEST: u32 = 8192;
/// Enough to count colors and to find the horizon.
const OVERVIEW: u32 = 1024;
/// Wider ones show the picture that is edited, of which only the latest state counts. Smaller
/// ones show several states beside each other, such as the presets.
const SEVERAL: u32 = 512;
const LOOK: Duration = Duration::from_millis(50);
/// More pictures than are edited in all windows together.
const REMEMBERED: usize = 1000;

pub struct Viewer {
    originals: Arc<Originals>,
    /// Only one, so that it has the picture that the others were made from.
    workers: Arc<Workers>,
    turns: Arc<Turns>,
    latest: Mutex<HashMap<String, u64>>,
    next: AtomicU64,
    /// Tokens of pictures whose edits begin from an original, the latest last.
    begun: Mutex<VecDeque<(String, i64)>>,
}

/// A picture as an address asks for it.
pub struct Asked<'a> {
    pub token: &'a str,
    pub path: &'a Path,
    /// Of the file.
    pub size: (u32, u32),
    pub width: Option<u32>,
    pub edit: ImageEdit,
    /// See `Context::arrived_ms`.
    pub arrived: f64,
}

/// Forgets a request that is answered.
struct Latest<'a> {
    viewer: &'a Viewer,
    token: &'a str,
    number: u64,
}

impl Latest<'_> {
    fn is_replaced(&self) -> bool {
        self.viewer.lock().get(self.token) != Some(&self.number)
    }
}

impl Drop for Latest<'_> {
    fn drop(&mut self) {
        let mut latest = self.viewer.lock();
        if latest.get(self.token) == Some(&self.number) {
            latest.remove(self.token);
        }
    }
}

impl Viewer {
    pub fn new(program: Option<PathBuf>, originals: Arc<Originals>) -> Self {
        let workers = Workers::new(Profile::Files, 1);
        Self {
            originals,
            workers: Arc::new(match program {
                Some(program) => workers.program(program),
                None => workers,
            }),
            turns: Arc::new(Turns::new(1)),
            latest: Mutex::default(),
            next: AtomicU64::new(0),
            begun: Mutex::default(),
        }
    }

    /// See `Edits::begin_from`.
    pub fn begin_from(&self, token: &str, original: Option<i64>) -> bool {
        let mut begun = self.begun.lock().unwrap_or_else(|e| e.into_inner());
        let known = begun.iter().position(|(known, _)| known == token);
        let known = known.and_then(|at| begun.remove(at));
        let before = known.as_ref().map(|(_, original)| *original);
        if before.is_some() && before != original {
            // The old address stays what it was.
            begun.extend(known);
            return false;
        }
        begun.extend(original.map(|original| (token.to_owned(), original)));
        if begun.len() > REMEMBERED {
            begun.pop_front();
        }
        true
    }

    /// Fails with `changed` when edits at this address began from another original.
    fn check_start(&self, token: &str, original: Option<i64>) -> Result<(), ErrorInfo> {
        let begun = self.begun.lock().unwrap_or_else(|e| e.into_inner());
        let known = begun.iter().find(|(known, _)| known == token);
        match known.is_none_or(|(_, known)| Some(*known) == original) {
            true => Ok(()),
            false => Err(ErrorCode::Changed.into()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, u64>> {
        self.latest.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Media type and contents of a picture with an edit. Fails with `cancelled` when `gone`
    /// says that nobody wants it, or when a later request for the same picture is there.
    pub fn show(
        &self,
        asked: &Asked,
        gone: &dyn Fn() -> bool,
    ) -> Result<(&'static str, Vec<u8>), ErrorInfo> {
        // The unchanged picture is compared with the edited one.
        let several = asked.width.is_some_and(|width| width <= SEVERAL);
        let latest = (!several && asked.edit != ImageEdit::default()).then(|| {
            let number = self.next.fetch_add(1, Ordering::Relaxed);
            self.lock().insert(asked.token.to_owned(), number);
            Latest {
                viewer: self,
                token: asked.token,
                number,
            }
        });
        let gone = || gone() || latest.as_ref().is_some_and(Latest::is_replaced);
        let original = self.original_of(asked.path, &CancelToken::new())?;
        self.check_start(asked.token, original.as_ref().and_then(Kept::start))?;
        let (file, size) = match original {
            Some(kept) => (kept.file, (kept.width, kept.height)),
            None => (asked.path.to_owned(), asked.size),
        };
        let turn = self.turns.take(asked.arrived, &gone);
        let _turn = turn.ok_or(ErrorCode::Cancelled)?;
        let view = View {
            file: FilePath::from(file.as_path()),
            step: step_for(size, asked.width, &asked.edit),
            edit: asked.edit.clone(),
        };
        let answer = self.workers.call::<Show>(&view, &CancelToken::new());
        let answer = answer.map_err(of_file)?;
        match answer.bytes.is_empty() {
            true => Err(ErrorCode::Corrupt.into()),
            false => Ok((KIND, answer.bytes)),
        }
    }

    /// The original that an edit starts from, unless that is the file itself.
    fn original_of(&self, path: &Path, cancel: &CancelToken) -> Result<Option<Kept>, ErrorInfo> {
        let kept = self.originals.of_file(path, cancel)?;
        Ok(kept.filter(|kept| kept.edit.is_some()))
    }

    /// Without an edit, of the file as it is.
    pub fn histogram(
        &self,
        path: &Path,
        edit: Option<ImageEdit>,
        arrived: f64,
        cancel: &CancelToken,
    ) -> Result<Histogram, ErrorInfo> {
        let Some(edit) = edit else {
            return self.ask::<Count>(path.to_owned(), ImageEdit::default(), arrived, cancel);
        };
        check(&edit)?;
        let original = self.original_of(path, cancel)?;
        let original = original.map_or_else(|| path.to_owned(), |kept| kept.file);
        self.ask::<Count>(original, edit, arrived, cancel)
    }

    pub fn suggest(
        &self,
        path: &Path,
        edit: ImageEdit,
        arrived: f64,
        cancel: &CancelToken,
    ) -> Result<EditSuggestion, ErrorInfo> {
        check(&edit)?;
        let original = self.original_of(path, cancel)?;
        let original = original.map_or_else(|| path.to_owned(), |kept| kept.file);
        self.ask::<Suggest>(original, edit, arrived, cancel)
    }

    /// Waits on another thread: after cancelling, the process finishes what it does, because
    /// ending it would cost the pictures that it has.
    fn ask<C>(
        &self,
        file: PathBuf,
        edit: ImageEdit,
        arrived: f64,
        cancel: &CancelToken,
    ) -> Result<C::Result, ErrorInfo>
    where
        C: Call<Params = View>,
        C::Result: Send + 'static,
    {
        let view = View {
            file: FilePath::from(file.as_path()),
            step: OVERVIEW,
            edit,
        };
        let (send, answer) = sync_channel(1);
        let (workers, turns, given_up) = (self.workers.clone(), self.turns.clone(), cancel.clone());
        let ask = move || {
            let Some(_turn) = turns.take(arrived, &|| given_up.is_cancelled()) else {
                return;
            };
            let result = workers.call::<C>(&view, &CancelToken::new());
            // Nobody listens after cancelling.
            let _ = send.send(result.map(|Answer { result, .. }| result).map_err(of_file));
        };
        let thread = std::thread::Builder::new().name("look at edit".into());
        let started = thread.spawn(ask);
        started.map_err(|error| ErrorInfo::from_io(&error))?;
        loop {
            cancel.check()?;
            match answer.recv_timeout(LOOK) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    cancel.check()?;
                    return Err(ErrorCode::Internal.into());
                }
            }
        }
    }
}

/// The longer side of the picture that is edited, so that the frame before cropping becomes
/// at least as wide as asked for.
fn step_for((width, height): (u32, u32), wanted: Option<u32>, edit: &ImageEdit) -> u32 {
    let longer = width.max(height);
    let limit = if longer == 0 {
        LARGEST
    } else {
        longer.min(LARGEST)
    };
    let Some(wanted) = wanted else { return limit };
    let frame = if longer == 0 {
        1
    } else {
        size_before_crop(width, height, edit).0.max(1)
    };
    let needed = u64::from(wanted) * u64::from(longer.max(1));
    let needed = needed.div_ceil(frame.into()).min(LARGEST.into()) as u32;
    let warps = edit.straighten != 0.0 || edit.perspective_x != 0.0 || edit.perspective_y != 0.0;
    let step = if warps { WIDE_STEP } else { STEP };
    needed.next_multiple_of(step).min(limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::media::Crop;

    #[test]
    fn the_frame_is_as_wide_as_the_screen_whatever_is_cropped() {
        let step = |edit: ImageEdit, wanted| step_for((6000, 4000), wanted, &edit);
        let plain = ImageEdit::default();
        assert_eq!(step(plain.clone(), Some(1600)), 1600);
        assert_eq!(step(plain.clone(), Some(1601)), 1664);
        assert_eq!(step(plain.clone(), Some(u32::MAX)), 6000);
        assert_eq!(step(plain.clone(), None), 6000);
        let cropped = ImageEdit {
            crop: Some(Crop {
                x: 0.5,
                y: 0.5,
                width: 0.1,
                height: 0.1,
            }),
            ..plain.clone()
        };
        assert_eq!(step(cropped, Some(1600)), 1600);
        // Lying on its side, the picture is as wide as it was high.
        let turned = ImageEdit {
            quarter_turns: 1,
            ..plain.clone()
        };
        assert_eq!(step(turned, Some(1600)), 2432);
        let straight = ImageEdit {
            straighten: 10.0,
            ..plain.clone()
        };
        let needed = step(straight.clone(), Some(1600));
        let frame = size_before_crop(needed, needed * 2 / 3, &straight).0;
        assert!((1600..2200).contains(&frame), "{frame}");
        // Nothing is known about the size.
        assert_eq!(step_for((0, 0), Some(1000), &plain), 1024);
        assert_eq!(step_for((0, 0), None, &plain), LARGEST);
    }
}
