use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // GNU import libraries for hid.dll / cfgmgr32.dll (not shipped with the rustup mingw sysroot).
    // If BH_MINGW_LIB points at an ASCII-only directory containing libhid.a / libcfgmgr32.a, use it;
    // otherwise the libraries are expected to sit in the linker's default search path (see README).
    if let Ok(dir) = std::env::var("BH_MINGW_LIB") {
        if !dir.is_empty() {
            println!("cargo:rustc-link-search=native={dir}");
        }
    }

    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    embed_icon();
}

/// Embed the application icon into the .exe on the GNU toolchain.
///
/// The manifest directory may contain non-ASCII characters, so `app.rc` and `app.ico` are copied
/// into the ASCII-only OUT_DIR first and windres runs there with relative file names.
fn embed_icon() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let ico = manifest.join("assets").join("app.ico");
    let rc = manifest.join("assets").join("app.rc");
    if !ico.exists() || !rc.exists() {
        return;
    }
    let Ok(out_dir) = std::env::var("OUT_DIR") else { return };
    let out = Path::new(&out_dir);
    let obj_path = out.join("app_icon.o");
    if std::fs::copy(&ico, out.join("app.ico")).is_err() || std::fs::copy(&rc, out.join("app.rc")).is_err() {
        return;
    }
    match Command::new("windres").arg("app.rc").arg("-O").arg("coff").arg("-o").arg("app_icon.o").current_dir(out).output() {
        Ok(r) if r.status.success() => println!("cargo:rustc-link-arg={}", obj_path.display()),
        Ok(r) => println!("cargo:warning=windres не смог встроить иконку: {}", String::from_utf8_lossy(&r.stderr).trim()),
        Err(e) => println!("cargo:warning=windres не найден ({e}); exe соберётся без встроенной иконки"),
    }
}
