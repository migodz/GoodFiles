//! The pipe between the application, which creates it, and the helper.

#[cfg(test)]
mod tests;

use super::process::{Peer, error, handle, own_program};
use super::trust;
use crate::com::wide;
use crate::names::key;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    HLOCAL, LocalFree, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES, ReadFile,
    SECURITY_IDENTIFICATION, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};
use windows::core::PCWSTR;

pub const NAME: &str = r"\\.\pipe\goodfiles-elevated-";

/// Reading, writing and waiting, but not creating further instances of the pipe.
const USE: u32 = 0x0012_019B;

/// `PIPE_ACCESS_DUPLEX`.
const BOTH_WAYS: u32 = 3;

/// The end of the application.
pub struct Pipe {
    pipe: OwnedHandle,
    /// Set by Windows when a call is complete.
    event: OwnedHandle,
}

/// Waits for the helper.
pub struct Listening {
    pipe: Pipe,
    call: Box<OVERLAPPED>,
    pending: bool,
}

/// Creates all instances of a pipe that does not exist yet, and starts to listen.
pub fn listen(name: &str, user: &str, count: usize) -> io::Result<Vec<Listening>> {
    let rights = wide(&format!("D:P(A;;GA;;;{user})(A;;{USE:#x};;;BA)"));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: The text ends with a zero; the descriptor is freed once, below.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(rights.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }
    .map_err(error)?;
    let instances = (0..count)
        .map(|index| Listening::new(create(name, descriptor, index == 0, count)?))
        .collect();
    // SAFETY: Nothing uses the descriptor any more.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    instances
}

fn create(
    name: &str,
    descriptor: PSECURITY_DESCRIPTOR,
    first: bool,
    count: usize,
) -> io::Result<Pipe> {
    let name = wide(name);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let mut flags = FILE_FLAG_OVERLAPPED.0 | BOTH_WAYS;
    if first {
        flags |= FILE_FLAG_FIRST_PIPE_INSTANCE.0;
    }
    // SAFETY: Name and attributes live until the calls return; each handle gets one owner.
    unsafe {
        let pipe = CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(flags),
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            count as u32,
            64 << 10,
            64 << 10,
            0,
            Some(&attributes),
        );
        if pipe.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        let pipe = OwnedHandle::from_raw_handle(pipe.0);
        let event = CreateEventW(None, true, false, None).map_err(error)?;
        let event = OwnedHandle::from_raw_handle(event.0);
        Ok(Pipe { pipe, event })
    }
}

impl Listening {
    fn new(pipe: Pipe) -> io::Result<Self> {
        let mut listening = Self {
            pipe,
            call: Box::default(),
            pending: false,
        };
        listening.connect()?;
        Ok(listening)
    }

    fn connect(&mut self) -> io::Result<()> {
        *self.call = self.pipe.call();
        // SAFETY: `call` stays in its place until the connection is made or `drop` ended it.
        let result = unsafe { ConnectNamedPipe(handle(&self.pipe.pipe), Some(&mut *self.call)) };
        match result.map_err(error) {
            Ok(()) => {}
            Err(e) if is(&e, ERROR_PIPE_CONNECTED.0) => {}
            // Someone connected and left already.
            Err(e) if is(&e, ERROR_NO_DATA.0) => {}
            Err(e) if is(&e, ERROR_IO_PENDING.0) => self.pending = true,
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Waits until `helper` connects, whose number is `id`. Others are sent away, and cannot
    /// make this last longer than `until`.
    pub fn accept(mut self, helper: &OwnedHandle, id: u32, until: Instant) -> io::Result<Pipe> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            if self.pending {
                let waited = [handle(&self.pipe.event), handle(helper)];
                // SAFETY: Both handles are open as long as this lasts.
                let result =
                    unsafe { WaitForMultipleObjects(&waited, false, left.as_millis() as u32) };
                match result {
                    WAIT_OBJECT_0 => {}
                    // The helper ended.
                    WAIT_EVENT(1) => return Err(ErrorKind::ConnectionRefused.into()),
                    _ => return Err(ErrorKind::TimedOut.into()),
                }
                self.pending = false;
                match self.pipe.finish(&self.call) {
                    Err(e) if !is(&e, ERROR_NO_DATA.0) && !is(&e, ERROR_BROKEN_PIPE.0) => {
                        return Err(e);
                    }
                    _ => {}
                }
            }
            let mut client = 0;
            // SAFETY: Ordinary calls on an open pipe.
            unsafe {
                let known = GetNamedPipeClientProcessId(handle(&self.pipe.pipe), &mut client);
                if known.is_ok() && client == id {
                    break;
                }
                DisconnectNamedPipe(handle(&self.pipe.pipe)).map_err(error)?;
            }
            self.connect()?;
        }
        let event = OwnedHandle::try_clone(&self.pipe.event)?;
        let pipe = OwnedHandle::try_clone(&self.pipe.pipe)?;
        Ok(Pipe { pipe, event })
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        if self.pending {
            // SAFETY: Windows must have finished with `call` before its memory is freed.
            unsafe {
                let _ = CancelIoEx(handle(&self.pipe.pipe), Some(&*self.call));
            }
            let _ = self.pipe.finish(&self.call);
        }
    }
}

impl Pipe {
    fn call(&self) -> OVERLAPPED {
        OVERLAPPED {
            hEvent: handle(&self.event),
            ..OVERLAPPED::default()
        }
    }

    /// Waits for the end of a call and returns the number of bytes.
    fn finish(&self, call: &OVERLAPPED) -> io::Result<usize> {
        let mut bytes = 0;
        // SAFETY: `call` was passed to a call on this pipe.
        unsafe { GetOverlappedResult(handle(&self.pipe), call, &mut bytes, true) }
            .map_err(error)?;
        Ok(bytes as usize)
    }

    fn run(
        &self,
        start: impl FnOnce(&mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<usize> {
        let mut call = self.call();
        match start(&mut call).map_err(error) {
            Err(error) if !is(&error, ERROR_IO_PENDING.0) => Err(error),
            // Always waits to the end, so `call` and the buffer live long enough.
            _ => self.finish(&call),
        }
    }
}

impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // SAFETY: `run` returns only after Windows is done with both.
        self.run(|call| unsafe { ReadFile(handle(&self.pipe), Some(buffer), None, Some(call)) })
    }
}

impl Write for Pipe {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        // SAFETY: As above.
        self.run(|call| unsafe { WriteFile(handle(&self.pipe), Some(buffer), None, Some(call)) })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Opens the end of the helper.
pub fn open(name: &str) -> io::Result<File> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let opened = OpenOptions::new()
            .access_mode(USE)
            .share_mode(0)
            // The other side may see who this is, but not act in its name.
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name);
        match opened {
            Err(error) if is(&error, ERROR_PIPE_BUSY.0) && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5));
            }
            opened => return opened,
        }
    }
}

/// The application that created all of the pipes, if it runs the program `expected`. It is
/// that program as long as both results are kept.
pub fn application(pipes: &[File], expected: &Path) -> io::Result<(Peer, File)> {
    let creator = |pipe: &File| -> io::Result<u32> {
        let mut process = 0;
        // SAFETY: The pipe is open.
        unsafe { GetNamedPipeServerProcessId(handle(pipe), &mut process) }.map_err(error)?;
        Ok(process)
    };
    let refused = || io::Error::from(ErrorKind::PermissionDenied);
    let first = creator(pipes.first().ok_or_else(refused)?)?;
    let peer = Peer::open(first)?;
    // From here on neither the number nor the file can become those of another program.
    let file = trust::hold(expected)?;
    for pipe in pipes {
        if creator(pipe)? != first {
            return Err(refused());
        }
    }
    let same = key(peer.program()?.as_os_str()) == key(expected.as_os_str());
    if same && peer.is_older()? && peer.is_running() {
        Ok((peer, file))
    } else {
        Err(refused())
    }
}

/// The program beside this one.
pub fn beside(name: &str) -> io::Result<std::path::PathBuf> {
    Ok(own_program()?.with_file_name(name))
}

fn is(error: &io::Error, code: u32) -> bool {
    error.raw_os_error() == Some(code.cast_signed())
}
