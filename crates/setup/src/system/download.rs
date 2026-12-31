use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::Path;
use windows::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

#[derive(Debug)]
pub enum DownloadError {
    Cancelled,
    /// The server answered with this status instead of the file.
    Status(u32),
    Network(io::Error),
    File(io::Error),
}

/// Downloads a file with the proxy settings of Windows. `progress` gets the received and the
/// complete size in bytes. A request to stop takes effect with the next data, or after 15
/// seconds without any; what has been written stays in the file.
pub fn download(
    url: &str,
    to: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>) -> ControlFlow<()>,
) -> Result<(), DownloadError> {
    let request = Request::send(url).map_err(DownloadError::Network)?;
    match request.number(WINHTTP_QUERY_STATUS_CODE) {
        Some(200) => {}
        status => return Err(DownloadError::Status(status.unwrap_or_default())),
    }
    let total = request.number(WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
    let mut file = File::create_new(to).map_err(DownloadError::File)?;
    let mut buffer = vec![0; 64 * 1024];
    let mut received = 0;
    loop {
        if progress(received, total).is_break() {
            return Err(DownloadError::Cancelled);
        }
        let read = request.read(&mut buffer).map_err(DownloadError::Network)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])
            .map_err(DownloadError::File)?;
        received += read as u64;
    }
    if total.is_some_and(|total| total != received) {
        return Err(DownloadError::Network(ErrorKind::UnexpectedEof.into()));
    }
    Ok(())
}

/// Closed when dropped.
struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn new(handle: *mut std::ffi::c_void) -> io::Result<Self> {
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: The handle is open and not used again.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// The fields are closed in this order.
struct Request {
    request: Handle,
    _connection: Handle,
    _session: Handle,
}

impl Request {
    /// Returns when the answer begins. WinHTTP follows redirections, but none from HTTPS to
    /// HTTP.
    fn send(url: &str) -> io::Result<Self> {
        let url: Vec<u16> = url.encode_utf16().collect();
        let mut parts = URL_COMPONENTS {
            dwStructSize: size_of::<URL_COMPONENTS>() as u32,
            dwHostNameLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            dwExtraInfoLength: u32::MAX,
            ..Default::default()
        };
        // SAFETY: The parts point into `url`, which lives until the end, and the handles are
        // open while they are used.
        unsafe {
            WinHttpCrackUrl(&url, 0, &mut parts)?;
            let host =
                std::slice::from_raw_parts(parts.lpszHostName.0, parts.dwHostNameLength as usize);
            // The query follows the path in `url`.
            let path = std::slice::from_raw_parts(
                parts.lpszUrlPath.0,
                (parts.dwUrlPathLength + parts.dwExtraInfoLength) as usize,
            );
            let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let session = Handle::new(WinHttpOpen(
                w!("GoodFiles-Setup"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 15_000)?;
            let connection = Handle::new(WinHttpConnect(
                session.0,
                &HSTRING::from_wide(host),
                parts.nPort,
                0,
            ))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &HSTRING::from_wide(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                secure,
            ))?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            Ok(Self {
                request,
                _connection: connection,
                _session: session,
            })
        }
    }

    fn number(&self, header: u32) -> Option<u32> {
        let mut number = 0_u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: The buffer is a number of the given size, as the flag asks for.
        unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                header | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut number).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .ok()?;
        Some(number)
    }

    /// Returns 0 at the end.
    fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut read = 0;
        let size = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: The buffer has at least this size and lives until the call returns.
        unsafe {
            WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), size, &mut read)?;
        }
        Ok(read as usize)
    }
}
