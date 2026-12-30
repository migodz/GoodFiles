//! Reads a file for the separate process and tells a location that does not answer from
//! contents that nobody can read.

use gf_contracts::{ErrorCode, ErrorInfo};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

const BLOCK: usize = 256 << 10;
/// Enough for the size of most pictures. Reading on doubles it, up to [`BLOCK`].
const FIRST_BLOCK: usize = 32 << 10;
/// A sleeping disk or a slow connection needs some seconds.
const PATIENCE: u32 = 30;

/// A buffer, where to begin and how much to read.
type Ask = (Vec<u8>, u64, usize);
type Work = Box<dyn FnMut(&mut Vec<u8>, u64, usize) -> io::Result<()> + Send>;

/// The file is read on a thread of its own, because nothing can interrupt a read. While it
/// waits, the process says that it is alive.
pub struct Source<'a> {
    ask: SyncSender<Ask>,
    answer: Receiver<(Vec<u8>, io::Result<()>)>,
    alive: &'a dyn Fn(),
    length: u64,
    position: u64,
    block: Vec<u8>,
    block_start: u64,
    next_block: usize,
    trouble: Trouble,
}

/// What went wrong while reading. Libraries report it as damaged contents.
#[derive(Clone, Default)]
pub struct Trouble(Rc<RefCell<Option<ErrorInfo>>>);

impl Trouble {
    pub fn take(&self) -> Option<ErrorInfo> {
        self.0.take()
    }

    fn keep(&self, error: ErrorInfo) {
        self.0.borrow_mut().get_or_insert(error);
    }
}

impl<'a> Source<'a> {
    pub fn open(path: &Path, alive: &'a dyn Fn(), trouble: Trouble) -> Result<Self, ErrorInfo> {
        let path = path.to_owned();
        let (send, opened) = sync_channel(1);
        let (ask, asked) = sync_channel(1);
        let (reply, answer) = sync_channel(1);
        let thread = std::thread::Builder::new().name("read".into());
        let started = thread.spawn(move || {
            let file = File::open(&path).and_then(|file| Ok((file.metadata()?.len(), file)));
            let mut file = match file {
                Ok((length, file)) => {
                    let _ = send.send(Ok(length));
                    file
                }
                Err(error) => return drop(send.send(Err(error))),
            };
            work(
                &asked,
                &reply,
                Box::new(move |block, start, length| {
                    file.seek(SeekFrom::Start(start))?;
                    file.by_ref().take(length as u64).read_to_end(block)?;
                    Ok(())
                }),
            );
        });
        started.map_err(|error| ErrorInfo::from_io(&error))?;
        let length = wait(&opened, alive).and_then(|length| length);
        Ok(Self {
            ask,
            answer,
            alive,
            length: length.map_err(|error| ErrorInfo::from_io(&error))?,
            position: 0,
            block: Vec::with_capacity(FIRST_BLOCK),
            block_start: 0,
            next_block: FIRST_BLOCK,
            trouble,
        })
    }

    pub fn len(&self) -> u64 {
        self.length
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
        let mut block = std::mem::take(&mut self.block);
        block.clear();
        let gone = |_| io::Error::from(io::ErrorKind::BrokenPipe);
        let ask = (block, self.position, self.next_block);
        self.ask.send(ask).map_err(gone)?;
        let (block, result) = wait(&self.answer, self.alive)?;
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

fn wait<T>(answer: &Receiver<T>, alive: &dyn Fn()) -> io::Result<T> {
    for _ in 0..PATIENCE {
        match answer.recv_timeout(Duration::from_secs(1)) {
            Ok(answer) => return Ok(answer),
            Err(RecvTimeoutError::Timeout) => alive(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Err(io::ErrorKind::NetworkDown.into())
}

impl Read for Source<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.rest().is_empty()
            && self.position < self.length
            && let Err(error) = self.load()
        {
            self.trouble.keep(ErrorInfo::from_io(&error));
            return Err(error);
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

#[cfg(not(windows))]
pub fn only_in_cloud(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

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
    fn a_slow_answer_keeps_the_process_alive() {
        let (send, answer) = sync_channel(1);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let _ = send.send(7);
        });
        let told = Cell::new(0);
        let answer = wait(&answer, &|| told.set(told.get() + 1)).unwrap();
        assert_eq!((answer, told.get()), (7, 1));
    }

    #[test]
    fn a_location_that_never_answers_is_offline() {
        let (send, answer) = sync_channel::<()>(1);
        drop(send);
        let error = wait(&answer, &|| {}).unwrap_err();
        assert_eq!(ErrorInfo::from_io(&error).code, ErrorCode::Offline);
    }
}
