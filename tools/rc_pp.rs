//! Tiny pass-through "C preprocessor" for windres.
//!
//! The minimal MSYS2 binutils copy used on this machine has no C compiler, so `windres` fails to
//! preprocess even a trivial `.rc` file (`1 ICON "app.ico"`). Installed as `gcc.exe` next to
//! `windres.exe` (see build.ps1 / README), this program accepts the preprocessor flags windres
//! passes (`-E`, `-xc-header`, `-DRC_INVOKED`, `-o out`, `-I dir`, ...) and simply copies the input
//! file to the output unchanged.
//!
//! Build: rustc -O tools/rc_pp.rs -o %LOCALAPPDATA%\bh-toolchain\bin\gcc.exe

use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::exit;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut out: Option<String> = None;
    let mut input: Option<String> = None;

    let takes_value = ["-I", "-D", "-U", "-include", "-imacros", "-isystem", "-iquote", "-x", "-idirafter"];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-o" {
            out = args.get(i + 1).cloned();
            i += 2;
            continue;
        }
        if let Some(rest) = a.strip_prefix("-o") {
            if !rest.is_empty() && !a.starts_with("--") {
                out = Some(rest.to_string());
                i += 1;
                continue;
            }
        }
        if takes_value.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        input = Some(a.clone());
        i += 1;
    }

    let Some(input) = input else {
        eprintln!("rc-pp: no input file");
        exit(1);
    };
    let data = match fs::read(&input) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("rc-pp: cannot read {input}: {e}");
            exit(1);
        }
    };
    match out {
        Some(path) => {
            if let Err(e) = fs::write(&path, &data) {
                eprintln!("rc-pp: cannot write {path}: {e}");
                exit(1);
            }
        }
        None => {
            if let Err(e) = io::stdout().write_all(&data) {
                eprintln!("rc-pp: stdout: {e}");
                exit(1);
            }
        }
    }
}
