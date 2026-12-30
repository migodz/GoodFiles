use super::about::{Audio, Tags, Video};
use super::*;
use crate::playback::{folder, sample};
use crate::source;
use gf_contracts::media::{Property, PropertyKey, PropertyValue};
use std::io::Seek;
use std::time::Duration;

/// Changes bytes in the same way each time.
struct Random(u64);

impl Random {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize
    }

    fn below(&mut self, end: usize) -> usize {
        self.next() % end.max(1)
    }
}

/// Damages of the kinds that parsers stumble over: other bytes, extreme numbers, parts that
/// are missing or repeated.
fn damaged(contents: &[u8], random: &mut Random) -> Vec<u8> {
    let mut changed = contents.to_vec();
    // Mostly where the structure is, which is at the beginning or the end.
    let place = |length: usize, random: &mut Random| match random.below(4) {
        0 => random.below(length),
        1 => length - 1 - random.below(length.min(4000)),
        _ => random.below(length.min(4000)),
    };
    for _ in 0..=random.below(6) {
        let at = place(changed.len(), random);
        match random.below(8) {
            0 => changed.truncate(at.max(1)),
            1 => {
                let end = (at + random.below(64)).min(changed.len());
                let part = changed[at..end].to_vec();
                changed.splice(at..at, part);
            }
            2 => {
                let end = (at + 1 + random.below(16)).min(changed.len() - 1);
                changed.drain(at.min(end)..end);
            }
            3 | 4 => {
                let number = [0, 1, 8, 0x7F, 0x80, 0xFF][random.below(6)];
                let end = (at + 4).min(changed.len());
                changed[at..end].fill(number);
            }
            _ => changed[at] = random.next() as u8,
        }
    }
    changed
}

const PLAYABLE: [&str; 20] = [
    "upright.mp4",
    "turned.mp4",
    "fragments.mp4",
    "modern.mp4",
    "tagged.m4a",
    "tagged.mkv",
    "recorded.webm",
    "newest.webm",
    "old.avi",
    "old.mp3",
    "tagged.mp3",
    "variable.mp3",
    "plain.aac",
    "tagged.flac",
    "tagged.ogg",
    "tagged.opus",
    "packed.wav",
    "plain.wav",
    "old.wmv",
    "tagged.wma",
];

const PHOTOS: [&str; 7] = [
    "photo.jpg",
    "local.jpg",
    "photo.png",
    "photo.webp",
    "photo.avif",
    "photo.tif",
    "photo.cr3",
];

fn about(contents: &[u8]) -> Option<About> {
    let container = Container::of(&contents[..contents.len().min(HEAD)])?;
    parse(container, &mut Cursor::new(contents), contents.len() as u64)
}

fn video(codec: &'static str, width: u32, height: u32, frames_per_second: f64) -> Option<Video> {
    Some(Video {
        codec: Some(codec),
        width,
        height,
        frames_per_second,
    })
}

fn audio(codec: &'static str, sample_rate: u32, channels: u32) -> Option<Audio> {
    Some(Audio {
        codec: Some(codec),
        sample_rate,
        channels,
    })
}

#[test]
fn every_container_tells_its_facts() {
    // Milliseconds as `ffprobe` tells them.
    for (name, duration, picture, sound) in [
        (
            "upright.mp4",
            5000.0,
            video("H.264", 96, 64, 10.0),
            audio("AAC", 22050, 1),
        ),
        (
            "turned.mp4",
            5000.0,
            video("H.264", 64, 96, 10.0),
            audio("AAC", 22050, 1),
        ),
        (
            "fragments.mp4",
            5200.0,
            video("H.264", 96, 64, 10.0),
            audio("AAC", 22050, 1),
        ),
        ("modern.mp4", 2000.0, video("H.265", 96, 64, 25.0), None),
        ("tagged.m4a", 3000.0, None, audio("AAC", 22050, 1)),
        (
            "tagged.mkv",
            5008.0,
            video("VP9", 96, 64, 10.0),
            audio("Opus", 48000, 1),
        ),
        (
            "recorded.webm",
            5000.0,
            video("VP9", 96, 64, 10.0),
            audio("Opus", 48000, 1),
        ),
        ("newest.webm", 2000.0, video("AV1", 96, 64, 25.0), None),
        (
            "old.avi",
            5000.0,
            video("MPEG-4", 96, 64, 10.0),
            audio("MP3", 22050, 1),
        ),
        ("old.mp3", 3000.0, None, audio("MP3", 22050, 1)),
        ("tagged.mp3", 3000.0, None, audio("MP3", 22050, 1)),
        ("variable.mp3", 3000.0, None, audio("MP3", 22050, 2)),
        ("plain.aac", 3000.0, None, audio("AAC", 22050, 1)),
        ("tagged.flac", 3000.0, None, audio("FLAC", 8000, 1)),
        ("tagged.ogg", 3000.0, None, audio("Vorbis", 22050, 1)),
        ("tagged.opus", 3000.0, None, audio("Opus", 48000, 1)),
        ("packed.wav", 3000.0, None, audio("ADPCM", 8000, 1)),
        ("plain.wav", 1000.0, None, audio("PCM", 8000, 1)),
    ] {
        let found = about(&sample(name)).unwrap_or_else(|| panic!("{name}"));
        println!("{name}: {found:?}");
        assert_eq!(found.video, picture, "{name}");
        assert_eq!(found.audio, sound, "{name}");
        let off = (found.duration_ms - duration).abs();
        assert!(off < 120.0, "{name}: {}", found.duration_ms);
        assert!(!found.is_incomplete(), "{name}");
        let exact = sample(name).len() as f64 * 8000.0 / duration;
        let ratio = found.bit_rate / exact;
        assert!((0.4..2.5).contains(&ratio), "{name}: {}", found.bit_rate);
    }
    // Only Windows reads these.
    for name in ["old.wmv", "tagged.wma"] {
        assert_eq!(about(&sample(name)), None);
    }
}

#[test]
fn tags_are_found_in_every_container() {
    let text = |text: &str| Some(text.to_owned());
    let tags = Tags {
        title: text("夜曲 Nocturne"),
        artist: text("Example Ensemble"),
        album: text("Test Album"),
        genre: text("Classical"),
        track: Some(3),
        year: Some(2021),
    };
    for name in [
        "tagged.mp3",
        "variable.mp3",
        "tagged.m4a",
        "tagged.flac",
        "tagged.ogg",
        "tagged.opus",
        "tagged.mkv",
        "packed.wav",
    ] {
        assert_eq!(about(&sample(name)).unwrap().tags, tags, "{name}");
    }
    let old = Tags {
        title: text("夜曲"),
        artist: text("示例乐团"),
        album: text("测试专辑"),
        genre: text("Classical"),
        track: Some(7),
        year: Some(1998),
    };
    assert_eq!(about(&sample("old.mp3")).unwrap().tags, old);
    for name in ["upright.mp4", "old.avi"] {
        let tags = about(&sample(name)).unwrap().tags;
        assert_eq!(tags.title, text("Colours"), "{name}");
    }
}

#[test]
fn covers_are_found_and_measured() {
    for name in PLAYABLE {
        let described = describe(&folder().join(name), &|| {});
        let has_one = ["tagged.mp3", "tagged.m4a", "tagged.flac", "tagged.mkv"];
        let expected = has_one.contains(&name).then_some((60, 60));
        match described {
            Ok(described) => assert_eq!(described.cover, expected, "{name}"),
            Err(error) => {
                assert!(
                    name.starts_with("old.wmv") || name == "tagged.wma",
                    "{name}"
                );
                assert_eq!(error.code, ErrorCode::Unsupported);
            }
        }
    }
    let picture = cover(&folder().join("tagged.mp3"), 512, &|| {}).unwrap();
    assert_eq!(size_of(&picture.bytes), Some((60, 60)));
    let without = cover(&folder().join("plain.wav"), 512, &|| {});
    assert_eq!(without.err().unwrap().code, ErrorCode::Unsupported);
}

#[test]
fn a_video_lists_the_subtitles_beside_it() {
    let described = describe(&folder().join("upright.mp4"), &|| {}).unwrap();
    assert!(described.video);
    let found: Vec<_> = described
        .subtitles
        .iter()
        .map(|found| (found.name.as_str(), found.language.as_deref(), found.cues))
        .collect();
    assert_eq!(
        found,
        [
            ("upright.ass", None, 2),
            ("upright.en.vtt", Some("en"), 1),
            ("upright.zh-CN.srt", Some("zh-CN"), 2),
        ]
    );
    for subtitles in &described.subtitles {
        let text = subtitles::convert(&folder().join("upright.mp4"), subtitles.id, &|| {});
        let text = text.unwrap();
        assert!(text.starts_with("WEBVTT\n"), "{text}");
        assert_eq!(text.matches(" --> ").count(), subtitles.cues as usize);
    }
    let other = subtitles::convert(&folder().join("upright.mp4"), 1, &|| {});
    assert_eq!(other.err().unwrap().code, ErrorCode::NotFound);
}

#[test]
fn a_waveform_is_quiet_where_the_sound_is() {
    for name in PLAYABLE {
        let measured = peaks(&folder().join(name), &|| {});
        let silent = ["modern.mp4", "newest.webm"];
        // Symphonia has no Opus, and the others belong to Windows.
        let system = [
            "tagged.mkv",
            "recorded.webm",
            "tagged.opus",
            "old.avi",
            "old.wmv",
            "tagged.wma",
        ];
        let measured = match measured {
            Err(error) if silent.contains(&name) => {
                assert_eq!(error.code, ErrorCode::Unsupported, "{name}");
                continue;
            }
            Err(error) if system.contains(&name) => {
                println!("skipped: {name}: no decoder ({error:?})");
                assert_eq!(error.code, ErrorCode::Unsupported, "{name}");
                continue;
            }
            Err(error) => panic!("{name}: {error:?}"),
            Ok(measured) => measured,
        };
        assert_eq!(measured.len(), PARTS, "{name}");
        // The sound changes in the middle, where encoders blur it.
        let range = |part: &[f32]| {
            let least = part.iter().copied().fold(f32::MAX, f32::min);
            (least, part.iter().copied().fold(0.0, f32::max))
        };
        let (first, last) = (range(&measured[20..180]), range(&measured[220..380]));
        // Two channels share the loudness of one.
        assert!(first.0 > 0.05 && first.1 < 0.25, "{name}: {first:?}");
        assert!(last.0 > 0.5 && last.1 <= 1.0, "{name}: {last:?}");
    }
}

#[test]
fn key_frames_are_equally_far_from_each_other() {
    assert_eq!(
        times_of_key_frames(100_000.0),
        [10_000.0, 30_000.0, 50_000.0, 70_000.0, 90_000.0]
    );
    assert_eq!(times_of_key_frames(5000.0).len(), 5);
    assert_eq!(times_of_key_frames(3900.0).len(), 3);
    assert_eq!(times_of_key_frames(400.0), [200.0]);
    assert_eq!(times_of_key_frames(0.0), [0.0]);
    // A sound has none, which is no failure.
    let none = frames(&folder().join("tagged.mp3"), &[], 320, &|| {});
    assert!(none.unwrap().is_empty());
}

#[test]
fn text_is_neither_sound_nor_video() {
    for name in ["make.py", "photo.jpg", "upright.en.vtt"] {
        let error = describe(&folder().join(name), &|| {}).err().unwrap();
        assert_eq!(error.code, ErrorCode::Unsupported, "{name}");
    }
}

/// The first block arrives, the next one never.
fn stalled(contents: Vec<u8>) -> impl FnOnce() -> Result<source::Opened, ErrorInfo> {
    move || {
        Ok(source::Opened {
            length: 1 << 30,
            modified: None,
            read: Box::new(move |block, start, size| {
                if start > 0 {
                    std::thread::sleep(Duration::from_secs(5));
                }
                let end = contents.len().min(size);
                block.extend_from_slice(&contents[..end]);
                block.resize(size, 0);
                Ok(())
            }),
        })
    }
}

#[test]
fn a_location_that_stops_answering_is_offline_and_the_file_not_damaged() {
    for name in ["tagged.mp3", "upright.mp4", "tagged.mkv", "tagged.ogg"] {
        let trouble = Trouble::default();
        let patience = Duration::from_millis(100);
        let open = stalled(sample(name));
        let source = Source::start(open, patience, &|| {}, trouble.clone()).unwrap();
        // Everything but its end is there.
        let result = with_source((Path::new(name), &|| {}), source, &trouble, |file| {
            file.source.seek(std::io::SeekFrom::Start(1 << 29)).ok();
            let _ = file.source.read(&mut [0; 10]);
            file.about()
        });
        assert_eq!(result.err().unwrap().code, ErrorCode::Offline, "{name}");
    }
}

#[test]
fn damaged_sound_and_video_never_cause_a_panic() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for name in PLAYABLE {
        let contents = sample(name);
        for _ in 0..200 {
            let changed = damaged(&contents, &mut random);
            let Some(about) = about(&changed) else {
                continue;
            };
            assert!(about.duration_ms.is_finite() && about.bit_rate.is_finite());
            if let Some(Cover::At { start, length }) = about.cover {
                let mut file = Cursor::new(&changed);
                let cover = reading::part(&mut file, start, length, LONGEST_COVER);
                let _ = cover.map(|cover| size_of(&cover));
            }
        }
        for end in (0..contents.len().min(2000)).step_by(7) {
            about(&contents[..end]);
        }
    }
}

#[test]
fn decoding_damaged_sound_ends() {
    let mut random = Random(0xD1B5_4A32_D192_ED03);
    for name in [
        "old.mp3",
        "tagged.m4a",
        "tagged.flac",
        "tagged.ogg",
        "packed.wav",
    ] {
        let contents = sample(name);
        for _ in 0..12 {
            let changed = damaged(&contents, &mut random);
            let measure = || {
                let length = changed.len() as u64;
                let mut file = Cursor::new(&changed);
                let mut sound = Decoded::open(&mut file, length).ok()?;
                waveform::measure(&mut sound, 3000.0, length, &|| {}).ok()
            };
            // A panic inside a library ends as `corrupt`, see `extract::of_file`.
            if let Ok(Some(peaks)) = std::panic::catch_unwind(measure) {
                assert_eq!(peaks.len(), PARTS);
                assert!(
                    peaks.iter().all(|peak| (0.0..=1.0).contains(peak)),
                    "{name}"
                );
            }
        }
    }
}

fn shown(property: &Property) -> (PropertyKey, String) {
    let text = match &property.value {
        PropertyValue::Text(text) => text.clone(),
        PropertyValue::Number(number) => format!("{number}"),
        PropertyValue::Bytes(bytes) => format!("{bytes}"),
        PropertyValue::DurationMs(ms) => format!("{ms}"),
        PropertyValue::Time(time) => format!("{time}"),
        PropertyValue::Dimensions { width, height } => format!("{width}×{height}"),
    };
    (property.key, text)
}

fn photo_of(name: &str, keys: &[PropertyKey]) -> Vec<(PropertyKey, String)> {
    let contents = sample(name);
    photo_in(&contents, name, keys)
}

/// On a computer that is two hours ahead.
fn photo_in(contents: &[u8], name: &str, keys: &[PropertyKey]) -> Vec<(PropertyKey, String)> {
    let mut wanted = properties::Wanted::new(keys);
    let to_utc = |local: clock::Local| Some(local.as_utc() - 7_200_000.0);
    let extension = name.rsplit('.').next().unwrap_or_default();
    let mut file = Cursor::new(contents);
    photo::read(&mut file, extension, &to_utc, &mut wanted);
    wanted.found.iter().map(shown).collect()
}

fn value(found: &[(PropertyKey, String)], key: PropertyKey) -> Option<&str> {
    let found = found.iter().find(|(known, _)| *known == key);
    found.map(|(_, value)| value.as_str())
}

#[test]
fn photos_tell_how_they_were_taken() {
    use PropertyKey as K;
    let taken = [
        (K::CameraMaker, "Example"),
        (K::CameraModel, "Example Camera 1"),
        (K::Lens, "Example 35mm F2.8"),
        (K::Aperture, "2.8"),
        (K::ExposureTime, "0.004"),
        (K::Iso, "400"),
        (K::FocalLength, "35"),
        (K::Latitude, "-33.8566667"),
        (K::Longitude, "151.21"),
        (K::Resolution, "300"),
    ];
    for name in ["photo.jpg", "local.jpg", "photo.webp", "photo.avif"] {
        let found = photo_of(name, &[]);
        println!("{name}: {found:?}");
        for (key, expected) in taken {
            assert_eq!(value(&found, key), Some(expected), "{name}: {key:?}");
        }
        // 10:30:15 UTC with the zone of the camera, 16:30:15 with that of the computer.
        let time = match name {
            "local.jpg" => "1719851415000",
            _ => "1719829815000",
        };
        assert_eq!(value(&found, K::DateTaken), Some(time), "{name}");
        let (title, author, rating) = match name {
            "photo.jpg" => ("雪山 Peak", "Example Author", "4"),
            _ => ("Harbour & Sea", "First Author; Second Author", "5"),
        };
        assert_eq!(value(&found, K::Title), Some(title), "{name}");
        assert_eq!(value(&found, K::Author), Some(author), "{name}");
        assert_eq!(value(&found, K::Rating), Some(rating), "{name}");
        assert!(
            value(&found, K::ColorSpace).unwrap().contains("sRGB"),
            "{name}"
        );
        assert!(value(&found, K::Dimensions).is_some(), "{name}");
    }
}

#[test]
fn every_format_has_its_own_places() {
    use PropertyKey as K;
    let png = photo_of("photo.png", &[]);
    assert_eq!(value(&png, K::Title), Some("Harbour"));
    assert_eq!(value(&png, K::Author), Some("Example Author"));
    assert_eq!(value(&png, K::CameraMaker), Some("Example"));
    assert!(value(&png, K::ColorSpace).unwrap().contains("sRGB"));
    let tiff = photo_of("photo.tif", &[]);
    assert_eq!(value(&tiff, K::CameraModel), Some("Example Camera 1"));
    assert_eq!(value(&tiff, K::Author), Some("Example Author"));
    assert!(value(&tiff, K::Dimensions).is_some());
    let canon = photo_of("photo.cr3", &[]);
    println!("{canon:?}");
    assert_eq!(value(&canon, K::CameraModel), Some("Example Mirrorless"));
    assert_eq!(value(&canon, K::Iso), Some("800"));
    assert_eq!(value(&canon, K::Latitude), Some("48.5"));
    assert_eq!(value(&canon, K::Longitude), Some("-2.25"));
    let raw = "../pictures/camera.dng";
    assert_eq!(value(&photo_of(raw, &[]), K::Dimensions), Some("1208×1808"));
}

#[test]
fn only_what_was_asked_for_is_read() {
    let keys = [PropertyKey::DateTaken, PropertyKey::Dimensions];
    let found = photo_of("photo.jpg", &keys);
    assert_eq!(found.len(), 2);
    let found = properties::of_picture(&folder().join("photo.jpg"), &keys, &|| {});
    assert_eq!(found.unwrap().len(), 2);
    let keys = [PropertyKey::Artist, PropertyKey::Duration];
    let found = properties::of_playable(&folder().join("tagged.mp3"), &keys, &|| {}).unwrap();
    let found: Vec<_> = found.iter().map(shown).collect();
    assert_eq!(value(&found, PropertyKey::Artist), Some("Example Ensemble"));
    assert_eq!(found.len(), 2);
}

#[test]
fn properties_of_sound_and_video_come_from_the_same_facts() {
    use PropertyKey as K;
    let found = properties::of_playable(&folder().join("tagged.mkv"), &[], &|| {}).unwrap();
    let found: Vec<_> = found.iter().map(shown).collect();
    for (key, expected) in [
        (K::Title, "夜曲 Nocturne"),
        (K::Album, "Test Album"),
        (K::Track, "3"),
        (K::Year, "2021"),
        (K::Genre, "Classical"),
        (K::Dimensions, "96×64"),
        (K::VideoCodec, "VP9"),
        (K::AudioCodec, "Opus"),
        (K::FramesPerSecond, "10"),
        (K::SampleRate, "48000"),
        (K::Channels, "1"),
    ] {
        assert_eq!(value(&found, key), Some(expected), "{key:?}");
    }
}

#[test]
fn damaged_photos_never_cause_a_panic() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    for name in PHOTOS {
        let contents = sample(name);
        for _ in 0..500 {
            photo_in(&damaged(&contents, &mut random), name, &[]);
        }
        for end in (0..contents.len().min(3000)).step_by(3) {
            photo_in(&contents[..end], name, &[]);
        }
    }
}

#[test]
fn lists_that_lead_to_each_other_end() {
    // One entry that says that the details are in this same list, and so on.
    let mut exif = b"II*\0\x08\0\0\0\x02\0".to_vec();
    for tag in [0x8769_u16, 0x8825] {
        exif.extend(tag.to_le_bytes());
        exif.extend([4, 0, 1, 0, 0, 0, 8, 0, 0, 0]);
    }
    exif.extend([8, 0, 0, 0]);
    assert!(photo_in(&exif, "loop.tif", &[]).is_empty());
}

/// Not part of the checks:
/// `cargo test --release -p gf-media --lib how_long -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn how_long_the_facts_take() {
    let folder = std::env::temp_dir().join(format!("gf-facts-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // As long as photos are.
    let mut photo = sample("photo.jpg");
    photo.resize(4 << 20, 0);
    let photos: Vec<_> = (0..200)
        .map(|number| folder.join(format!("{number}.jpg")))
        .collect();
    for path in &photos {
        std::fs::write(path, &photo).unwrap();
    }
    for keys in [&[PropertyKey::DateTaken][..], &[]] {
        let began = std::time::Instant::now();
        for path in &photos {
            assert!(
                !properties::of_picture(path, keys, &|| {})
                    .unwrap()
                    .is_empty()
            );
        }
        println!("{keys:?} of 200 photos: {:?}", began.elapsed());
    }
    std::fs::remove_dir_all(&folder).unwrap();
    for name in ["upright.mp4", "tagged.mkv", "tagged.mp3", "tagged.ogg"] {
        let began = std::time::Instant::now();
        for _ in 0..200 {
            properties::of_playable(&crate::playback::folder().join(name), &[], &|| {}).unwrap();
        }
        println!("200 times {name}: {:?}", began.elapsed());
    }
    // Any file can be measured like this.
    if let Some(path) = std::env::var_os("GF_SOUND") {
        for _ in 0..3 {
            let began = std::time::Instant::now();
            let measured = peaks(Path::new(&path), &|| {}).unwrap();
            println!("waveform: {:?}, {} parts", began.elapsed(), measured.len());
        }
    }
}

#[test]
fn damaged_subtitles_never_cause_a_panic() {
    let mut random = Random(0x9FB2_1C65_1E98_DF25);
    for name in ["upright.ass", "upright.en.vtt", "upright.zh-CN.srt"] {
        let contents = sample(name);
        for _ in 0..500 {
            let changed = damaged(&contents, &mut random);
            let cues = subtitles::cues(&changed, name.ends_with(".ass"));
            let text = subtitles::webvtt(&cues);
            assert!(text.starts_with("WEBVTT\n"));
            assert_eq!(text.matches(" --> ").count(), cues.len(), "{text}");
        }
    }
}
