//! Only on this branch: how fast the building blocks of copying small files are.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a measurement"
)]

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod windows {
    use ::windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, NTSTATUS};
    use ::windows::Win32::Storage::FileSystem::*;
    use ::windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use ::windows::Win32::System::IO::IO_STATUS_BLOCK;
    use ::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use ::windows::Win32::UI::Shell::{
        FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT, FileOperation,
        IFileOperation, IShellItem, SHCreateItemFromParsingName,
    };
    use ::windows::core::{HSTRING, PCWSTR, s, w};
    use std::ffi::c_void;
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    type Flush = unsafe extern "system" fn(
        HANDLE,
        u32,
        *const c_void,
        u32,
        *mut IO_STATUS_BLOCK,
    ) -> NTSTATUS;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum How {
        /// CopyFileExW to the final name.
        Copy,
        /// CopyFileExW and MoveFileExW.
        CopyRename,
        /// As before: opened again to write out, one flush for a group.
        CopyFlushRename,
        /// One handle for everything, nothing is flushed.
        Handle,
        /// One handle, written out, one flush for a group, renamed by the open handle.
        HandleFlush,
        /// As before, but written past the memory of the system.
        Direct,
        /// As `HandleFlush` with one flush at a time for all threads, shared.
        Shared,
    }

    struct Shared {
        /// Number of the last flush that began and of the last that ended.
        began: AtomicUsize,
        ended: AtomicUsize,
        turn: Mutex<()>,
    }

    static SHARED: Shared = Shared {
        began: AtomicUsize::new(0),
        ended: AtomicUsize::new(0),
        turn: Mutex::new(()),
    };

    fn handle(file: &File) -> HANDLE {
        HANDLE(file.as_raw_handle())
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn write_out() -> Flush {
        // SAFETY: the function has this type.
        unsafe {
            let library = GetModuleHandleW(w!("ntdll.dll")).unwrap();
            let function = GetProcAddress(library, s!("NtFlushBuffersFileEx")).unwrap();
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Flush>(function)
        }
    }

    fn rename(file: &File, to: &Path) {
        let name: Vec<u16> = to.as_os_str().encode_wide().collect();
        let size = size_of::<FILE_RENAME_INFO>() + name.len() * 2;
        let mut memory = vec![0_u64; size.div_ceil(8)];
        let info = memory.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: the memory is large enough and aligned.
        unsafe {
            (*info).FileNameLength = (name.len() * 2) as u32;
            let at = (&raw mut (*info).FileName).cast::<u16>();
            std::ptr::copy_nonoverlapping(name.as_ptr(), at, name.len());
            SetFileInformationByHandle(handle(file), FileRenameInfo, info.cast(), size as u32)
        }
        .unwrap();
    }

    fn copy_api(from: &Path, to: &Path) {
        let (from, to) = (wide(from), wide(to));
        // SAFETY: both end with 0.
        unsafe {
            let (from, to) = (PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()));
            CopyFileExW(from, to, None, None, None, COPY_FILE_FAIL_IF_EXISTS)
        }
        .unwrap();
    }

    fn copy_handle(from: &Path, to: &Path, direct: bool, buffer: &mut [u8]) -> File {
        let mut source = OpenOptions::new()
            .access_mode(GENERIC_READ.0)
            .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(from)
            .unwrap();
        let data = source.metadata().unwrap();
        let mut streams = [0_u64; 512];
        // SAFETY: the buffer has the size given.
        unsafe {
            let to = streams.as_mut_ptr().cast();
            GetFileInformationByHandleEx(handle(&source), FileStreamInfo, to, 4096)
        }
        .unwrap();
        let start = buffer.as_ptr().align_offset(4096);
        let buffer = &mut buffer[start..];
        let size = data.len() as usize;
        let read = source.read(&mut buffer[..size + 1]).unwrap();
        assert_eq!(read, size);
        let mut copy = OpenOptions::new()
            .access_mode(GENERIC_WRITE.0 | DELETE.0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
            .custom_flags(if direct { FILE_FLAG_NO_BUFFERING.0 } else { 0 })
            .attributes(FILE_ATTRIBUTE_ARCHIVE.0)
            .create_new(true)
            .open(to)
            .unwrap();
        if direct {
            copy.write_all(&buffer[..size.next_multiple_of(4096)])
                .unwrap();
            copy.set_len(size as u64).unwrap();
        } else {
            copy.write_all(&buffer[..size]).unwrap();
        }
        copy.set_modified(data.modified().unwrap()).unwrap();
        copy
    }

    fn sync(file: &File) {
        // SAFETY: open for writing.
        unsafe { FlushFileBuffers(handle(file)) }.unwrap();
    }

    fn shared(file: &File) {
        // A flush that begins after this moment is enough.
        let needed = SHARED.began.load(Ordering::SeqCst) + 1;
        let _turn = SHARED.turn.lock().unwrap();
        if SHARED.ended.load(Ordering::SeqCst) >= needed {
            return;
        }
        let own = SHARED.began.fetch_add(1, Ordering::SeqCst) + 1;
        sync(file);
        SHARED.ended.store(own, Ordering::SeqCst);
    }

    fn run(how: How, threads: usize, group: usize, files: &[(PathBuf, PathBuf)]) {
        let next = AtomicUsize::new(0);
        let flush = write_out();
        let written = |file: &File| {
            let mut status = IO_STATUS_BLOCK::default();
            // SAFETY: open for writing.
            assert!(unsafe { flush(handle(file), 2, std::ptr::null(), 0, &mut status) }.is_ok());
        };
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    let mut buffer = vec![0; 1 << 20];
                    loop {
                        let first = next.fetch_add(group, Ordering::Relaxed);
                        if first >= files.len() {
                            return;
                        }
                        let files = &files[first..(first + group).min(files.len())];
                        let temporary = |number: usize| {
                            let name = format!("~gf-{}.tmp", first + number);
                            files[number].1.with_file_name(name)
                        };
                        let mut open = vec![];
                        for (number, (from, to)) in files.iter().enumerate() {
                            match how {
                                How::Copy => copy_api(from, to),
                                How::CopyRename | How::CopyFlushRename => {
                                    copy_api(from, &temporary(number));
                                }
                                _ => {
                                    let to = temporary(number);
                                    let direct = how == How::Direct;
                                    open.push(copy_handle(from, &to, direct, &mut buffer));
                                }
                            }
                        }
                        match how {
                            How::CopyFlushRename => {
                                for number in 0..files.len() {
                                    let mut options = OpenOptions::new();
                                    let file = options
                                        .access_mode(GENERIC_WRITE.0 | FILE_READ_ATTRIBUTES.0)
                                        .open(temporary(number))
                                        .unwrap();
                                    written(&file);
                                    if number + 1 == files.len() {
                                        sync(&file);
                                    }
                                }
                            }
                            How::HandleFlush | How::Shared => open.iter().for_each(written),
                            _ => {}
                        }
                        match how {
                            How::HandleFlush | How::Direct => sync(&open[0]),
                            How::Shared => shared(&open[0]),
                            _ => {}
                        }
                        for (number, (_, to)) in files.iter().enumerate() {
                            match how {
                                How::Copy => {}
                                How::CopyRename | How::CopyFlushRename => {
                                    fs::rename(temporary(number), to).unwrap();
                                }
                                _ => rename(&open[number], to),
                            }
                        }
                    }
                });
            }
        });
    }

    fn explorer(source: &Path, target: &Path) {
        let item = |path: &Path| -> IShellItem {
            // SAFETY: the text lives until the call returns.
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.unwrap()
        };
        // SAFETY: COM is initialised on this thread.
        unsafe {
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
            let flags = FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR;
            operation.SetOperationFlags(flags).unwrap();
            operation
                .CopyItem(&item(source), &item(target), None, None)
                .unwrap();
            operation.PerformOperations().unwrap();
        }
    }

    pub fn main() {
        let folder = PathBuf::from(std::env::args().nth(1).unwrap());
        let count: usize = std::env::args().nth(2).unwrap().parse().unwrap();
        // SAFETY: this thread uses COM from here to its end.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        let source = folder.join("source");
        let folders = count / 100;
        let mut names = vec![];
        for inner in 0..folders {
            fs::create_dir_all(source.join(format!("folder {inner}"))).unwrap();
            for file in 0..100 {
                let name = format!("folder {inner}\\file {file}.txt");
                let size = ((inner * 100 + file) % 16 + 1) << 10;
                fs::write(source.join(&name), vec![b'x'; size]).unwrap();
                names.push(name);
            }
        }
        let measure = |what: String, work: &dyn Fn(&Path)| {
            let target = folder.join("target");
            fs::create_dir(&target).unwrap();
            let start = Instant::now();
            work(&target);
            let time = start.elapsed().as_secs_f64();
            println!("{what:40} {time:7.2} s {:7.0} files/s", count as f64 / time);
            std::thread::scope(|scope| {
                for part in 0..8 {
                    let target = &target;
                    scope.spawn(move || {
                        for inner in (part..folders).step_by(8) {
                            let inner = format!("folder {inner}");
                            let _ = fs::remove_dir_all(target.join("source").join(&inner));
                            let _ = fs::remove_dir_all(target.join(&inner));
                        }
                    });
                }
            });
            fs::remove_dir_all(&target).unwrap();
            // Whatever is still to be written shall not burden the next one.
            let end = File::create(folder.join("end")).unwrap();
            sync(&end);
        };
        let variant = |how: How, threads: usize, group: usize| {
            measure(
                format!("{how:?} threads {threads} group {group}"),
                &|target| {
                    for inner in 0..folders {
                        fs::create_dir(target.join(format!("folder {inner}"))).unwrap();
                    }
                    let files: Vec<_> = (names.iter())
                        .map(|name| (source.join(name), target.join(name)))
                        .collect();
                    run(how, threads, group, &files);
                },
            );
        };
        for _ in 0..2 {
            measure("File Explorer".into(), &|target| explorer(&source, target));
        }
        for threads in [1, 8] {
            variant(How::Copy, threads, 64);
        }
        variant(How::CopyRename, 8, 64);
        variant(How::CopyFlushRename, 8, 64);
        for threads in [1, 4, 8, 16] {
            variant(How::Handle, threads, 64);
            variant(How::HandleFlush, threads, 64);
        }
        for group in [16, 256] {
            variant(How::HandleFlush, 8, group);
        }
        for threads in [4, 8, 16] {
            variant(How::Direct, threads, 64);
            variant(How::Shared, threads, 64);
        }
        variant(How::Shared, 8, 256);
        variant(How::CopyRename, 4, 64);
        measure("File Explorer".into(), &|target| explorer(&source, target));
        fs::remove_dir_all(&folder).unwrap();
    }
}
