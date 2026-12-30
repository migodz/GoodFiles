use super::*;
use crate::data::tests::Offer;
use crate::incoming::tests::{entry, group};
use crate::sta;
use crate::testing::Folder;
use windows::Win32::System::Com::StructuredStorage::StgCreateDocfile;
use windows::core::w;

fn receiver(folder: &Folder) -> Arc<Receiver> {
    Arc::new(Receiver::new(
        folder.path().join("received"),
        Arc::default(),
    ))
}

/// Fetches in this thread what `offer` makes.
fn fetch(
    folder: &Folder,
    job: Arc<Job>,
    offer: impl FnOnce() -> Offer + Send + 'static,
) -> Arc<Job> {
    let (receiver, folder) = (receiver(folder), folder.path().join("files"));
    std::fs::create_dir(&folder).unwrap();
    sta::run(move || {
        let data: IDataObject = offer().into();
        let result = receiver.fetch_all(&job, &data, &folder);
        job.finish(result.err());
        Ok(job)
    })
    .unwrap()
}

fn names(job: &Job, folder: &Folder) -> Vec<String> {
    let base = folder.path().join("files");
    let state = job.state();
    let paths = state.paths.iter();
    paths
        .map(|path| path.strip_prefix(&base).unwrap().to_string_lossy().into())
        .collect()
}

fn descriptor() -> u16 {
    data::format(CFSTR_FILEDESCRIPTORW)
}

fn contents() -> u16 {
    data::format(CFSTR_FILECONTENTS)
}

#[test]
fn files_and_folders_arrive_with_their_contents() {
    for streams in [false, true] {
        let folder = Folder::new(&format!("receive-{streams}"));
        let large = vec![7; PIECE * 2 + 5];
        let size = large.len() as u64;
        let sent = large.clone();
        let job = fetch(&folder, Arc::default(), move || Offer {
            streams,
            ..Offer::with(&[
                (
                    descriptor(),
                    -1,
                    &group(&[
                        entry("说明.txt", Some(3), false),
                        entry("资料", None, true),
                        entry("资料\\图.bin", Some(size), false),
                        entry("说明.txt", Some(1), false),
                        entry("空.txt", Some(0), false),
                    ]),
                ),
                (contents(), 0, b"abc"),
                (contents(), 2, &sent),
                (contents(), 3, b"d"),
                (contents(), 4, b""),
            ])
        });
        assert_eq!(job.state().error, None);
        assert_eq!(
            names(&job, &folder),
            ["说明.txt", "说明 (2).txt", "空.txt", "资料"]
        );
        let read = |name: &str| std::fs::read(folder.path().join("files").join(name)).unwrap();
        assert_eq!(read("说明.txt"), b"abc");
        assert_eq!(read("说明 (2).txt"), b"d");
        assert_eq!(read("空.txt"), b"");
        assert_eq!(read("资料\\图.bin"), large);
        assert_eq!(job.state().done, (size + 4) as f64);
        assert_eq!(job.state().total, Some((size + 4) as f64));
    }
}

#[test]
fn nothing_is_written_outside_and_the_rest_still_arrives() {
    let folder = Folder::new("receive-outside");
    let job = fetch(&folder, Arc::default(), || {
        Offer::with(&[
            (
                descriptor(),
                -1,
                &group(&[
                    entry("..\\outside.txt", Some(1), false),
                    entry("nul.txt", Some(1), false),
                    entry("半\\有.txt", Some(1), false),
                    entry("半\\无.txt", Some(1), false),
                ]),
            ),
            (contents(), 0, b"x"),
            (contents(), 1, b"y"),
            (contents(), 2, b"z"),
        ])
    });
    // The folder is not complete, so it is not reported.
    assert_eq!(names(&job, &folder), ["nul_.txt"]);
    let error = job.state().error.clone().unwrap();
    assert_eq!(error.code, ErrorCode::InvalidName);
    assert!(!folder.path().join("outside.txt").exists());
}

/// The source ended early, or its connection did.
#[test]
fn a_file_that_is_not_complete_is_an_error_and_goes() {
    for streams in [false, true] {
        let folder = Folder::new(&format!("receive-short-{streams}"));
        let job = fetch(&folder, Arc::default(), move || Offer {
            streams,
            ..Offer::with(&[
                (
                    descriptor(),
                    -1,
                    &group(&[
                        entry("短.bin", Some(1000), false),
                        entry("b", Some(1), false),
                    ]),
                ),
                (contents(), 0, b"abc"),
                (contents(), 1, b"b"),
            ])
        });
        assert_eq!(names(&job, &folder), ["b"]);
        let error = job.state().error.clone().unwrap();
        assert_eq!(error.code, ErrorCode::Corrupt);
        assert_eq!(error.path.as_deref(), Some("短.bin"));
        assert!(!folder.path().join("files\\短.bin").exists());
    }
}

#[test]
fn sizes_that_are_too_large_do_not_overflow() {
    let folder = Folder::new("receive-sizes");
    let job = fetch(&folder, Arc::default(), || {
        let files = ["a", "b"].map(|name| entry(name, Some(u64::MAX), false));
        Offer::with(&[(descriptor(), -1, &group(&files))])
    });
    assert_eq!(job.state().total, Some(u64::MAX as f64));
    assert!(job.state().error.is_some() && job.state().paths.is_empty());
}

#[test]
fn text_becomes_a_file_also_beside_a_picture() {
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    let folder = Folder::new("receive-text");
    let job = fetch(&folder, Arc::default(), || {
        let text = "第一行\r\nb 😀\0left over";
        let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        Offer::with(&[(CF_DIB.0, -1, &bitmap()), (CF_UNICODETEXT.0, -1, &text)])
    });
    assert_eq!(job.state().error, None);
    assert_eq!(names(&job, &folder), ["Text.txt"]);
    let text = std::fs::read_to_string(folder.path().join("files\\Text.txt")).unwrap();
    assert_eq!(text, "第一行\r\nb 😀");
}

#[test]
fn a_stop_is_answered_at_once_and_keeps_what_is_complete() {
    let folder = Folder::new("receive-stop");
    let job = Arc::new(Job::default());
    let stopped = job.clone();
    let thread = std::thread::spawn(move || {
        while stopped.state().paths.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let start = Instant::now();
        stopped.stop();
        assert!(start.elapsed() < Duration::from_millis(100));
        assert_eq!(stopped.state().paths.len(), 1);
        assert!(stopped.state().finished);
    });
    let job = fetch(&folder, job, || Offer {
        delay: Duration::from_millis(300),
        ..Offer::with(&[
            (
                descriptor(),
                -1,
                &group(&[entry("a", None, false), entry("b", None, false)]),
            ),
            (contents(), 0, b"a"),
            (contents(), 1, b"b"),
        ])
    });
    thread.join().unwrap();
    assert_eq!(names(&job, &folder), ["a"]);
    let error = job.state().error.clone().unwrap();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert!(!folder.path().join("files\\b").exists());
    assert_eq!(job.state().total, None);
}

#[test]
fn a_mail_that_comes_as_a_storage_becomes_a_file() {
    let folder = Folder::new("receive-storage");
    let (source, target) = (folder.path().join("source"), folder.path().join("方案.msg"));
    let written = target.clone();
    sta::run(move || {
        let mode = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
        // SAFETY: plain calls.
        unsafe {
            let storage = StgCreateDocfile(&HSTRING::from(source.as_os_str()), mode, None).unwrap();
            let stream = storage.CreateStream(w!("text"), mode, 0, 0).unwrap();
            stream.Write(b"content".as_ptr().cast(), 7, None).unwrap();
            drop(stream);
            copy_storage(&storage, &written).unwrap();
        }
        Ok(())
    })
    .unwrap();
    let bytes = std::fs::read(target).unwrap();
    assert!(bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
    assert!(bytes.windows(7).any(|part| part == b"content"));
}

/// Two pixels, the way the clipboard holds them: no file header.
fn bitmap() -> Vec<u8> {
    let mut bytes = Vec::new();
    for long in [40, 2, 1, 1 | 32 << 16, 0, 8, 0, 0, 0, 0] {
        bytes.extend(i32::to_le_bytes(long));
    }
    bytes.extend([1, 2, 3, 255, 4, 5, 6, 255]);
    bytes
}

#[test]
fn pictures_become_files() {
    let folder = Folder::new("receive-picture");
    let job = fetch(&folder, Arc::default(), || {
        Offer::with(&[(CF_DIB.0, -1, &bitmap())])
    });
    assert_eq!(job.state().error, None);
    assert_eq!(names(&job, &folder), ["Picture.png"]);
    let png = std::fs::read(folder.path().join("files\\Picture.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG"));

    let folder = Folder::new("receive-png");
    let job = fetch(&folder, Arc::default(), move || {
        Offer::with(&[
            (CF_DIB.0, -1, &bitmap()),
            (data::format(data::PNG), -1, b"\x89PNG as it is"),
        ])
    });
    assert_eq!(names(&job, &folder), ["Picture.png"]);
    let png = std::fs::read(folder.path().join("files\\Picture.png")).unwrap();
    assert_eq!(png, b"\x89PNG as it is");
}

#[test]
fn the_pixels_of_a_bitmap_are_found_behind_masks_and_colours() {
    let start = |bitmap: &[u8]| {
        let file = bitmap_file(bitmap)?;
        assert_eq!(&file[14..], bitmap);
        assert_eq!(file[2..6], (file.len() as u32).to_le_bytes());
        Some(u32::from_le_bytes(file[10..14].try_into().unwrap()))
    };
    let header = |size: u32, bits: u16, compression: u32, colors: u32| {
        let mut bytes = vec![0; 2000];
        bytes[..4].copy_from_slice(&size.to_le_bytes());
        bytes[14..16].copy_from_slice(&bits.to_le_bytes());
        bytes[16..20].copy_from_slice(&compression.to_le_bytes());
        bytes[32..36].copy_from_slice(&colors.to_le_bytes());
        bytes
    };
    assert_eq!(start(&bitmap()), Some(54));
    assert_eq!(start(&header(40, 32, 3, 0)), Some(66));
    assert_eq!(start(&header(124, 32, 3, 0)), Some(138));
    assert_eq!(start(&header(40, 8, 0, 0)), Some(54 + 1024));
    assert_eq!(start(&header(40, 8, 0, 3)), Some(54 + 12));
    for damaged in [
        header(12, 24, 0, 0),
        header(40, 24, 0, u32::MAX),
        vec![40; 9],
        vec![],
    ] {
        assert_eq!(start(&damaged), None);
    }
}

#[test]
fn only_what_no_process_uses_is_cleaned_up() {
    let folder = Folder::new("receive-clean");
    let root = folder.path().join("received");
    let (running, starting) = (Temporary::new(root.clone()), Temporary::new(root.clone()));
    let used = running.next().unwrap();
    std::fs::write(used.join("a.txt"), "a").unwrap();
    assert_ne!(used, running.next().unwrap());

    let left = root.join("1-1");
    std::fs::create_dir_all(left.join("1").join("资料")).unwrap();
    std::fs::write(left.join("1").join("资料").join("b"), "b").unwrap();
    std::fs::write(root.join("1-1.lock"), "").unwrap();
    starting.clean_up();
    assert!(!left.exists() && !root.join("1-1.lock").exists());
    assert!(used.join("a.txt").exists());

    // Still open somewhere: stays, and goes with the next start.
    let mut options = File::options();
    let open = options.read(true).share_mode(0).open(used.join("a.txt"));
    running.remove();
    assert!(used.join("a.txt").exists());
    drop(open);
    starting.clean_up();
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
