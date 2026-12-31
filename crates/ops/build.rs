//! Links the helper `goodfiles-elevated.exe` so that it loads nothing from its own folder.
//!
//! Windows loads the libraries that a program names before the program does anything, and looks
//! beside it first. The helper runs with administrator rights in a folder that every program of
//! the user may write to. So the program itself has to say that only the folder of Windows
//! counts. It must not need the runtime library of Visual C++ either, which belongs beside a
//! program and not into that folder; the part that is always there, `ucrtbase.dll`, stays.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Other tools than those of Visual C++ only serve to check the code on other systems.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    for argument in [
        // `LOAD_LIBRARY_SEARCH_SYSTEM32`.
        "/DEPENDENTLOADFLAG:0x800",
        "/NODEFAULTLIB:msvcrt.lib",
        "/NODEFAULTLIB:vcruntime.lib",
        "/NODEFAULTLIB:libucrt.lib",
        "/DEFAULTLIB:libcmt.lib",
        "/DEFAULTLIB:libvcruntime.lib",
        "/DEFAULTLIB:ucrt.lib",
        // Without a manifest inside, Windows takes one that lies beside the program, or a folder
        // `goodfiles-elevated.exe.local`. Both can lead to other libraries, whatever the flags
        // above say.
        "/MANIFEST:EMBED",
        "/MANIFESTUAC:level='asInvoker' uiAccess='false'",
    ] {
        println!("cargo:rustc-link-arg-bin=goodfiles-elevated={argument}");
    }
}
