//! Compressing with several threads that end soon after the operation is cancelled.

use super::{stopped, system};
use crate::control::Control;
use lzma_rust2::{LzmaOptions, XzOptions, XzWriter};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// How often the threads look at the signals, and somebody else at the operation.
const LOOK: Duration = Duration::from_millis(20);

/// An encoder looks at the signals after so many bytes, which take it a few hundredths of a second.
const PART: usize = 64 << 10;

/// Tells the threads of an encoder about the operation. The thread that started them cannot do so,
/// because it waits for them, and they can outlive a borrowed [`Control`].
#[derive(Clone, Default)]
pub struct Signals {
    cancelled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
}

impl Signals {
    pub fn cancelled(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    /// Keeps the signals up to date during the work.
    pub fn follow<T>(&self, control: &Control, work: impl FnOnce() -> T) -> T {
        let over = AtomicBool::new(false);
        let look = || {
            while !over.load(Ordering::Relaxed) {
                self.cancelled
                    .store(control.is_cancelled(), Ordering::Relaxed);
                self.paused.store(control.is_paused(), Ordering::Relaxed);
                thread::park_timeout(LOOK);
            }
        };
        thread::scope(|scope| {
            // Without it, cancelling only takes longer.
            let looking = thread::Builder::new().spawn_scoped(scope, look).ok();
            let _end = End(&over, looking.as_ref().map(|looking| looking.thread()));
            work()
        })
    }

    /// Waits while the operation is paused.
    fn check(&self, over: &AtomicBool) -> io::Result<()> {
        loop {
            if self.cancelled.load(Ordering::Relaxed) || over.load(Ordering::Relaxed) {
                return Err(stopped());
            }
            if !self.paused.load(Ordering::Relaxed) {
                return Ok(());
            }
            thread::sleep(LOOK);
        }
    }
}

/// Also when the work panics.
struct End<'a>(&'a AtomicBool, Option<&'a thread::Thread>);

impl Drop for End<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        if let Some(looking) = self.1 {
            looking.unpark();
        }
    }
}

/// How LZMA is used with several threads: each compresses blocks of its own.
#[derive(Clone, Copy)]
pub struct Plan {
    pub level: u32,
    pub dictionary: u32,
    pub block: u64,
    pub threads: u32,
}

impl Plan {
    /// For so many bytes at most. All blocks together take up no more than half of the memory
    /// that is available, unless a single one needs more.
    pub fn new(level: u32, block: u64, most: u32, bytes: u64) -> Self {
        let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
        let most = most.min(u32::try_from(cores).unwrap_or(u32::MAX));
        Self::within(level, block, most, bytes, system::memory())
    }

    pub(super) fn within(
        level: u32,
        block: u64,
        most: u32,
        bytes: u64,
        memory: Option<u64>,
    ) -> Self {
        let mut options = LzmaOptions::with_preset(level);
        // More than there is to compress is of no use, but would take up memory. 64 KB is enough
        // for the smallest files.
        let needed = bytes.clamp(64 << 10, 1 << 30).next_power_of_two();
        let needed = u32::try_from(needed).unwrap_or(options.dict_size);
        options.dict_size = options.dict_size.min(needed);
        let block = block.max(options.dict_size.into());
        // The encoder, the block, and what becomes of it.
        let each = (u64::from(options.get_memory_usage()) << 10) + 2 * block.min(bytes.max(1));
        let fit = memory.map_or(u64::MAX, |memory| memory / 2 / each);
        let blocks = bytes.div_ceil(block);
        let threads = u64::from(most).min(fit).min(blocks).max(1);
        Self {
            level,
            dictionary: options.dict_size,
            block,
            threads: u32::try_from(threads).unwrap_or(1),
        }
    }
}

/// Compresses to XZ. The library can do that with several threads too, but not end before all
/// blocks are complete. Here each block becomes a complete file; several after each other are one,
/// which all programs know.
pub struct Blocks<W> {
    output: W,
    options: XzOptions,
    size: usize,
    block: Vec<u8>,
    is_empty: bool,
    workers: Workers,
}

struct Workers {
    /// In the order of the blocks.
    all: VecDeque<JoinHandle<io::Result<Vec<u8>>>>,
    most: usize,
    signals: Signals,
    /// Nobody needs the results any more.
    over: Arc<AtomicBool>,
}

impl<W: Write> Blocks<W> {
    pub fn new(output: W, plan: Plan, signals: Signals) -> Self {
        let mut options = XzOptions::with_preset(plan.level);
        options.lzma_options.dict_size = plan.dictionary;
        Self {
            output,
            options,
            size: usize::try_from(plan.block).unwrap_or(usize::MAX),
            block: Vec::new(),
            is_empty: true,
            workers: Workers {
                all: VecDeque::new(),
                most: plan.threads as usize,
                signals,
                over: Arc::default(),
            },
        }
    }

    pub fn finish(mut self) -> io::Result<W> {
        if !self.block.is_empty() || self.is_empty {
            self.start()?;
        }
        while let Some(done) = self.workers.next()? {
            self.output.write_all(&done)?;
        }
        Ok(self.output)
    }

    /// Gives the block to a thread, after waiting for one that has nothing to do.
    fn start(&mut self) -> io::Result<()> {
        while self.workers.are_busy() {
            if self.workers.is_next_done() {
                if let Some(done) = self.workers.next()? {
                    self.output.write_all(&done)?;
                }
            } else {
                self.workers.signals.check(&self.workers.over)?;
                thread::sleep(Duration::from_millis(2));
            }
        }
        let block = std::mem::take(&mut self.block);
        self.is_empty = false;
        self.workers.start(block, self.options.clone())
    }
}

impl<W: Write> Write for Blocks<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let length = data.len().min(self.size - self.block.len());
        self.block.extend_from_slice(&data[..length]);
        if self.block.len() == self.size {
            self.start()?;
        }
        Ok(length)
    }

    /// Ending a block early would only make the file larger.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Workers {
    fn start(&mut self, block: Vec<u8>, options: XzOptions) -> io::Result<()> {
        let (signals, over) = (self.signals.clone(), self.over.clone());
        let work = move || {
            let mut writer = XzWriter::new(Vec::new(), options)?;
            for part in block.chunks(PART) {
                signals.check(&over)?;
                writer.write_all(part)?;
            }
            writer.finish()
        };
        self.all.push_back(thread::Builder::new().spawn(work)?);
        Ok(())
    }

    /// Results wait for the ones before them, but there are never many.
    fn are_busy(&self) -> bool {
        let busy = self.all.iter().filter(|worker| !worker.is_finished());
        busy.count() >= self.most || self.all.len() >= 2 * self.most
    }

    fn is_next_done(&self) -> bool {
        self.all.front().is_some_and(JoinHandle::is_finished)
    }

    /// Waits for the result of the first block.
    fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        let Some(worker) = self.all.pop_front() else {
            return Ok(None);
        };
        let result = worker.join();
        result.unwrap_or_else(|_| Err(stopped())).map(Some)
    }
}

impl Drop for Workers {
    /// Gives the memory back before the next attempt or the next operation needs it.
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        for worker in self.all.drain(..) {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::Instant;

    fn plan(block: u64, threads: u32) -> Plan {
        Plan {
            level: 1,
            dictionary: 64 << 10,
            block,
            threads,
        }
    }

    #[test]
    fn blocks_stay_in_their_order() {
        let data: Vec<u8> = (0..1_000_000_u32).flat_map(u32::to_le_bytes).collect();
        for (length, threads) in [(0, 3), (1, 1), (100_000, 2), (4_000_000, 3)] {
            let plan = plan(100_000, threads);
            let mut writer = Blocks::new(Vec::new(), plan, Signals::default());
            writer.write_all(&data[..length]).unwrap();
            let packed = writer.finish().unwrap();
            let mut unpacked = Vec::new();
            let mut reader = lzma_rust2::XzReader::new(&*packed, true);
            reader.read_to_end(&mut unpacked).unwrap();
            assert!(unpacked == data[..length], "{length}");
        }
    }

    #[test]
    fn threads_wait_while_the_operation_is_paused() {
        let control = Control::new(Arc::default());
        let signals = Signals::default();
        control.pause();
        signals.follow(&control, || {
            while !signals.paused.load(Ordering::Relaxed) {
                thread::yield_now();
            }
            let mut writer = Blocks::new(Vec::new(), plan(1000, 2), signals.clone());
            writer.write_all(&[1; 2000]).unwrap();
            thread::sleep(Duration::from_millis(100));
            assert!(!writer.workers.is_next_done());
            control.resume();
            assert!(!writer.finish().unwrap().is_empty());

            // Whoever gives up does not wait for the operation.
            control.pause();
            while !signals.paused.load(Ordering::Relaxed) {
                thread::yield_now();
            }
            let mut writer = Blocks::new(Vec::new(), plan(1000, 2), signals.clone());
            writer.write_all(&[1; 2000]).unwrap();
            let start = Instant::now();
            drop(writer);
            assert!(start.elapsed() < Duration::from_secs(2));
        });
    }

    #[test]
    fn little_memory_means_fewer_threads() {
        const MB: u64 = 1 << 20;
        let threads = |level, block, bytes, memory: Option<u64>| {
            Plan::within(level, block * MB, 8, bytes * MB, memory.map(|m| m * MB)).threads
        };
        assert_eq!(threads(5, 16, 4000, None), 8);
        assert_eq!(threads(5, 16, 4000, Some(64_000)), 8);
        assert_eq!(threads(9, 128, 4000, Some(8000)), 4);
        assert_eq!(threads(9, 128, 4000, Some(2500)), 1);
        assert_eq!(threads(9, 128, 4000, Some(10)), 1);
        // Not more than there are blocks.
        assert_eq!(threads(5, 16, 30, None), 2);
        assert_eq!(threads(5, 16, 0, None), 1);
        // A small file does not need a dictionary of 64 MB.
        assert_eq!(Plan::within(9, 128 * MB, 8, 1000, None).dictionary, 1 << 16);
        assert_eq!(
            Plan::within(9, 128 * MB, 8, 4000 * MB, None).dictionary,
            64 << 20
        );
    }
}
