//! Fast scrolling past many pictures that are not known yet, with everything that decides who
//! goes first, but without files. Also imitates `gf_runtime`, which begins as many requests at
//! the same time as there are processors, in the order of their arrival.

use super::ORIGIN;
use super::released::Released;
use super::turns::Turns;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc::channel};
use std::time::{Duration, Instant};

const REQUESTS: usize = 300;
/// The last ones, which are on the screen when it stands still.
const SEEN: usize = 30;
const DECODING: Duration = Duration::from_millis(40);

#[derive(Clone, Copy)]
struct Case {
    processors: usize,
    /// Whether the interface gives up what has left the screen.
    releases: bool,
    /// Whether the runtime begins with the latest request instead of the oldest.
    latest_first: bool,
}

struct Outcome {
    decoded: usize,
    /// Since the screen stands still.
    first: Duration,
    all: Duration,
    /// For one more picture, such as the one of a preview, that is asked for after the others.
    one_more: Duration,
}

fn scroll(case: Case) -> Outcome {
    let start = Instant::now();
    let now = || start.elapsed().as_secs_f64() * 1e3;
    let address = |number: usize| format!("/{number}?w=360");
    let released = Released::default();
    let turns = Turns::new(case.processors.min(super::MOST_PROCESSES));
    let decoded = AtomicUsize::new(0);
    let waiting = Mutex::new(VecDeque::new());
    let answer = |number: usize, arrived: f64| {
        let gone = || released.holds(&address(number), arrived);
        if gone() {
            return;
        }
        if let Some(_turn) = turns.take(arrived, &gone) {
            decoded.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(DECODING);
        }
    };
    let (send, answers) = channel();
    let mut outcome = std::thread::scope(|scope| {
        waiting
            .lock()
            .unwrap()
            .extend((0..REQUESTS).map(|n| (n, now())));
        for _ in 0..case.processors {
            let (waiting, answer, send) = (&waiting, &answer, send.clone());
            scope.spawn(move || {
                let next = || {
                    let mut waiting = waiting.lock().unwrap();
                    if case.latest_first {
                        waiting.pop_back()
                    } else {
                        waiting.pop_front()
                    }
                };
                while let Some((number, arrived)) = next() {
                    answer(number, arrived);
                    send.send((number, Instant::now())).unwrap();
                }
            });
        }
        drop(send);
        // The interface notices what has left the screen with its next picture.
        std::thread::sleep(Duration::from_millis(16));
        let still = Instant::now();
        waiting.lock().unwrap().push_back((REQUESTS, now()));
        if case.releases {
            let left = (0..REQUESTS - SEEN).map(|n| format!("{ORIGIN}{}", address(n)));
            released.add(&left.collect::<Vec<_>>(), now());
            turns.look();
        }
        let mut seen = vec![];
        let mut one_more = Duration::ZERO;
        for (number, end) in answers {
            match number {
                REQUESTS => one_more = end - still,
                _ if number >= REQUESTS - SEEN => seen.push(end.saturating_duration_since(still)),
                _ => {}
            }
        }
        seen.sort();
        Outcome {
            decoded: 0,
            first: seen[0],
            all: seen[SEEN - 1],
            one_more,
        }
    });
    outcome.decoded = decoded.into_inner();
    outcome
}

#[test]
fn what_left_the_screen_is_not_decoded() {
    for processors in [4, 20] {
        let outcome = scroll(Case {
            processors,
            releases: true,
            latest_first: false,
        });
        // What had begun, what is seen and the one more.
        let most = processors.min(super::MOST_PROCESSES) + SEEN + 1;
        assert!(outcome.decoded <= most, "{processors}: {}", outcome.decoded);
    }
}

/// `cargo test -p gf-media scrolling -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn the_first_screen_after_scrolling() {
    for (releases, latest_first) in [(true, false), (true, true), (false, false), (false, true)] {
        println!("releases {releases}, latest first {latest_first}");
        for processors in [4, 6, 8, 12, 16, 20] {
            let outcome = scroll(Case {
                processors,
                releases,
                latest_first,
            });
            println!(
                "{processors:3} processors: first {:4} ms, all {SEEN} {:4} ms, one more {:4} ms, \
                 {} decoded",
                outcome.first.as_millis(),
                outcome.all.as_millis(),
                outcome.one_more.as_millis(),
                outcome.decoded,
            );
        }
    }
}
