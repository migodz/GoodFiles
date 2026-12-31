#[path = "../../installer/windows/resources.rs"]
mod resources;

use std::env;
use std::io;

/// Every library of Windows in use, except those that Windows always takes from its own folder.
const LATER: [&str; 11] = [
    "comctl32", "crypt32", "d2d1", "dwmapi", "dwrite", "propsys", "rstrtmgr", "userenv", "version",
    "winhttp", "wintrust",
];

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=GOODFILES_PUBLIC_KEY");
    // A mistake here would only show when the finished program refuses to install.
    if let Some(keys) = env::var_os("GOODFILES_PUBLIC_KEY")
        && !keys
            .to_str()
            .is_some_and(|keys| keys.split(',').all(is_key))
    {
        return Err(io::Error::other(
            "GOODFILES_PUBLIC_KEY must be 64 lower-case hexadecimal digits, or several of them separated by commas",
        ));
    }
    // Windows looks for libraries in the folder of a program first, and the folder for downloads
    // may have any. The first argument keeps it to its own folder for what this program needs
    // before `main`, but not for what those libraries need in turn. So the others come later,
    // after `main` has said the same for all.
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        for library in LATER {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}.dll");
        }
    }
    resources::embed(&resources::Program {
        file: "goodfiles-setup.exe",
        description: ["GoodFiles Setup", "GoodFiles 安装程序"],
        // Its controls draw themselves.
        modern_controls: false,
    })
}

fn is_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}
