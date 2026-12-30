//! Memory and times of an index that is read in its file. Linux only.
//! `cargo run --release -p gf-search --example memory -- make <file> [names] [bytes of a part]`,
//! then with the same file `searches <file> [rounds]`, `cold <file> [rounds]`, or
//! `change <file> again|far|near|new|gone|renamed [count]`. Writes only next to the file.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use gf_search::measure_memory::{change, cold, make, searches};
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize| arguments.get(at).and_then(|text| text.parse().ok());
    let [what, file, ..] = arguments.as_slice() else {
        eprintln!("what to measure and a file expected");
        return Ok(());
    };
    let file = file.as_ref();
    match what.as_str() {
        "make" => make(file, number(2).unwrap_or(1_000_000), number(3)),
        "searches" => searches(file, number(2).unwrap_or(15)),
        "cold" => cold(file, number(2).unwrap_or(7)),
        _ => {
            let kind = arguments.get(2).map_or("again", String::as_str);
            change(file, kind, number(3).unwrap_or(1000))
        }
    }
}
