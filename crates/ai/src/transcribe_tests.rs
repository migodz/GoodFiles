use super::*;
use crate::testing::{base64, wav};

fn heard(start_ms: impl Into<Option<f64>>, end_ms: impl Into<Option<f64>>, text: &str) -> Heard {
    Heard {
        start_ms: start_ms.into(),
        end_ms: end_ms.into(),
        text: text.into(),
    }
}

/// Of a part from 1,000 to 11,000 ms in which somebody speaks all the time.
fn arranged(all: Vec<Heard>) -> Vec<(f64, f64, String)> {
    let arranged = arrange(all, 1_000.0, 11_000.0, &Loudness(vec![true; 100]), &[]);
    let mut before = 1_000.0;
    for spoken in &arranged {
        assert!(
            before <= spoken.start_ms && spoken.start_ms < spoken.end_ms,
            "{arranged:?}"
        );
        before = spoken.end_ms;
    }
    assert!(before <= 11_000.0, "{arranged:?}");
    let all = arranged.into_iter();
    all.map(|s| (s.start_ms, s.end_ms, s.text)).collect()
}

#[test]
fn times_are_put_in_order_whatever_the_service_tells() {
    let is = |start: f64, end: f64, text: &str| (start, end, text.to_owned());
    // Overlapping.
    let two = vec![heard(0.0, 5_000.0, "a"), heard(4_000.0, 6_000.0, "b")];
    assert_eq!(
        arranged(two),
        [is(1_000.0, 5_000.0, "a"), is(5_000.0, 7_000.0, "b")]
    );
    // Missing.
    let two = vec![heard(None, None, "a"), heard(4_000.0, None, "b")];
    assert_eq!(
        arranged(two),
        [is(1_000.0, 5_000.0, "a"), is(5_000.0, 11_000.0, "b")]
    );
    assert_eq!(
        arranged(vec![heard(None, None, "a")]),
        [is(1_000.0, 11_000.0, "a")]
    );
    // Beyond the end, before the beginning, backwards, and no number.
    for (start, end) in [
        (1e300, 2e300),
        (-5.0, -1.0),
        (9_000.0, 2.0),
        (f64::NAN, f64::INFINITY),
        (9_999.9, 1e9),
    ] {
        let all = vec![
            heard(start, end, "a"),
            heard(3.0, 2.0, "b"),
            heard(end, start, "c"),
        ];
        let text: Vec<_> = arranged(all).into_iter().map(|s| s.2).collect();
        assert_eq!(text.join(" "), "a b c");
    }
}

#[test]
fn silence_is_not_believed_and_repetitions_are_cut() {
    let quiet = Loudness((0..100).map(|index| index < 40).collect());
    let all = || {
        vec![
            heard(0.0, 3_000.0, "Hello."),
            heard(6_000.0, 9_000.0, "Thanks for watching!"),
        ]
    };
    let arranged = |all, before: &[_]| arrange(all, 0.0, 10_000.0, &quiet, before);
    let hello = arranged(all(), &[]);
    assert_eq!(hello.len(), 1);
    // Also when it goes on from one part to the next.
    assert!(
        arranged(
            all(),
            &[hello[0].clone(), hello[0].clone(), hello[0].clone()]
        )
        .is_empty()
    );

    assert_eq!(without_loops(&"so what ".repeat(50)), "so what ".repeat(3));
    assert_eq!(
        without_loops(&format!("好{}", "谢谢大家。".repeat(90))),
        format!("好{}", "谢谢大家。".repeat(3))
    );
    for kept in [
        "no no no no",
        "1000000000000000000000000000000",
        "哈哈哈哈",
        "",
    ] {
        assert_eq!(without_loops(kept), kept);
    }
}

#[test]
fn a_hostile_answer_stays_small() {
    let many = (0..300_000)
        .map(|index| heard(None, None, &format!("w{index}")))
        .collect();
    let digits = vec![heard(0.0, 9.0, &"0".repeat(4 << 20)); 3];
    for all in [many, digits, vec![heard(0.0, 9.0, "\u{202E}\0a\r\nb"); 2]] {
        let begun = std::time::Instant::now();
        let texts = arranged(all).into_iter().map(|s| s.2);
        let text = texts.collect::<Vec<_>>().concat();
        assert!(text.chars().count() < 1_500);
        assert!(!text.contains(|c: char| c.is_control() || c == '\u{202E}'));
        assert!(begun.elapsed().as_millis() < 2_000);
    }
}

#[test]
fn sound_is_read_and_measured() {
    for length in 0..9 {
        let bytes: Vec<u8> = (250..).take(length).map(|n: u32| n as u8).collect();
        assert_eq!(decode(&base64(&bytes)), Some(bytes));
    }
    assert_eq!(decode("ab c"), None);
    assert_eq!(decode("ä"), None);

    let level = |level: i16, count: usize| level.to_le_bytes().repeat(count);
    let mut samples = level(20, SECOND);
    samples.extend(level(300, SECOND));
    let loud = Loudness::of(&wav(&samples)).unwrap();
    assert!(!loud.between(0.0, 1_000.0) && loud.between(0.0, 1_100.0));
    assert!(!loud.between(2_000.0, 1e300) && !loud.between(-9.0, 0.0));
    // Too short for a word.
    let short = Loudness::of(&wav(&level(300, 2_000))).unwrap();
    assert!(!short.between(0.0, 1e9));
    let whole = wav(&samples);
    for damaged in [&b""[..], b"RIFF", &whole[..20], &whole[..40], &[0; 100]] {
        assert!(Loudness::of(damaged).is_none());
    }
    assert!(Loudness::of(&whole[..whole.len() - 1]).is_some());
}
