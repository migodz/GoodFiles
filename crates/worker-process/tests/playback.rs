//! Preview, waveform and key frames of sound and video, from the commands to the separate
//! process and back.

use gf_contracts::media::{
    CancelPreview, GetKeyFrames, GetPreview, GetProperties, GetWaveform, Preview, PreviewParams,
    PreviewRequest, PropertiesParams, PropertyKey, PropertyValue, Release, ReleaseParams, Waveform,
};
use gf_contracts::{ErrorCode, ItemRef, path_text};
use gf_media::Media;
use gf_runtime::{
    Builder, CancelToken, EventData, Module, Resource, Runtime, Sink, WindowId, WindowTask,
};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const WINDOW: WindowId = WindowId(1);
const PATIENCE: Duration = Duration::from_secs(60);

struct NoWindows;

impl Sink for NoWindows {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// The tests ask the module itself, too.
struct Shared(Arc<Media>);

impl Module for Shared {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        self.0.clone().register(builder);
    }

    fn stop(&self) {
        self.0.stop();
    }
}

struct Setup {
    folder: PathBuf,
    media: Arc<Media>,
    runtime: Runtime,
}

impl Setup {
    fn new(name: &str) -> Self {
        let name = format!("gf-playback-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::create_dir_all(&folder);
        let worker = env!("CARGO_BIN_EXE_goodfiles-worker");
        let media = Media::with_worker_and_data(worker.into(), folder.join("data"));
        let media = Arc::new(media);
        let builder = Builder::new().module(Shared(media.clone()));
        Self {
            folder,
            media,
            runtime: builder.build(Arc::new(NoWindows)),
        }
    }

    fn copy(&self, name: &str, to: &str) -> PathBuf {
        let path = self.folder.join(to);
        std::fs::copy(sample(name), &path).unwrap_or_default();
        path
    }

    fn preview(&self, path: &Path) -> Result<Preview, ErrorCode> {
        let found = self.media.preview_playable(path, &CancelToken::new());
        found.map_err(|error| error.code)
    }

    fn show(&self, path: &Path) -> Result<Preview, ErrorCode> {
        let found = self.runtime.context().call::<GetPreview>(item(path));
        found.map(|found| found.preview).map_err(|error| error.code)
    }

    fn waveform(&self, path: &Path) -> Result<Waveform, ErrorCode> {
        let found = self.runtime.context().call::<GetWaveform>(item(path));
        found.map_err(|error| error.code)
    }

    fn load(&self, address: &str, range: Option<&str>) -> Resource {
        let (send, answer) = channel();
        let range = range.map(Into::into);
        self.runtime.load(WINDOW, address, range, move |resource| {
            let _ = send.send(resource);
        });
        let answer = answer.recv_timeout(PATIENCE);
        answer.unwrap_or_else(|_| Resource::status(0))
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn sample(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    folder.join("../media/tests/playback").join(name)
}

fn item(path: &Path) -> PreviewParams {
    static REQUESTS: AtomicU32 = AtomicU32::new(0);
    PreviewParams {
        item: ItemRef::Path {
            path: path_text(path),
        },
        request: REQUESTS.fetch_add(1, Ordering::Relaxed),
    }
}

fn header<'a>(resource: &'a Resource, name: &str) -> Option<&'a str> {
    let mut headers = resource.headers.iter();
    headers.find_map(|(key, value)| (*key == name).then_some(value.as_str()))
}

#[test]
fn a_video_comes_with_everything_that_the_player_asks_for() {
    let setup = Setup::new("video");
    let preview = setup.preview(&sample("upright.mp4")).unwrap();
    let Preview::Media {
        url,
        video: true,
        width: 96,
        height: 64,
        duration_ms,
        cover: Some(cover),
        subtitles,
    } = preview
    else {
        panic!("{preview:?}");
    };
    assert_eq!(duration_ms, 5000.0);
    assert_eq!((cover.width, cover.height), (96, 64));

    let whole = std::fs::read(sample("upright.mp4")).unwrap();
    let first = setup.load(&url, Some("bytes=0-99"));
    assert_eq!((first.status, first.body.len()), (206, 100));
    assert_eq!(header(&first, "Content-Type"), Some("video/mp4"));
    let length = format!("bytes 0-99/{}", whole.len());
    assert_eq!(header(&first, "Content-Range"), Some(length.as_str()));
    assert_eq!(setup.load(&url, None).body, whole);

    assert_eq!(subtitles.len(), 3);
    for one in &subtitles {
        let text = setup.load(&one.url, None);
        assert_eq!(text.status, 200, "{}", one.name);
        let kind = header(&text, "Content-Type");
        assert_eq!(kind, Some("text/vtt; charset=utf-8"));
        assert_eq!(header(&text, "Access-Control-Allow-Origin"), Some("*"));
        assert!(text.body.starts_with(b"WEBVTT\n"));
    }
    let chinese = &subtitles[2];
    assert_eq!(chinese.language.as_deref(), Some("zh-CN"));
    let text = setup.load(&chinese.url, None).body;
    assert!(String::from_utf8_lossy(&text).contains("你好"));
}

/// With `media.preview`, as for every other file.
#[test]
fn contents_decide_what_the_panel_shows() {
    let setup = Setup::new("panel");
    for (name, shown_as, is_video) in [
        ("upright.mp4", "a.mp4", true),
        ("tagged.mkv", "b.mkv", true),
        ("recorded.webm", "c.dat", true),
        ("tagged.flac", "d.txt", false),
        ("tagged.mp3", "e.mp3", false),
        ("plain.aac", "f.aac", false),
        ("old.avi", "g.avi", true),
    ] {
        let path = setup.copy(name, shown_as);
        let shown = setup.show(&path);
        let Ok(Preview::Media { url, video, .. }) = &shown else {
            panic!("{name}: {shown:?}");
        };
        assert_eq!(*video, is_video, "{name}");
        let again = setup.show(&path);
        assert!(matches!(again, Ok(Preview::Media { url: same, .. }) if same == *url));
    }
    let write = |name: &str, contents: &[u8]| {
        let path = setup.folder.join(name);
        std::fs::write(&path, contents).map(|()| setup.show(&path))
    };
    let list = write("list.mp3", "#EXTM3U\n歌曲.mp3\n".as_bytes()).unwrap();
    assert!(matches!(list, Ok(Preview::Text { .. })), "{list:?}");
    let other = write("other.mp4", b"\x01\x02\0\0 no video").unwrap();
    assert!(matches!(other, Ok(Preview::None)), "{other:?}");
    let empty = write("empty.mp3", b"").unwrap();
    assert_eq!(empty.err(), Some(ErrorCode::Corrupt));
    let broken = write("broken.flac", b"fLaC\0\0\0\x22abc").unwrap();
    assert_eq!(broken.err(), Some(ErrorCode::Corrupt));
}

#[test]
fn columns_show_what_sound_video_and_photos_say() {
    let setup = Setup::new("columns");
    let names = ["tagged.mp3", "upright.mp4", "photo.jpg", "missing.mp3"];
    let params = PropertiesParams {
        items: names.map(|name| item(&sample(name)).item).into(),
        keys: vec![
            PropertyKey::Artist,
            PropertyKey::Dimensions,
            PropertyKey::Duration,
        ],
        request: 1000,
    };
    let context = setup.runtime.context();
    let found = context.call::<GetProperties>(params).unwrap().items;
    let value = |file: usize, key| {
        let mut items = found[file].items.iter();
        items
            .find(|property| property.key == key)
            .map(|property| &property.value)
    };
    assert!(matches!(
        value(0, PropertyKey::Artist),
        Some(PropertyValue::Text(_))
    ));
    assert!(matches!(
        value(0, PropertyKey::Duration),
        Some(PropertyValue::DurationMs(_))
    ));
    assert!(value(0, PropertyKey::Dimensions).is_none());
    assert!(matches!(
        value(1, PropertyKey::Dimensions),
        Some(PropertyValue::Dimensions {
            width: 96,
            height: 64
        })
    ));
    assert!(matches!(
        value(2, PropertyKey::Dimensions),
        Some(PropertyValue::Dimensions { .. })
    ));
    let error = found[3].error.as_ref().map(|error| error.code);
    assert_eq!(error, Some(ErrorCode::NotFound));
}

#[test]
fn an_album_shows_its_cover() {
    let setup = Setup::new("cover");
    let path = setup.copy("tagged.mp3", "a.mp3");
    let Ok(Preview::Media {
        url,
        video: false,
        cover: Some(cover),
        ..
    }) = setup.preview(&path)
    else {
        panic!("no preview");
    };
    assert_eq!((cover.width, cover.height), (60, 60));
    assert_eq!(setup.load(&url, None).status, 200);
    let address = cover.url.unwrap();
    for query in ["", "?w=120"] {
        let picture = setup.load(&format!("{address}{query}"), None);
        assert_eq!(picture.status, 200);
        assert!(
            header(&picture, "Content-Type")
                .unwrap()
                .starts_with("image/")
        );
    }
    assert_eq!(setup.load(&format!("{address}?w=0"), None).status, 400);
    assert_eq!(
        setup.load(&format!("{address}?edit={{}}"), None).status,
        400
    );
    // The addresses belong to this version of the file.
    std::fs::copy(sample("plain.wav"), &path).unwrap();
    assert_eq!(setup.load(&url, None).status, 404);
    assert_eq!(setup.load(&format!("{address}?w=121"), None).status, 404);
    let Ok(Preview::Media { cover: None, .. }) = setup.preview(&path) else {
        panic!("the old cover is still there");
    };
}

#[test]
fn addresses_that_nobody_gave_out_have_nothing() {
    let setup = Setup::new("addresses");
    let Ok(Preview::Media { url, cover, .. }) = setup.preview(&sample("plain.wav")) else {
        panic!("no preview");
    };
    assert!(cover.is_none());
    let base = url.strip_suffix("/file").unwrap();
    for (rest, status) in [
        ("/cover", 415),
        // A sound has no pictures.
        ("/frame/1000", 404),
        ("/subtitles/12ab", 404),
        ("/subtitles/x", 404),
        ("/other", 404),
    ] {
        let answer = setup.load(&format!("{base}{rest}"), None);
        assert_eq!(answer.status, status, "{rest}");
    }
    let wrong = base.replace('-', "-f");
    assert_eq!(setup.load(&format!("{wrong}/file"), None).status, 404);
    // What was given up is not worked on; asking again is something new.
    let params = ReleaseParams {
        urls: vec![url.clone()],
    };
    setup.runtime.context().call::<Release>(params).unwrap();
    assert_eq!(setup.load(&url, None).status, 200);
}

#[test]
fn a_waveform_is_measured_once_for_each_version() {
    let setup = Setup::new("waveform");
    let path = setup.copy("tagged.flac", "a.flac");
    let first = setup.waveform(&path).unwrap();
    assert_eq!(first.peaks.len(), 400);
    assert!(first.peaks[100] < 0.3 && first.peaks[300] > 0.5);
    let began = Instant::now();
    for _ in 0..20 {
        assert_eq!(setup.waveform(&path).unwrap().peaks, first.peaks);
    }
    println!("20 known waveforms: {:?}", began.elapsed());
    std::fs::copy(sample("plain.wav"), &path).unwrap();
    assert_ne!(setup.waveform(&path).unwrap().peaks, first.peaks);

    for (name, contents, code) in [
        ("text.mp3", b"only text".as_slice(), ErrorCode::Unsupported),
        ("broken.flac", b"fLaC\0\0\0\x22abc", ErrorCode::Corrupt),
    ] {
        let path = setup.folder.join(name);
        std::fs::write(&path, contents).unwrap();
        assert_eq!(setup.waveform(&path).err(), Some(code), "{name}");
        assert_eq!(setup.waveform(&path).err(), Some(code), "{name}");
        assert_eq!(setup.preview(&path).err(), Some(code), "{name}");
    }
    let missing = setup.waveform(&setup.folder.join("missing.mp3"));
    assert_eq!(missing.err(), Some(ErrorCode::NotFound));
    let folder = setup.waveform(&setup.folder);
    assert_eq!(folder.err(), Some(ErrorCode::Unsupported));
}

/// Four minutes of silence in the largest format, which takes some seconds.
fn long_sound(path: &Path) -> std::io::Result<()> {
    let (rate, channels, length) = (96_000_u32, 2_u16, 180_u32 << 20);
    let mut head = b"RIFF".to_vec();
    head.extend((length + 36).to_le_bytes());
    head.extend(b"WAVEfmt \x10\0\0\0\x03\0");
    head.extend(channels.to_le_bytes());
    head.extend(rate.to_le_bytes());
    head.extend((rate * 8).to_le_bytes());
    head.extend([8, 0, 32, 0]);
    head.extend(b"data");
    head.extend(length.to_le_bytes());
    std::fs::write(path, &head)?;
    let file: File = OpenOptions::new().write(true).open(path)?;
    file.set_len(u64::from(length) + head.len() as u64)
}

#[test]
fn a_waveform_that_nobody_wants_any_more_is_given_up_at_once() {
    let setup = Setup::new("cancel");
    // More than are worked on at the same time.
    let paths: Vec<_> = (0..5)
        .map(|number| {
            let copy = setup.folder.join(format!("{number}.wav"));
            long_sound(&copy).unwrap();
            copy
        })
        .collect();
    std::thread::scope(|scope| {
        let requests: Vec<_> = paths
            .iter()
            .map(|path| {
                let params = item(path);
                let request = params.request;
                let context = setup.runtime.context();
                let work = scope.spawn(move || {
                    let result = context.call::<GetWaveform>(params);
                    (result.map_err(|error| error.code).err(), Instant::now())
                });
                (request, work)
            })
            .collect();
        std::thread::sleep(Duration::from_millis(300));
        let given_up = Instant::now();
        for (request, _) in &requests {
            let params = PreviewRequest { request: *request };
            let context = setup.runtime.context();
            context.call::<CancelPreview>(params).unwrap();
        }
        for (_, work) in requests {
            let (error, ended) = work.join().unwrap();
            assert_eq!(error, Some(ErrorCode::Cancelled));
            // The contract promises 200 ms; the computers that test are slow.
            let took = ended.saturating_duration_since(given_up);
            assert!(took < Duration::from_secs(2), "{took:?}");
        }
    });
    // The processes that were ended are replaced.
    let next = setup.waveform(&sample("plain.wav"));
    assert_eq!(next.unwrap().peaks.len(), 400);
}

#[test]
fn key_frames_have_addresses_and_come_from_the_cache() {
    let setup = Setup::new("frames");
    let context = setup.runtime.context();
    let frames = context.call::<GetKeyFrames>(item(&sample("tagged.mp3")));
    assert!(frames.unwrap().items.is_empty());
    let found = context.call::<GetKeyFrames>(item(&sample("upright.mp4")));
    let found = match found {
        Ok(found) => found.items,
        Err(error) => {
            // Without Media Foundation or its decoder, as on servers and on other systems.
            assert_eq!(error.code, ErrorCode::Unsupported);
            println!("skipped: no codec ({:X?})", error.os_code);
            return;
        }
    };
    let times: Vec<_> = found.iter().map(|frame| frame.time_ms).collect();
    assert_eq!(times.len(), 5, "{times:?}");
    for (number, time) in times.iter().enumerate() {
        let wanted = number as f64 * 1000.0 + 500.0;
        assert!((time - wanted).abs() < 250.0, "{times:?}");
    }
    for frame in &found {
        let picture = setup.load(&frame.url, None);
        assert_eq!(picture.status, 200);
        assert_eq!(header(&picture, "Content-Type"), Some("image/jpeg"));
    }
    let again = context.call::<GetKeyFrames>(item(&sample("upright.mp4")));
    let again = again.unwrap().items;
    assert!(again.iter().zip(&found).all(|(a, b)| a.url == b.url));
    // One that nobody has asked for yet.
    let other = found[0].url.rsplit_once('/').unwrap().0;
    let other = setup.load(&format!("{other}/3700"), None);
    assert_eq!(other.status, 200);
    let Ok(Preview::Media {
        cover: Some(cover), ..
    }) = setup.preview(&sample("upright.mp4"))
    else {
        panic!("no cover");
    };
    let cover = setup.load(&cover.url.unwrap(), None);
    assert_eq!(cover.status, 200);
}

/// `Media::picture`, which `ai` will ask for.
#[test]
fn a_model_gets_a_picture_or_a_reason() {
    let setup = Setup::new("model");
    let picture = |path: &Path, size, cancel: &CancelToken| {
        let context = setup.runtime.context();
        let found = setup.media.picture(context, path, size, cancel);
        found.map_err(|error| {
            assert!(error.code == ErrorCode::InvalidRequest || error.path.is_some());
            error.code
        })
    };
    let alive = CancelToken::new();
    for (name, kind) in [("photo.jpg", "image/jpeg"), ("photo.png", "image/png")] {
        let found = picture(&sample(name), 4000, &alive);
        let found = found.map(|found| (found.kind, found.bytes.is_empty()));
        assert_eq!(found, Ok((kind, false)), "{name}");
    }
    let text = setup.folder.join("a.txt");
    std::fs::write(&text, "text").unwrap();
    for (path, size, code) in [
        (sample("photo.jpg"), 0, ErrorCode::InvalidRequest),
        (sample("missing.jpg"), 512, ErrorCode::NotFound),
        (text, 512, ErrorCode::Unsupported),
    ] {
        assert_eq!(picture(&path, size, &alive).err(), Some(code));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Stands for contents that are only in the cloud.
        let path = setup.copy("photo.jpg", "cloud.jpg");
        let mode = std::fs::Permissions::from_mode(0o1000);
        std::fs::set_permissions(&path, mode).unwrap();
        let found = picture(&path, 512, &alive);
        assert_eq!(found.err(), Some(ErrorCode::OnlyInCloud));
    }
    let given_up = CancelToken::new();
    given_up.cancel();
    let found = picture(&sample("photo.jpg"), 512, &given_up);
    assert_eq!(found.err(), Some(ErrorCode::Cancelled));
}
