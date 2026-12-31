//! Downloads the local model and the program that runs it, in pieces when it has to be, and
//! checks them.
//!
//! What the disk holds is the state: a file is called `<name>.part` until its checksum was
//! found right, so nothing has to be read again when the application starts. Only what the
//! application has written down in [`LIST`] is ever deleted.

use super::catalog::{Catalog, RemoteFile};
use super::{ModelFiles, digest, length, program, system};
use crate::http::{Http, Method, Request, Response};
use gf_contracts::ai::LocalModel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Result};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Stays free on the disk besides the download, and is enough to unpack the program.
const RESERVE: u64 = 512 << 20;
/// How often progress is reported.
const REPORT: Duration = Duration::from_millis(250);
/// How often a pause between attempts looks at the cancel token.
const LOOK: Duration = Duration::from_millis(50);
/// How long Windows may keep a new file busy, mostly for a virus scan.
const BUSY: Duration = Duration::from_secs(5);
/// How long a pause waits for the download to stop. A slow disk may take longer.
const STOP: Duration = Duration::from_millis(100);
/// Bytes after which the disk has to catch up, so that it does not have to at the end.
const SYNC: u64 = 64 << 20;
/// Names of the files and folders that the application made here, one per line.
const LIST: &str = "installed.txt";
/// How long a mirror may send nothing before the other one gets its turn.
const QUIET: Duration = Duration::from_secs(30);
/// Attempts in a row that bring nothing, over all mirrors.
const ATTEMPTS: u32 = 4;
const MOST_REDIRECTS: usize = 5;

type Listener = Box<dyn Fn(LocalModel) + Send + Sync>;

/// Its calls wait for the disk, so none belongs on the interface thread.
pub struct Installer {
    work: Arc<Work>,
    /// The download that runs. Locked for as long as one of the calls below takes.
    running: Mutex<Option<Running>>,
}

struct Running {
    cancel: CancelToken,
    /// Set before the last state is reported, so that the user can start again at once.
    ended: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Running {
    fn is_active(&self) -> bool {
        !self.cancel.is_cancelled() && !self.ended.load(Ordering::SeqCst)
    }
}

struct Work {
    http: Arc<dyn Http>,
    catalog: Catalog,
    root: PathBuf,
    free_space: fn(&Path) -> Option<u64>,
    /// Pause after an attempt that brought nothing; doubles with each.
    patience: Duration,
    /// See [`QUIET`].
    quiet: Duration,
    /// Where the next attempt goes.
    mirror: AtomicUsize,
    state: Mutex<LocalModel>,
    /// Number of the download that began last. Locked while a state is told, so that the
    /// listener gets them in their order.
    telling: Mutex<u32>,
    changed: Listener,
}

/// One file of the download.
struct Piece {
    file: RemoteFile,
    part: PathBuf,
    /// Where it goes once it was checked. The archive becomes a folder.
    place: PathBuf,
    is_program: bool,
}

impl Installer {
    /// `folder` is for the models. `changed` receives every new state, on the thread
    /// that caused it, and must not call back.
    pub fn new(
        http: Arc<dyn Http>,
        catalog: Catalog,
        folder: &Path,
        changed: impl Fn(LocalModel) + Send + Sync + 'static,
    ) -> Self {
        Self::with(Work {
            http,
            catalog,
            root: folder.into(),
            free_space: system::free_space,
            patience: Duration::from_secs(1),
            quiet: QUIET,
            mirror: AtomicUsize::new(system::nearest() as usize),
            state: Mutex::new(LocalModel::Verifying),
            telling: Mutex::default(),
            changed: Box::new(changed),
        })
    }

    fn with(work: Work) -> Self {
        work.remove_leftovers();
        let state = work.on_disk();
        if matches!(state, LocalModel::Installed { .. }) {
            // Left over when the application ended before the older version was removed.
            work.remove_older();
        }
        *work.state() = state;
        Self {
            work: Arc::new(work),
            running: Mutex::default(),
        }
    }

    pub fn state(&self) -> LocalModel {
        self.work.state().clone()
    }

    /// `None` until everything is installed. Looks at the disk, because the user or a virus
    /// scanner may have deleted something.
    pub fn files(&self) -> Option<ModelFiles> {
        if !matches!(*self.work.state(), LocalModel::Installed { .. }) {
            return None;
        }
        let pieces = self.work.pieces();
        if !pieces.iter().all(|piece| self.work.is_installed(piece)) {
            self.work.report(self.work.on_disk());
            return None;
        }
        let [model, vision, program] = pieces.map(|piece| piece.place);
        Some(ModelFiles {
            model,
            vision,
            program,
            contents: self.work.catalog.program.files,
        })
    }

    /// Starts the download or goes on with it, on a thread of its own. What an older version of
    /// the application installed is replaced as far as it differs.
    pub fn install(&self) -> Result<()> {
        let mut running = lock(&self.running);
        if running.as_ref().is_some_and(Running::is_active) || self.files().is_some() {
            return Ok(());
        }
        let (cancel, ended) = (CancelToken::new(), Arc::new(AtomicBool::default()));
        let state = self.work.state().clone();
        let number = self.work.begin();
        let mut before = running.take();
        let thread = thread::Builder::new().name("model download".into()).spawn({
            let (work, cancel, ended) = (self.work.clone(), cancel.clone(), ended.clone());
            move || {
                if before.is_some() {
                    stop(&mut before);
                    work.progress(&cancel, work.downloading());
                }
                work.run(number, &cancel, &ended);
            }
        });
        match thread {
            Ok(thread) => {
                *running = Some(Running {
                    cancel,
                    ended,
                    thread,
                });
                Ok(())
            }
            Err(error) => {
                self.work.report(state);
                Err(ErrorInfo::from_io(&error))
            }
        }
    }

    /// Keeps what was downloaded. Also for the moment in which AI is turned off, because an
    /// answer that is already arriving does not pass the gate again.
    pub fn pause(&self) {
        // Held until all is told, so that a removal does not come in between.
        let running = lock(&self.running);
        if !halt(running.as_ref()) {
            self.work.report(self.work.on_disk());
        }
    }

    /// For a program that is not the one that was installed. The user can install it anew.
    pub fn discard_program(&self) {
        self.discard(|piece| {
            if piece.is_program {
                let _ = fs::remove_dir_all(&piece.place);
            }
        });
    }

    /// For a model that the program cannot read. The next installation compares its files with
    /// their checksums, and downloads only those that are damaged.
    pub fn discard_model(&self) {
        self.discard(|piece| {
            if !piece.is_program {
                let _ = fs::rename(&piece.place, &piece.part);
            }
        });
    }

    fn discard(&self, remove: impl FnMut(&Piece)) {
        let mut running = lock(&self.running);
        if running.as_ref().is_some_and(Running::is_active) {
            return;
        }
        stop(&mut running);
        self.work.pieces().iter().for_each(remove);
        let failed = self.work.failed(ErrorCode::VerificationFailed.into());
        self.work.report(failed);
    }

    /// Deletes what was downloaded, but nothing that an older version uses.
    pub fn cancel(&self) -> Result<()> {
        let mut running = lock(&self.running);
        stop(&mut running);
        if self.files().is_some() {
            return Ok(());
        }
        let mut older = self.work.older();
        older.retain(|path| was_installed(path));
        if older.is_empty() {
            return self.work.remove();
        }
        // The older version may have the same model with another program, or the other way round.
        let (models, programs): (Vec<_>, Vec<_>) = older.iter().partition(|path| {
            let mut entries = fs::read_dir(path).into_iter().flatten().flatten();
            entries.any(|entry| entry.path().extension().is_some_and(|e| e == "gguf"))
        });
        let mut unneeded = vec![];
        for piece in self.work.pieces() {
            if piece.is_program {
                unneeded.push(unpacked(&piece.place));
            }
            let others = if piece.is_program { &programs } else { &models };
            if !others.is_empty() {
                unneeded.push(piece.place);
            }
            unneeded.push(piece.part);
        }
        let mut removed = Ok(());
        for path in unneeded {
            if let Err(error) = delete(&path) {
                removed = Err(self.work.disk(&error));
            }
        }
        self.work.report(self.work.on_disk());
        removed
    }

    /// Deletes everything that was installed. The server must not run, because it keeps the
    /// files open.
    pub fn remove(&self) -> Result<()> {
        let mut running = lock(&self.running);
        stop(&mut running);
        self.work.remove()
    }
}

impl Drop for Installer {
    /// Tells nothing: this can happen on the thread of the download, while it tells a state.
    fn drop(&mut self) {
        halt(lock(&self.running).as_ref());
    }
}

/// Returns whether the download has ended, for which this waits only a moment.
fn halt(running: Option<&Running>) -> bool {
    let Some(running) = running.filter(|running| !running.thread.is_finished()) else {
        return true;
    };
    running.cancel.cancel();
    let began = Instant::now();
    while !running.thread.is_finished() {
        if began.elapsed() > STOP {
            return false;
        }
        thread::sleep(STOP / 20);
    }
    true
}

/// Until nothing uses the files any more.
fn stop(running: &mut Option<Running>) {
    if let Some(running) = running.take() {
        running.cancel.cancel();
        let _ = running.thread.join();
    }
}

impl Work {
    fn state(&self) -> MutexGuard<'_, LocalModel> {
        lock(&self.state)
    }

    fn report(&self, state: LocalModel) {
        let _telling = lock(&self.telling);
        self.tell(state);
    }

    /// Only while `telling` is locked.
    fn tell(&self, state: LocalModel) {
        self.state().clone_from(&state);
        (self.changed)(state);
    }

    /// From now on, an earlier download that has not ended yet tells nothing more.
    fn begin(&self) -> u32 {
        let state = self.downloading();
        let mut number = lock(&self.telling);
        *number += 1;
        self.tell(state);
        *number
    }

    /// Of a download. Nothing after it was cancelled: the user sees a pause already, while the
    /// thread may still wait for the disk.
    fn progress(&self, cancel: &CancelToken, state: LocalModel) {
        let _telling = lock(&self.telling);
        if !cancel.is_cancelled() {
            self.tell(state);
        }
    }

    fn remove(&self) -> Result<()> {
        let mut removed = Ok(());
        for name in self.own().into_iter().chain(self.listed()) {
            if let Err(error) = delete(&self.root.join(name)) {
                removed = Err(self.disk(&error));
            }
        }
        if removed.is_ok() {
            let _ = fs::remove_file(self.root.join(LIST));
            // Fails when there is something else in it.
            let _ = fs::remove_dir(&self.root);
        }
        self.report(self.on_disk());
        removed
    }

    /// The program is the last one.
    fn pieces(&self) -> [Piece; 3] {
        let Catalog {
            folder,
            files,
            program,
        } = self.catalog;
        let folder = self.root.join(folder);
        let of_model = |file: RemoteFile| Piece {
            file,
            part: folder.join(format!("{}.part", file.name)),
            place: folder.join(file.name),
            is_program: false,
        };
        let [model, vision] = files;
        [
            of_model(model),
            of_model(vision),
            Piece {
                file: program.archive,
                part: self.root.join(format!("{}.part", program.archive.name)),
                place: self.root.join(program.folder),
                is_program: true,
            },
        ]
    }

    fn is_installed(&self, piece: &Piece) -> bool {
        if piece.is_program {
            program::is_present(&piece.place, self.catalog.program.files)
        } else {
            length(&piece.place) == piece.file.bytes
        }
    }

    fn done(&self) -> u64 {
        let of = |piece: &Piece| {
            if self.is_installed(piece) {
                piece.file.bytes
            } else {
                length(&piece.part).min(piece.file.bytes)
            }
        };
        self.pieces().iter().map(of).sum()
    }

    fn on_disk(&self) -> LocalModel {
        let pieces = self.pieces();
        if pieces.iter().all(|piece| self.is_installed(piece)) {
            return LocalModel::Installed {
                bytes: self.catalog.installed_bytes() as f64,
            };
        }
        let total = self.catalog.download_bytes();
        let done = self.done();
        let begun = |piece: &Piece| !self.is_installed(piece) && length(&piece.part) > 0;
        if !pieces.iter().any(begun) && self.older().iter().any(|path| was_installed(path)) {
            LocalModel::Outdated {
                bytes: self
                    .listed()
                    .iter()
                    .map(|name| bytes_in(&self.root.join(name)))
                    .sum::<u64>() as f64,
                download_bytes: (total - done) as f64,
            }
        } else if done == 0 {
            LocalModel::NotInstalled {
                download_bytes: total as f64,
            }
        } else {
            LocalModel::Paused {
                done_bytes: done as f64,
                total_bytes: total as f64,
            }
        }
    }

    /// Names of everything that this version makes.
    fn own(&self) -> [String; 4] {
        let Catalog {
            folder, program, ..
        } = self.catalog;
        [
            folder.into(),
            program.folder.into(),
            format!("{}.new", program.folder),
            format!("{}.part", program.archive.name),
        ]
    }

    /// Names of everything that any version made and that is still there.
    fn listed(&self) -> Vec<String> {
        let list = fs::read_to_string(self.root.join(LIST)).unwrap_or_default();
        let ours = |name: &&str| {
            let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
            !name.starts_with('.') && name.chars().all(known) && !name.is_empty()
        };
        let names = list.lines().filter(ours);
        let there = names.filter(|name| self.root.join(name).symlink_metadata().is_ok());
        there.map(Into::into).collect()
    }

    /// Before anything new is made.
    fn write_list(&self) -> io::Result<()> {
        let mut names = Vec::from(self.own());
        names.extend(self.older_names());
        let new = self.root.join(format!("{LIST}.new"));
        fs::write(&new, names.join("\n"))?;
        fs::rename(new, self.root.join(LIST))
    }

    fn older_names(&self) -> Vec<String> {
        let own = self.own();
        let mut names = self.listed();
        names.retain(|name| !own.contains(name));
        names
    }

    fn older(&self) -> Vec<PathBuf> {
        let names = self.older_names();
        names.iter().map(|name| self.root.join(name)).collect()
    }

    /// What cannot be deleted now is deleted at the next start.
    fn remove_older(&self) {
        for path in self.older() {
            let _ = delete(&path);
        }
    }

    /// The application may have ended at any point of an installation.
    fn remove_leftovers(&self) {
        for piece in self.pieces() {
            if piece.is_program {
                let _ = delete(&unpacked(&piece.place));
            }
            if self.is_installed(&piece) {
                let _ = delete(&piece.part);
            }
        }
    }

    fn downloading(&self) -> LocalModel {
        LocalModel::Downloading {
            done_bytes: self.done() as f64,
            total_bytes: self.catalog.download_bytes() as f64,
        }
    }

    fn failed(&self, error: ErrorInfo) -> LocalModel {
        LocalModel::Failed {
            error,
            done_bytes: self.done() as f64,
            total_bytes: self.catalog.download_bytes() as f64,
        }
    }

    fn run(&self, number: u32, cancel: &CancelToken, ended: &AtomicBool) {
        let result = self.install(cancel);
        ended.store(true, Ordering::SeqCst);
        let state = match result {
            Err(error) if !cancel.is_cancelled() => self.failed(error),
            _ => self.on_disk(),
        };
        let last = lock(&self.telling);
        if *last == number {
            self.tell(state);
        }
    }

    fn install(&self, cancel: &CancelToken) -> Result<()> {
        let folder = self.root.join(self.catalog.folder);
        fs::create_dir_all(folder)
            .and_then(|()| self.write_list())
            .map_err(|error| self.disk(&error))?;
        let mut pieces = Vec::from(self.pieces());
        pieces.retain(|piece| !self.is_installed(piece));
        // Ended before they were checked, or the program could not read them.
        for piece in &pieces {
            if length(&piece.part) == piece.file.bytes {
                self.progress(cancel, LocalModel::Verifying);
                self.verify(piece, cancel)?;
            }
        }
        pieces.retain(|piece| !self.is_installed(piece));
        let missing = self.catalog.download_bytes() - self.done();
        if (self.free_space)(&self.root).is_some_and(|free| free < missing + RESERVE) {
            return Err(ErrorInfo::from(ErrorCode::DiskFull).at(self.root.to_string_lossy()));
        }
        for piece in &pieces {
            self.download(piece, cancel)?;
        }
        cancel.check()?;
        self.progress(cancel, LocalModel::Verifying);
        // All of them, so that the next attempt fetches every damaged one from the other mirror.
        let mut intact = true;
        for piece in &pieces {
            intact &= self.verify(piece, cancel)?;
        }
        if !intact {
            return Err(ErrorCode::VerificationFailed.into());
        }
        self.remove_older();
        Ok(())
    }

    /// Goes on until the file has its full length, with the other mirror after each failure.
    fn download(&self, piece: &Piece, cancel: &CancelToken) -> Result<()> {
        let mut failures = 0;
        loop {
            let before = length(&piece.part);
            if before == piece.file.bytes {
                return Ok(());
            }
            let Err(error) = self.fetch(piece, cancel) else {
                continue;
            };
            let after = length(&piece.part);
            let elsewhere = matches!(
                error.code,
                ErrorCode::Network | ErrorCode::RateLimited | ErrorCode::Offline
            );
            failures = if after > before { 1 } else { failures + 1 };
            if !elsewhere || failures >= ATTEMPTS {
                return Err(error);
            }
            self.change_mirror();
            let until = Instant::now() + self.patience * (1 << (failures - 1));
            while Instant::now() < until {
                cancel.check()?;
                thread::sleep(LOOK.min(self.patience));
            }
        }
    }

    fn change_mirror(&self) {
        self.mirror.fetch_add(1, Ordering::Relaxed);
    }

    /// One answer of one mirror, added to what is there. Fails unless the file is complete.
    fn fetch(&self, piece: &Piece, cancel: &CancelToken) -> Result<()> {
        let Piece { file, part, .. } = piece;
        let mut done = length(part);
        if done > file.bytes {
            fs::remove_file(part).map_err(|error| self.disk(&error))?;
            done = 0;
        }
        let address = file.addresses[self.mirror.load(Ordering::Relaxed) % file.addresses.len()];
        let mut answer = self.get(address, done, cancel)?;
        // A server that ignores the range sends the file from its beginning.
        let start = match answer.status {
            206 if starts_at(&answer, done) => done,
            200 => 0,
            429 => return Err(ErrorCode::RateLimited.into()),
            _ => return Err(ErrorCode::Network.into()),
        };
        // Such as the page on which a public network asks to sign in.
        let expected = file.bytes - start;
        let announced = answer.header("content-length").map(str::parse);
        let certain = announced == Some(Ok(expected));
        if !certain && (announced.is_some() || done > 0) {
            return Err(ErrorCode::Network.into());
        }

        let mut to = File::options()
            .create(true)
            .write(true)
            .truncate(start == 0)
            .open(part)
            .map_err(|error| self.disk(&error))?;
        to.seek(SeekFrom::Start(start))
            .map_err(|error| self.disk(&error))?;
        let mut left = expected;
        let mut unsynced = 0;
        let mut buffer = vec![0; 256 << 10];
        let mut reported = Instant::now();
        while left > 0 {
            cancel.check()?;
            let most = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
            let read = match answer.body.read(&mut buffer[..most]) {
                Ok(0) => {
                    if !certain {
                        // It may have been anything.
                        to.set_len(0).map_err(|error| self.disk(&error))?;
                    }
                    return Err(ErrorCode::Network.into());
                }
                Ok(read) => read,
                Err(_) => {
                    cancel.check()?;
                    return Err(ErrorCode::Network.into());
                }
            };
            to.write_all(&buffer[..read])
                .map_err(|error| self.disk(&error))?;
            left -= read as u64;
            unsynced += read as u64;
            if unsynced >= SYNC {
                unsynced = 0;
                to.sync_data().map_err(|error| self.disk(&error))?;
            }
            if reported.elapsed() >= REPORT {
                reported = Instant::now();
                self.progress(cancel, self.downloading());
            }
        }
        to.sync_all().map_err(|error| self.disk(&error))
    }

    /// Follows redirects itself: only to encrypted addresses, and with nothing but the range.
    fn get(&self, address: &str, from: u64, cancel: &CancelToken) -> Result<Response> {
        let mut url = address.to_owned();
        for _ in 0..=MOST_REDIRECTS {
            let range = (from > 0).then(|| ("range".into(), format!("bytes={from}-")));
            let request = Request {
                method: Method::Get,
                url: url.clone(),
                headers: range.into_iter().collect(),
                body: Vec::new(),
                quiet: Some(self.quiet),
            };
            let answer = self.http.send(&request, cancel)?;
            if !matches!(answer.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(answer);
            }
            url = answer
                .header("location")
                .and_then(|location| target(&url, location))
                .ok_or(ErrorCode::Network)?;
        }
        Err(ErrorCode::Network.into())
    }

    /// Puts the file in its place, or deletes it when it is damaged.
    fn verify(&self, piece: &Piece, cancel: &CancelToken) -> Result<bool> {
        let Piece {
            file, part, place, ..
        } = piece;
        let failed = |error: io::Error| self.disk(&error);
        let digest = digest(File::open(part).map_err(failed)?, cancel)?;
        let intact = digest == file.sha256
            && if piece.is_program {
                self.unpack(part, place, cancel)?
            } else {
                patiently(cancel, || fs::rename(part, place)).map_err(failed)?;
                return Ok(true);
            };
        patiently(cancel, || delete(part)).map_err(failed)?;
        if !intact {
            self.change_mirror();
        }
        Ok(intact)
    }

    /// The folder appears complete or not at all.
    fn unpack(&self, archive: &Path, place: &Path, cancel: &CancelToken) -> Result<bool> {
        let unpacked = unpacked(place);
        for old in [place, &unpacked] {
            patiently(cancel, || delete(old)).map_err(|error| self.disk(&error))?;
        }
        let files = self.catalog.program.files;
        let intact = program::extract(archive, files, &unpacked, cancel)?;
        if intact {
            patiently(cancel, || fs::rename(&unpacked, place))
                .map_err(|error| self.disk(&error))?;
        }
        Ok(intact)
    }

    fn disk(&self, error: &io::Error) -> ErrorInfo {
        ErrorInfo::from_io(error).at(self.root.to_string_lossy())
    }
}

/// Where the archive is unpacked.
fn unpacked(place: &Path) -> PathBuf {
    place.with_added_extension("new")
}

/// Whether an older version has more here than the beginning of a download.
fn was_installed(path: &Path) -> bool {
    let unfinished = |path: &Path| {
        let extension = path.extension().unwrap_or_default();
        extension == "part" || extension == "new"
    };
    let mut entries = fs::read_dir(path).into_iter().flatten().flatten();
    !unfinished(path) && entries.any(|entry| !unfinished(&entry.path()))
}

/// A link is deleted, not what it points to.
fn delete(path: &Path) -> io::Result<()> {
    let result = match path.symlink_metadata() {
        Ok(data) if data.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path).or_else(|_| fs::remove_dir(path)),
        Err(error) => Err(error),
    };
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Changes a new file or folder, which a virus scanner may be reading.
fn patiently(cancel: &CancelToken, change: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let began = Instant::now();
    loop {
        let result = change();
        let busy = result.as_ref().is_err_and(|error| {
            let code = ErrorInfo::from_io(error).code;
            matches!(code, ErrorCode::AccessDenied | ErrorCode::InUse)
        });
        if !busy || cancel.is_cancelled() || began.elapsed() > BUSY {
            return result;
        }
        thread::sleep(LOOK);
    }
}

fn starts_at(answer: &Response, position: u64) -> bool {
    let range = answer.header("content-range").unwrap_or_default();
    range.starts_with(&format!("bytes {position}-"))
}

fn target(from: &str, location: &str) -> Option<String> {
    if location.starts_with("https://") {
        return Some(location.into());
    }
    let host = from.strip_prefix("https://")?.split('/').next()?;
    (location.starts_with('/') && !location.starts_with("//"))
        .then(|| format!("https://{host}{location}"))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Of a file, or of everything in a folder.
fn bytes_in(path: &Path) -> u64 {
    match fs::read_dir(path) {
        Ok(entries) => entries.flatten().map(|entry| bytes_in(&entry.path())).sum(),
        Err(_) => length(path),
    }
}

#[cfg(test)]
#[path = "install_tests.rs"]
pub(crate) mod tests;
