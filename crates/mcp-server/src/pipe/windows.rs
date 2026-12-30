use super::{Address, Connection, PATIENCE, Peer};
use std::ffi::c_void;
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, FILETIME, GENERIC_READ,
    GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeClientSessionId, GetNamedPipeServerProcessId, GetNamedPipeServerSessionId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetProcessTimes, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, PWSTR};

const BUFFER: u32 = 64 * 1024;

/// User and session.
pub fn user() -> io::Result<String> {
    Ok(format!("{}-{}", own_sid()?, own_session()?))
}

fn own_session() -> io::Result<u32> {
    let mut session = 0;
    // SAFETY: `session` lives through the call.
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }?;
    Ok(session)
}

pub fn address(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

fn own_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: `token` receives a handle that nothing else owns.
    let token = unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        OwnedHandle::from_raw_handle(token.0)
    };
    const SIZE: usize = size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize;
    let mut user = [0_u64; SIZE.div_ceil(8)];
    let mut length = 0;
    // SAFETY: `user` is aligned, large enough for the structure with its identifier, and
    // outlives the pointer into it.
    unsafe {
        GetTokenInformation(
            raw(&token),
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            size_of_val(&user) as u32,
            &mut length,
        )?;
        sid_text((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// # Safety
/// `sid` must point to an identifier.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: The identifier is valid, see above. The text ends with a zero, is copied and then
    // freed once.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text)?;
        let copy = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        copy.map_err(|_| ErrorKind::InvalidData.into())
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn is(error: &Error, code: windows::Win32::Foundation::WIN32_ERROR) -> bool {
    error.code() == HRESULT::from_win32(code.0)
}

struct Event(OwnedHandle);

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: The handle is new and nothing else owns it.
        unsafe {
            let event = CreateEventW(None, true, false, None)?;
            Ok(Self(OwnedHandle::from_raw_handle(event.0)))
        }
    }

    fn set(&self) {
        // SAFETY: The handle is open.
        let _ = unsafe { SetEvent(raw(&self.0)) };
    }

    fn is_set(&self) -> bool {
        // SAFETY: The handle is open.
        unsafe { WaitForSingleObject(raw(&self.0), 0) == WAIT_OBJECT_0 }
    }
}

struct Pipe {
    handle: OwnedHandle,
    closed: Event,
    /// Belongs to the side that listens.
    server: bool,
}

/// Runs one operation on a pipe and waits for it, for `closed` or for `patience`. Returns the
/// number of bytes.
fn overlapped(
    pipe: &OwnedHandle,
    closed: &Event,
    patience: u32,
    start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<()>,
) -> Result<u32, End> {
    let done = Event::new().map_err(End::Io)?;
    let mut operation = OVERLAPPED {
        hEvent: raw(&done.0),
        ..Default::default()
    };
    let pipe = raw(pipe);
    match start(pipe, &raw mut operation) {
        Err(error) if !is(&error, ERROR_IO_PENDING) => return Err(End::Windows(error)),
        _ => {}
    }
    // SAFETY: All handles are open. `closed` comes first, so it wins.
    let wait = unsafe { WaitForMultipleObjects(&[raw(&closed.0), raw(&done.0)], false, patience) };
    let interrupted = wait.0 != WAIT_OBJECT_0.0 + 1;
    let mut bytes = 0;
    // SAFETY: `operation` and the buffer of the caller stay until Windows no longer uses them,
    // because the last call waits for that.
    let result = unsafe {
        if interrupted {
            let _ = CancelIoEx(pipe, Some(&raw const operation));
        }
        GetOverlappedResult(pipe, &raw const operation, &mut bytes, true)
    };
    match result {
        Ok(()) => Ok(bytes),
        Err(_) if wait == WAIT_TIMEOUT => Err(End::Io(ErrorKind::TimedOut.into())),
        Err(_) if interrupted => Err(End::Closed),
        Err(error) => Err(End::Windows(error)),
    }
}

enum End {
    Closed,
    Io(io::Error),
    Windows(Error),
}

impl From<End> for io::Error {
    fn from(end: End) -> Self {
        match end {
            End::Closed => ErrorKind::BrokenPipe.into(),
            End::Io(error) => error,
            End::Windows(error) => error.into(),
        }
    }
}

pub struct Reader(Arc<Pipe>);

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let read = overlapped(
            &self.0.handle,
            &self.0.closed,
            INFINITE,
            |pipe, operation| {
                // SAFETY: `overlapped` keeps both until the operation has ended.
                unsafe { ReadFile(pipe, Some(buffer), None, Some(operation)) }
            },
        );
        match read {
            // What has arrived does not count either.
            _ if self.0.closed.is_set() => Ok(0),
            Ok(bytes) => Ok(bytes as usize),
            Err(End::Closed) => Ok(0),
            Err(End::Windows(error))
                if is(&error, ERROR_BROKEN_PIPE) || is(&error, ERROR_PIPE_NOT_CONNECTED) =>
            {
                Ok(0)
            }
            Err(end) => Err(end.into()),
        }
    }
}

/// Every write has its own time, so a large message to a slow reader does not count as hanging.
pub struct Writer(Arc<Pipe>);

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            // The other side would take it for the end.
            return Ok(0);
        }
        let part = &bytes[..bytes.len().min(BUFFER as usize)];
        let patience = PATIENCE.as_millis() as u32;
        let written = overlapped(
            &self.0.handle,
            &self.0.closed,
            patience,
            |pipe, operation| {
                // SAFETY: `overlapped` keeps both until the operation has ended.
                unsafe { WriteFile(pipe, Some(part), None, Some(operation)) }
            },
        );
        match written {
            Err(End::Windows(error)) if is(&error, ERROR_NO_DATA) => {
                Err(ErrorKind::BrokenPipe.into())
            }
            written => Ok(written? as usize),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Closer(Weak<Pipe>);

impl Closer {
    /// Ends reading and writing here, also when they wait. What the other side has not read yet
    /// is lost.
    pub fn close(&self) {
        let Some(pipe) = self.0.upgrade() else { return };
        pipe.closed.set();
        if pipe.server {
            disconnect(&pipe.handle);
        }
    }
}

/// Without this, a client that never closes its side keeps the name of the pipe, also after the
/// handle here is gone, and nobody can listen again.
fn disconnect(pipe: &OwnedHandle) {
    // SAFETY: The handle is open.
    let _ = unsafe { DisconnectNamedPipe(raw(pipe)) };
}

pub struct Listener {
    name: HSTRING,
    /// The instance that waits for the next client. While there is one, nobody else can take
    /// the name.
    waiting: Mutex<OwnedHandle>,
    stopped: Event,
    session: u32,
}

impl Listener {
    /// Fails with `AddrInUse` when another process of the user listens already.
    pub fn new(address: &Address) -> io::Result<Self> {
        let name = HSTRING::from(&address.0);
        let mut attempts = 0;
        let first = loop {
            match instance(&name, true) {
                // Clients of a process that has just ended keep the name until they notice.
                Err(error) if is(&error, ERROR_ACCESS_DENIED) && attempts < 20 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(error) if is(&error, ERROR_ACCESS_DENIED) => {
                    return Err(ErrorKind::AddrInUse.into());
                }
                result => break result?,
            }
        };
        Ok(Self {
            name,
            waiting: Mutex::new(first),
            stopped: Event::new()?,
            session: own_session()?,
        })
    }

    /// Waits for the next client; `None` after [`Self::stop`]. After an error the next call can
    /// succeed.
    pub fn accept(&self) -> io::Result<Option<Connection>> {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let connected = overlapped(&waiting, &self.stopped, INFINITE, |pipe, operation| {
                // SAFETY: `overlapped` keeps the structure until the operation has ended.
                match unsafe { ConnectNamedPipe(pipe, Some(operation)) } {
                    // The client was faster, so nothing signals the event.
                    Err(error) if is(&error, ERROR_PIPE_CONNECTED) => {
                        // SAFETY: The event is open until `overlapped` returns.
                        unsafe { SetEvent((*operation).hEvent) }
                    }
                    result => result,
                }
            });
            let gone = match connected {
                Ok(_) => false,
                Err(End::Closed) => return Ok(None),
                // The client has left again, and the instance cannot be used a second time.
                Err(End::Windows(error)) if is(&error, ERROR_NO_DATA) => true,
                Err(end) => return Err(end.into()),
            };
            // The client can have been there before the stop.
            if self.stopped.is_set() {
                return Ok(None);
            }
            // Exists before the old one can end, so that the name stays taken.
            let next = instance(&self.name, false)?;
            let handle = std::mem::replace(&mut *waiting, next);
            let (mut session, mut process) = (0, 0);
            // The rights do not tell the sessions of a user apart.
            // SAFETY: The pipe is open and `session` lives through the call.
            let known = unsafe { GetNamedPipeClientSessionId(raw(&handle), &mut session) }.is_ok();
            if gone || !known || session != self.session {
                disconnect(&handle);
                continue;
            }
            // SAFETY: The pipe is open and `process` lives through the call.
            let _ = unsafe { GetNamedPipeClientProcessId(raw(&handle), &mut process) };
            return connection(handle, process, true).map(Some);
        }
    }

    pub fn stop(&self) {
        self.stopped.set();
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // A client may have come that nobody accepted.
        disconnect(self.waiting.get_mut().unwrap_or_else(|e| e.into_inner()));
    }
}

fn instance(name: &HSTRING, first: bool) -> windows::core::Result<OwnedHandle> {
    let user = own_sid()?;
    // Only the user has access, and is the owner also when the application runs as
    // administrator. The label keeps out programs with low integrity, such as web pages, and
    // lets in ordinary ones.
    let rights = HSTRING::from(format!("O:{user}D:P(A;;GA;;;{user})S:(ML;;NW;;;ME)"));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: The strings end with a zero. The descriptor is freed once, after its last use. The
    // new handle has no other owner.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &rights,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let pipe = CreateNamedPipeW(
            name,
            mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            Some(&raw const attributes),
        );
        let result = if pipe == INVALID_HANDLE_VALUE {
            Err(Error::from_thread())
        } else {
            Ok(OwnedHandle::from_raw_handle(pipe.0))
        };
        LocalFree(Some(HLOCAL(descriptor.0)));
        result
    }
}

/// Fails with `NotFound` when nobody listens, and with `PermissionDenied` when the one who
/// listens is not the same user in the same session.
pub fn connect(address: &Address) -> io::Result<Connection> {
    connect_within(address, own_session()?)
}

fn connect_within(address: &Address, own: u32) -> io::Result<Connection> {
    let name = HSTRING::from(&address.0);
    let handle = open(&name).map_err(|error| {
        if is(&error, ERROR_FILE_NOT_FOUND) {
            ErrorKind::NotFound.into()
        } else {
            io::Error::from(error)
        }
    })?;
    let (mut session, mut process) = (0, 0);
    // SAFETY: The pipe is open and the numbers live through the calls.
    unsafe {
        GetNamedPipeServerSessionId(raw(&handle), &mut session)?;
        GetNamedPipeServerProcessId(raw(&handle), &mut process)?;
    }
    if session != own || owner(&handle)? != own_sid()? {
        return Err(ErrorKind::PermissionDenied.into());
    }
    connection(handle, process, false)
}

fn open(name: &HSTRING) -> windows::core::Result<OwnedHandle> {
    let mut attempts = 0;
    loop {
        // SAFETY: The name ends with a zero and the new handle has no other owner. The server
        // can learn who the user is, but not act in their name.
        let result = unsafe {
            CreateFileW(
                name,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
            .map(|pipe| OwnedHandle::from_raw_handle(pipe.0))
        };
        match result {
            // Several clients come at once. The wait ends early when an instance is free, which
            // another client can take again.
            Err(error) if is(&error, ERROR_PIPE_BUSY) && attempts < 20 => {
                attempts += 1;
                // SAFETY: The name ends with a zero.
                let _ = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), 200) };
            }
            result => return result,
        }
    }
}

fn owner(pipe: &OwnedHandle) -> io::Result<String> {
    let mut sid = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `sid` points into the descriptor, which is freed once, after its last use.
    unsafe {
        GetSecurityInfo(
            raw(pipe),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut sid),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let text = sid_text(sid);
        LocalFree(Some(HLOCAL(descriptor.0)));
        text
    }
}

fn connection(handle: OwnedHandle, process: u32, server: bool) -> io::Result<Connection> {
    let pipe = Arc::new(Pipe {
        handle,
        closed: Event::new()?,
        server,
    });
    Ok(Connection {
        closer: Closer(Arc::downgrade(&pipe)),
        reader: Reader(pipe.clone()),
        writer: Writer(pipe),
        peer: peer(process),
    })
}

fn peer(process: u32) -> Peer {
    let own = Process::open(process);
    let parent = parent(process).and_then(Process::open);
    // A process that started later only got the number of the parent, which has ended.
    let parent = parent.filter(|parent| {
        let own = own.as_ref().and_then(Process::started);
        own.is_some() && parent.started() <= own
    });
    Peer {
        process,
        program: own.as_ref().and_then(Process::program),
        started_by: parent.as_ref().and_then(Process::program),
    }
}

struct Process(OwnedHandle);

impl Process {
    fn open(id: u32) -> Option<Self> {
        // SAFETY: The new handle has no other owner.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            Some(Self(OwnedHandle::from_raw_handle(process.0)))
        }
    }

    fn started(&self) -> Option<u64> {
        let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: The handle is open and the values live through the call.
        unsafe {
            GetProcessTimes(
                raw(&self.0),
                &mut created,
                &mut ended,
                &mut kernel,
                &mut user,
            )
        }
        .ok()?;
        Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }

    fn program(&self) -> Option<PathBuf> {
        let mut path = vec![0_u16; 32 * 1024];
        let mut length = path.len() as u32;
        // SAFETY: The handle is open and `length` is the size of the buffer.
        unsafe {
            QueryFullProcessImageNameW(
                raw(&self.0),
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        Some(std::ffi::OsString::from_wide(path.get(..length as usize)?).into())
    }
}

fn parent(process: u32) -> Option<u32> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: The snapshot has no other owner, and `entry` knows its size.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let all = OwnedHandle::from_raw_handle(all.0.cast::<c_void>());
        let mut more = Process32FirstW(raw(&all), &mut entry).is_ok();
        while more && entry.th32ProcessID != process {
            more = Process32NextW(raw(&all), &mut entry).is_ok();
        }
        more.then_some(entry.th32ParentProcessID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(name: &str) -> Address {
        Address::of(Some(format!("{name}-{}", std::process::id()).as_ref())).unwrap()
    }

    #[test]
    fn clients_of_another_session_are_dropped() {
        let address = address("client-session");
        let mut listener = Listener::new(&address).unwrap();
        listener.session += 1;
        let listener = Arc::new(listener);
        let accepting = std::thread::spawn({
            let listener = listener.clone();
            move || listener.accept().unwrap().is_none()
        });
        let mut client = connect(&address).unwrap();
        assert_eq!(client.reader.read(&mut [0]).unwrap(), 0);
        listener.stop();
        assert!(accepting.join().unwrap());
    }

    #[test]
    fn a_server_of_another_session_is_refused() {
        let address = address("server-session");
        let _listener = Listener::new(&address).unwrap();
        let other = own_session().unwrap() + 1;
        let error = connect_within(&address, other).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }
}
