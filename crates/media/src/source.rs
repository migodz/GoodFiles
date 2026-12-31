//! Reads a file for the separate process and tells a location that does not answer from
//! contents that nobody can read.

use gf_contracts::{ErrorCode, ErrorInfo};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant, SystemTime};

const BLOCK: usize = 256 << 10;
/// Enough for the size of most pictures. Reading on doubles it, up to [`BLOCK`].
const FIRST_BLOCK: usize = 32 << 10;
/// A sleeping disk or a slow connection needs some seconds.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// A buffer, where to begin and how much to read.
type Ask = (Vec<u8>, u64, usize);
type Work = Box<dyn FnMut(&mut Vec<u8>, u64, usize) -> io::Result<()> + Send>;

/// A file once its location has answered.
pub struct Opened {
    pub length: u64,
    pub modified: Option<SystemTime>,
    /// Appends the block that begins here and has this length.
    pub read: Work,
}

/// The file is read on a thread of its own, because nothing can interrupt a read. While it
/// waits, the process says that it is alive.
pub struct Source<'a> {
    ask: SyncSender<Ask>,
    answer: Receiver<(Vec<u8>, io::Result<()>)>,
    alive: &'a dyn Fn(),
    length: u64,
    modified: Option<SystemTime>,
    position: u64,
    block: Vec<u8>,
    block_start: u64,
    next_block: usize,
    trouble: Trouble,
    patience: Duration,
}

/// What went wrong while reading, which libraries report as damaged contents, and how long the
/// work on the file has taken.
#[derive(Clone, Default)]
pub struct Trouble(Rc<Progress>);

struct Progress {
    error: RefCell<Option<ErrorInfo>>,
    /// Reading fails when the work has taken longer.
    most: Duration,
    /// Work until it was counted last, without waiting for the location of the file.
    done: Cell<Duration>,
    counted: Cell<Instant>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            error: RefCell::default(),
            most: Duration::MAX,
            done: Cell::default(),
            counted: Cell::new(Instant::now()),
        }
    }
}

impl Trouble {
    /// Ends the work on a file after this time. A small file can refer to the same contents
    /// thousands of times, or unpack to more than fits on a disk.
    pub fn within(most: Duration) -> Self {
        Self(Rc::new(Progress {
            most,
            ..Progress::default()
        }))
    }

    pub fn take(&self) -> Option<ErrorInfo> {
        self.0.error.take()
    }

    fn keep(&self, error: ErrorInfo) {
        self.0.error.borrow_mut().get_or_insert(error);
    }

    pub fn most(&self) -> Duration {
        self.0.most
    }

    /// How long the work has taken. Must be asked every few seconds.
    pub fn worked(&self) -> Duration {
        // The application ends the process when a step takes longer, so more than that is a
        // computer that slept.
        const LONGEST_STEP: Duration = Duration::from_secs(10);
        let now = Instant::now();
        let step = now - self.0.counted.replace(now);
        let done = self.0.done.get() + step.min(LONGEST_STEP);
        self.0.done.set(done);
        done
    }

    pub fn is_late(&self) -> bool {
        self.worked() > self.0.most
    }

    /// The time since the work was counted last was spent waiting.
    fn waited(&self) {
        self.0.counted.set(Instant::now());
    }
}

impl<'a> Source<'a> {
    /// Fails with `unsupported` for a folder, and with `onlyInCloud` instead of downloading.
    /// These checks are made here and not by the application, because a location that does not
    /// answer holds up even them.
    pub fn open(path: &Path, alive: &'a dyn Fn(), trouble: Trouble) -> Result<Self, ErrorInfo> {
        let path = path.to_owned();
        Self::start(move || open(&path), PATIENCE, alive, trouble)
    }

    /// Like [`Source::open`] for something else than a file, or with another time after which a
    /// location that is silent counts as offline.
    pub fn start(
        open: impl FnOnce() -> Result<Opened, ErrorInfo> + Send + 'static,
        patience: Duration,
        alive: &'a dyn Fn(),
        trouble: Trouble,
    ) -> Result<Self, ErrorInfo> {
        let (send, opened) = sync_channel(1);
        let (ask, asked) = sync_channel(1);
        let (reply, answer) = sync_channel(1);
        let thread = std::thread::Builder::new().name("read".into());
        let started = thread.spawn(move || match open() {
            Ok(file) => {
                let _ = send.send(Ok((file.length, file.modified)));
                work(&asked, &reply, file.read);
            }
            Err(error) => drop(send.send(Err(error))),
        });
        started.map_err(|error| ErrorInfo::from_io(&error))?;
        let known = wait(&opened, patience, alive);
        let (length, modified) = known.map_err(|error| ErrorInfo::from_io(&error))??;
        Ok(Self {
            ask,
            answer,
            alive,
            length,
            modified,
            position: 0,
            block: Vec::with_capacity(FIRST_BLOCK),
            block_start: 0,
            next_block: FIRST_BLOCK,
            trouble,
            patience,
        })
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    /// When the file was changed last, if its location tells.
    pub fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// The part of the current block that begins at the position.
    fn rest(&self) -> &[u8] {
        let start = self.position.checked_sub(self.block_start);
        let start = start.and_then(|start| usize::try_from(start).ok());
        start
            .and_then(|start| self.block.get(start..))
            .unwrap_or_default()
    }

    fn load(&mut self) -> io::Result<()> {
        // After a jump little may be needed: a list at the end, or a sound at many places.
        let goes_on = self.position == self.block_start + self.block.len() as u64;
        if !goes_on && self.position > 0 {
            self.next_block = FIRST_BLOCK;
        }
        let mut block = std::mem::take(&mut self.block);
        block.clear();
        let gone = |_| io::Error::from(io::ErrorKind::BrokenPipe);
        let ask = (block, self.position, self.next_block);
        self.ask.send(ask).map_err(gone)?;
        let answer = wait(&self.answer, self.patience, self.alive);
        self.trouble.waited();
        let (block, result) = answer?;
        // A slow location that keeps answering makes progress, too.
        (self.alive)();
        result?;
        self.block = block;
        self.block_start = self.position;
        self.next_block = (self.next_block * 2).min(BLOCK);
        Ok(())
    }
}

fn work(asked: &Receiver<Ask>, reply: &SyncSender<(Vec<u8>, io::Result<()>)>, mut read: Work) {
    while let Ok((mut block, start, length)) = asked.recv() {
        let result = read(&mut block, start, length);
        if reply.send((block, result)).is_err() {
            return;
        }
    }
}

pub fn wait<T>(answer: &Receiver<T>, patience: Duration, alive: &dyn Fn()) -> io::Result<T> {
    let mut left = patience;
    while !left.is_zero() {
        let step = left.min(Duration::from_secs(1));
        match answer.recv_timeout(step) {
            Ok(answer) => return Ok(answer),
            Err(RecvTimeoutError::Timeout) => alive(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
        left -= step;
    }
    Err(io::ErrorKind::NetworkDown.into())
}

fn open(path: &Path) -> Result<Opened, ErrorInfo> {
    let failed = |error: io::Error| ErrorInfo::from_io(&error);
    let metadata = std::fs::metadata(path).map_err(failed)?;
    if metadata.is_dir() {
        return Err(ErrorCode::Unsupported.into());
    }
    if only_in_cloud(&metadata) {
        return Err(ErrorCode::OnlyInCloud.into());
    }
    let mut file = File::open(path).map_err(failed)?;
    Ok(Opened {
        length: metadata.len(),
        modified: metadata.modified().ok(),
        read: Box::new(move |block, start, length| {
            file.seek(SeekFrom::Start(start))?;
            file.by_ref().take(length as u64).read_to_end(block)?;
            Ok(())
        }),
    })
}

/// Reading such a file would download it.
#[cfg(windows)]
pub fn only_in_cloud(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    };
    let recalled = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0;
    metadata.file_attributes() & recalled != 0
}

/// Other systems only run the tests, in which a mode that no ordinary file has stands for it.
#[cfg(not(windows))]
pub fn only_in_cloud(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    const STICKY: u32 = 0o1000;
    metadata.permissions().mode() & STICKY != 0
}

impl Read for Source<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.rest().is_empty() && self.position < self.length {
            if self.trouble.is_late() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if let Err(error) = self.load() {
                self.trouble.keep(ErrorInfo::from_io(&error));
                return Err(error);
            }
        }
        let rest = self.rest();
        let count = rest.len().min(into.len());
        into[..count].copy_from_slice(&rest[..count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for Source<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.length.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

/// Reads the whole file, unless it is longer than `limit`.
pub fn whole(source: &mut Source, limit: u64) -> io::Result<Result<Vec<u8>, ErrorCode>> {
    if source.len() > limit {
        return Ok(Err(ErrorCode::TooLarge));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(source.len()).unwrap_or(0));
    source.take(limit).read_to_end(&mut bytes)?;
    Ok(Ok(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_are_read_in_any_order() {
        let path = std::env::temp_dir().join(format!("gf-source-{}", std::process::id()));
        let contents: Vec<u8> = (0..700_001_u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&path, &contents).unwrap();
        let mut source = Source::open(&path, &|| {}, Trouble::default()).unwrap();
        assert_eq!(source.len(), contents.len() as u64);
        let mut part = [0; 1000];
        for start in [600_000, 0, 261_900, 262_144] {
            source.seek(SeekFrom::Start(start as u64)).unwrap();
            source.read_exact(&mut part).unwrap();
            assert_eq!(part, contents[start..][..1000]);
        }
        source.rewind().unwrap();
        let all = whole(&mut source, 1 << 20).unwrap();
        assert!(all == Ok(contents));
        source.rewind().unwrap();
        assert_eq!(whole(&mut source, 1000).unwrap(), Err(ErrorCode::TooLarge));
        assert_eq!(source.seek(SeekFrom::End(5)).unwrap(), 700_006);
        assert_eq!(source.read(&mut part).unwrap(), 0);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_missing_file_is_named_as_such() {
        let missing = Source::open(Path::new("gf-missing"), &|| {}, Trouble::default());
        assert_eq!(missing.err().unwrap().code, ErrorCode::NotFound);
    }

    #[test]
    fn a_folder_and_a_file_in_the_cloud_are_not_opened() {
        let open = |path: &Path| Source::open(path, &|| {}, Trouble::default());
        let folder = open(&std::env::temp_dir());
        assert_eq!(folder.err().unwrap().code, ErrorCode::Unsupported);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = std::env::temp_dir().join(format!("gf-cloud-{}", std::process::id()));
            std::fs::write(&path, "text").unwrap();
            let mode = std::fs::Permissions::from_mode(0o1644);
            std::fs::set_permissions(&path, mode).unwrap();
            let cloud = open(&path);
            std::fs::remove_file(path).unwrap();
            assert_eq!(cloud.err().unwrap().code, ErrorCode::OnlyInCloud);
        }
    }

    /// Contents of zeros in blocks, each of which needs this long.
    fn slow(length: u64, each: Duration) -> impl FnOnce() -> Result<Opened, ErrorInfo> {
        move || {
            Ok(Opened {
                length,
                modified: None,
                read: Box::new(move |block, start, size| {
                    std::thread::sleep(each);
                    let rest = usize::try_from(length - start).unwrap();
                    block.resize(rest.min(size), 0);
                    Ok(())
                }),
            })
        }
    }

    #[test]
    fn every_block_shows_that_reading_goes_on() {
        let told = Cell::new(0);
        let alive = || told.set(told.get() + 1);
        let file = slow(7 * FIRST_BLOCK as u64, Duration::from_millis(1));
        let mut source = Source::start(file, PATIENCE, &alive, Trouble::default()).unwrap();
        whole(&mut source, 1 << 30).unwrap().unwrap();
        assert_eq!(told.get(), 3);
    }

    #[test]
    fn work_on_a_file_ends_but_waiting_for_it_does_not_count() {
        const MOST: Duration = Duration::from_millis(400);
        let length = 4 * FIRST_BLOCK as u64;
        let read = |busy: bool| {
            let trouble = Trouble::within(MOST);
            let file = slow(length, Duration::from_millis(300));
            let mut source = Source::start(file, PATIENCE, &|| {}, trouble.clone()).unwrap();
            source.read_exact(&mut vec![0; FIRST_BLOCK]).unwrap();
            if busy {
                std::thread::sleep(MOST);
            }
            let rest = source.read_to_end(&mut vec![]);
            // The file itself is all right.
            assert_eq!(trouble.take(), None);
            assert_eq!(trouble.is_late(), busy);
            rest.map_err(|error| error.kind())
        };
        assert_eq!(read(false), Ok(3 * FIRST_BLOCK));
        assert_eq!(read(true), Err(io::ErrorKind::TimedOut));
    }

    #[test]
    fn a_slow_answer_keeps_the_process_alive() {
        let (send, answer) = sync_channel(1);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let _ = send.send(7);
        });
        let told = Cell::new(0);
        let answer = wait(&answer, PATIENCE, &|| told.set(told.get() + 1)).unwrap();
        assert_eq!((answer, told.get()), (7, 1));
    }

    #[test]
    fn a_location_that_never_answers_is_offline() {
        const SHORT: Duration = Duration::from_millis(100);
        let never = || -> Result<Opened, ErrorInfo> {
            std::thread::sleep(Duration::from_secs(60));
            Err(ErrorCode::Internal.into())
        };
        let opened = Source::start(never, SHORT, &|| {}, Trouble::default());
        assert_eq!(opened.err().unwrap().code, ErrorCode::Offline);

        let trouble = Trouble::default();
        let file = slow(10, Duration::from_secs(60));
        let mut source = Source::start(file, SHORT, &|| {}, trouble.clone()).unwrap();
        source.read(&mut [0; 4]).unwrap_err();
        assert_eq!(trouble.take().unwrap().code, ErrorCode::Offline);
    }
}
