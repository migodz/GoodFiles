//! HTTP through WinHTTP, with the certificates and the proxy of Windows.
//!
//! Requests run asynchronously: the only safe way to end one early is to close its handle, and
//! a handle must not be closed while a synchronous call uses it.

use crate::address::Address;
use crate::http::{Http, Method, Request, Response, TIMED_OUT};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Result};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR};

/// How long a cancelled request may go on unnoticed.
const TICK: Duration = Duration::from_millis(50);
const BUFFER: usize = 16 << 10;

const CANNOT_CONNECT: u32 = 0x8007_0000 | ERROR_WINHTTP_CANNOT_CONNECT;

const TO_CONNECT: i32 = 15_000;
const TO_SEND: i32 = 60_000;
/// A model can think or load for minutes before it writes. `Request::quiet` shortens it.
const TO_ANSWER: i32 = 300_000;

/// Opens nothing before the first request.
pub struct WinHttp {
    to_answer: i32,
    /// For this computer, where no proxy may see the requests.
    direct: OnceLock<Arc<Handle>>,
    proxied: OnceLock<Arc<Handle>>,
}

impl Default for WinHttp {
    fn default() -> Self {
        Self {
            to_answer: TO_ANSWER,
            direct: OnceLock::new(),
            proxied: OnceLock::new(),
        }
    }
}

impl WinHttp {
    fn session(&self, local: bool) -> Result<&Arc<Handle>> {
        let session = if local { &self.direct } else { &self.proxied };
        if let Some(session) = session.get() {
            return Ok(session);
        }
        let agent = HSTRING::from(concat!("GoodFiles/", env!("CARGO_PKG_VERSION")));
        // SAFETY: Plain values.
        let new = Handle::new(unsafe {
            WinHttpOpen(
                &agent,
                access(local),
                PCWSTR::null(),
                PCWSTR::null(),
                WINHTTP_FLAG_ASYNC,
            )
        })?;
        // SAFETY: The handle is open.
        unsafe { WinHttpSetTimeouts(new.0, TO_CONNECT, TO_CONNECT, TO_SEND, self.to_answer) }
            .map_err(failed)?;
        new.set(
            WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT,
            self.to_answer.cast_unsigned(),
        )?;
        Ok(session.get_or_init(|| Arc::new(new)))
    }
}

fn access(local: bool) -> WINHTTP_ACCESS_TYPE {
    if local {
        WINHTTP_ACCESS_TYPE_NO_PROXY
    } else {
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
    }
}

impl Http for WinHttp {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response> {
        cancel.check()?;
        let (url, query) = match request.url.split_once('?') {
            Some((url, query)) => (url, Some(query)),
            None => (&*request.url, None),
        };
        let address = Address::parse(url)?;
        let path = if address.path.is_empty() {
            "/"
        } else {
            &address.path
        };
        let path = match query {
            Some(query) => format!("{path}?{query}"),
            None => path.to_owned(),
        };
        let mut headers = String::new();
        for (name, value) in &request.headers {
            if [name, value]
                .iter()
                .any(|text| text.contains(['\r', '\n', '\0']))
            {
                return Err(ErrorCode::InvalidRequest.into());
            }
            headers.extend([name, ": ", value, "\r\n"]);
        }
        let headers: Vec<u16> = headers.encode_utf16().collect();

        let call = Call::open(
            self.session(address.is_this_computer())?,
            request,
            &address,
            &path,
        )?;
        let body = &call.shared.body;
        let length = u32::try_from(body.len()).map_err(|_| ErrorCode::TooLarge)?;
        // SAFETY: `Shared` keeps the body until the request handle is closed for good. The
        // headers are copied.
        unsafe {
            WinHttpSendRequest(
                call.request.0,
                (!headers.is_empty()).then_some(&headers[..]),
                (length > 0).then(|| body.as_ptr().cast()),
                length,
                length,
                call.context(),
            )
        }
        .map_err(failed)?;
        // Windows may end this step only when the answer begins, so its end does not tell
        // whether the service knows the request.
        call.wait(cancel).map_err(|error| match error.os_code {
            Some(TIMED_OUT) if !call.shared.sent.load(Ordering::Relaxed) => ErrorInfo {
                os_code: Some(CANNOT_CONNECT),
                ..error
            },
            _ => error,
        })?;
        // SAFETY: The request was sent.
        unsafe { WinHttpReceiveResponse(call.request.0, std::ptr::null_mut()) }.map_err(failed)?;
        call.wait(cancel)?;

        Ok(Response {
            status: call.status()?,
            headers: call.headers()?,
            body: Box::new(Body {
                call,
                cancel: cancel.clone(),
                ready: 0..0,
                ended: false,
            }),
        })
    }
}

/// Closed when dropped.
struct Handle(*mut c_void);

// SAFETY: WinHTTP handles can be used from every thread.
unsafe impl Send for Handle {}
// SAFETY: As above.
unsafe impl Sync for Handle {}

impl Handle {
    /// Directly after the call that returned `raw`, whose error it reads.
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(failed(windows::core::Error::from_thread()))
        } else {
            Ok(Self(raw))
        }
    }

    fn set(&self, option: u32, value: u32) -> Result<()> {
        // SAFETY: The handle is open, and the options used here are numbers of 32 bits.
        unsafe { WinHttpSetOption(Some(self.0), option, Some(&value.to_ne_bytes())) }
            .map_err(failed)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: The handle is open and not used after this.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// How a step ended: with a number of bytes, or an error of Windows.
type Ended = std::result::Result<usize, u32>;

/// What the request works with. WinHTTP holds a reference until it is done with the handle, so
/// that a cancelled request never writes to memory that was freed.
struct Shared {
    body: Vec<u8>,
    /// Belongs to WinHTTP between the start of a read and its end.
    buffer: UnsafeCell<[u8; BUFFER]>,
    ended: Mutex<Option<Ended>>,
    /// Whether at least a part of the request has left.
    sent: AtomicBool,
    changed: Condvar,
}

// SAFETY: `buffer` has one user at a time, see there; the rest is `Sync`.
unsafe impl Sync for Shared {}

impl Shared {
    fn ended(&self) -> MutexGuard<'_, Option<Ended>> {
        self.ended.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// Closes the request before its connection. Keeps the session, because closing that would end
/// the request.
struct Call {
    request: Handle,
    _server: Handle,
    _session: Arc<Handle>,
    shared: Arc<Shared>,
    /// See [`Request::quiet`].
    quiet: Option<Duration>,
}

impl Call {
    fn open(
        session: &Arc<Handle>,
        request: &Request,
        address: &Address,
        path: &str,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            body: request.body.clone(),
            buffer: UnsafeCell::new([0; BUFFER]),
            ended: Mutex::new(None),
            sent: AtomicBool::new(false),
            changed: Condvar::new(),
        });
        let verb = match request.method {
            Method::Get => "GET",
            Method::Post => "POST",
        };
        let flags = if address.secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let host = HSTRING::from(&address.host);
        // SAFETY: The session is open, and the strings live during the calls.
        let server = Handle::new(unsafe { WinHttpConnect(session.0, &host, address.port, 0) })?;
        // SAFETY: As above.
        let handle = Handle::new(unsafe {
            WinHttpOpenRequest(
                server.0,
                &HSTRING::from(verb),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            )
        })?;
        // A redirect could take the key to another server.
        handle.set(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION,
        )?;

        let events = WINHTTP_CALLBACK_STATUS_REQUEST_SENT
            | WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
            | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
            | WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE
            | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
            | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
            | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
        // SAFETY: `progress` ignores calls without a context, which is set next.
        let previous = unsafe {
            WinHttpSetStatusCallback(
                handle.0,
                Some(progress),
                if cfg!(test) { u32::MAX } else { events },
                0,
            )
        };
        // On failure it returns `WINHTTP_INVALID_STATUS_CALLBACK`, which is -1.
        if previous.is_some_and(|previous| previous as usize == usize::MAX) {
            return Err(failed(windows::core::Error::from_thread()));
        }
        let context = Arc::into_raw(Arc::clone(&shared));
        let value = (context as usize).to_ne_bytes();
        // SAFETY: The handle is open, and the option has the size of a pointer.
        let set =
            unsafe { WinHttpSetOption(Some(handle.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&value)) };
        if let Err(error) = set {
            // SAFETY: WinHTTP did not take this reference.
            drop(unsafe { Arc::from_raw(context) });
            return Err(failed(error));
        }
        Ok(Self {
            request: handle,
            _server: server,
            _session: Arc::clone(session),
            shared,
            quiet: request.quiet,
        })
    }

    fn context(&self) -> usize {
        Arc::as_ptr(&self.shared) as usize
    }

    /// Waits for the step that was started. Each of them ends as soon as something arrives.
    fn wait(&self, cancel: &CancelToken) -> Result<usize> {
        let began = Instant::now();
        let mut ended = self.shared.ended();
        loop {
            cancel.check()?;
            if let Some(result) = ended.take() {
                return result.map_err(|code| {
                    failed(windows::core::Error::from_hresult(
                        windows::core::HRESULT::from_win32(code),
                    ))
                });
            }
            if self.quiet.is_some_and(|quiet| began.elapsed() >= quiet) {
                return Err(ErrorInfo {
                    os_code: Some(TIMED_OUT),
                    ..ErrorCode::Network.into()
                });
            }
            ended = match self.shared.changed.wait_timeout(ended, TICK) {
                Ok((ended, _)) => ended,
                Err(error) => error.into_inner().0,
            };
        }
    }

    fn status(&self) -> Result<u16> {
        let mut status = 0_u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: `status` has the size that is given.
        unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .map_err(failed)?;
        Ok(status as u16)
    }

    fn headers(&self) -> Result<Vec<(String, String)>> {
        let query = |buffer: Option<*mut c_void>, size: &mut u32| {
            // SAFETY: The buffer has `size` bytes; without one, only the size is returned.
            unsafe {
                WinHttpQueryHeaders(
                    self.request.0,
                    WINHTTP_QUERY_RAW_HEADERS_CRLF,
                    PCWSTR::null(),
                    buffer,
                    size,
                    std::ptr::null_mut(),
                )
            }
        };
        let mut size = 0;
        // Fails because there is no buffer, and tells its size.
        let _ = query(None, &mut size);
        let mut text = vec![0_u16; size as usize / 2 + 1];
        query(Some(text.as_mut_ptr().cast()), &mut size).map_err(failed)?;
        let text = String::from_utf16_lossy(&text[..size as usize / 2]);
        let header = |line: &str| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_lowercase(), value.trim().to_owned()))
        };
        Ok(text.lines().skip(1).filter_map(header).collect())
    }
}

struct Body {
    call: Call,
    cancel: CancelToken,
    /// Bytes in the buffer that were not given out yet.
    ready: std::ops::Range<usize>,
    ended: bool,
}

impl Body {
    fn fill(&mut self) -> Result<()> {
        let request = self.call.request.0;
        // Reading at once would wait until the buffer is full.
        // SAFETY: The request is open, and no other step runs.
        unsafe { WinHttpQueryDataAvailable(request, std::ptr::null_mut()) }.map_err(failed)?;
        let available = self.call.wait(&self.cancel)?.min(BUFFER);
        if available > 0 {
            // SAFETY: Nobody else uses the buffer, which `Shared` keeps until the end.
            unsafe {
                WinHttpReadData(
                    request,
                    self.call.shared.buffer.get().cast(),
                    available as u32,
                    std::ptr::null_mut(),
                )
            }
            .map_err(failed)?;
            self.ready = 0..self.call.wait(&self.cancel)?.min(BUFFER);
        }
        self.ended = self.ready.is_empty();
        Ok(())
    }
}

impl Read for Body {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.ready.is_empty() && !self.ended {
            // After a failure, a step may still run.
            self.ended = true;
            self.fill().map_err(|error| {
                let kind = match error.os_code {
                    Some(TIMED_OUT) => io::ErrorKind::TimedOut,
                    _ => io::ErrorKind::Other,
                };
                io::Error::new(kind, format!("{:?}", error.code))
            })?;
        }
        if self.ready.is_empty() {
            return Ok(0);
        }
        // SAFETY: `fill` succeeded, so no read runs.
        let bytes = unsafe { &*self.call.shared.buffer.get() };
        let count = buffer.len().min(self.ready.len());
        buffer[..count].copy_from_slice(&bytes[self.ready.start..][..count]);
        self.ready.start += count;
        Ok(count)
    }
}

/// WinHTTP calls it from its own threads, and for one request never twice at the same time.
unsafe extern "system" fn progress(
    _handle: *mut c_void,
    context: usize,
    status: u32,
    information: *mut c_void,
    length: u32,
) {
    let context = context as *const Shared;
    if context.is_null() {
        return;
    }
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: The last call for this request returns the reference from `Call::open`.
        drop(unsafe { Arc::from_raw(context) });
        return;
    }
    // SAFETY: That reference lives until the call above.
    let shared = unsafe { &*context };
    #[cfg(test)]
    tests::note(format!("event {status:#x}"));
    let result = match status {
        WINHTTP_CALLBACK_STATUS_REQUEST_SENT => {
            shared.sent.store(true, Ordering::Relaxed);
            return;
        }
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
        | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Ok(0),
        WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE => {
            // SAFETY: `information` points to a number for this status.
            Ok(unsafe { *information.cast::<u32>() } as usize)
        }
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Ok(length as usize),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
            // SAFETY: `information` points to this structure for this status.
            Err(unsafe { (*information.cast::<WINHTTP_ASYNC_RESULT>()).dwError })
        }
        _ => return,
    };
    *shared.ended() = Some(result);
    shared.changed.notify_one();
}

fn failed(error: windows::core::Error) -> ErrorInfo {
    ErrorInfo {
        os_code: Some(error.code().0.cast_unsigned()),
        ..ErrorCode::Network.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static NOTES: Mutex<Vec<(Instant, String)>> = Mutex::new(Vec::new());

    pub fn note(text: String) {
        NOTES.lock().unwrap().push((Instant::now(), text));
    }

    /// Only for this trial. Run alone: `cargo test -p gf-ai trial`.
    #[test]
    #[ignore = "is run by the other test"]
    fn trial_inner() {
        let mut all = String::new();
        for (name, method, body, to_answer, quiet, warm) in [
            (
                "post, quiet 2 s",
                Method::Post,
                &b"{} END"[..],
                TO_ANSWER,
                Some(2_000),
                false,
            ),
            (
                "post, quiet 2 s, warm",
                Method::Post,
                b"{} END",
                TO_ANSWER,
                Some(2_000),
                true,
            ),
            (
                "get, quiet 2 s",
                Method::Get,
                b"",
                TO_ANSWER,
                Some(2_000),
                false,
            ),
            (
                "post, system 500 ms",
                Method::Post,
                b"{} END",
                500,
                None,
                false,
            ),
            (
                "post, system 5 s",
                Method::Post,
                b"{} END",
                5_000,
                None,
                false,
            ),
            ("get, system 500 ms", Method::Get, b"", 500, None, false),
            (
                "https",
                Method::Post,
                b"{} END",
                TO_ANSWER,
                Some(2_000),
                false,
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            thread::spawn(move || {
                for (n, stream) in listener.incoming().enumerate() {
                    note(format!("server: connection {n}"));
                    thread::spawn(move || {
                        let mut stream = stream.unwrap();
                        let mut piece = [0; 4096];
                        while let Ok(count) = stream.read(&mut piece) {
                            note(format!("server: {n} got {count} bytes"));
                            if count == 0 {
                                break;
                            }
                            if warm && n == 0 {
                                stream.write_all(b"HTTP/1.1 204 No\r\n\r\n").unwrap();
                            }
                        }
                    });
                }
            });
            let http = WinHttp {
                to_answer,
                ..WinHttp::default()
            };
            let request = Request {
                method,
                url: format!(
                    "{}://{address}/a",
                    if name == "https" { "https" } else { "http" }
                ),
                headers: vec![],
                body: body.to_vec(),
                quiet: quiet.map(Duration::from_millis),
            };
            if warm {
                let _ = http.send(&request, &CancelToken::new());
            }
            NOTES.lock().unwrap().clear();
            let began = Instant::now();
            let result = http.send(&request, &CancelToken::new());
            let took = began.elapsed();
            thread::sleep(Duration::from_secs(1));
            all += &format!(
                "== {name}: {:x?} after {took:?}\n",
                result.err().map(|e| e.os_code)
            );
            for (at, text) in NOTES.lock().unwrap().iter() {
                all += &format!("  {:?} {text}\n", at.saturating_duration_since(began));
            }
        }
        panic!("{all}");
    }

    #[test]
    fn trial() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "winhttp::tests::trial_inner"])
            .output()
            .unwrap();
        panic!(
            "{}",
            String::from_utf8_lossy(&[output.stdout, output.stderr].concat())
        );
    }

    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc::{Sender, channel};
    use std::thread;

    /// Answers one request with `answer` and returns its address and what was received.
    fn serve(
        answer: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/ask?a=b", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            let mut piece = [0; 4096];
            while !received.ends_with(b"END") {
                let count = stream.read(&mut piece).unwrap();
                assert!(count > 0, "the request ended early");
                received.extend_from_slice(&piece[..count]);
            }
            answer(&mut stream);
            String::from_utf8(received).unwrap()
        });
        (url, server)
    }

    fn post(url: String) -> Request {
        Request {
            method: Method::Post,
            url,
            headers: vec![("X-Key".into(), "secret".into())],
            body: b"{} END".to_vec(),
            quiet: None,
        }
    }

    fn send(url: String) -> Result<Response> {
        WinHttp::default().send(&post(url), &CancelToken::new())
    }

    #[test]
    fn a_request_and_its_answer_arrive_completely() {
        let body = "ab".repeat(50_000);
        let answer = format!(
            "HTTP/1.1 429 Slow\r\nRetry-After: 7\r\nX-Name:  a: b \r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let (url, server) = serve(move |stream| stream.write_all(answer.as_bytes()).unwrap());
        let mut response = send(url).unwrap();
        assert_eq!(response.status, 429);
        assert_eq!(response.header("retry-after"), Some("7"));
        assert_eq!(response.header("x-name"), Some("a: b"));
        let mut received = String::new();
        response.body.read_to_string(&mut received).unwrap();
        assert!(received == body);
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /v1/ask?a=b HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(request.contains("X-Key: secret\r\n"), "{request}");
        assert!(request.contains("User-Agent: GoodFiles/"), "{request}");
    }

    #[test]
    fn pieces_arrive_while_the_answer_is_written() {
        let (go_on, continued) = channel::<()>();
        let (url, server) = serve(move |stream| {
            let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
            stream.write_all(head.as_bytes()).unwrap();
            for chunk in ["3\r\none\r\n", "3\r\ntwo\r\n", "0\r\n\r\n"] {
                stream.write_all(chunk.as_bytes()).unwrap();
                // Goes on only after the piece was received.
                continued.recv_timeout(Duration::from_secs(20)).unwrap();
            }
        });
        let mut body = send(url).unwrap().body;
        let mut buffer = [0; 100];
        for expected in ["one", "two", ""] {
            let count = body.read(&mut buffer).unwrap();
            assert_eq!(&buffer[..count], expected.as_bytes());
            go_on.send(()).unwrap();
        }
        assert_eq!(body.read(&mut buffer).unwrap(), 0);
        server.join().unwrap();
    }

    /// Cancels a little later and returns when that was.
    fn cancel_soon(cancel: &CancelToken) -> thread::JoinHandle<Instant> {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancel.cancel();
            Instant::now()
        })
    }

    fn waiting(head: &'static str) -> (String, Sender<()>) {
        let (stop, stopped) = channel::<()>();
        let (url, _) = serve(move |stream| {
            stream.write_all(head.as_bytes()).unwrap();
            let _ = stopped.recv();
        });
        (url, stop)
    }

    #[test]
    fn cancelling_ends_the_wait_for_an_answer() {
        let (url, _stop) = waiting("");
        let cancel = CancelToken::new();
        let cancelled = cancel_soon(&cancel);
        let result = WinHttp::default().send(&post(url), &cancel);
        let late = cancelled.join().unwrap().elapsed();
        assert_eq!(result.err().unwrap().code, ErrorCode::Cancelled);
        assert!(late < Duration::from_millis(200), "{late:?}");
    }

    #[test]
    fn cancelling_ends_the_wait_for_the_rest() {
        let (url, _stop) = waiting("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc");
        let cancel = CancelToken::new();
        let mut body = WinHttp::default().send(&post(url), &cancel).unwrap().body;
        let mut buffer = [0; 100];
        assert_eq!(body.read(&mut buffer).unwrap(), 3);
        let cancelled = cancel_soon(&cancel);
        let error = body.read(&mut buffer).unwrap_err();
        let late = cancelled.join().unwrap().elapsed();
        assert_ne!(error.kind(), io::ErrorKind::Interrupted);
        assert!(late < Duration::from_millis(200), "{late:?}");
    }

    #[test]
    fn a_late_answer_differs_from_a_failed_connection() {
        assert_eq!(TIMED_OUT, 0x8007_0000 | ERROR_WINHTTP_TIMEOUT);
        let impatient = || WinHttp {
            to_answer: 500,
            ..WinHttp::default()
        };
        let (url, _stop) = waiting("");
        let error = impatient().send(&post(url), &CancelToken::new());
        assert_eq!(error.err().unwrap().os_code, Some(TIMED_OUT));

        let (url, _stop) = waiting("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc");
        let response = impatient().send(&post(url), &CancelToken::new());
        let mut body = response.unwrap().body;
        let mut buffer = [0; 100];
        assert_eq!(body.read(&mut buffer).unwrap(), 3);
        let error = body.read(&mut buffer).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_request_can_wait_for_less_time_than_a_model_needs() {
        let hasty = |url| Request {
            quiet: Some(Duration::from_secs(2)),
            ..post(url)
        };
        let http = WinHttp::default();
        let began = Instant::now();
        let (url, _stop) = waiting("");
        let error = http.send(&hasty(url), &CancelToken::new());
        assert_eq!(error.err().unwrap().os_code, Some(TIMED_OUT));

        // Nobody answers the greeting that comes before a protected request.
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/a", silent.local_addr().unwrap());
        let error = http.send(&hasty(url), &CancelToken::new());
        assert_eq!(error.err().unwrap().os_code, Some(CANNOT_CONNECT));

        let (url, _stop) = waiting("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc");
        let response = http.send(&hasty(url), &CancelToken::new());
        let mut body = response.unwrap().body;
        let mut buffer = [0; 100];
        assert_eq!(body.read(&mut buffer).unwrap(), 3);
        let error = body.read(&mut buffer).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(began.elapsed() < Duration::from_secs(20));
    }

    /// What counts is the time without a byte, not that of the whole answer.
    #[test]
    fn an_answer_that_goes_on_may_take_longer() {
        let (url, server) = serve(|stream| {
            let head = "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n";
            stream.write_all(head.as_bytes()).unwrap();
            for _ in 0..10 {
                thread::sleep(Duration::from_millis(200));
                stream.write_all(b"a").unwrap();
            }
        });
        let request = Request {
            quiet: Some(Duration::from_millis(1_500)),
            ..post(url)
        };
        let response = WinHttp::default().send(&request, &CancelToken::new());
        let mut received = String::new();
        let read = response.unwrap().body.read_to_string(&mut received);
        assert_eq!((read.unwrap(), &*received), (10, "aaaaaaaaaa"));
        server.join().unwrap();
    }

    #[test]
    fn requests_to_this_computer_use_no_proxy() {
        assert_eq!(access(true), WINHTTP_ACCESS_TYPE_NO_PROXY);
        assert_eq!(access(false), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY);
        let (url, server) = serve(|stream| stream.write_all(b"HTTP/1.1 204 No\r\n\r\n").unwrap());
        let http = WinHttp::default();
        http.send(&post(url), &CancelToken::new()).unwrap();
        server.join().unwrap();
        assert!(http.direct.get().is_some());
        assert!(http.proxied.get().is_none());
    }

    #[test]
    fn a_refused_connection_is_a_network_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let error = send(url).err().unwrap();
        assert_eq!(error.code, ErrorCode::Network);
        assert_eq!(error.os_code, Some(CANNOT_CONNECT));
    }

    #[test]
    fn redirects_are_not_followed() {
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        other.set_nonblocking(true).unwrap();
        let head = format!(
            "HTTP/1.1 307 Moved\r\nLocation: http://{}/\r\nContent-Length: 0\r\n\r\n",
            other.local_addr().unwrap()
        );
        let (url, server) = serve(move |stream| stream.write_all(head.as_bytes()).unwrap());
        assert_eq!(send(url).unwrap().status, 307);
        server.join().unwrap();
        assert!(other.accept().is_err());
    }

    #[test]
    fn unsafe_requests_are_not_sent() {
        for url in ["http://example.com/", "https://user@example.com/"] {
            assert_eq!(
                send(url.into()).err().unwrap().code,
                ErrorCode::InvalidRequest
            );
        }
        let mut split = post("http://127.0.0.1:9/".into());
        split.headers = vec![("X-Key".into(), "a\r\nHost: b".into())];
        let result = WinHttp::default().send(&split, &CancelToken::new());
        assert_eq!(result.err().unwrap().code, ErrorCode::InvalidRequest);
    }
}
