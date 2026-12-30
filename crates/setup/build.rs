#[path = "../../installer/windows/resources.rs"]
mod resources;

use std::env;
use std::io;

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
    // The folder of downloads may have a library with the name of one that Windows has. This makes
    // Windows look for all of them, also before `main`, only where its own are.
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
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
