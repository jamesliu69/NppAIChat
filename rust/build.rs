use std::{env, path::PathBuf, process::Command};

// Both plugins build from the same dialog templates and icons.
fn main() {
    let object = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("res.o");
    let windres = env::var_os("WINDRES").unwrap_or_else(|| "windres".into());
    let status = Command::new(windres)
        .args(["-D", "NPPAICHAT_RUST", "-I", "../src", "-c", "65001", "../src/AIChat.rc", "-O", "coff", "-o"])
        .arg(&object)
        .status()
        .expect("windres not found; put MinGW-w64 on PATH or set WINDRES");
    assert!(status.success(), "windres failed");
    println!("cargo:rustc-link-arg-cdylib={}", object.display());
    println!("cargo:rerun-if-env-changed=WINDRES");
    for file in ["AIChat.rc", "resource.h", "AIChat.manifest", "toolbar_chat.ico", "toolbar_chat_dark.ico", "toolbar_chat.bmp"] {
        println!("cargo:rerun-if-changed=../src/{file}");
    }
}
