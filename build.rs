// Embed the icon in the .exe (Explorer, taskbar, shortcuts).
// windres chokes on spaces in paths, so everything is done inside OUT_DIR
// with relative file names.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::copy("assets/icon.ico", out.join("icon.ico")).expect("copy icon");
    std::fs::write(out.join("icon.rc"), "1 ICON \"icon.ico\"\n").expect("write rc");

    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if env == "gnu" {
        let ok = Command::new("windres")
            .current_dir(&out)
            .args(["-i", "icon.rc", "-O", "coff", "-o", "icon.res.o"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", out.join("icon.res.o").display());
        } else {
            println!("cargo:warning=windres not found: the exe will have no icon");
        }
    } else if env == "msvc" {
        let ok = Command::new("rc.exe")
            .current_dir(&out)
            .args(["/nologo", "/fo", "icon.res", "icon.rc"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", out.join("icon.res").display());
        } else {
            println!("cargo:warning=rc.exe not found: the exe will have no icon");
        }
    }
}
