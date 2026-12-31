//! What preparing a version needs besides the memory of the application, which goes on meanwhile
//! and has hardly any left in its budget, see docs/architecture/performance.md.

use gf_install::{
    ARCHITECTURE, Installation, Manifest, PROGRAM, PackedFile, PublicKey, Release, Sha256, Source,
    WINDOW,
};
use lzma_rust2::{XzOptions, XzWriter};
use sha2::Digest;
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{self, Read, Write};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Counts what is in use. Growing a block takes both, the old and the new one, for a moment.
struct Counting;

static USED: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Passes everything on to the allocator of the system.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let used = USED.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        MOST.fetch_max(used, Ordering::Relaxed);
        // SAFETY: As the caller promises.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: As the caller promises.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static MEMORY: Counting = Counting;

struct Package(Vec<u8>);

impl Source for Package {
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>> {
        Ok(Box::new(&self.0[offset as usize..][..length as usize]))
    }
}

#[test]
fn a_large_file_needs_little_memory() {
    let size = 20 << 20;
    let mut options = XzOptions::with_preset(0);
    options.lzma_options.dict_size = WINDOW;
    let mut writer = XzWriter::new(Vec::new(), options).unwrap();
    let mut hash = sha2::Sha256::new();
    let part = vec![7; 1 << 20];
    for _ in 0..size / part.len() {
        writer.write_all(&part).unwrap();
        hash.update(&part);
    }
    let mut package = Package(writer.finish().unwrap());
    let manifest = Manifest {
        version: "1.0.0".parse().unwrap(),
        architecture: ARCHITECTURE.into(),
        notes: None,
        files: vec![PackedFile {
            path: PROGRAM.into(),
            size: size as u64,
            sha256: Sha256(hash.finalize().into()),
            offset: 0,
            packed: package.0.len() as u64,
        }],
    };
    let key = [7; 32];
    let envelope = Release::sign(&serde_json::to_string(&manifest).unwrap(), &key).unwrap();
    let release = Release::open(&envelope, &[PublicKey::of(&key)]).unwrap();
    let root = std::env::temp_dir().join(format!("gf-install-memory-{}", std::process::id()));
    let before = USED.load(Ordering::Relaxed);
    MOST.store(before, Ordering::Relaxed);
    let mut progress = |_| ControlFlow::Continue(());
    let prepared = Installation::at(&root).prepare(&release, &mut package, &mut progress);
    let most = MOST.load(Ordering::Relaxed) - before;
    let left = USED.load(Ordering::Relaxed).saturating_sub(before);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(prepared.unwrap(), "1.0.0");
    println!("at most {} KiB, {left} bytes at the end", most >> 10);
    assert!(most < 7 << 20, "{most}");
    assert!(left < 10 << 10, "{left}");
}
