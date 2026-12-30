//! Fetches files that another application offers without a path, such as the attachments of a
//! mail, into a temporary folder. The interface moves them on from there with `ops`.

use crate::data::{self, Medium};
use crate::incoming::{self, Incoming};
use crate::language::Language;
use crate::native::verbatim;
use crate::sta::Apartment;
use crate::{clipboard, items};
use gf_contracts::shell::{Receive, ReceiveFiles, ReceiveFrom, Received, StopReceiving};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, path_from_text, path_text};
use gf_runtime::{Builder, CancelToken, Context, Result, WindowId};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::{E_FAIL, GENERIC_WRITE, HANDLE, S_OK};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW,
    LPPROGRESS_ROUTINE_CALLBACK_REASON, PROGRESS_CANCEL, PROGRESS_CONTINUE,
};
use windows::Win32::System::Com::Marshal::{
    CoMarshalInterThreadInterfaceInStream, CoReleaseMarshalData,
};
use windows::Win32::System::Com::StructuredStorage::{
    CoGetInterfaceAndReleaseStream, IStorage, STGFMT_DOCFILE, StgCreateStorageEx,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject, IStream, STGC_DEFAULT, STGM_CREATE,
    STGM_READWRITE, STGM_SHARE_EXCLUSIVE, STREAM_SEEK_SET, TYMED_HGLOBAL, TYMED_ISTORAGE,
    TYMED_ISTREAM,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, DROPEFFECT};
use windows::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CFSTR_UNTRUSTEDDRAGDROP, CFSTR_ZONEIDENTIFIER,
    IDataObjectAsyncCapability,
};
use windows::core::{HSTRING, IUnknown, Interface};

/// Read at once. Stopping waits for one of these at most.
const PIECE: usize = 256 * 1024;
const NEWS_EVERY: Duration = Duration::from_millis(200);

pub struct Receiver {
    temporary: Temporary,
    language: Arc<Language>,
    jobs: Mutex<Jobs>,
}

#[derive(Default)]
struct Jobs {
    /// By window and the number that the interface chose.
    running: HashMap<(WindowId, u32), Arc<Job>>,
    /// What was dropped on a window last and has not been asked for.
    dropped: HashMap<WindowId, Arc<Job>>,
}

pub fn register(receiver: &Arc<Receiver>, builder: &mut Builder) {
    const LANE: &str = "shell.receive";
    let this = receiver.clone();
    builder.ordered::<Receive>(
        LANE,
        |params: &ReceiveFiles| params.receive,
        move |context, params| this.begin(context, params).map(|()| Empty {}),
    );
    let this = receiver.clone();
    builder.ordered::<StopReceiving>(
        LANE,
        |params| params.receive,
        move |context, params| {
            let job = this
                .jobs()
                .running
                .remove(&(context.window(), params.receive));
            if let Some(job) = job {
                job.stop();
            }
            Ok(Empty {})
        },
    );
}

impl Receiver {
    pub fn new(root: PathBuf, language: Arc<Language>) -> Self {
        Self {
            temporary: Temporary::new(root),
            language,
            jobs: Mutex::default(),
        }
    }

    /// Deletes what a process that did not end properly has left. Reads the disk.
    pub fn clean_up(&self) {
        self.temporary.clean_up();
    }

    /// Deletes everything that was fetched and is not in use.
    pub fn stop(&self) {
        let jobs = std::mem::take(&mut *self.jobs());
        for job in jobs.running.values().chain(jobs.dropped.values()) {
            job.stop();
        }
        self.temporary.remove();
    }

    pub fn window_closed(&self, window: WindowId) {
        let mut jobs = self.jobs();
        let dropped = jobs.dropped.remove(&window);
        let running = jobs.running.extract_if(|(owner, _), _| *owner == window);
        let stopped: Vec<_> = running.map(|(_, job)| job).chain(dropped).collect();
        drop(jobs);
        for job in stopped {
            job.stop();
        }
    }

    fn jobs(&self) -> MutexGuard<'_, Jobs> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(self: &Arc<Self>, context: &Context, params: ReceiveFiles) -> Result<()> {
        let window = context.window();
        let job = match params.from {
            ReceiveFrom::Clipboard { version } => {
                if clipboard::version() != version {
                    return Err(ErrorCode::NotFound.into());
                }
                self.fetch(move |use_it| {
                    let turn = clipboard::Turn::take();
                    let data = clipboard::contents().ok_or(ErrorCode::Unavailable)?;
                    if clipboard::version() != version {
                        return Err(ErrorCode::NotFound.into());
                    }
                    // Files come from the other application directly and can take long.
                    let _turn =
                        (!data::has(&data, data::format(CFSTR_FILEDESCRIPTORW))).then_some(turn);
                    use_it(&data)
                })
            }
            ReceiveFrom::Drop => {
                let dropped = self.jobs().dropped.remove(&window);
                dropped.ok_or(ErrorCode::NotFound)?
            }
        };
        let mut jobs = self.jobs();
        jobs.running.retain(|_, job| !job.state().finished);
        let before = jobs.running.insert((window, params.receive), job.clone());
        drop(jobs);
        if let Some(before) = before {
            before.stop();
        }
        job.report_to(context.clone(), params.receive);
        // The window may have closed before it was entered above.
        if context.window_closed() {
            job.stop();
        }
        Ok(())
    }

    /// Begins to fetch what is dropped. Call on the window thread, within the drop. A source
    /// that cannot go on after the drop has to be waited for, see [`Fetch::must_wait`].
    pub fn fetch_drop(
        self: &Arc<Self>,
        window: WindowId,
        data: &IDataObject,
        effect: DROPEFFECT,
    ) -> windows::core::Result<Fetch> {
        let passed = Passed::new(data)?;
        let operation = Operation::begin(data, effect);
        let must_wait = operation.is_none();
        let job = self.fetch(move |use_it| {
            // Ends in every case, also when something panics.
            let mut operation = operation;
            let result = passed
                .take()
                .map_err(|cause| items::error(&cause))
                .and_then(|data| use_it(&data));
            if let Some(operation) = &mut operation {
                operation.succeeded = result.is_ok();
            }
            result
        });
        let before = self.jobs().dropped.insert(window, job.clone());
        if let Some(before) = before {
            before.stop();
        }
        Ok(Fetch { job, must_wait })
    }

    /// Runs on a thread of its own, because the other application can take any time. `open`
    /// gives the data to its argument.
    fn fetch(
        self: &Arc<Self>,
        open: impl FnOnce(&dyn Fn(&IDataObject) -> Result<()>) -> Result<()> + Send + 'static,
    ) -> Arc<Job> {
        let job = Arc::new(Job::default());
        let (this, kept) = (self.clone(), job.clone());
        std::thread::spawn(move || {
            // Also when this thread panics: a drop may be waiting.
            let done = Finish(&job);
            // `open` runs in every case: it may have to end what the drop began.
            let use_it = |data: &IDataObject| {
                let folder = this.temporary.next()?;
                this.fetch_all(&job, data, &folder)
            };
            let result = Apartment::enter().and_then(|_apartment| open(&use_it));
            done.0.finish(result.err());
        });
        kept
    }

    fn fetch_all(&self, job: &Job, data: &IDataObject, folder: &Path) -> Result<()> {
        let descriptor = data::request(data::format(CFSTR_FILEDESCRIPTORW), -1, TYMED_HGLOBAL.0);
        let entries = Medium::get(data, &descriptor)
            .ok()
            .and_then(|medium| Some(incoming::read(&medium.memory()?)))
            .unwrap_or_default();
        let paths = data::paths(data).unwrap_or_default();
        if entries.is_empty() && !paths.is_empty() {
            return copy_all(job, &paths, folder);
        }
        if entries.is_empty() {
            let made = if let Some(text) = data::text(data) {
                save_text(&text, folder, self.language.choose("文本", "Text"))
            } else {
                save_picture(data, folder, self.language.choose("图片", "Picture"))
            }?;
            job.state().paths.push(made);
            return Ok(());
        }
        let mut files = entries.iter().filter(|entry| !entry.folder);
        // The numbers come from outside and can be anything.
        let sizes = files.try_fold(0, |all: u64, entry| Some(all.saturating_add(entry.size?)));
        job.state().total = sizes.map(|bytes| bytes as f64);

        let zone = zone(data);
        let mut error = None;
        let mut folders = Vec::new();
        let mut incomplete = HashSet::new();
        for entry in &entries {
            job.cancel.check()?;
            let result = fetch_one(job, data, folder, entry, zone);
            let top = entry.place.as_ref().and_then(|place| place.first());
            match (result, top) {
                (Ok(path), Some(_)) if path.parent() == Some(folder) && !entry.folder => {
                    job.state().paths.push(path);
                }
                (Ok(_), Some(top)) => {
                    let top = folder.join(top);
                    if !folders.contains(&top) {
                        folders.push(top);
                    }
                }
                (Ok(_), None) => {}
                (Err(cause), top) => {
                    incomplete.extend(top.map(|top| folder.join(top)));
                    let stop = matches!(cause.code, ErrorCode::Cancelled | ErrorCode::DiskFull);
                    error.get_or_insert(cause.clone());
                    if stop {
                        return Err(cause);
                    }
                }
            }
        }
        // Known to be complete only now, because the order is up to the source.
        folders.retain(|folder| !incomplete.contains(folder));
        job.state().paths.extend(folders);
        error.map_or(Ok(()), Err)
    }
}

/// An object of another application on its way to another thread. Calls from there go to that
/// application directly and need nothing from the thread where the object came in.
pub struct Passed<T>(IStream, PhantomData<T>);

// SAFETY: the stream is memory that any thread may read, made for this purpose.
unsafe impl<T> Send for Passed<T> {}

impl<T: Interface> Passed<T> {
    pub fn new(object: &T) -> windows::core::Result<Self> {
        // SAFETY: a plain call.
        let object =
            unsafe { CoMarshalInterThreadInterfaceInStream(&T::IID, &object.cast::<IUnknown>()?) };
        Ok(Self(object?, PhantomData))
    }

    /// Call on the other thread.
    pub fn take(self) -> windows::core::Result<T> {
        // SAFETY: a plain call on what `new` made. It releases the stream, so that must not
        // happen here again.
        unsafe { CoGetInterfaceAndReleaseStream(&ManuallyDrop::new(self).0) }
    }
}

/// Not taken: the object must not be kept for ever.
impl<T> Drop for Passed<T> {
    fn drop(&mut self) {
        // SAFETY: plain calls on what `new` made.
        unsafe {
            let _ = self.0.Seek(0, STREAM_SEEK_SET, None);
            let _ = CoReleaseMarshalData(&self.0);
        }
    }
}

/// Makes the source go on after the drop, until this ends on the thread that uses the data.
struct Operation {
    source: Option<Passed<IDataObjectAsyncCapability>>,
    effect: DROPEFFECT,
    succeeded: bool,
}

impl Operation {
    /// `None` when the source gives nothing out after the drop.
    fn begin(data: &IDataObject, effect: DROPEFFECT) -> Option<Self> {
        let source: IDataObjectAsyncCapability = data.cast().ok()?;
        // SAFETY: a plain call.
        let able = unsafe { source.GetAsyncMode() };
        if !able.is_ok_and(|able| able.as_bool()) {
            return None;
        }
        // First, because without this nobody could end the operation.
        let passed = Passed::new(&source).ok()?;
        // SAFETY: as above.
        unsafe { source.StartOperation(None) }.ok()?;
        Some(Self {
            source: Some(passed),
            effect,
            succeeded: false,
        })
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        let source = self.source.take().and_then(|source| source.take().ok());
        let Some(source) = source else { return };
        let code = if self.succeeded { S_OK } else { E_FAIL };
        // SAFETY: ends what `StartOperation` began.
        let _ = unsafe { source.EndOperation(code, None, self.effect.0) };
    }
}

/// What a drop has begun to fetch.
pub struct Fetch {
    job: Arc<Job>,
    /// The source gives the data out only until the drop returns.
    pub must_wait: bool,
}

impl Fetch {
    pub fn finished(&self) -> bool {
        self.job.state().finished
    }

    pub fn stop(&self) {
        self.job.stop();
    }
}

#[derive(Default)]
struct Job {
    cancel: CancelToken,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    done: f64,
    total: Option<f64>,
    finished: bool,
    error: Option<ErrorInfo>,
    paths: Vec<PathBuf>,
    /// Who hears about it, and under which number.
    to: Option<(Context, u32)>,
    told: Option<Instant>,
}

impl Job {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report_to(&self, context: Context, receive: u32) {
        let mut state = self.state();
        state.to = Some((context, receive));
        state.tell();
    }

    fn add(&self, bytes: usize) {
        let mut state = self.state();
        state.done += bytes as f64;
        if state.told.is_none_or(|told| told.elapsed() >= NEWS_EVERY) {
            state.tell();
        }
    }

    /// The first call counts: after a stop, nothing that the thread still does is reported.
    fn finish(&self, error: Option<ErrorInfo>) {
        let mut state = self.state();
        if !state.finished {
            state.finished = true;
            state.error = error;
            state.tell();
        }
    }

    /// Answered at once, also while the other application does not answer.
    fn stop(&self) {
        self.cancel.cancel();
        self.finish(Some(ErrorCode::Cancelled.into()));
    }
}

struct Finish<'a>(&'a Job);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.finish(Some(ErrorCode::Internal.into()));
    }
}

impl State {
    fn tell(&mut self) {
        // What was dropped can be finished before anybody asks for it.
        let Some((context, receive)) = &self.to else {
            return;
        };
        let paths = self.paths.iter().filter(|_| self.finished);
        context.emit_to_window(Received {
            receive: *receive,
            done_bytes: self.done,
            total_bytes: self.total,
            finished: self.finished,
            paths: paths.map(path_text).collect(),
            error: self.error.clone(),
        });
        self.told = Some(Instant::now());
        if self.finished {
            self.to = None;
        }
    }
}

fn fetch_one(
    job: &Job,
    data: &IDataObject,
    folder: &Path,
    entry: &Incoming,
    zone: Option<u32>,
) -> Result<PathBuf> {
    let in_entry = |error: std::io::Error| ErrorInfo::from_io(&error).at(&entry.name);
    let Some(place) = &entry.place else {
        return Err(ErrorInfo::new(ErrorCode::InvalidName).at(&entry.name));
    };
    let mut path = folder.to_owned();
    path.extend(place);
    if entry.folder {
        std::fs::create_dir_all(&path).map_err(in_entry)?;
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(in_entry)?;
    }
    let path = unused(path);
    let result = copy_contents(job, data, &path, entry).map(|()| {
        if let Some(zone) = zone {
            mark_untrusted(&path, zone);
        }
        if let Some(modified) = entry.modified {
            // Only a hint; the file is complete without it.
            let file = File::options().write(true).open(&path);
            let _ = file.and_then(|file| file.set_modified(modified));
        }
    });
    if let Err(error) = result {
        // Our own incomplete file. The folder is deleted later in any case.
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

/// Files that have a path, but that the source deletes after the drop.
fn copy_all(job: &Job, paths: &[String], folder: &Path) -> Result<()> {
    let mut error = None;
    for path in paths {
        job.cancel.check()?;
        let from = path_from_text(path);
        let name = from.file_name().ok_or(ErrorCode::InvalidName)?;
        let to = unused(folder.join(name));
        match copy_item(job, &from, &to) {
            // Shown only when it is complete.
            Ok(()) => job.state().paths.push(to),
            Err(cause) if matches!(cause.code, ErrorCode::Cancelled | ErrorCode::DiskFull) => {
                return Err(cause);
            }
            Err(cause) => {
                error.get_or_insert(cause);
            }
        }
    }
    error.map_or(Ok(()), Err)
}

/// Also what belongs to a file beside its contents, such as the mark of a download.
fn copy_item(job: &Job, from: &Path, to: &Path) -> Result<()> {
    let at = |error: std::io::Error| ErrorInfo::from_io(&error).at(path_text(from));
    let kind = std::fs::symlink_metadata(from).map_err(at)?.file_type();
    if kind.is_symlink() {
        // Leads to somewhere else, which nobody has dragged.
        return Err(ErrorInfo::new(ErrorCode::Unsupported).at(path_text(from)));
    }
    if kind.is_dir() {
        std::fs::create_dir(to).map_err(at)?;
        for entry in std::fs::read_dir(from).map_err(at)? {
            let name = entry.map_err(at)?.file_name();
            copy_item(job, &from.join(&name), &to.join(&name))?;
        }
        return Ok(());
    }
    let mut copying = Copying { job, done: 0 };
    // SAFETY: the texts and `copying` live until the call returns, which calls `copied` on
    // this thread in the meantime.
    let result = unsafe {
        CopyFileExW(
            &verbatim(from),
            &verbatim(to),
            Some(copied),
            Some((&raw mut copying).cast()),
            None,
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    job.cancel.check()?;
    result.map_err(|cause| items::error(&cause).at(path_text(from)))
}

struct Copying<'a> {
    job: &'a Job,
    /// Of this file, as far as it is reported.
    done: i64,
}

unsafe extern "system" fn copied(
    _: i64,
    done: i64,
    _: i64,
    _: i64,
    _: u32,
    _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _: HANDLE,
    _: HANDLE,
    copying: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: `copy_item` passes its value, which nobody else uses in the meantime.
    let copying = unsafe { &mut *copying.cast_mut().cast::<Copying>() };
    copying.job.add((done - copying.done).max(0) as usize);
    copying.done = done;
    if copying.job.cancel.is_cancelled() {
        // Windows deletes the part that is there.
        PROGRESS_CANCEL
    } else {
        PROGRESS_CONTINUE
    }
}

/// `name (2).txt` when `name.txt` was sent before.
fn unused(path: PathBuf) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, extension) = incoming::split(&name);
    let mut number = 1;
    let mut candidate = path.clone();
    while candidate.exists() {
        number += 1;
        candidate = path.with_file_name(format!("{stem} ({number}){extension}"));
    }
    candidate
}

fn copy_contents(job: &Job, data: &IDataObject, path: &Path, entry: &Incoming) -> Result<()> {
    let in_file = |error: std::io::Error| ErrorInfo::from_io(&error).at(&entry.name);
    let in_source = |error: &windows::core::Error| items::error(error).at(&entry.name);
    let contents = data::format(CFSTR_FILECONTENTS);
    let any = TYMED_ISTREAM.0 | TYMED_HGLOBAL.0 | TYMED_ISTORAGE.0;
    // Some sources know only one kind at a time.
    let mut attempts = [any, TYMED_ISTREAM.0, TYMED_HGLOBAL.0, TYMED_ISTORAGE.0].into_iter();
    let medium = loop {
        let Some(kind) = attempts.next() else {
            return Err(ErrorInfo::new(ErrorCode::Unsupported).at(&entry.name));
        };
        match Medium::get(data, &data::request(contents, entry.index, kind)) {
            Ok(medium) => break medium,
            Err(error) if attempts.len() == 0 => return Err(in_source(&error)),
            Err(_) => job.cancel.check()?,
        }
    };
    if medium.0.tymed == TYMED_ISTORAGE.0 as u32 {
        // SAFETY: the union holds this member, as `tymed` says.
        let storage = unsafe { &*medium.0.u.pstg };
        let storage = storage.as_ref().ok_or(ErrorCode::Unsupported)?;
        return copy_storage(storage, path).map_err(|error| in_source(&error));
    }
    // What ends early is not the file, whatever the reason.
    let is_short = |size: usize| entry.size.is_some_and(|whole| (size as u64) < whole);
    let short = || ErrorInfo::new(ErrorCode::Corrupt).at(&entry.name);
    let mut file = File::create_new(path).map_err(in_file)?;
    if medium.0.tymed == TYMED_ISTREAM.0 as u32 {
        // SAFETY: as above.
        let stream = unsafe { &*medium.0.u.pstm };
        let stream = stream.as_ref().ok_or(ErrorCode::Unsupported)?;
        // SAFETY: a plain call. Some sources leave the position at the end.
        let _ = unsafe { stream.Seek(0, STREAM_SEEK_SET, None) };
        let mut piece = vec![0; PIECE];
        let mut size = 0;
        loop {
            job.cancel.check()?;
            let read = read_piece(stream, &mut piece).map_err(|error| in_source(&error))?;
            if read == 0 {
                return if is_short(size) { Err(short()) } else { Ok(()) };
            }
            size += read;
            file.write_all(&piece[..read]).map_err(in_file)?;
            job.add(read);
        }
    }
    let memory = medium.memory().ok_or(ErrorCode::Unsupported)?;
    if is_short(memory.len()) {
        return Err(short());
    }
    // Windows rounds the size of memory up.
    let size = entry.size.map_or(memory.len(), |size| {
        usize::try_from(size).map_or(memory.len(), |size| size.min(memory.len()))
    });
    for piece in memory[..size].chunks(PIECE) {
        job.cancel.check()?;
        file.write_all(piece).map_err(in_file)?;
        job.add(piece.len());
    }
    Ok(())
}

fn read_piece(stream: &IStream, piece: &mut [u8]) -> windows::core::Result<usize> {
    let mut read = 0;
    // SAFETY: the buffer is as long as it says and lives until the call returns.
    unsafe {
        stream.Read(
            piece.as_mut_ptr().cast(),
            piece.len() as u32,
            Some(&mut read),
        )
    }
    .ok()?;
    Ok((read as usize).min(piece.len()))
}

/// Messages of Outlook come like this.
fn copy_storage(source: &IStorage, path: &Path) -> windows::core::Result<()> {
    let mode = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
    let mut target: Option<IStorage> = None;
    // SAFETY: plain calls; `target` has the type that is asked for.
    unsafe {
        StgCreateStorageEx(
            &HSTRING::from(path.as_os_str()),
            mode,
            STGFMT_DOCFILE,
            0,
            None,
            None,
            &IStorage::IID,
            (&raw mut target).cast(),
        )?;
        let Some(target) = target else {
            return Err(E_FAIL.into());
        };
        source.CopyTo(None, None, &target)?;
        target.Commit(STGC_DEFAULT.0 as u32)
    }
}

/// Files from the internet and other places that Windows does not trust. 3 is the internet.
fn zone(data: &IDataObject) -> Option<u32> {
    [CFSTR_ZONEIDENTIFIER, CFSTR_UNTRUSTEDDRAGDROP]
        .into_iter()
        .find_map(|name| data::number(data, data::format(name)))
        .filter(|zone| matches!(zone, 3 | 4))
}

/// The mark that browsers leave on downloads. Windows then warns before a program runs. Not
/// every file system can keep it.
fn mark_untrusted(path: &Path, zone: u32) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let _ = std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId={zone}\r\n"));
}

fn save_text(text: &str, folder: &Path, name: &str) -> Result<PathBuf> {
    let path = folder.join(format!("{name}.txt"));
    std::fs::write(&path, text).map_err(|error| ErrorInfo::from_io(&error))?;
    Ok(path)
}

fn save_picture(data: &IDataObject, folder: &Path, name: &str) -> Result<PathBuf> {
    let read = |format| {
        let request = data::request(format, -1, TYMED_HGLOBAL.0);
        Some(Medium::get(data, &request).ok()?.memory()?.to_vec())
    };
    let path = folder.join(format!("{name}.png"));
    let in_file = |error: std::io::Error| ErrorInfo::from_io(&error);
    if let Some(png) = read(data::format(data::PNG)).filter(|png| png.starts_with(b"\x89PNG")) {
        std::fs::write(&path, png).map_err(in_file)?;
        return Ok(path);
    }
    let bitmap = read(CF_DIBV5.0).or_else(|| read(CF_DIB.0));
    let bitmap = bitmap.and_then(|bitmap| bitmap_file(&bitmap));
    let bitmap = bitmap.ok_or(ErrorCode::NotFound)?;
    if save_png(&bitmap, &path).is_ok() {
        return Ok(path);
    }
    let _ = std::fs::remove_file(&path);
    let path = path.with_extension("bmp");
    std::fs::write(&path, bitmap).map_err(in_file)?;
    Ok(path)
}

fn save_png(bitmap: &[u8], path: &Path) -> windows::core::Result<()> {
    // SAFETY: plain calls; the bitmap lives until the end of this function.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source = factory.CreateStream()?;
        source.InitializeFromMemory(bitmap)?;
        let options = WICDecodeMetadataCacheOnDemand;
        let picture = factory.CreateDecoderFromStream(&source, std::ptr::null(), options)?;
        let picture = picture.GetFrame(0)?;
        let target = factory.CreateStream()?;
        target.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&target, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let Some(frame) = frame else {
            return Err(E_FAIL.into());
        };
        frame.Initialize(None)?;
        frame.WriteSource(&picture, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// Puts the header of a file before a bitmap from the clipboard. `None` when it is damaged.
fn bitmap_file(bitmap: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| Some(u32::from_le_bytes(bitmap.get(at..at + 4)?.try_into().ok()?));
    let header = long(0)?;
    if !(40..=124).contains(&header) {
        return None;
    }
    let bits = u16::from_le_bytes([*bitmap.get(14)?, *bitmap.get(15)?]);
    // Only the oldest header has its colour masks behind it.
    let masks = match (header, long(16)?) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let colors = match (long(32)?, bits) {
        (0, 1..=8) => 1 << bits,
        (count, _) if count <= 256 => count,
        _ => return None,
    };
    let start = header + masks + 4 * colors;
    if start as usize >= bitmap.len() {
        return None;
    }
    let mut file = b"BM".to_vec();
    file.extend((14 + bitmap.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend((14 + start).to_le_bytes());
    file.extend(bitmap);
    Some(file)
}

/// `<root>\<name>` for the files of one process, and beside it `<name>.lock`, which that
/// process keeps open, so that others can tell what is left over.
struct Temporary {
    root: PathBuf,
    mine: Mutex<Mine>,
}

#[derive(Default)]
struct Mine {
    folder: Option<(PathBuf, File)>,
    last: u32,
}

impl Temporary {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            mine: Mutex::default(),
        }
    }

    fn mine(&self) -> MutexGuard<'_, Mine> {
        self.mine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new, empty folder.
    fn next(&self) -> Result<PathBuf> {
        let mut mine = self.mine();
        mine.last += 1;
        let number = mine.last.to_string();
        let folder = match &mine.folder {
            Some((folder, _)) => folder.join(number),
            None => {
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                let now = now.unwrap_or_default().as_nanos();
                let folder = self.root.join(format!("{}-{now}", std::process::id()));
                let lock = std::fs::create_dir_all(&folder).and_then(|()| {
                    let mut options = File::options();
                    options.write(true).create_new(true).share_mode(0);
                    options.open(folder.with_extension("lock"))
                });
                let lock = lock.map_err(|error| ErrorInfo::from_io(&error))?;
                let next = folder.join(number);
                mine.folder = Some((folder, lock));
                next
            }
        };
        std::fs::create_dir(&folder).map_err(|error| ErrorInfo::from_io(&error))?;
        Ok(folder)
    }

    fn remove(&self) {
        if let Some((folder, lock)) = self.mine().folder.take() {
            drop(lock);
            remove_folder(&folder);
        }
    }

    fn clean_up(&self) {
        // Held, so that the folder of this process does not appear between the two steps.
        let mine = self.mine();
        let own = mine.folder.as_ref().map(|(folder, _)| folder.as_path());
        let entries = std::fs::read_dir(&self.root).into_iter().flatten();
        for entry in entries.flatten() {
            let path = entry.path();
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder && Some(path.as_path()) != own {
                remove_folder(&path);
            }
        }
    }
}

/// Deletes the folder of a process that has ended. What is in use stays for the next time.
fn remove_folder(folder: &Path) {
    let lock = folder.with_extension("lock");
    let free = match File::options().write(true).share_mode(0).open(&lock) {
        Ok(_) => true,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    if free {
        empty(folder);
        if !folder.exists() {
            let _ = std::fs::remove_file(lock);
        }
    }
}

/// Unlike `remove_dir_all`, goes on after a file that is in use. Never follows links.
fn empty(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        // For a link to a folder this is false, and removing it leaves its target alone.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            empty(&path);
        } else if std::fs::remove_file(&path).is_err() {
            let _ = std::fs::remove_dir(&path);
        }
    }
    let _ = std::fs::remove_dir(folder);
}

#[cfg(test)]
mod tests;
