//! HTTPS with WinHTTP, which brings the proxy settings, certificates and TLS of Windows.
//!
//! WinHTTP runs in its asynchronous mode, although callers wait for each step: only there may a
//! request be closed while it waits for the network. A synchronous call returns after its
//! timeout at the earliest, and closing its handle from another thread is not allowed. The
//! thread that waits also looks at `cancelled`, so no handle is ever used by two threads.

#[cfg(test)]
mod tests;

use crate::{FetchError, Transport, Web};
use gf_install::Source;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::io::{self, ErrorKind, Read};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, w};

const USER_AGENT: &str = concat!("GoodFiles/", env!("CARGO_PKG_VERSION"));

/// For each step: to connect, to answer, to send more.
const PATIENCE: Duration = Duration::from_secs(30);
/// Shorter, so that one address of a server that does not answer leaves time for the next.
const CONNECT_PATIENCE: Duration = Duration::from_secs(10);
/// How often a waiting thread looks at `cancelled`.
const POLL: Duration = Duration::from_millis(50);

/// GitHub uses two.
const MOST_REDIRECTS: usize = 5;
/// In a row without [`PROGRESS`]. The waits double from one second to about one minute, three
/// minutes in all: a failure costs everything that has been downloaded.
const MOST_RETRIES: u32 = 8;
const FIRST_WAIT: Duration = Duration::from_secs(1);
const MOST_DOUBLINGS: u32 = 6;
/// So much has to arrive on one connection. With less, a download might never end.
const PROGRESS: u64 = 16 << 10;

/// Windows Sockets, whose errors WinHTTP sometimes passes on.
const WSAETIMEDOUT: u32 = 10060;

const BUFFER: usize = 64 << 10;

/// The calls of [`notify`]: the end of a step, and the end of the request.
const NOTIFICATIONS: u32 = WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
    | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
    | WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE
    | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
    | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
    | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;

/// The [`Transport`] of the application.
pub struct Internet;

impl Transport for Internet {
    fn connect<'a>(
        &self,
        cancelled: &'a (dyn Fn() -> bool + Sync),
    ) -> Result<Box<dyn Web + 'a>, FetchError> {
        Ok(Box::new(Client::with(cancelled, PATIENCE, FIRST_WAIT)?))
    }
}

/// Everything that one check or download needs, with connections that are used again.
struct Client<'a> {
    session: Handle,
    cancelled: &'a (dyn Fn() -> bool + Sync),
    patience: Duration,
    first_wait: Duration,
}

impl<'a> Client<'a> {
    /// Requests end with [`FetchError::Cancelled`] soon after `cancelled` returns true.
    fn with(
        cancelled: &'a (dyn Fn() -> bool + Sync),
        patience: Duration,
        first_wait: Duration,
    ) -> Result<Self, FetchError> {
        // SAFETY: The name lives through the call.
        let session = Handle::new(unsafe {
            WinHttpOpen(
                &HSTRING::from(USER_AGENT),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                None,
                None,
                WINHTTP_FLAG_ASYNC,
            )
        })?;
        // `open` follows redirects itself.
        session.set(
            WINHTTP_OPTION_REDIRECT_POLICY,
            &WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes(),
        )?;
        // Older versions of Windows 10 refuse a value with TLS 1.3.
        let tls = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
        session
            .set(
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                &(tls | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3).to_ne_bytes(),
            )
            .or_else(|_| session.set(WINHTTP_OPTION_SECURE_PROTOCOLS, &tls.to_ne_bytes()))?;
        let step = patience.as_millis() as i32;
        let connect = patience.min(CONNECT_PATIENCE).as_millis() as i32;
        // SAFETY: The handle is open.
        unsafe { WinHttpSetTimeouts(session.0, step, connect, step, step) }.map_err(failure)?;
        Ok(Self {
            session,
            cancelled,
            patience,
            first_wait,
        })
    }

    fn open(&self, url: &str, headers: &str) -> Result<Response<'_>, FetchError> {
        let mut response = self.send(url, headers)?;
        for _ in 0..MOST_REDIRECTS {
            if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            let to = response
                .header(WINHTTP_QUERY_LOCATION)
                .ok_or(FetchError::Unexpected("redirect without an address"))?;
            response = self.send(&to, headers)?;
        }
        match response.status {
            300..400 => Err(FetchError::Unexpected("too many redirects")),
            _ => Ok(response),
        }
    }

    /// Asks one server and waits for the headers of its answer.
    fn send(&self, url: &str, headers: &str) -> Result<Response<'_>, FetchError> {
        let (secure, host, port, path) = split(url)?;
        // SAFETY: The session is open and the name lives through the call.
        let connection =
            Handle::new(unsafe { WinHttpConnect(self.session.0, &HSTRING::from(host), port, 0) })?;
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        // SAFETY: The connection is open and the text lives through the call.
        let request = Handle::new(unsafe {
            WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &HSTRING::from(path),
                None,
                None,
                std::ptr::null(),
                flags,
            )
        })?;
        request.set(
            WINHTTP_OPTION_DISABLE_FEATURE,
            &WINHTTP_DISABLE_COOKIES.to_ne_bytes(),
        )?;
        if !headers.is_empty() {
            let headers: Vec<u16> = headers.encode_utf16().collect();
            // SAFETY: The request is open; the call returns when the headers are part of it.
            unsafe { WinHttpAddRequestHeaders(request.0, &headers, WINHTTP_ADDREQ_FLAG_ADD) }
                .map_err(failure)?;
        }

        let (done, events) = channel();
        let shared = Arc::new(Shared {
            done,
            buffer: UnsafeCell::new([0; BUFFER]),
        });
        // SAFETY: `notify` matches the declaration and ignores the context until it is set.
        unsafe { WinHttpSetStatusCallback(request.0, Some(notify), NOTIFICATIONS, 0) };
        // From here on WinHTTP owns one reference, which `notify` gives back in the last call.
        let context = Arc::into_raw(shared.clone());
        let value = (context as usize).to_ne_bytes();
        if let Err(error) = request.set(WINHTTP_OPTION_CONTEXT_VALUE, &value) {
            // SAFETY: WinHTTP did not take the reference.
            drop(unsafe { Arc::from_raw(context) });
            return Err(error);
        }
        let mut response = Response {
            request,
            _connection: connection,
            shared,
            events,
            client: self,
            status: 0,
        };
        let handle = response.request.0;
        // SAFETY: The request is open and the context is the one from above.
        let begun = unsafe { WinHttpSendRequest(handle, None, None, 0, 0, context as usize) };
        response.step(begun)?;
        // SAFETY: The request is open and the step before has ended.
        response.step(unsafe { WinHttpReceiveResponse(handle, null_mut()) })?;
        response.status = response.status()?;
        Ok(response)
    }

    fn check(&self) -> Result<(), FetchError> {
        if (self.cancelled)() {
            Err(FetchError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn pause(&self, time: Duration) -> Result<(), FetchError> {
        let end = Instant::now() + time;
        loop {
            self.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(POLL));
        }
    }
}

impl Web for Client<'_> {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        let mut response = self.open(url, "")?;
        if response.status != 200 {
            return Err(FetchError::Server(response.status));
        }
        let mut content = Vec::new();
        loop {
            let part = response.read(BUFFER)?;
            if part.is_empty() {
                return Ok(content);
            }
            if part.len() > limit - content.len() {
                return Err(FetchError::Unexpected("too long"));
            }
            content.extend_from_slice(part);
        }
    }

    /// Readers ask the server when they are first read.
    fn source(&self, url: &str) -> Box<dyn Source + '_> {
        Box::new(RangeSource {
            client: self,
            url: url.to_owned(),
        })
    }
}

/// Whether TLS is used, the host, the port and the path. Only here is an address accepted, also
/// after a redirect.
fn split(url: &str) -> Result<(bool, &str, u16, &str), FetchError> {
    const REFUSED: FetchError = FetchError::Unexpected("address without https");
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        // The servers of the tests.
        None if cfg!(test) && url.starts_with("http://127.0.0.1:") => (false, &url[7..]),
        None => return Err(REFUSED),
    };
    let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| REFUSED)?),
        None => (server, 443),
    };
    Ok((secure, host, port, path))
}

/// The parts of the file at one address, see [`Web::source`].
struct RangeSource<'a> {
    client: &'a Client<'a>,
    url: String,
}

impl Source for RangeSource<'_> {
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>> {
        let end = offset.checked_add(length).ok_or(ErrorKind::InvalidInput)?;
        Ok(Box::new(Range {
            source: self,
            response: None,
            position: offset,
            end,
            received: 0,
            retries: 0,
        }))
    }
}

struct Range<'a> {
    source: &'a RangeSource<'a>,
    /// `None` before the first request and after a failure.
    response: Option<Response<'a>>,
    position: u64,
    end: u64,
    /// Since the last failure.
    received: u64,
    retries: u32,
}

impl Range<'_> {
    fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, FetchError> {
        let response = match &mut self.response {
            Some(response) => response,
            none => none.insert(self.source.open(self.position, self.end)?),
        };
        let left = usize::try_from(self.end - self.position).unwrap_or(usize::MAX);
        let part = response.read(buffer.len().min(left))?;
        if part.is_empty() {
            return Err(FetchError::Unreachable(ERROR_WINHTTP_CONNECTION_ERROR));
        }
        buffer[..part.len()].copy_from_slice(part);
        Ok(part.len())
    }
}

impl RangeSource<'_> {
    /// Asks the original address each time: what it redirects to expires after an hour.
    fn open(&self, from: u64, end: u64) -> Result<Response<'_>, FetchError> {
        let last = end - 1;
        let response = self
            .client
            .open(&self.url, &format!("Range: bytes={from}-{last}\r\n"))?;
        match response.status {
            206 => {}
            200 => return Err(FetchError::Unexpected("the whole file instead of a part")),
            status => return Err(FetchError::Server(status)),
        }
        let range = response.header(WINHTTP_QUERY_CONTENT_RANGE);
        if range.is_some_and(|range| range.starts_with(&format!("bytes {from}-{last}/"))) {
            Ok(response)
        } else {
            Err(FetchError::Unexpected("another part of the file"))
        }
    }
}

impl Read for Range<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.position == self.end {
            return Ok(0);
        }
        loop {
            match self.receive(buffer) {
                Ok(count) => {
                    self.position += count as u64;
                    self.received += count as u64;
                    if self.received >= PROGRESS {
                        self.retries = 0;
                    }
                    return Ok(count);
                }
                Err(
                    FetchError::Unreachable(_) | FetchError::Timeout | FetchError::Server(500..),
                ) if self.retries < MOST_RETRIES => {
                    self.response = None;
                    self.received = 0;
                    let client = self.source.client;
                    let doublings = self.retries.min(MOST_DOUBLINGS);
                    client.pause(client.first_wait * 2_u32.pow(doublings))?;
                    self.retries += 1;
                }
                Err(error) => {
                    self.response = None;
                    return Err(error.into());
                }
            }
        }
    }
}

struct Response<'a> {
    // Closed before the connection.
    request: Handle,
    _connection: Handle,
    shared: Arc<Shared>,
    events: Receiver<Result<usize, u32>>,
    client: &'a Client<'a>,
    status: u16,
}

// SAFETY: WinHTTP and the waiting thread take turns with `buffer`, see there.
unsafe impl Sync for Shared {}

/// What WinHTTP uses from its own threads, possibly for a moment after the request is closed.
struct Shared {
    done: Sender<Result<usize, u32>>,
    /// WinHTTP writes to it between `WinHttpReadData` and the end of that step.
    buffer: UnsafeCell<[u8; BUFFER]>,
}

impl Response<'_> {
    /// Waits for the end of the step that a function of WinHTTP has just begun. After an error,
    /// the request can only be closed.
    fn step(&self, begun: windows::core::Result<()>) -> Result<usize, FetchError> {
        begun.map_err(failure)?;
        let since = Instant::now();
        loop {
            self.client.check()?;
            match self.events.recv_timeout(POLL) {
                Ok(done) => return done.map_err(reason),
                Err(RecvTimeoutError::Timeout) if since.elapsed() < self.client.patience => {}
                // WinHTTP does not count the search for a proxy.
                Err(_) => return Err(FetchError::Timeout),
            }
        }
    }

    /// The next bytes of the content, none at its end.
    fn read(&mut self, most: usize) -> Result<&[u8], FetchError> {
        // Asks first: reading may wait until everything it was asked for has arrived.
        // SAFETY: The request is open and the step before has ended.
        let there = self.step(unsafe { WinHttpQueryDataAvailable(self.request.0, null_mut()) })?;
        let most = most.min(there).min(BUFFER);
        if most == 0 {
            return Ok(&[]);
        }
        let buffer = self.shared.buffer.get();
        // SAFETY: The buffer has `BUFFER` bytes, which `Shared` keeps until the last callback.
        // The step before has ended, so nothing else uses them.
        let begun =
            unsafe { WinHttpReadData(self.request.0, buffer.cast(), most as u32, null_mut()) };
        let count = self.step(begun)?;
        // SAFETY: The step has ended; the next one needs `&mut self` again.
        Ok(unsafe { &(&*buffer)[..count.min(most)] })
    }

    fn status(&self) -> Result<u16, FetchError> {
        let mut status = 0_u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: The headers are there; `size` is the size of the number.
        unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut size,
                null_mut(),
            )
        }
        .map_err(failure)?;
        Ok(status as u16)
    }

    /// `None` when it is missing, or far longer than the addresses of GitHub with their 1000
    /// characters.
    fn header(&self, which: u32) -> Option<String> {
        let mut text = vec![0_u16; 8 << 10];
        let mut size = size_of_val(&*text) as u32;
        // SAFETY: The headers are there; `size` is that of the buffer in bytes.
        unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                which,
                PCWSTR::null(),
                Some(text.as_mut_ptr().cast()),
                &mut size,
                null_mut(),
            )
        }
        .ok()?;
        String::from_utf16(text.get(..size as usize / 2)?).ok()
    }
}

/// Runs on a thread of WinHTTP.
unsafe extern "system" fn notify(
    _: *mut c_void,
    context: usize,
    status: u32,
    information: *mut c_void,
    length: u32,
) {
    let context = context as *const Shared;
    if context.is_null() {
        return;
    }
    let result = match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
        | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Ok(0),
        WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE => {
            // SAFETY: This is what `information` points to with this status: the count of bytes.
            Ok(unsafe { *information.cast::<u32>() } as usize)
        }
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Ok(length as usize),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
            // SAFETY: This is what `information` points to with this status.
            Err(unsafe { (*information.cast::<WINHTTP_ASYNC_RESULT>()).dwError })
        }
        WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => {
            // SAFETY: The reference from `send`. No call follows this one.
            drop(unsafe { Arc::from_raw(context) });
            return;
        }
        _ => return,
    };
    // SAFETY: The reference of WinHTTP is still there. Only `done` is used here.
    let done = unsafe { &(*context).done };
    // Nobody listens any more after a cancelled request.
    let _ = done.send(result);
}

struct Handle(*mut c_void);

impl Handle {
    /// Call it right after the function that returned the handle.
    fn new(handle: *mut c_void) -> Result<Self, FetchError> {
        if handle.is_null() {
            Err(failure(Error::from_thread()))
        } else {
            Ok(Self(handle))
        }
    }

    fn set(&self, option: u32, value: &[u8]) -> Result<(), FetchError> {
        // SAFETY: The handle is open and WinHTTP copies the value.
        unsafe { WinHttpSetOption(Some(self.0), option, Some(value)) }.map_err(failure)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Open until now, and no other thread uses it. Pending steps end by this.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn failure(error: Error) -> FetchError {
    // The low half of an HRESULT is the error number of Windows.
    reason(error.code().0 as u32 & 0xffff)
}

fn reason(code: u32) -> FetchError {
    match code {
        ERROR_WINHTTP_TIMEOUT | WSAETIMEDOUT => FetchError::Timeout,
        _ => FetchError::Unreachable(code),
    }
}
