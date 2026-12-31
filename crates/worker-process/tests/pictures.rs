//! Addresses and pictures from the commands to the separate process and back.

use gf_contracts::media::{
    ArchiveQuery, Block, ClearCache, GetArchiveEntries, GetCacheInfo, GetPreview, GetVisuals,
    Preview, PreviewParams, Previewed, VisualInfo, VisualsParams,
};
use gf_contracts::settings::{GetSettings, SettingsChanged, SettingsMap};
use gf_contracts::{Empty, ErrorCode, ItemRef, path_text};
use gf_media::Media;
use gf_runtime::{Builder, EventData, Module, Resource, Runtime, Sink, WindowId, WindowTask};
use std::fs::{File, FileTimes};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

const WINDOW: WindowId = WindowId(1);
const PATIENCE: Duration = Duration::from_secs(60);

struct NoWindows;

impl Sink for NoWindows {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn sample(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    folder.join("../media/tests/pictures").join(name)
}

/// A folder of its own for the files and the cache of a test.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let name = format!("gf-pictures-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::create_dir_all(folder.join("files"));
        Self(folder)
    }

    fn files(&self) -> PathBuf {
        self.0.join("files")
    }

    /// Changed so many seconds after a fixed time.
    fn write(&self, name: &str, contents: &[u8], seconds: u64) -> std::io::Result<PathBuf> {
        let path = self.files().join(name);
        let mut file = File::create(&path)?;
        file.write_all(contents)?;
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds);
        file.set_times(FileTimes::new().set_modified(time))?;
        Ok(path)
    }

    fn copy(&self, name: &str, to: &str, seconds: u64) -> std::io::Result<PathBuf> {
        self.write(to, &std::fs::read(sample(name))?, seconds)
    }

    fn runtime(&self) -> Runtime {
        self.runtime_with(env!("CARGO_BIN_EXE_goodfiles-worker"))
    }

    /// Everything that this one answers comes from the cache or from the file itself.
    fn runtime_without_worker(&self) -> Runtime {
        self.runtime_with("gf-no-such-program")
    }

    fn runtime_with(&self, worker: &str) -> Runtime {
        let media = Media::with_worker_and_data(worker.into(), self.0.join("data"));
        Builder::new().module(media).build(Arc::new(NoWindows))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn items(paths: &[PathBuf]) -> VisualsParams {
    static REQUESTS: AtomicU32 = AtomicU32::new(0);
    let item = |path| ItemRef::Path {
        path: path_text(path),
    };
    VisualsParams {
        items: paths.iter().map(item).collect(),
        request: REQUESTS.fetch_add(1, Ordering::Relaxed),
    }
}

fn visuals(runtime: &Runtime, paths: &[PathBuf]) -> Vec<VisualInfo> {
    let found = runtime.context().call::<GetVisuals>(items(paths));
    found.map(|found| found.items).unwrap_or_default()
}

fn url(runtime: &Runtime, path: &Path) -> String {
    let found = visuals(runtime, &[path.to_owned()]).pop();
    found.and_then(|one| one.url).unwrap_or_default()
}

fn begin(runtime: &Runtime, address: &str, range: Option<&str>) -> Receiver<Resource> {
    let (send, answer) = channel();
    let range = range.map(Into::into);
    runtime.load(WINDOW, address, range, move |resource| {
        let _ = send.send(resource);
    });
    answer
}

fn load(runtime: &Runtime, address: &str, range: Option<&str>) -> Resource {
    let answer = begin(runtime, address, range);
    let missing = |_| Resource::status(0);
    let answer = answer.recv_timeout(PATIENCE).unwrap_or_else(missing);
    let allowed = header(&answer, "Access-Control-Allow-Origin");
    assert_eq!(allowed, Some("*"), "{address}: {}", answer.status);
    answer
}

fn header<'a>(resource: &'a Resource, name: &str) -> Option<&'a str> {
    let mut headers = resource.headers.iter();
    headers.find_map(|(key, value)| (*key == name).then_some(value.as_str()))
}

#[test]
fn sizes_arrive_with_the_addresses_and_one_missing_file_holds_up_nothing() {
    let folder = Scratch::new("sizes");
    let runtime = folder.runtime();
    let damaged = folder.write("damaged.png", b"\x89PNG\r\n\x1A\n", 0);
    let paths = [
        sample("turned.jpg"),
        folder.files().join("missing.jpg"),
        damaged.unwrap(),
        sample("camera.dng"),
        folder.files(),
        folder.write("notes.zip", b"PK", 0).unwrap(),
        folder.write("empty.jpg", b"", 0).unwrap(),
        // By contents, whatever the name says.
        folder.copy("turned.png", "really a png.jpg", 0).unwrap(),
    ];
    let found = visuals(&runtime, &paths);
    let sizes: Vec<_> = found.iter().map(|one| (one.width, one.height)).collect();
    let none = (0, 0);
    assert_eq!(
        sizes,
        [
            (200, 300),
            none,
            none,
            (1208, 1808),
            none,
            none,
            none,
            (20, 40)
        ]
    );
    for one in &found {
        assert_eq!(one.url.is_some(), one.width > 0);
    }
    let many = vec![sample("turned.jpg"); 201];
    let refused = runtime.context().call::<GetVisuals>(items(&many));
    assert_eq!(refused.unwrap_err().code, ErrorCode::InvalidRequest);
}

#[test]
fn an_address_stays_until_the_file_changes() {
    let folder = Scratch::new("tokens");
    let runtime = folder.runtime();
    let path = folder.copy("turned.jpg", "a.jpg", 0).unwrap();
    let first = url(&runtime, &path);
    assert_eq!(url(&runtime, &path), first);
    assert_eq!(load(&runtime, &first, None).status, 200);

    folder.copy("large.jpg", "a.jpg", 10).unwrap();
    // The old address belongs to contents that are gone.
    let gone = load(&runtime, &first, None);
    assert_eq!(gone.status, 404);
    assert_eq!(header(&gone, "Cache-Control"), Some("no-store"));
    let changed = visuals(&runtime, std::slice::from_ref(&path)).swap_remove(0);
    assert_ne!(changed.url.as_ref(), Some(&first));
    assert_eq!((changed.width, changed.height), (2400, 1600));
    let changed = changed.url.unwrap();
    assert_eq!(load(&runtime, &changed, None).status, 200);
    // The same when the file itself is gone.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(load(&runtime, &changed, None).status, 404);
}

#[test]
fn a_known_picture_needs_no_process() {
    let folder = Scratch::new("cached");
    let paths = [sample("large.jpg"), sample("clear.png")];
    let runtime = folder.runtime();
    let found = visuals(&runtime, &paths);
    let pictures = |runtime: &Runtime, width: u32| {
        let found = visuals(runtime, &paths);
        let urls = found.into_iter().map(|one| one.url.unwrap());
        let all = urls.map(|url| load(runtime, &format!("{url}?w={width}"), None));
        all.map(|one| (one.status, one.body)).collect::<Vec<_>>()
    };
    let first = pictures(&runtime, 200);
    assert!(first.iter().all(|one| one.0 == 200 && !one.1.is_empty()));
    // Longer than a page of the database, so that clearing it makes a difference.
    let larger = format!("{}?w=1000", url(&runtime, &paths[0]));
    assert_eq!(load(&runtime, &larger, None).status, 200);
    let info = runtime.context().call::<GetCacheInfo>(Empty {}).unwrap();
    assert_eq!(info.limit_bytes, f64::from(1 << 30));
    runtime.stop();
    drop(runtime);

    let runtime = folder.runtime_without_worker();
    assert_eq!(visuals(&runtime, &paths).len(), found.len());
    for (one, before) in visuals(&runtime, &paths).iter().zip(&found) {
        assert_eq!((one.width, one.height), (before.width, before.height));
    }
    // Another width with the same step, and a smaller one.
    assert_eq!(pictures(&runtime, 256), first);
    assert_eq!(pictures(&runtime, 100), first);
    assert!(pictures(&runtime, 2000).iter().all(|one| one.0 == 503));

    let before = runtime.context().call::<GetCacheInfo>(Empty {}).unwrap();
    let after = runtime.context().call::<ClearCache>(Empty {}).unwrap();
    assert!(after.bytes < before.bytes);
    // Nothing is known any more, and nothing can be found out.
    let unknown = visuals(&runtime, &paths);
    assert!(unknown.iter().all(|one| one.width == 0));
}

/// Contents that must not be read, see `source::only_in_cloud`.
#[cfg(unix)]
mod in_the_cloud {
    use super::*;
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;

    fn put(path: &Path, is_away: bool) -> std::io::Result<()> {
        let mode = if is_away { 0o1000 } else { 0o644 };
        set_permissions(path, Permissions::from_mode(mode))
    }

    /// Stands for the thumbnail that Windows has.
    fn beside(folder: &Scratch, name: &str) -> std::io::Result<PathBuf> {
        let to = format!("{name}.thumbnail");
        folder.copy("turned.jpg", &to, 0)
    }

    #[test]
    fn a_thumbnail_that_windows_has_is_shown() {
        let folder = Scratch::new("cloud");
        let runtime = folder.runtime();
        let names = ["photo.jpg", "movie.mp4", "none.jpg", "drawing.svg"];
        let paths = names.map(|name| folder.copy("large.jpg", name, 0).unwrap());
        for path in &paths {
            put(path, true).unwrap();
        }
        for name in [names[0], names[1], names[3]] {
            beside(&folder, name).unwrap();
        }
        let found = visuals(&runtime, &paths);
        for one in [&found[0], &found[1], &found[3]] {
            assert_eq!((one.width, one.height), (200, 300));
            assert!(one.approximate);
        }
        assert_eq!((&found[2].url, found[2].width), (&None, 0));
        let thumbnail = std::fs::read(sample("turned.jpg")).unwrap();
        let address = found[0].url.clone().unwrap();
        for query in ["", "?w=100", "?w=5000"] {
            let answer = load(&runtime, &format!("{address}{query}"), None);
            assert_eq!((answer.status, &answer.body), (200, &thumbnail), "{query}");
        }
        // Nothing but the picture: the file itself stays where it is.
        assert_eq!(load(&runtime, &format!("{address}/file"), None).status, 415);

        // As soon as it is here, it is shown as it is, and the browser has not kept the other.
        let larger = format!("{address}?w=5000");
        let kept = load(&runtime, &larger, None);
        assert_eq!(header(&kept, "Cache-Control"), Some("no-store"));
        put(&paths[0], false).unwrap();
        let own = std::fs::read(sample("large.jpg")).unwrap();
        assert_eq!(load(&runtime, &larger, None).body, own);
        let here = visuals(&runtime, &paths[..1]).swap_remove(0);
        assert_eq!((here.width, here.height), (2400, 1600));
        assert!(!here.approximate);
    }

    #[test]
    fn a_picture_that_was_seen_before_stays() {
        let folder = Scratch::new("freed");
        let runtime = folder.runtime();
        let seen = folder.copy("large.jpg", "seen.jpg", 0).unwrap();
        let unseen = folder.copy("large.jpg", "unseen.jpg", 0).unwrap();
        let paths = [seen, unseen];
        let found = visuals(&runtime, &paths);
        let address = found[0].url.clone().unwrap();
        let before = load(&runtime, &format!("{address}?w=300"), None);
        assert_eq!(before.status, 200);
        runtime.context().call::<GetCacheInfo>(Empty {}).unwrap();
        runtime.stop();
        drop(runtime);

        // The user frees the space of both. The size that was read is still right.
        for path in &paths {
            put(path, true).unwrap();
        }
        let runtime = folder.runtime();
        let found = visuals(&runtime, &paths);
        assert_eq!((found[0].width, found[0].height), (2400, 1600));
        assert!(!found[0].approximate);
        assert_eq!((&found[1].url, found[1].width), (&None, 0));
        let address = found[0].url.clone().unwrap();
        for query in ["?w=300", "?w=2400", ""] {
            let answer = load(&runtime, &format!("{address}{query}"), None);
            assert_eq!(
                (answer.status, &answer.body),
                (200, &before.body),
                "{query}"
            );
        }
    }

    #[test]
    fn no_command_reads_the_contents() {
        let folder = Scratch::new("unread");
        let runtime = folder.runtime();
        let path = folder.copy("large.jpg", "a.jpg", 0).unwrap();
        let address = url(&runtime, &path);
        put(&path, true).unwrap();
        // Given out before, with nothing at hand.
        for query in ["", "?w=100", "/file"] {
            let answer = load(&runtime, &format!("{address}{query}"), None);
            assert_eq!(answer.status, 415, "{query}");
        }
        let error = preview(&runtime, &path).err().map(|error| error.code);
        assert_eq!(error, Some(ErrorCode::OnlyInCloud));
    }
}

#[test]
fn the_file_itself_is_answered_with_its_type_and_in_parts() {
    let folder = Scratch::new("ranges");
    let runtime = folder.runtime();
    for (name, kind) in [
        ("turned.jpg", "image/jpeg"),
        ("clear.png", "image/png"),
        ("moving.gif", "image/gif"),
        ("exact.webp", "image/webp"),
        ("turned.avif", "image/avif"),
        ("simple.bmp", "image/bmp"),
        ("sizes.ico", "image/x-icon"),
    ] {
        let path = folder.copy(name, &format!("{name}.jpg"), 0).unwrap();
        let answer = load(&runtime, &url(&runtime, &path), None);
        assert_eq!(answer.status, 200, "{name}");
        assert_eq!(header(&answer, "Content-Type"), Some(kind));
        let lasting = Some("max-age=31536000, immutable");
        assert_eq!(header(&answer, "Cache-Control"), lasting);
        assert_eq!(answer.body, std::fs::read(sample(name)).unwrap());
    }
    let drawing = "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='20'/>";
    let drawing = folder.write("a.svg", drawing.as_bytes(), 0).unwrap();
    let address = url(&runtime, &drawing);
    // A drawing is sharp at every size.
    let small = load(&runtime, &format!("{address}?w=16"), None);
    assert_eq!(header(&small, "Content-Type"), Some("image/svg+xml"));
    assert_eq!(small.body, std::fs::read(&drawing).unwrap());

    let contents = std::fs::read(sample("large.jpg")).unwrap();
    let address = url(&runtime, &sample("large.jpg"));
    let part = load(&runtime, &address, Some("bytes=100-199"));
    assert_eq!((part.status, &part.body[..]), (206, &contents[100..200]));
    let whole = format!("bytes 100-199/{}", contents.len());
    assert_eq!(header(&part, "Content-Range"), Some(whole.as_str()));
    let beyond = load(&runtime, &address, Some("bytes=999999999-"));
    assert_eq!((beyond.status, beyond.body.len()), (416, 0));
}

#[test]
fn a_format_that_the_interface_cannot_show_is_decoded() {
    let folder = Scratch::new("raw");
    let runtime = folder.runtime();
    let address = url(&runtime, &sample("camera.dng"));
    for address in [address.clone(), format!("{address}?w=300")] {
        let answer = load(&runtime, &address, None);
        assert_eq!(answer.status, 200);
        assert_eq!(header(&answer, "Content-Type"), Some("image/jpeg"));
        assert!(answer.body.starts_with(b"\xFF\xD8\xFF"));
    }
}

#[test]
fn wrong_addresses_are_not_answered() {
    let folder = Scratch::new("wrong");
    let runtime = folder.runtime();
    let address = url(&runtime, &sample("large.jpg"));
    for wrong in [
        "https://thumb.goodfiles.example/".to_owned(),
        "https://thumb.goodfiles.example/0-0".to_owned(),
        format!("{address}0"),
        format!("{address}/1"),
        format!("{address}/page"),
    ] {
        assert_eq!(load(&runtime, &wrong, None).status, 404, "{wrong}");
    }
    for query in ["w=none", "w=0", "page=1", "edit=1"] {
        for part in ["", "/inside/1", "/page/1"] {
            let wrong = format!("{address}{part}?{query}");
            assert_eq!(load(&runtime, &wrong, None).status, 400, "{wrong}");
        }
    }
    // Only the picture that the file is can be edited.
    for part in ["/file", "/inside/1", "/page/1"] {
        let wrong = format!("{address}{part}?edit=%7B%7D");
        assert_eq!(load(&runtime, &wrong, None).status, 400, "{wrong}");
    }
    // A picture is neither a font nor an archive nor a document.
    for part in ["file", "inside/0", "page/1"] {
        let wrong = format!("{address}/{part}");
        assert_eq!(load(&runtime, &wrong, None).status, 415, "{wrong}");
    }
}

fn preview(runtime: &Runtime, path: &Path) -> gf_runtime::Result<Previewed> {
    let params = items(&[path.to_owned()]);
    let params = PreviewParams {
        item: params.items[0].clone(),
        request: params.request,
    };
    runtime.context().call::<GetPreview>(params)
}

/// Width of a PNG or JPEG file, 0 for anything else.
fn width(answer: &Resource) -> u32 {
    let number = |at: usize| {
        let bytes = answer.body.get(at..).and_then(<[u8]>::first_chunk);
        bytes.map_or(0, |bytes| u16::from_be_bytes(*bytes))
    };
    match header(answer, "Content-Type") {
        // Two halves, of which the first is 0 for a usual picture.
        Some("image/png") if number(16) == 0 => number(18).into(),
        Some("image/jpeg") => {
            let mut at = 2;
            while matches!(number(at), 0xFF01..) && !matches!(number(at), 0xFFC0..=0xFFC2) {
                at += 2 + usize::from(number(at + 2));
            }
            number(at + 7).into()
        }
        _ => 0,
    }
}

#[test]
fn pages_are_drawn_once() {
    let folder = Scratch::new("pages");
    let runtime = folder.runtime();
    let pdf = sample("../documents/outline.pdf");
    let Preview::Pages { url: pages, .. } = preview(&runtime, &pdf).unwrap().preview else {
        panic!("no pages");
    };
    let page = |rest: &str| load(&runtime, &format!("{pages}/{rest}"), None);
    let first = page("1?w=300");
    assert_eq!((first.status, width(&first)), (200, 512));
    assert_eq!(width(&page("3")), 2048);
    assert_eq!([page("0"), page("4")].map(|one| one.status), [404, 404]);
    let whole = pages.replace("/page", "/file");
    assert_eq!(load(&runtime, &whole, None).status, 415);
    runtime.stop();
    drop(runtime);

    let runtime = folder.runtime_without_worker();
    let address = url(&runtime, &pdf);
    let page = |rest: &str| load(&runtime, &format!("{address}/page/{rest}"), None);
    // Another width with the same step.
    assert_eq!(page("1?w=500").body, first.body);
    assert_eq!(page("2?w=500").status, 503);
}

#[test]
fn a_font_is_answered_as_it_is() {
    let folder = Scratch::new("font");
    let runtime = folder.runtime();
    // Only a name, which is all that is needed to describe it.
    let name: Vec<u8> = "Sample".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let short = |numbers: &[u16]| -> Vec<u8> {
        let numbers = numbers.iter();
        numbers.flat_map(|number| number.to_be_bytes()).collect()
    };
    let record = short(&[0, 1, 18, 3, 1, 0x409, 1, name.len() as u16, 0]);
    let mut font = short(&[1, 0, 1, 16, 0, 0]);
    font.extend(b"name\0\0\0\0");
    font.extend(28_u32.to_be_bytes());
    font.extend(((record.len() + name.len()) as u32).to_be_bytes());
    font.extend([record, name].concat());
    let path = folder.write("sample.ttf", &font, 0).unwrap();
    let shown = preview(&runtime, &path).unwrap().preview;
    let Preview::Font { url, family, .. } = shown else {
        panic!("{shown:?}");
    };
    assert_eq!(family, "Sample");
    let answer = load(&runtime, &url, None);
    assert_eq!(header(&answer, "Content-Type"), Some("font/ttf"));
    assert_eq!(answer.body, font);
    let part = load(&runtime, &url, Some("bytes=4-9"));
    assert_eq!((part.status, part.body.as_slice()), (206, &font[4..10]));
}

/// An archive without compression.
fn archive_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut contents = Vec::new();
    let mut directory = Vec::new();
    for (name, file) in files {
        let mut check = u32::MAX;
        for byte in *file {
            check ^= u32::from(*byte);
            for _ in 0..8 {
                check = (check >> 1) ^ (0xEDB8_8320 * (check & 1));
            }
        }
        let length = (file.len() as u32).to_le_bytes();
        let mut common = vec![20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
        common.extend([(!check).to_le_bytes(), length, length].concat());
        common.extend([name.len() as u8, 0, 0, 0]);
        directory.extend(b"PK\x01\x02\x14\0");
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend((contents.len() as u32).to_le_bytes());
        directory.extend(name.as_bytes());
        contents.extend(b"PK\x03\x04");
        contents.extend(&common);
        contents.extend(name.as_bytes());
        contents.extend(*file);
    }
    let (start, count) = (contents.len() as u32, files.len() as u8);
    contents.extend(&directory);
    contents.extend([b'P', b'K', 5, 6, 0, 0, 0, 0, count, 0, count, 0]);
    contents.extend([(directory.len() as u32).to_le_bytes(), start.to_le_bytes()].concat());
    contents.extend([0, 0]);
    contents
}

#[test]
fn pictures_inside_of_files_have_addresses() {
    let folder = Scratch::new("inside");
    let runtime = folder.runtime();
    let shown = preview(&runtime, &sample("../documents/styled.docx"))
        .unwrap()
        .preview;
    let Preview::Document {
        contents, cover, ..
    } = shown
    else {
        panic!("{shown:?}");
    };
    let picture = contents.blocks.into_iter().find_map(|block| match block {
        Block::Picture { visual, .. } => visual.url,
        _ => None,
    });
    for address in [picture.unwrap(), cover.unwrap().url.unwrap()] {
        let whole = width(&load(&runtime, &address, None));
        let small = width(&load(&runtime, &format!("{address}?w=100"), None));
        assert!((100..=whole).contains(&small), "{small} of {whole}");
    }

    let gif = std::fs::read(sample("moving.gif")).unwrap();
    let raw = std::fs::read(sample("camera.dng")).unwrap();
    let archive = archive_of(&[
        ("a/moving.gif", &gif),
        ("a/photo.dng", &raw),
        ("a/text.jpg", b"only text"),
        ("a/text.txt", b"only text"),
    ]);
    let archive = folder.write("a.zip", &archive, 0).unwrap();
    let version = preview(&runtime, &archive).unwrap().version;
    let open = |version: String| {
        let params = items(std::slice::from_ref(&archive));
        runtime.context().call::<GetArchiveEntries>(ArchiveQuery {
            item: params.items[0].clone(),
            version,
            folder: "a".into(),
            offset: 0,
            limit: 10,
            password: None,
            request: params.request,
        })
    };
    let urls = open(version.clone()).unwrap().entries.into_iter();
    let urls: Vec<_> = urls.map(|entry| entry.url).collect();
    let [Some(moving), Some(photo), Some(text), None] = urls.as_slice() else {
        panic!("{urls:?}");
    };
    let whole = load(&runtime, moving, None);
    assert_eq!(header(&whole, "Content-Type"), Some("image/gif"));
    assert_eq!(whole.body, gif);
    // A format that the interface cannot show.
    assert!(width(&load(&runtime, photo, None)) > 1000);
    assert!(width(&load(&runtime, &format!("{photo}?w=200"), None)) >= 200);
    for _ in 0..2 {
        assert_eq!(load(&runtime, text, None).status, 415);
    }
    let beyond = moving.replace("/inside/0", "/inside/9");
    assert_eq!(load(&runtime, &beyond, None).status, 404);

    folder.write("a.zip", &archive_of(&[]), 9).unwrap();
    assert_eq!(load(&runtime, moving, None).status, 404);
    assert_eq!(open(version).unwrap_err().code, ErrorCode::Changed);
}

#[test]
fn a_picture_has_one_address_in_folders_and_large() {
    let folder = Scratch::new("large");
    let runtime = folder.runtime();
    let shown = preview(&runtime, &sample("moving.gif")).unwrap().preview;
    let Preview::Image { url, animated, .. } = shown else {
        panic!("{shown:?}");
    };
    assert!(animated);
    assert_eq!(self::url(&runtime, &sample("moving.gif")), url);
    assert_eq!(load(&runtime, &url, None).status, 200);
    let layers = preview(&runtime, &sample("layers.psd")).unwrap().preview;
    let Preview::Image { url, layers, .. } = layers else {
        panic!("{layers:?}");
    };
    assert!(layers.is_some());
    assert!(width(&load(&runtime, &url, None)) > 0);
}

/// Stands in for the settings module, with a limit of 50 MB.
struct Preferences;

fn limit(bytes: u64) -> SettingsMap {
    let key = "settings.thumbnailCacheLimit".to_owned();
    SettingsMap {
        values: [(key, bytes.into())].into(),
    }
}

impl Module for Preferences {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetSettings>(|_, _| Ok(limit(50_000_000)));
    }
}

#[test]
fn the_limit_follows_the_setting() {
    let folder = Scratch::new("setting");
    let media = Media::with_worker_and_data("gf-no-such-program".into(), folder.0.join("data"));
    let runtime = Builder::new().module(media).module(Preferences);
    let runtime = runtime.build(Arc::new(NoWindows));
    let most = || {
        let info = runtime.context().call::<GetCacheInfo>(Empty {});
        info.unwrap().limit_bytes
    };
    assert_eq!(most(), 50_000_000.0);
    runtime.context().emit(SettingsChanged {
        values: limit(70_000_000).values,
        reset: vec![],
    });
    assert_eq!(most(), 70_000_000.0);
    runtime.context().emit(SettingsChanged {
        values: Default::default(),
        reset: vec!["settings.thumbnailCacheLimit".into()],
    });
    assert_eq!(most(), f64::from(1 << 30));
}

/// These need files at which the process crashes or takes long, which only the decoder for
/// other systems offers.
#[cfg(not(windows))]
mod with_strange_files {
    use super::*;
    use gf_contracts::media::{CancelPreview, PreviewRequest, Release, ReleaseParams};
    use std::time::Instant;

    fn picture_with(mark: &str) -> Vec<u8> {
        let mut contents = std::fs::read(sample("large.jpg")).unwrap_or_default();
        contents.extend(mark.as_bytes());
        contents
    }

    #[test]
    fn a_crash_concerns_only_the_file_that_causes_it() {
        let folder = Scratch::new("crash");
        let runtime = folder.runtime();
        let mut paths = Vec::new();
        for number in 0..40 {
            let name = format!("{number}.jpg");
            paths.push(if number % 13 == 5 {
                folder.write(&name, b"strange gf-test:crash", 0).unwrap()
            } else {
                folder.copy("turned.jpg", &name, number).unwrap()
            });
        }
        let found = visuals(&runtime, &paths);
        for (number, one) in found.iter().enumerate() {
            let expected = if number % 13 == 5 { 0 } else { 200 };
            assert_eq!(one.width, expected, "{number}");
            assert_eq!(one.url.is_some(), expected > 0);
        }
        // The crash is remembered, also on the disk.
        runtime.stop();
        let runtime = folder.runtime_without_worker();
        let again = visuals(&runtime, &paths);
        assert!(again[5].url.is_none() && again[5].width == 0);
        assert_eq!(again[6].width, 200);
    }

    #[test]
    fn a_picture_that_crashes_the_decoder_is_not_shown_again() {
        let folder = Scratch::new("decoder");
        let runtime = folder.runtime();
        let contents = picture_with("gf-test:crash");
        let path = folder.write("a.jpg", &contents, 0).unwrap();
        let fine = folder.copy("large.jpg", "b.jpg", 0).unwrap();
        let address = format!("{}?w=300", url(&runtime, &path));
        assert_eq!(load(&runtime, &address, None).status, 415);
        let fine = format!("{}?w=300", url(&runtime, &fine));
        assert_eq!(load(&runtime, &fine, None).status, 200);
        assert_eq!(visuals(&runtime, &[path])[0].url, None);
    }

    #[test]
    fn a_picture_that_left_the_screen_is_dropped_until_it_is_asked_for_again() {
        let folder = Scratch::new("release");
        let runtime = folder.runtime();
        let contents = picture_with("gf-test:slow");
        let processors = std::thread::available_parallelism().unwrap().get() as u64;
        let paths: Vec<_> = (0..processors * 4)
            .map(|n| folder.write(&format!("{n}.jpg"), &contents, n).unwrap())
            .collect();
        let addresses: Vec<_> = visuals(&runtime, &paths)
            .into_iter()
            .map(|one| format!("{}?w=300", one.url.unwrap()))
            .collect();
        let waiting: Vec<_> = addresses.iter().map(|a| begin(&runtime, a, None)).collect();
        // As many as there are processors have begun; the others wait.
        let (seen, left) = waiting.split_at(processors as usize);
        std::thread::sleep(Duration::from_millis(100));
        let urls = addresses[processors as usize..].to_vec();
        let again = urls[0].clone();
        let released = runtime.context().call::<Release>(ReleaseParams { urls });
        released.unwrap();
        let again = begin(&runtime, &again, None);
        for answer in left {
            assert_eq!(answer.recv_timeout(PATIENCE).unwrap().status, 404);
        }
        for answer in seen.iter().chain([&again]) {
            assert_eq!(answer.recv_timeout(PATIENCE).unwrap().status, 200);
        }
    }

    #[test]
    fn a_request_for_sizes_can_be_given_up_and_repeated() {
        let folder = Scratch::new("cancel");
        let runtime = folder.runtime();
        // Without a readable header the size comes from the decoder, which takes its time.
        let paths: Vec<_> = (0..200)
            .map(|n| {
                let name = format!("{n}.tif");
                folder.write(&name, b"II*\0gf-test:slow", n).unwrap()
            })
            .collect();
        let request = items(&paths);
        let number = request.request;
        std::thread::scope(|scope| {
            let context = runtime.context();
            let first = scope.spawn(move || {
                let result = context.call::<GetVisuals>(request);
                (result.map(|_| ()), Instant::now())
            });
            std::thread::sleep(Duration::from_millis(400));
            let start = Instant::now();
            let cancel = PreviewRequest { request: number };
            runtime.context().call::<CancelPreview>(cancel).unwrap();
            let (result, end) = first.join().unwrap();
            assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
            assert!(
                end - start < Duration::from_millis(200),
                "{:?}",
                end - start
            );
        });
        // The number is free again, and nothing counts as damaged.
        let mut again = items(&[sample("turned.jpg")]);
        again.request = number;
        let again = runtime.context().call::<GetVisuals>(again);
        assert_eq!(again.unwrap().items[0].width, 200);
        let info = visuals(&runtime, &[sample("large.jpg")]);
        assert_eq!(info[0].width, 2400);
    }

    /// The numbers of a page only rise, so the same one again comes from another page.
    #[test]
    fn a_page_that_is_loaded_anew_ends_the_requests_of_the_one_before() {
        let folder = Scratch::new("anew");
        let runtime = folder.runtime();
        let path = folder.write("a.tif", b"II*\0gf-test:slow", 0).unwrap();
        let request = items(&vec![path; 50]);
        let number = request.request;
        std::thread::scope(|scope| {
            let context = runtime.context();
            let first = scope.spawn(move || context.call::<GetVisuals>(request));
            std::thread::sleep(Duration::from_millis(400));
            let mut same = items(&[sample("turned.jpg")]);
            same.request = number;
            let same = runtime.context().call::<GetVisuals>(same);
            assert_eq!(same.unwrap().items[0].width, 200);
            let first = first.join().unwrap();
            assert_eq!(first.unwrap_err().code, ErrorCode::Cancelled);
        });
    }

    /// Four requests take as long as one, also when there is only one processor.
    #[test]
    fn a_picture_that_is_asked_for_twice_is_decoded_once() {
        let folder = Scratch::new("twice");
        let runtime = folder.runtime();
        let path = folder.write("a.jpg", &picture_with("gf-test:slow"), 0);
        let address = format!("{}?w=300", url(&runtime, &path.unwrap()));
        let start = Instant::now();
        let answers: Vec<_> = (0..4).map(|_| begin(&runtime, &address, None)).collect();
        for answer in &answers {
            assert_eq!(answer.recv_timeout(PATIENCE).unwrap().status, 200);
        }
        let took = start.elapsed();
        assert!(took < Duration::from_millis(900), "{took:?}");
    }
}

/// Windows on the machines that run the checks differs from that of the users, above all in its
/// codecs, so these tests also say what they found. Written past the test harness, which shows
/// what a test prints only when it fails.
#[cfg(windows)]
mod on_windows {
    use super::*;
    use std::time::Instant;

    fn say(text: &str) {
        let _ = writeln!(std::io::stderr(), "[pictures] {text}");
    }

    #[test]
    fn windows_takes_pictures_of_videos_albums_and_documents() {
        let folder = Scratch::new("shell");
        let runtime = folder.runtime();
        for name in ["video.mp4", "album.mp3", "report.docx"] {
            let path = folder.copy(name, name, 0).unwrap();
            let start = Instant::now();
            let found = visuals(&runtime, &[path]).swap_remove(0);
            let took = start.elapsed();
            let status = found.url.as_ref().map(|url| {
                let answer = load(&runtime, &format!("{url}?w=128"), None);
                (answer.status, answer.body.len())
            });
            let (size, duration) = ((found.width, found.height), found.duration_ms);
            say(&format!(
                "{name}: {size:?}, {duration:?} ms, picture {status:?}, {took:?}"
            ));
            let expected = match name {
                "video.mp4" => ((320, 180), 1900.0..2500.0),
                "album.mp3" => ((200, 200), 900.0..1300.0),
                // Needs a program that brings a handler for it.
                _ => continue,
            };
            assert_eq!(size, expected.0, "{name}");
            assert!(duration.is_some_and(|duration| expected.1.contains(&duration)));
            assert!(status.is_some_and(|(status, length)| status == 200 && length > 500));
        }
    }

    /// Like a photo: shapes, noise and 36 MB of pixels.
    fn photo(width: u32, height: u32) -> Vec<u8> {
        let length = 54 + width * height * 3;
        let mut file = b"BM".to_vec();
        for number in [
            length,
            0,
            54,
            40,
            width,
            height,
            1 | 24 << 16,
            0,
            0,
            0,
            0,
            0,
            0,
        ] {
            file.extend(number.to_le_bytes());
        }
        let mut noise = 1_u32;
        for y in 0..height {
            for x in 0..width {
                let wave = ((x as f32 / 97.0).sin() + (y as f32 / 61.0).cos()) * 50.0 + 110.0;
                let edge = if (x / 150 + y / 200) % 3 == 0 {
                    40.0
                } else {
                    0.0
                };
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let grain = (noise >> 27) as f32;
                let light = wave + edge + grain;
                file.extend([light * 0.7, light * 0.85, light].map(|value| value as u8));
            }
        }
        file
    }

    /// Says how long it takes, and expects nothing of it.
    #[test]
    fn large_photos_get_small_pictures() {
        const PHOTOS: usize = 50;
        const ALONE: usize = 10;
        const AT_ONCE: usize = 8;
        let folder = Scratch::new("photos");
        let runtime = folder.runtime();
        // The application itself makes the photo.
        let original = folder.write("a.bmp", &photo(4000, 3000), 0).unwrap();
        let address = format!("{}?w=4000", url(&runtime, &original));
        let photo = load(&runtime, &address, None);
        assert_eq!(photo.status, 200);
        let length = photo.body.len() >> 10;
        let paths: Vec<_> = (0..(PHOTOS + ALONE) as u64)
            .map(|n| {
                let name = format!("{n}.jpg");
                folder.write(&name, &photo.body, n).unwrap()
            })
            .collect();

        let start = Instant::now();
        let found = visuals(&runtime, &paths);
        let sizes = start.elapsed();
        let whole = found
            .iter()
            .all(|one| (one.width, one.height) == (4000, 3000));
        assert!(whole && found.len() == paths.len());

        let mut addresses: Vec<_> = found.into_iter().filter_map(|one| one.url).collect();
        let start = Instant::now();
        for url in addresses.drain(..ALONE) {
            assert_eq!(load(&runtime, &format!("{url}?w=360"), None).status, 200);
        }
        let alone = start.elapsed() / ALONE as u32;

        let next = AtomicU32::new(0);
        let times = std::sync::Mutex::new(vec![]);
        let start = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    let place = || next.fetch_add(1, Ordering::Relaxed) as usize;
                    while let Some(url) = addresses.get(place()) {
                        let start = Instant::now();
                        let answer = load(&runtime, &format!("{url}?w=360"), None);
                        times.lock().unwrap().push(start.elapsed());
                        assert_eq!(answer.status, 200);
                    }
                });
            }
        });
        let all = start.elapsed();
        let mut times = times.into_inner().unwrap();
        times.sort();
        let (median, longest) = (times[times.len() / 2], times[times.len() - 1]);
        let processors = std::thread::available_parallelism().map_or(0, usize::from);
        let each = all / PHOTOS as u32;
        say(&format!(
            "{PHOTOS} photos of 4000 x 3000 and {length} KB, {processors} processors: \
             sizes {sizes:?}; pictures 360 wide: {alone:?} for each one after another; \
             {AT_ONCE} at a time {all:?}, {each:?} for each, answered after {median:?} \
             (median) to {longest:?}"
        ));
    }
}
