//! Cancelling while the encoders work, and drives that are nearly full.

use super::*;
use std::time::Instant;

/// 7z and XZ: several threads compress blocks of 16 MB, for which the thread that reads the files
/// waits. The others read and compress in turn. A limit for them makes sure that they are not done
/// before they are cancelled, however fast the machine and the build are.
#[test]
fn packing_ends_soon_after_it_is_cancelled() {
    const BLOCK: usize = 16 << 20;
    const LIMIT: f64 = 40e6;
    let place = Place::new();
    let block = noise(BLOCK);
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    let mut file = File::create(place.path("in/b.bin")).unwrap();
    for _ in 0..cores.min(8) + 3 {
        file.write_all(&block).unwrap();
    }
    drop(file);
    let items = [place.path("in")];
    for format in all_formats() {
        let archive = place.path("new.tmp");
        // Nobody can end the library while it compresses one of its blocks, which takes long
        // when it is not optimized.
        let one = if format == Format::Tar(Some(Filter::Bzip2)) {
            let start = Instant::now();
            let level = bzip2::Compression::new(6);
            let mut encoder = bzip2::write::BzEncoder::new(io::sink(), level);
            encoder.write_all(&block[..600_000]).unwrap();
            encoder.finish().unwrap();
            start.elapsed()
        } else {
            Duration::ZERO
        };
        let in_turn = !matches!(format, Format::SevenZip | Format::Tar(Some(Filter::Xz)));
        let speed = Speed::default();
        speed.set_limit(in_turn.then_some(LIMIT));
        let control = Control::new(Arc::new(speed));
        let (result, waited) = thread::scope(|scope| {
            let packing = scope.spawn(|| {
                let result = pack(&items, &archive, format, Normal, None, &control, None);
                (result, Instant::now())
            });
            // Until all blocks are taken, or in the middle, or for long enough.
            let start = Instant::now();
            let mut last = (0, start);
            while start.elapsed() < Duration::from_secs(3) {
                if in_turn && control.bytes() >= BLOCK as u64 {
                    break;
                }
                if control.bytes() != last.0 {
                    last = (control.bytes(), Instant::now());
                } else if last.0 > 0 && last.1.elapsed() > Duration::from_millis(300) {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            assert!(!packing.is_finished(), "{format:?}");
            let cancelled = Instant::now();
            control.cancel();
            let (result, end) = packing.join().unwrap();
            (result, end.duration_since(cancelled))
        });
        assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled, "{format:?}");
        assert!(!archive.exists(), "{format:?}");
        // Tests are not optimized and run beside others: a build for users needs 0.1 seconds.
        let limit = Duration::from_secs(3) + 2 * one;
        assert!(waited < limit, "{format:?}: {waited:?}, {one:?}");
    }
}

/// The part that stays free is smaller there than the distance at which it is looked up.
#[test]
fn a_small_drive_is_not_filled_up() {
    const TOTAL: u64 = 1 << 30;
    fn used(out: &Path) -> u64 {
        fs::metadata(out.join("in").join("a.bin")).map_or(0, |data| data.len())
    }
    fn space(out: &Path) -> Option<system::Space> {
        let free = (18_u64 << 20).saturating_sub(used(out));
        let total = TOTAL;
        Some(system::Space { free, total })
    }
    let place = Place::new();
    place.write("in/a.bin", vec![0; 20 << 20]);
    let archive = place.path("new.tmp");
    pack_all(&place, &archive, Format::Tar(None));
    let limits = Limits { space, ..LIMITS };
    let control = control();
    let out = place.empty_out();
    let cancel = |control: &Control| {
        let free = space(&out).unwrap().free;
        assert!(free >= TOTAL / 100, "{free}");
        control.cancel();
    };
    let result = while_waiting(&control, cancel, || {
        unpack_within(&archive, &out, &[], None, &control, limits, None)
    });
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
}
