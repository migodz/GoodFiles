//! Gives the application its icon, manifest and version.

mod resources;

use resources::{Resources, Text};

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build");
    println!("cargo::rerun-if-changed=assets");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return Ok(());
    }
    let mut resources = Resources::default();
    resources.icon(include_bytes!("../assets/goodfiles.ico"));
    resources.manifest(include_str!("../assets/goodfiles.manifest"));
    // Windows shows the description as the name of the application, for example in the Task
    // Manager and in the list of applications that open a file.
    resources.version(
        env!("CARGO_PKG_VERSION"),
        "goodfiles",
        &[
            Text {
                language: 0x0804,
                description: "GoodFiles",
                comments: "适用于 Windows 的文件管理器",
                copyright: "GoodFiles 贡献者。依据 Apache 许可证 2.0 版发布。",
            },
            Text {
                language: 0x0409,
                description: "GoodFiles",
                comments: "File manager for Windows",
                copyright: "GoodFiles contributors. Licensed under the Apache License 2.0.",
            },
        ],
    );
    resources.link()
}
