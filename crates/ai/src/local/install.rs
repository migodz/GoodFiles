//! Downloads the local model and the program that runs it, in pieces when it has to be, and
//! checks them.
//!
//! What the disk holds is the state: a file is called `<name>.part` until its checksum was
//! found right, so nothing has to be read again when the application starts.

use super::catalog::{Catalog, RemoteFile};
use super::{ModelFiles, digest, length, program, system};
use crate::http::{Http, Method, Request, Response};
use gf_contracts::ai::LocalModel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Result};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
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
/// Attempts in a row that bring nothing, over all mirrors.
const ATTEMPTS: u32 = 4;
const MOST_REDIRECTS: usize = 5;

type Listener = Box<dyn Fn(LocalModel) + Send + Sync>;

/// Its calls wait for the disk and for the download to stop, so none belongs on the interface
/// thread.
pub struct Installer {
    work: Arc<Work>,
    /// The download that runs. Locked for as long as one of the calls below takes.
    running: Mutex<Option<Running>>,
}

struct Running {
    cancel: CancelToken,
    thread: JoinHandle<()>,
}

struct Work {
    http: Arc<dyn Http>,
    catalog: Catalog,
    root: PathBuf,
    free_space: fn(&Path) -> Option<u64>,
    /// Pause after an attempt that brought nothing; doubles with each.
    patience: Duration,
    /// Where the next attempt goes.
    mirror: AtomicUsize,
    state: Mutex<LocalModel>,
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
    /// `folder` belongs to the models alone. `changed` receives every new state, on the thread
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
            mirror: AtomicUsize::new(system::nearest() as usize),
            state: Mutex::new(LocalModel::Verifying),
            changed: Box::new(changed),
        })
    }

    fn with(work: Work) -> Self {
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

    /// `None` until everything is installed.
    pub fn files(&self) -> Option<ModelFiles> {
        let installed = matches!(*self.work.state(), LocalModel::Installed { .. });
        let [model, vision, program] = self.work.pieces().map(|piece| piece.place);
        installed.then_some(ModelFiles {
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
        if running.as_ref().is_some_and(|r| !r.thread.is_finished()) || self.files().is_some() {
            return Ok(());
        }
        let cancel = CancelToken::new();
        let before = self.work.state().clone();
        self.work.report(self.work.downloading());
        let thread = thread::Builder::new().name("model download".into()).spawn({
            let (work, cancel) = (self.work.clone(), cancel.clone());
            move || work.run(&cancel)
        });
        match thread {
            Ok(thread) => *running = Some(Running { cancel, thread }),
            Err(error) => {
                self.work.report(before);
                return Err(ErrorInfo::from_io(&error));
            }
        }
        Ok(())
    }

    /// Keeps what was downloaded. Also for the moment in which AI is turned off, because an
    /// answer that is already arriving does not pass the gate again.
    pub fn pause(&self) {
        stop(&mut lock(&self.running));
    }

    /// For a program that is not the one that was installed. The user can install it anew.
    pub fn discard_program(&self) {
        let running = lock(&self.running);
        if running.as_ref().is_some_and(|r| !r.thread.is_finished()) {
            return;
        }
        let [.., program] = self.work.pieces();
        let _ = fs::remove_dir_all(&program.place);
        self.work.fail(ErrorCode::VerificationFailed.into());
    }

    /// Deletes everything. The server must not run, because it keeps the files open.
    pub fn remove(&self) -> Result<()> {
        let mut running = lock(&self.running);
        stop(&mut running);
        let removed = match fs::remove_dir_all(&self.work.root) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(self.work.disk(&error)),
            _ => Ok(()),
        };
        self.work.report(self.work.on_disk());
        removed
    }
}

impl Drop for Installer {
    fn drop(&mut self) {
        self.pause();
    }
}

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
        self.state().clone_from(&state);
        (self.changed)(state);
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
        let begun = pieces.iter().any(|piece| length(&piece.part) > 0);
        if !begun && self.older().iter().any(|path| was_installed(path)) {
            LocalModel::Outdated {
                bytes: bytes_in(&self.root) as f64,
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

    /// Everything that does not belong to this version.
    fn older(&self) -> Vec<PathBuf> {
        let folder = self.root.join(self.catalog.folder);
        let [.., program] = self.pieces();
        let unpacked = unpacked(&program.place);
        let own = [folder, program.part, program.place, unpacked];
        let entries = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let paths = entries.map(|entry| entry.path());
        paths.filter(|path| !own.contains(path)).collect()
    }

    /// What cannot be deleted now is deleted at the next start.
    fn remove_older(&self) {
        for path in self.older() {
            let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
        }
    }

    fn downloading(&self) -> LocalModel {
        LocalModel::Downloading {
            done_bytes: self.done() as f64,
            total_bytes: self.catalog.download_bytes() as f64,
        }
    }

    fn fail(&self, error: ErrorInfo) {
        self.report(LocalModel::Failed {
            error,
            done_bytes: self.done() as f64,
            total_bytes: self.catalog.download_bytes() as f64,
        });
    }

    fn run(&self, cancel: &CancelToken) {
        match self.install(cancel) {
            Err(error) if !cancel.is_cancelled() => self.fail(error),
            _ => self.report(self.on_disk()),
        }
    }

    fn install(&self, cancel: &CancelToken) -> Result<()> {
        let folder = self.root.join(self.catalog.folder);
        fs::create_dir_all(folder).map_err(|error| self.disk(&error))?;
        let missing = self.catalog.download_bytes() - self.done();
        if (self.free_space)(&self.root).is_some_and(|free| free < missing + RESERVE) {
            return Err(ErrorInfo::from(ErrorCode::DiskFull).at(self.root.to_string_lossy()));
        }
        let mut pieces = Vec::from(self.pieces());
        pieces.retain(|piece| !self.is_installed(piece));
        for piece in &pieces {
            self.download(piece, cancel)?;
        }
        self.report(LocalModel::Verifying);
        // All of them, so that the next attempt fetches every damaged one from the other mirror.
        let mut intact = true;
        for piece in &pieces {
            intact &= self.verify(piece, cancel)?;
        }
        if !intact {
            self.change_mirror();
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
        if announced.is_some_and(|length| length != Ok(expected)) {
            return Err(ErrorCode::Network.into());
        }

        let mut to = File::options()
            .create(true)
            .append(true)
            .open(part)
            .map_err(|error| self.disk(&error))?;
        if start == 0 {
            to.set_len(0).map_err(|error| self.disk(&error))?;
        }
        let mut left = expected;
        let mut buffer = vec![0; 256 << 10];
        let mut reported = Instant::now();
        while left > 0 {
            cancel.check()?;
            let most = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
            let read = match answer.body.read(&mut buffer[..most]) {
                Ok(0) => return Err(ErrorCode::Network.into()),
                Ok(read) => read,
                Err(_) => {
                    cancel.check()?;
                    return Err(ErrorCode::Network.into());
                }
            };
            to.write_all(&buffer[..read])
                .map_err(|error| self.disk(&error))?;
            left -= read as u64;
            if reported.elapsed() >= REPORT {
                reported = Instant::now();
                self.report(self.downloading());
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
        let failed = |error: std::io::Error| self.disk(&error);
        let digest = digest(File::open(part).map_err(failed)?, cancel)?;
        let intact = digest == file.sha256
            && if piece.is_program {
                self.unpack(part, place, cancel)?
            } else {
                rename(part, place, cancel).map_err(failed)?;
                return Ok(true);
            };
        fs::remove_file(part).map_err(failed)?;
        Ok(intact)
    }

    /// The folder appears complete or not at all.
    fn unpack(&self, archive: &Path, place: &Path, cancel: &CancelToken) -> Result<bool> {
        let unpacked = unpacked(place);
        for old in [place, &unpacked] {
            match fs::remove_dir_all(old) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(self.disk(&error)),
                _ => {}
            }
        }
        let files = self.catalog.program.files;
        let intact = program::extract(archive, files, &unpacked, cancel)?;
        if intact {
            rename(&unpacked, place, cancel).map_err(|error| self.disk(&error))?;
        }
        Ok(intact)
    }

    fn disk(&self, error: &std::io::Error) -> ErrorInfo {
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

fn rename(from: &Path, to: &Path, cancel: &CancelToken) -> std::io::Result<()> {
    let began = Instant::now();
    loop {
        let result = fs::rename(from, to);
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
pub(super) mod tests;
