//! Times searches in an index of a million names, on all processors:
//! `cargo run --release -p gf-search --example speed`. `RAYON_NUM_THREADS` limits the threads;
//! the first argument is another number of names, the second one the number of rounds,
//! and the third one the only text to look for.

fn main() {
    let mut words = std::env::args().skip(1);
    let mut number = |usual| {
        words
            .next()
            .and_then(|text| text.parse().ok())
            .unwrap_or(usual)
    };
    let (names, rounds) = (number(1_000_000), number(20));
    gf_search::measure::searches(names, rounds, words.next().as_deref());
}
