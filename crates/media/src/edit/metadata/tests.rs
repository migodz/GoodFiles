use super::exif::{Facts, Field, Tiff, corrected};
use super::*;
use crate::edit::engine::Pixels;

fn picture(name: &str) -> Vec<u8> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/");
    let read = |part: &str| std::fs::read(format!("{folder}{part}/{name}"));
    read("pictures").or_else(|_| read("edits")).unwrap()
}

const SMALL_COPY: &[u8] = b"\xFF\xD8 a small copy of the picture \xFF\xD9";

/// What a camera writes, with a small copy at the end.
fn camera() -> Vec<u8> {
    let text = |tag, text: &str| Field {
        kind: 2,
        ..Field::bytes(tag, format!("{text}\0").into_bytes())
    };
    let facts = Facts {
        main: vec![
            text(271, "Maker"),
            text(272, "Model 1"),
            Field::shorts(0x112, &[6]),
            Field::longs(0x100, &[4000]),
        ],
        exif: vec![
            text(0x9003, "2026:05:04 03:02:01"),
            Field::shorts(0xA002, &[4000]),
            Field::longs(0xA003, &[3000]),
            Field::bytes(0x927C, b"notes of the maker".to_vec()),
        ],
        gps: vec![Field::bytes(1, b"N\0".to_vec())],
    };
    let mut data = facts.alone().unwrap();
    let next = data.len() - 4;
    let start = data.len() as u32;
    data[next..].copy_from_slice(&start.to_le_bytes());
    let copy = start + 2 + 3 * 12 + 4;
    data.extend(3u16.to_le_bytes());
    for (tag, value) in [(0x103, 6), (0x201, copy), (0x202, SMALL_COPY.len() as u32)] {
        data.extend(u16::to_le_bytes(tag));
        data.extend(4u16.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(value.to_le_bytes());
    }
    data.extend([0; 4]);
    data.extend(SMALL_COPY);
    data
}

fn contains(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|window| window == part)
}

fn number(exif: &[u8], tag: u16) -> Option<u32> {
    let tiff = Tiff::read(exif)?;
    let first = tiff.first()?;
    let below = first.find(super::exif::EXIF).and_then(|entry| {
        let start = tiff.number(entry)?;
        tiff.directory(start as usize)
    });
    let entry = first.find(tag).cloned();
    let entry = entry.or_else(|| below?.find(tag).cloned())?;
    tiff.number(&entry)
}

#[test]
fn the_new_picture_stands_upright_without_the_old_small_copy() {
    let before = camera();
    assert_eq!(number(&before, 0x112), Some(6));
    let after = corrected(&before, 300, 200).unwrap();
    assert_eq!(number(&after, 0x112), Some(1));
    assert_eq!(number(&after, 0x100), Some(300));
    assert_eq!(number(&after, 0xA002), Some(300));
    assert_eq!(number(&after, 0xA003), Some(200));
    assert!(contains(&before, SMALL_COPY));
    assert!(!contains(&after, b"small copy"));
    assert_eq!(Tiff::read(&after).unwrap().first().unwrap().next, 0);
    // Nothing else moved, and nothing empty is left at the end.
    assert!(contains(&after, b"notes of the maker"));
    assert!(after.len() + SMALL_COPY.len() < before.len());
    let place = |data: &[u8]| data.windows(5).position(|part| part == b"notes");
    assert_eq!(place(&after), place(&before));
}

#[test]
fn a_small_copy_in_the_middle_is_overwritten() {
    let mut before = camera();
    before.extend(b"more that nobody knows");
    let after = corrected(&before, 300, 200).unwrap();
    assert_eq!(after.len(), before.len());
    assert!(!contains(&after, b"small copy"));
    assert!(contains(&after, b"more that nobody knows"));
}

#[test]
fn damaged_exif_data_never_causes_a_panic() {
    let data = camera();
    for end in 0..data.len() {
        let _ = corrected(&data[..end], 1, 1);
    }
    for at in 0..data.len() {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut changed = data.clone();
            changed[at] = value;
            let _ = corrected(&changed, 1, 1);
            let _ = Tiff::read(&changed).and_then(|tiff| tiff.facts());
        }
    }
    assert_eq!(corrected(b"", 1, 1), None);
    assert_eq!(corrected(b"II*\0\x04\0\0\0", 1, 1), None);
}

fn full() -> Metadata {
    let mut profile = vec![7; 200_000];
    profile[16..20].copy_from_slice(b"RGB ");
    Metadata {
        exif: Some(camera()),
        xmp: Some(b"<x:xmpmeta tiff:Orientation=\"6\"></x:xmpmeta>".to_vec()),
        iptc: Some(b"\x1C\x02\x05\0\x05title".to_vec()),
        profile: Some(profile),
        density: Some(Density {
            across: 300.0 / 0.0254,
            down: 150.0 / 0.0254,
        }),
        ..Metadata::default()
    }
}

fn close(a: &Option<Density>, b: &Option<Density>) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 30.0;
    match (a, b) {
        (Some(a), Some(b)) => near(a.across, b.across) && near(a.down, b.down),
        (None, None) => true,
        _ => false,
    }
}

#[test]
fn everything_arrives_in_every_format() {
    let mut metadata = full();
    metadata.correct(300, 200);
    let small = Pixels {
        width: 3,
        height: 2,
        data: (0..24).collect(),
    };
    let tiff = write_tiff(&small, false, &metadata).unwrap();
    for (format, file) in [
        (Format::Jpeg, picture("large.jpg")),
        (Format::Png, picture("clear.png")),
        (Format::Tiff, tiff),
    ] {
        let written = match format {
            Format::Tiff => file,
            format => metadata.write_into(format, &file).unwrap(),
        };
        let found = read(format, &written);
        assert_eq!(found.xmp, metadata.xmp, "{format:?}");
        assert_eq!(found.profile, metadata.profile, "{format:?}");
        assert!(close(&found.density, &metadata.density), "{format:?}");
        if format != Format::Png {
            assert_eq!(found.iptc, metadata.iptc, "{format:?}");
        }
        let exif = found.exif.unwrap();
        assert_eq!(number(&exif, 0xA002), Some(300), "{format:?}");
        assert_eq!(number(&exif, 0xA003), Some(200), "{format:?}");
        assert!(contains(&exif, b"Model 1"), "{format:?}");
        assert!(contains(&exif, b"2026:05:04"), "{format:?}");
        assert!(matches!(number(&exif, 0x112), None | Some(1)), "{format:?}");
        // Writing the same again changes nothing.
        if format != Format::Tiff {
            assert_eq!(metadata.write_into(format, &written).unwrap(), written);
        }
    }
}

#[test]
fn without_descriptions_the_colors_stay() {
    let mut metadata = full();
    metadata.comments.push(b"comment".to_vec());
    let plain = metadata.clone().without_descriptions();
    assert_eq!(
        (&plain.exif, &plain.xmp, &plain.iptc),
        (&None, &None, &None)
    );
    assert!(plain.comments.is_empty());
    assert_eq!(plain.profile, metadata.profile);
    let file = plain
        .write_into(Format::Jpeg, &picture("large.jpg"))
        .unwrap();
    assert!(!contains(&file, b"Exif"));
}

#[test]
fn long_data_is_shortened_until_it_fits() {
    let mut facts = Tiff::read(&camera()).unwrap().facts().unwrap();
    facts.exif.push(Field::bytes(0x927C, vec![9; 70_000]));
    facts
        .exif
        .retain(|field| field.value != b"notes of the maker");
    let room = [&b"<x:xmpmeta></x:xmpmeta>"[..], &[b' '; 70_000]].concat();
    let metadata = Metadata {
        exif: facts.alone(),
        xmp: Some(room),
        ..Metadata::default()
    };
    let file = metadata.write_into(Format::Jpeg, &picture("large.jpg"));
    let found = read(Format::Jpeg, &file.unwrap());
    assert!(contains(&found.exif.unwrap(), b"Model 1"));
    assert_eq!(found.xmp.unwrap(), b"<x:xmpmeta></x:xmpmeta>");
}

#[test]
fn files_of_the_samples_are_understood() {
    let profile = read(Format::Jpeg, &picture("exchanged.jpg"));
    assert!(profile.has_color_profile());
    assert!(!read(Format::Jpeg, &picture("large.jpg")).has_color_profile());
    for (name, format) in [
        ("turned.jpg", Format::Jpeg),
        ("turned.png", Format::Png),
        ("turned.webp", Format::WebP),
    ] {
        let exif = read(format, &picture(name)).exif;
        assert_eq!(
            exif.and_then(|exif| number(&exif, 0x112)),
            Some(6),
            "{name}"
        );
    }
    assert!(holds_one_picture(Format::Tiff, &picture("turned.tif")));
    assert!(!holds_one_picture(Format::Tiff, &picture("pages.tif")));
    assert!(holds_one_picture(Format::Png, &picture("turned.png")));
    assert!(!holds_one_picture(Format::Gif, &picture("moving.gif")));
    assert!(!holds_one_picture(Format::Tiff, b"II*\0"));
    let mut moving = picture("turned.png");
    let chunk = [&8u32.to_be_bytes()[..], b"acTL", &[0; 12]].concat();
    moving.splice(33..33, chunk);
    assert!(!holds_one_picture(Format::Png, &moving));
}

#[test]
fn damaged_files_never_cause_a_panic() {
    let full = full();
    for (format, file) in [
        (
            Format::Jpeg,
            full.write_into(Format::Jpeg, &picture("turned.jpg")),
        ),
        (
            Format::Png,
            full.write_into(Format::Png, &picture("turned.png")),
        ),
        (Format::Tiff, Some(picture("turned.tif"))),
        (Format::WebP, Some(picture("turned.webp"))),
        (Format::Avif, Some(picture("described.avif"))),
    ] {
        let file = file.unwrap();
        for at in 0..file.len().min(1200) {
            let _ = read(format, &file[..at]);
            for value in [0, 1, 0x7F, 0xFF] {
                let mut changed = file[..file.len().min(4000)].to_vec();
                if let Some(byte) = changed.get_mut(at) {
                    *byte = value;
                }
                let _ = read(format, &changed);
                let _ = holds_one_picture(format, &changed);
                let _ = Metadata::default().write_into(format, &changed);
            }
        }
    }
}
