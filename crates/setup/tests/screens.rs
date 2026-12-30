//! Pictures of the window, as people review them. Continuous integration writes all of them
//! with `goodfiles-setup --render <folder>`.

#![cfg(windows)]

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

#[test]
fn a_state_is_drawn_in_every_language_theme_and_scale() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("setup-screens");
    let _ = std::fs::remove_dir_all(&folder);
    let status = Command::new(env!("CARGO_BIN_EXE_goodfiles-setup"))
        .arg("--render")
        .arg(&folder)
        .args(["--simulate", "install"])
        .status()
        .unwrap();
    assert!(status.success());
    let mut different = HashSet::new();
    for language in ["zh-CN", "en"] {
        for theme in ["light", "dark"] {
            for percent in [100, 125, 150, 200] {
                let name = format!("install-{language}-{theme}-{percent}.png");
                let file = std::fs::read(folder.join(&name)).unwrap();
                // The header of a PNG file has the size at a fixed place.
                let number = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
                let size = (number(16), number(20));
                assert_eq!(size, (520 * percent / 100, 500 * percent / 100), "{name}");
                different.insert(file);
            }
        }
    }
    assert_eq!(different.len(), 16);
}
