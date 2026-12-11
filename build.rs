// Gives the Windows executable its icon. Linux builds skip this entirely.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/spotlight.rc");
    println!("cargo:rerun-if-changed=packaging/windows/spotlight.ico");
    let windows_gnu = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    if !windows_gnu {
        return;
    }
    let object = PathBuf::from(env::var("OUT_DIR").unwrap()).join("spotlight-resources.o");
    let built = Command::new(env::var("WINDRES").unwrap_or_else(|_| "windres".into()))
        .args(["--include-dir", "packaging/windows", "-O", "coff", "-o"])
        .arg(&object)
        .arg("packaging/windows/spotlight.rc")
        .status()
        .is_ok_and(|status| status.success());
    if built {
        println!("cargo:rustc-link-arg-bins={}", object.display());
    } else {
        println!("cargo:warning=windres failed; spotlight.exe is built without its icon");
    }
}
