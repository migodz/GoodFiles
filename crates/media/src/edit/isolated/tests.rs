use super::super::engine::render;
use super::*;
use gf_contracts::media::{Adjustments, Crop};
use std::path::PathBuf;

const RED: [u8; 3] = [220, 30, 30];
const GREEN: [u8; 3] = [30, 180, 60];
const BLUE: [u8; 3] = [30, 60, 220];
const WHITE: [u8; 3] = [240, 240, 240];

fn sample(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let path = folder.join("edits").join(name);
    if path.exists() {
        path
    } else {
        folder.join("pictures").join(name)
    }
}

/// COM, which the separate process has on every thread.
fn prepare() {
    #[cfg(windows)]
    // SAFETY: A thread may ask for the same more than once.
    let _ = unsafe {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        CoInitializeEx(None, COINIT_MULTITHREADED)
    };
}

fn wanted(path: &Path, edit: ImageEdit, format: ImageFormat) -> Wanted {
    prepare();
    Wanted {
        file: path.into(),
        edit,
        format,
        quality: 95,
        keep_metadata: true,
    }
}

/// A file that is removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str, contents: &[u8]) -> Self {
        let name = format!("gf-made-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn pixels(path: &Path) -> (Pixels, Metadata) {
    prepare();
    let (decoded, about) = decode(path, u32::MAX, &|| {}).unwrap();
    (decoded.pixels, about)
}

/// The color in the middle of a quarter: 0 and 1 above, 2 and 3 below.
fn quarter(pixels: &Pixels, number: u32) -> [u8; 4] {
    let x = pixels.width * (1 + 2 * (number % 2)) / 4;
    let y = pixels.height * (1 + 2 * (number / 2)) / 4;
    let at = (y * pixels.width + x) as usize;
    pixels.data.as_chunks::<4>().0[at]
}

fn assert_quarters(pixels: &Pixels, expected: [[u8; 3]; 4], name: &str) {
    for (number, color) in expected.iter().enumerate() {
        let found = quarter(pixels, number as u32);
        let close = found.iter().zip(color).all(|(a, b)| a.abs_diff(*b) <= 6);
        assert!(close && found[3] == 255, "{name}, {number}: {found:?}");
    }
}

fn contains(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|window| window == part)
}

#[test]
fn a_photo_is_saved_upright_with_what_the_camera_wrote() {
    prepare();
    let photo = sample("photo.jpg");
    let looked = look(&photo, &|| {}).unwrap();
    assert_eq!((looked.width, looked.height), (400, 600));
    assert!(looked.replaceable && looked.format == Some(ImageFormat::Jpeg));
    let turned = ImageEdit {
        quarter_turns: 1,
        ..ImageEdit::default()
    };
    for (edit, size, colors) in [
        (ImageEdit::default(), (400, 600), [RED, GREEN, BLUE, WHITE]),
        (turned, (600, 400), [BLUE, RED, WHITE, GREEN]),
    ] {
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Tiff] {
            let name = format!("{size:?} {format:?}");
            let (made, file) = make(&wanted(&photo, edit.clone(), format), &|| {}).unwrap();
            assert_eq!((made.width, made.height), size, "{name}");
            let file = Scratch::new(&format!("{}-{format:?}.tif", size.0), &file);
            let looked = look(&file.0, &|| {}).unwrap();
            assert_eq!((looked.width, looked.height), size, "{name}");
            assert_eq!(looked.format, Some(format));
            assert!(looked.replaceable);
            let (pixels, about) = pixels(&file.0);
            assert_quarters(&pixels, colors, &name);
            assert!(about.has_color_profile(), "{name}");
            assert!(contains(&about.exif.unwrap(), b"Camera One"), "{name}");
            let xmp = about.xmp.unwrap();
            assert!(contains(&xmp, b"tiff:Orientation=\"1\""), "{name}");
        }
    }
}

#[test]
fn descriptions_are_left_out_on_request() {
    let mut wanted = wanted(
        &sample("photo.jpg"),
        ImageEdit::default(),
        ImageFormat::Jpeg,
    );
    wanted.keep_metadata = false;
    let (_, file) = make(&wanted, &|| {}).unwrap();
    for text in ["Camera One", "Four colours", "A comment", "2026"] {
        assert!(!contains(&file, text.as_bytes()), "{text}");
    }
    let file = Scratch::new("plain.jpg", &file);
    let (pixels, about) = pixels(&file.0);
    assert_quarters(&pixels, [RED, GREEN, BLUE, WHITE], "plain");
    assert!(about.has_color_profile());
}

#[test]
fn transparency_stays_or_becomes_white() {
    let clear = sample("clear.png");
    for format in [ImageFormat::Png, ImageFormat::Tiff] {
        let (_, file) = make(&wanted(&clear, ImageEdit::default(), format), &|| {}).unwrap();
        let file = Scratch::new(&format!("clear-{format:?}.tif"), &file);
        let found = pixels(&file.0).0;
        assert_eq!(quarter(&found, 0)[3], 0, "{format:?}");
        assert_eq!(quarter(&found, 1)[3], 255, "{format:?}");
    }
    let (_, file) = make(
        &wanted(&clear, ImageEdit::default(), ImageFormat::Jpeg),
        &|| {},
    )
    .unwrap();
    let file = Scratch::new("clear.jpg", &file);
    let found = pixels(&file.0).0;
    assert!(quarter(&found, 0).iter().all(|&value| value > 250));
}

#[test]
fn what_cannot_be_replaced_is_known() {
    prepare();
    for (name, format) in [
        ("camera.dng", None),
        ("moving.gif", None),
        ("simple.webp", None),
        ("pages.tif", Some(ImageFormat::Tiff)),
    ] {
        let looked = look(&sample(name), &|| {}).unwrap();
        assert_eq!(
            (looked.replaceable, looked.format),
            (false, format),
            "{name}"
        );
    }
    for name in ["turned.tif", "deep.png", "cmyk.jpg"] {
        assert!(look(&sample(name), &|| {}).unwrap().replaceable, "{name}");
    }
    assert!(look(&sample("report.docx"), &|| {}).is_err());
}

#[test]
fn inks_and_deep_colors_become_usual_ones() {
    let (_, file) = make(
        &wanted(&sample("cmyk.jpg"), ImageEdit::default(), ImageFormat::Jpeg),
        &|| {},
    )
    .unwrap();
    let file = Scratch::new("cmyk.jpg", &file);
    let (found, about) = pixels(&file.0);
    let [r, g, b, _] = quarter(&found, 0);
    assert!(r > 150 && g < 100 && b < 100, "{r} {g} {b}");
    assert_eq!(about.profile, None);
    let (found, _) = pixels(&sample("deep.png"));
    assert_quarters(&found, [GREEN; 4], "deep.png");
}

#[test]
fn too_large_results_are_refused_before_decoding() {
    let edit = ImageEdit {
        output_width: Some(32_769),
        ..ImageEdit::default()
    };
    let wanted = wanted(&sample("photo.jpg"), edit, ImageFormat::Jpeg);
    let error = make(&wanted, &|| {}).unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
}

#[test]
fn the_screen_shows_what_is_saved() {
    prepare();
    let edit = ImageEdit {
        quarter_turns: 1,
        straighten: 3.0,
        crop: Some(Crop {
            x: 0.1,
            y: 0.2,
            width: 0.7,
            height: 0.6,
        }),
        output_width: Some(999),
        adjust: Adjustments {
            exposure: 0.2,
            saturation: -0.3,
            ..Adjustments::default()
        },
        ..ImageEdit::default()
    };
    let photo = sample("photo.jpg");
    let mut bases = Bases::default();
    let base = bases.get(&photo, 300, &|| {}).unwrap();
    assert_eq!((base.pixels.width, base.pixels.height), (200, 300));
    assert!(base.profile.is_some());
    let shown = render(&base.pixels, &for_the_screen(edit.clone()), base.scale).unwrap();
    let (_, file) = make(&wanted(&photo, edit, ImageFormat::Png), &|| {}).unwrap();
    let file = Scratch::new("shown.png", &file);
    let saved = pixels(&file.0).0;
    assert_eq!(saved.width, 999);
    for number in 0..4 {
        let (a, b) = (quarter(&shown, number), quarter(&saved, number));
        assert!(
            a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6),
            "{a:?} {b:?}"
        );
    }
}

#[test]
fn decoded_pictures_stay_until_the_file_changes() {
    prepare();
    let file = Scratch::new("base.jpg", &std::fs::read(sample("photo.jpg")).unwrap());
    let mut bases = Bases::default();
    let sizes = |bases: &mut Bases, step| {
        let base = bases.get(&file.0, step, &|| {}).unwrap();
        (base.pixels.width.max(base.pixels.height), base.scale)
    };
    assert_eq!(sizes(&mut bases, 400), (400, 400.0 / 600.0));
    // Large enough, and not worth another one.
    assert_eq!(sizes(&mut bases, 300).0, 400);
    // Made from the larger one.
    assert_eq!(sizes(&mut bases, 100).0, 100);
    assert_eq!(sizes(&mut bases, 5000), (600, 1.0));
    std::fs::write(&file.0, std::fs::read(sample("large.jpg")).unwrap()).unwrap();
    assert_eq!(sizes(&mut bases, 5000), (2400, 1.0));
    assert_eq!(
        bases
            .get(&sample("missing.jpg"), 1, &|| {})
            .err()
            .unwrap()
            .code,
        ErrorCode::NotFound
    );
}

#[test]
fn the_quick_picture_is_a_bitmap_with_its_profile() {
    let pixels = [1, 2, 3, 4, 5, 6, 7, 8];
    let behind = || [&[0; quick::ROOM][..], &pixels].concat();
    let file = quick::finish((2, 1), behind(), Some(b"profile")).unwrap();
    let number = |at: usize| u32::from_le_bytes(*file[at..].first_chunk().unwrap());
    assert_eq!(number(2) as usize, file.len());
    assert_eq!((number(10), number(14)), (138, 124));
    assert_eq!((number(18), number(22).cast_signed()), (2, -1));
    let start = 14 + number(14 + 112) as usize;
    assert_eq!(&file[start..][..number(14 + 116) as usize], b"profile");
    assert_eq!(file[138..][..8], pixels);
    let plain = quick::finish((2, 1), behind(), None).unwrap();
    assert_eq!(plain.len(), 138 + 8);
}
