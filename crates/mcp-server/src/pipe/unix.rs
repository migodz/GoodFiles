use super::{Address, Connection, PATIENCE, Peer};
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

pub struct Reader(Arc<Stream>);
pub struct Writer(Arc<Stream>);

struct Stream {
    stream: UnixStream,
    closed: AtomicBool,
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = (&self.0.stream).read(buffer);
        if self.0.closed.load(Ordering::SeqCst) {
            return Ok(0);
        }
        read
    }
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&self.0.stream).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn user() -> io::Result<String> {
    Ok(std::env::var("USER").unwrap_or_default())
}

pub fn address(name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    path.to_string_lossy().into_owned()
}

pub struct Closer(Weak<Stream>);

impl Closer {
    pub fn close(&self) {
        if let Some(stream) = self.0.upgrade() {
            stream.closed.store(true, Ordering::SeqCst);
            let _ = stream.stream.shutdown(Shutdown::Both);
        }
    }
}

pub struct Listener {
    listener: UnixListener,
    path: PathBuf,
    stopped: AtomicBool,
}

impl Listener {
    pub fn new(address: &Address) -> io::Result<Self> {
        Ok(Self {
            listener: UnixListener::bind(&address.0)?,
            path: address.0.clone().into(),
            stopped: AtomicBool::new(false),
        })
    }

    pub fn accept(&self) -> io::Result<Option<Connection>> {
        if self.stopped.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let (stream, _) = self.listener.accept()?;
        if self.stopped.load(Ordering::SeqCst) {
            return Ok(None);
        }
        connection(stream).map(Some)
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.path);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn connect(address: &Address) -> io::Result<Connection> {
    UnixStream::connect(&address.0)
        .map_err(|error| match error.kind() {
            ErrorKind::ConnectionRefused => ErrorKind::NotFound.into(),
            _ => error,
        })
        .and_then(connection)
}

fn connection(stream: UnixStream) -> io::Result<Connection> {
    stream.set_write_timeout(Some(PATIENCE))?;
    let stream = Arc::new(Stream {
        stream,
        closed: AtomicBool::new(false),
    });
    Ok(Connection {
        closer: Closer(Arc::downgrade(&stream)),
        reader: Reader(stream.clone()),
        writer: Writer(stream),
        peer: Peer::default(),
    })
}
