use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

const LONG: Duration = Duration::from_secs(20);
const SHORT: Duration = Duration::from_millis(300);
const WAIT: Duration = Duration::from_millis(5);

/// A server for one test. Each connection carries one request.
struct Server {
    address: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// `answer` gets the headers of the request, how many came before, and the connection, which
    /// closes when it returns.
    fn new(answer: impl Fn(&str, usize, &mut TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (log, answer) = (requests.clone(), Arc::new(answer));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = BufReader::new(&stream)
                    .lines()
                    .map(|line| line.unwrap_or_default())
                    .take_while(|line| !line.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if request.is_empty() {
                    continue;
                }
                let before = {
                    let mut log = log.lock().unwrap();
                    log.push(request.clone());
                    log.len() - 1
                };
                let answer = answer.clone();
                thread::spawn(move || answer(&request, before, &mut stream));
            }
        });
        Self { address, requests }
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    /// The first byte that each request asked for.
    fn offsets(&self) -> Vec<usize> {
        self.requests()
            .iter()
            .map(|request| range(request).0)
            .collect()
    }
}

fn respond(stream: &mut TcpStream, status: &str, headers: &str, body: &[u8]) {
    let length = body.len();
    let head = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {length}\r\n{headers}\r\n"
    );
    // The client may have closed the connection already.
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn redirect(stream: &mut TcpStream, to: &str) {
    respond(stream, "302 Found", &format!("Location: {to}\r\n"), b"");
}

fn range(request: &str) -> (usize, usize) {
    let range = request
        .lines()
        .find_map(|line| line.strip_prefix("Range: bytes="))
        .unwrap();
    let (first, last) = range.split_once('-').unwrap();
    (first.parse().unwrap(), last.parse().unwrap())
}

fn file() -> Vec<u8> {
    (0..400_000_u32).map(|n| (n % 251) as u8).collect()
}

/// Answers as GitHub does.
fn part(request: &str, stream: &mut TcpStream) {
    let (first, last) = range(request);
    let header = format!("Content-Range: bytes {first}-{last}/400000\r\n");
    respond(
        stream,
        "206 Partial Content",
        &header,
        &file()[first..=last],
    );
}

fn never() -> bool {
    false
}

fn client() -> Client<'static> {
    Client::with(&never, LONG, WAIT).unwrap()
}

fn read(client: &Client, url: &str, offset: u64, length: u64) -> Result<Vec<u8>, FetchError> {
    let mut content = Vec::new();
    match client
        .source(url)
        .read(offset, length)
        .unwrap()
        .read_to_end(&mut content)
    {
        Ok(_) => Ok(content),
        Err(error) => Err(error.downcast().unwrap()),
    }
}

#[test]
fn a_file_is_downloaded() {
    let server = Server::new(|_, _, stream| respond(stream, "200 OK", "", b"content"));
    let url = format!("{}/release.json", server.address);
    assert_eq!(client().get(&url, 7).unwrap(), b"content");
    assert_eq!(
        client().get(&url, 6),
        Err(FetchError::Unexpected("too long"))
    );
    let request = &server.requests()[0];
    assert!(request.starts_with("GET /release.json HTTP/1.1\n"));
    let agent = format!("User-Agent: GoodFiles/{}", env!("CARGO_PKG_VERSION"));
    assert!(request.lines().any(|line| line == agent), "{request}");
}

#[test]
fn the_status_of_a_failure_is_kept() {
    let server = Server::new(|_, _, stream| respond(stream, "404 Not Found", "", b"no"));
    let client = client();
    assert_eq!(client.get(&server.address, 9), Err(FetchError::Server(404)));
    assert_eq!(
        read(&client, &server.address, 0, 9),
        Err(FetchError::Server(404))
    );
    assert_eq!(server.requests().len(), 2, "asking again does not help");
}

#[test]
fn redirects_are_followed_with_the_range() {
    let server = Server::new(|request, before, stream| match before {
        0 => {
            let host = request
                .lines()
                .find_map(|line| line.strip_prefix("Host: "))
                .unwrap();
            redirect(stream, &format!("http://{host}/asset?sig=a%2Fb%3D"));
        }
        _ => part(request, stream),
    });
    let content = read(&client(), &server.address, 1000, 100_000).unwrap();
    assert!(content == file()[1000..101_000]);
    assert!(server.requests()[1].starts_with("GET /asset?sig=a%2Fb%3D HTTP/1.1"));
}

#[test]
fn redirects_end_at_some_point() {
    let server = Server::new(|request, _, stream| {
        let host = request
            .lines()
            .find_map(|line| line.strip_prefix("Host: "))
            .unwrap();
        redirect(stream, &format!("http://{host}/again"));
    });
    assert_eq!(
        client().get(&server.address, 9),
        Err(FetchError::Unexpected("too many redirects"))
    );
    assert_eq!(server.requests().len(), MOST_REDIRECTS + 1);
}

#[test]
fn addresses_without_https_are_refused() {
    const REFUSED: Result<Vec<u8>, FetchError> =
        Err(FetchError::Unexpected("address without https"));
    assert_eq!(client().get("http://localhost/", 9), REFUSED);
    let server = Server::new(|_, _, stream| redirect(stream, "http://localhost/"));
    assert_eq!(client().get(&server.address, 9), REFUSED);
}

#[test]
fn an_interrupted_range_goes_on_where_it_stopped() {
    let server = Server::new(|request, before, stream| {
        let (first, last) = range(request);
        if before == 2 {
            return respond(stream, "503 Service Unavailable", "", b"");
        }
        if before > 2 {
            return part(request, stream);
        }
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {first}-{last}/400000\r\n\r\n",
            last - first + 1
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&file()[first..first + 100_000]);
        // Lets the client receive it before the connection ends.
        thread::sleep(Duration::from_millis(200));
    });
    let content = read(&client(), &server.address, 5, 399_990).unwrap();
    assert!(content == file()[5..399_995]);
    let offsets = server.offsets();
    assert_eq!(offsets.len(), 4);
    assert!(
        offsets[0] < offsets[1] && offsets[1] < offsets[2] && offsets[2] == offsets[3],
        "{offsets:?}"
    );
}

/// Every connection ends after so many bytes, and nothing comes any more after 50 of them, so
/// that a client without a limit fails, too.
fn unreliable(most: usize) -> Server {
    Server::new(move |request, before, stream| {
        if before >= 50 {
            return respond(stream, "404 Not Found", "", b"");
        }
        let (first, last) = range(request);
        let length = last - first + 1;
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {length}\r\nContent-Range: bytes {first}-{last}/400000\r\n\r\n"
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&file()[first..][..most.min(length)]);
        // Lets the client receive it before the connection ends.
        thread::sleep(Duration::from_millis(50));
    })
}

#[test]
fn a_range_goes_on_as_long_as_it_grows() {
    let server = unreliable(32_000);
    let content = read(&client(), &server.address, 0, 400_000).unwrap();
    assert!(content == file());
    let requests = server.requests().len();
    assert!(requests > 1 + MOST_RETRIES as usize, "{requests}");

    let server = unreliable(1);
    let result = read(&client(), &server.address, 0, 400_000);
    assert!(result.is_err(), "this would take forever");
    assert_eq!(server.requests().len(), 1 + MOST_RETRIES as usize);
}

#[test]
fn cookies_are_ignored() {
    let server = Server::new(|_, _, stream| {
        respond(stream, "200 OK", "Set-Cookie: id=1; Path=/\r\n", b"content");
    });
    let client = client();
    for _ in 0..2 {
        client.get(&server.address, 9).unwrap();
    }
    let requests = server.requests();
    assert!(
        !requests[1].to_lowercase().contains("cookie"),
        "{requests:?}"
    );
}

#[test]
fn an_interrupted_range_fails_in_the_end() {
    let server = Server::new(|_, _, _| ());
    let since = Instant::now();
    let result = read(&client(), &server.address, 0, 10);
    assert!(
        matches!(result, Err(FetchError::Unreachable(_))),
        "{result:?}"
    );
    assert!(since.elapsed() >= WAIT * 191, "the waits get longer");
    assert_eq!(server.requests().len(), 1 + MOST_RETRIES as usize);
}

#[test]
fn only_the_requested_part_is_accepted() {
    for (status, headers, reason) in [
        ("200 OK", "", "the whole file instead of a part"),
        ("206 Partial Content", "", "another part of the file"),
        (
            "206 Partial Content",
            "Content-Range: bytes 0-9/400000\r\n",
            "another part of the file",
        ),
        (
            "206 Partial Content",
            "Content-Range: bytes 10-190/400000\r\n",
            "another part of the file",
        ),
    ] {
        let server = Server::new(move |_, _, stream| respond(stream, status, headers, &[0; 10]));
        assert_eq!(
            read(&client(), &server.address, 10, 10),
            Err(FetchError::Unexpected(reason)),
            "{status} {headers}"
        );
        assert_eq!(server.requests().len(), 1);
    }
}

#[test]
fn an_empty_part_needs_no_request() {
    assert_eq!(read(&client(), "https://unused", 10, 0).unwrap(), b"");
}

#[test]
fn nobody_answers() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let result = client().get(&format!("http://127.0.0.1:{port}/"), 9);
    assert!(
        matches!(result, Err(FetchError::Unreachable(_))),
        "{result:?}"
    );
}

/// Sends half of the content, or nothing, and then stays silent.
fn silent(half: bool) -> Server {
    Server::new(move |_, _, stream| {
        if half {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf");
        }
        thread::sleep(LONG);
    })
}

#[test]
fn a_silent_server_is_given_up() {
    let client = Client::with(&never, SHORT, WAIT).unwrap();
    for half in [false, true] {
        let since = Instant::now();
        assert_eq!(
            client.get(&silent(half).address, 99),
            Err(FetchError::Timeout)
        );
        assert!(since.elapsed() < SHORT * 5);
    }
}

#[test]
fn another_thread_cancels() {
    let retrying = Server::new(|_, _, _| ());
    for (server, wait) in [
        (silent(false), WAIT),
        (silent(true), WAIT),
        (retrying, LONG),
    ] {
        let flag = Arc::new(AtomicBool::new(false));
        let cancel = {
            let flag = flag.clone();
            thread::spawn(move || {
                thread::sleep(SHORT);
                flag.store(true, Ordering::Relaxed);
                Instant::now()
            })
        };
        let cancelled = || flag.load(Ordering::Relaxed);
        let client = Client::with(&cancelled, LONG, wait).unwrap();
        let result = if wait == WAIT {
            client.get(&server.address, 99)
        } else {
            read(&client, &server.address, 0, 99)
        };
        drop(client);
        assert_eq!(
            result,
            Err(FetchError::Cancelled),
            "{:?}",
            server.requests()
        );
        let late = cancel.join().unwrap().elapsed();
        assert!(late < Duration::from_millis(200), "{late:?}");
    }
}

#[test]
fn a_request_closed_while_reading_gives_its_memory_back() {
    let server = silent(true);
    let client = Client::with(&never, SHORT, WAIT).unwrap();
    let mut response = client.open(&server.address, "").unwrap();
    while response.read(BUFFER).is_ok() {}
    let shared = Arc::downgrade(&response.shared);
    drop(response);
    let since = Instant::now();
    while shared.strong_count() > 0 {
        assert!(since.elapsed() < Duration::from_secs(5));
        thread::sleep(WAIT);
    }
}
