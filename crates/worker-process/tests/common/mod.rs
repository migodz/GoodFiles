//! What the tests of the commands have in common.

use gf_media::Media;
use gf_runtime::{Builder, Context, EventData, Sink, WindowId, WindowTask};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

struct NoWindows;

impl Sink for NoWindows {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

pub fn context() -> Context {
    let media = Media::with_worker(env!("CARGO_BIN_EXE_goodfiles-worker").into());
    let runtime = Builder::new().module(media).build(Arc::new(NoWindows));
    runtime.context().clone()
}

pub fn document(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    folder.join("../media/tests/documents").join(name)
}

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str, contents: &[u8]) -> std::io::Result<Self> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-worker-{}-{number}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, contents)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Takes many seconds to read, without being large.
pub fn slow() -> std::io::Result<Scratch> {
    let mut contents = b"{\\rtf1 ".to_vec();
    contents.resize(200 << 20, b'{');
    Scratch::new("slow.rtf", &contents)
}
