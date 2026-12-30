#[path = "../../installer/windows/resources.rs"]
mod resources;

fn main() -> std::io::Result<()> {
    resources::embed(&resources::Program {
        file: "goodfiles.exe",
        description: ["GoodFiles"; 2],
        // For its message box.
        modern_controls: true,
    })
}
