//! `unsafe` may appear only in the Polkit FFI bridge.
//!
//! `#![deny(unsafe_code)]` already rejects it elsewhere at compile time; this
//! test also fails when someone adds an `allow(unsafe_code)` to another file,
//! which the lint would accept.

use std::fs;
use std::path::{Path, PathBuf};

const ALLOWED: &[&str] = &[
    "src/providers/polkit/ffi.rs",
    "src/providers/polkit/listener.rs",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn unsafe_code_is_confined_to_the_polkit_bridge() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("examples"), &mut files);

    let offenders: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if ALLOWED.contains(&relative.as_str()) {
                return None;
            }
            let text = fs::read_to_string(path).unwrap();
            // Comments may mention the word; code may not use the keyword.
            let uses = text.lines().any(|line| {
                let code = line.trim_start();
                !code.starts_with("//")
                    && (code.contains("unsafe {")
                        || code.contains("unsafe fn")
                        || code.contains("unsafe impl")
                        || code.contains("unsafe extern")
                        || code.contains("allow(unsafe_code)"))
            });
            uses.then_some(relative)
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "unsafe code outside the FFI bridge: {offenders:?}"
    );
}
