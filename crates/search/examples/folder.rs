//! Times the first reading of a folder or a whole drive, how soon changes are noticed, and the
//! next start: `cargo run --release -p gf-search --example folder -- C:\\ <scratch folder>`.
//! Changes nothing outside the scratch folder.

fn main() -> std::io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [folder, scratch] = arguments.as_slice() else {
        eprintln!("folder and scratch folder expected");
        return Ok(());
    };
    gf_search::measure::folder(folder, scratch.as_ref())
}
