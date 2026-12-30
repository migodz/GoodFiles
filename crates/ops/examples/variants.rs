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
    use std::io::{Read, Write as _};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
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
    enum Write {
        /// CopyFileExW, opened again when it is to be flushed.
        Copy,
        /// One handle for everything.
        Own,
        /// The same, past the memory of the system.
        Direct,
    }

    /// Flags for `NtFlushBuffersFileEx`, one pass over the group each, then one flush for all.
    type Passes = &'static [u32];
    const DATA: u32 = 1;
    const ALL: u32 = 2;
    /// Really `FlushFileBuffers`.
    const SYNC: u32 = 0;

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
            .write(true)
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

    fn run(how: Write, passes: Passes, threads: usize, group: usize, files: &[(PathBuf, PathBuf)]) {
        let next = AtomicUsize::new(0);
        let flush = write_out();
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
                        let mut open = vec![];
                        for (number, (from, to)) in files.iter().enumerate() {
                            let new = to.with_file_name(format!("~gf-{}.tmp", first + number));
                            if how == Write::Copy {
                                copy_api(from, &new);
                                if passes.is_empty() {
                                    fs::rename(&new, to).unwrap();
                                } else {
                                    let access =
                                        GENERIC_WRITE.0 | DELETE.0 | FILE_READ_ATTRIBUTES.0;
                                    let mut options = OpenOptions::new();
                                    open.push(options.access_mode(access).open(new).unwrap());
                                }
                            } else {
                                open.push(copy_handle(
                                    from,
                                    &new,
                                    how == Write::Direct,
                                    &mut buffer,
                                ));
                            }
                        }
                        for pass in passes {
                            if *pass == SYNC {
                                sync(&open[0]);
                                continue;
                            }
                            for file in &open {
                                let mut status = IO_STATUS_BLOCK::default();
                                // SAFETY: open for writing.
                                let done = unsafe {
                                    flush(handle(file), *pass, std::ptr::null(), 0, &mut status)
                                };
                                assert!(done.is_ok(), "{done:?}");
                            }
                        }
                        for (file, (_, to)) in open.iter().zip(files) {
                            rename(file, to);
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
        let variant = |how: Write, passes: Passes, threads: usize, group: usize| {
            measure(
                format!("{how:?} {passes:?} threads {threads} group {group}"),
                &|target| {
                    for inner in 0..folders {
                        fs::create_dir(target.join(format!("folder {inner}"))).unwrap();
                    }
                    let files: Vec<_> = (names.iter())
                        .map(|name| (source.join(name), target.join(name)))
                        .collect();
                    run(how, passes, threads, group, &files);
                },
            );
        };
        for _ in 0..2 {
            measure("File Explorer".into(), &|target| explorer(&source, target));
        }
        variant(Write::Copy, &[], 8, 64);
        variant(Write::Own, &[], 8, 64);
        variant(Write::Own, &[ALL], 8, 64);
        variant(Write::Own, &[ALL, SYNC], 8, 64);
        variant(Write::Own, &[DATA, SYNC], 8, 64);
        for (threads, group) in [(4, 64), (8, 64), (16, 64), (8, 256)] {
            variant(Write::Own, &[DATA, ALL, SYNC], threads, group);
            variant(Write::Direct, &[ALL, SYNC], threads, group);
        }
        variant(Write::Direct, &[SYNC], 8, 64);
        variant(Write::Copy, &[DATA, ALL, SYNC], 8, 64);
        measure("File Explorer".into(), &|target| explorer(&source, target));
        fs::remove_dir_all(&folder).unwrap();
    }
}
