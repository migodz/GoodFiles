//! The connection between `goodfiles-mcp.exe` and the application, for both sides. A named
//! pipe that only programs of the same user in the same session can open. Elsewhere than on
//! Windows a socket takes its place, for tests.

#[cfg(not(windows))]
#[path = "pipe/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "pipe/windows.rs"]
mod system;

pub use system::{Closer, Listener, Reader, Writer, connect};

use std::ffi::OsStr;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// How long the other side may leave the pipe full before it counts as hanging.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(String);

impl Address {
    /// Where the application of this user listens. A copy with its own data folder has its own
    /// address.
    pub fn of_app() -> io::Result<Self> {
        Self::of(std::env::var_os("GOODFILES_DATA").as_deref())
    }

    /// `data` is the value of `GOODFILES_DATA`.
    pub fn of(data: Option<&OsStr>) -> io::Result<Self> {
        let user = system::user()?;
        // FNV-1a, because the hashes of the standard library may change between versions.
        let copy = data.map(|data| {
            data.as_encoded_bytes()
                .iter()
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        });
        let copy = copy.map_or_else(String::new, |copy| format!("-{copy:016x}"));
        Ok(Self(system::address(&format!(
            "GoodFiles-mcp-{user}{copy}"
        ))))
    }
}

/// Both directions work at the same time, also from different threads. The connection ends when
/// the reader and the writer are dropped, or through `closer`.
pub struct Connection {
    pub reader: Reader,
    pub writer: Writer,
    pub closer: Closer,
    pub peer: Peer,
}

/// The process on the other side, as Windows tells. Parts are missing when it has ended or has
/// more rights.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Peer {
    pub process: u32,
    pub program: Option<PathBuf>,
    /// The program that started it: for `goodfiles-mcp.exe` the MCP application, or the
    /// command interpreter that the application used.
    pub started_by: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{ErrorKind, Read, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;

    fn address() -> Address {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        Address::of(Some(format!("{}-{next}", std::process::id()).as_ref())).unwrap()
    }

    fn pair() -> (Connection, Connection) {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let client = thread::spawn(move || connect(&address).unwrap());
        let server = listener.accept().unwrap().unwrap();
        (client.join().unwrap(), server)
    }

    #[test]
    fn every_data_folder_has_its_own_address() {
        let of = |data: Option<&str>| Address::of(data.map(OsStr::new)).unwrap();
        assert_eq!(of(None), of(None));
        assert_eq!(of(Some("a")), of(Some("a")));
        assert_ne!(of(Some("a")), of(None));
        assert_ne!(of(Some("a")), of(Some("b")));
    }

    #[test]
    fn nobody_listens() {
        assert_eq!(
            connect(&address()).err().map(|error| error.kind()),
            Some(ErrorKind::NotFound)
        );
    }

    #[test]
    fn the_address_belongs_to_one_listener() {
        let address = address();
        let first = Listener::new(&address).unwrap();
        assert_eq!(
            Listener::new(&address).err().map(|error| error.kind()),
            Some(ErrorKind::AddrInUse)
        );
        drop(first);
        Listener::new(&address).unwrap();
    }

    #[test]
    fn several_connections_at_a_time() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let clients: Vec<_> = (0..5_u8)
            .map(|n| {
                let address = address.clone();
                thread::spawn(move || {
                    let mut client = connect(&address).unwrap();
                    client.writer.write_all(&[n]).unwrap();
                    let mut answer = [0];
                    client.reader.read_exact(&mut answer).unwrap();
                    assert_eq!(answer, [n + 1]);
                })
            })
            .collect();
        let servers: Vec<_> = (0..5)
            .map(|_| listener.accept().unwrap().unwrap())
            .collect();
        for mut server in servers {
            let mut question = [0];
            server.reader.read_exact(&mut question).unwrap();
            server.writer.write_all(&[question[0] + 1]).unwrap();
        }
        for client in clients {
            client.join().unwrap();
        }
    }

    #[test]
    fn reading_does_not_keep_the_other_direction_waiting() {
        let (client, server) = pair();
        let much = vec![7; 1 << 20];
        let reading = thread::spawn({
            let mut reader = client.reader;
            move || {
                let mut all = vec![];
                reader.read_to_end(&mut all).unwrap();
                all
            }
        });
        // The reader waits by now, or will: both have to work.
        let mut writer = client.writer;
        writer.write_all(b"question").unwrap();
        let mut question = [0; 8];
        let mut from = server.reader;
        from.read_exact(&mut question).unwrap();
        assert_eq!(&question, b"question");

        let mut to = server.writer;
        to.write_all(&much).unwrap();
        drop((to, from));
        assert_eq!(reading.join().unwrap(), much);
    }

    #[test]
    fn closing_ends_what_waits() {
        let (client, server) = pair();
        let mut reader = client.reader;
        let waiting = thread::spawn(move || reader.read(&mut [0]).unwrap_or(0));
        thread::sleep(Duration::from_millis(50));
        client.closer.close();
        assert_eq!(waiting.join().unwrap(), 0);
        drop(client.writer);
        let mut from = server.reader;
        assert_eq!(from.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn a_closed_reader_returns_the_end_even_when_data_is_ready() {
        for close_server in [true, false] {
            let (client, server) = pair();
            let (mut from, mut to) = if close_server {
                (server, client)
            } else {
                (client, server)
            };
            to.writer.write_all(b"late").unwrap();
            from.closer.close();
            assert_eq!(from.reader.read(&mut [0; 4]).unwrap(), 0);
        }
    }

    #[test]
    fn a_client_that_never_closes_does_not_keep_the_address() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let mut client = connect(&address).unwrap();
        let server = listener.accept().unwrap().unwrap();
        server.closer.close();
        // Also while the server still has a part of the connection.
        assert_eq!(client.reader.read(&mut [0]).unwrap(), 0);
        // Nor does one that nobody accepted.
        let other = connect(&address).unwrap();
        drop((server, listener));
        let _again = Listener::new(&address).unwrap();
        drop((client, other));
    }

    #[test]
    fn a_listener_can_be_stopped() {
        let listener = Arc::new(Listener::new(&address()).unwrap());
        let waiting = thread::spawn({
            let listener = listener.clone();
            move || listener.accept().unwrap().is_none()
        });
        thread::sleep(Duration::from_millis(50));
        listener.stop();
        assert!(waiting.join().unwrap());
        assert!(listener.accept().unwrap().is_none());
    }

    #[test]
    fn a_client_that_came_before_the_stop_is_not_accepted() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let _client = connect(&address).unwrap();
        listener.stop();
        assert!(listener.accept().unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn the_other_process_is_known() {
        let (client, server) = pair();
        let own = std::env::current_exe().unwrap();
        for peer in [&client.peer, &server.peer] {
            assert_eq!(peer.process, std::process::id());
            let program = peer.program.as_ref().unwrap();
            assert_eq!(program.file_name(), own.file_name());
            let parent = peer.started_by.as_ref().unwrap();
            assert!(parent.is_absolute(), "{parent:?}");
        }
    }
}
