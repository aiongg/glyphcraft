//! Build metadata for `--version -v`: the commit comes from `GLYPHCRAFT_BUILD_COMMIT` (never from
//! git, so the build works without it) and the versions of the font-handling crates from the
//! workspace's `Cargo.lock`. Anything missing is left out.

use std::path::Path;

/// The crates whose versions `--version -v` lists.
const CRATES: &[&str] = &[
    "glyphcraft-model",
    "glyphcraft-compile",
    "glyphcraft-decompile",
    "glyphcraft-fea",
    "glyphcraft-cff",
    "glyphcraft-engine",
    "kurbo",
    "font-types",
    "brotli",
    "flate2",
];

fn main() {
    println!("cargo:rerun-if-env-changed=GLYPHCRAFT_BUILD_COMMIT");
    println!("cargo:rerun-if-changed=build.rs");
    if let Ok(commit) = std::env::var("GLYPHCRAFT_BUILD_COMMIT") {
        let commit: String = commit.trim().chars().filter(char::is_ascii_alphanumeric).take(40).collect();
        if !commit.is_empty() {
            println!("cargo:rustc-env=GLYPHCRAFT_BUILD_COMMIT={commit}");
        }
    }
    let lock = std::env::var("CARGO_MANIFEST_DIR").ok().map(|dir| Path::new(&dir).join("../../Cargo.lock"));
    if let Some(lock) = lock {
        println!("cargo:rerun-if-changed={}", lock.display());
        if let Ok(text) = std::fs::read_to_string(&lock) {
            let versions = lock_versions(&text);
            if !versions.is_empty() {
                println!("cargo:rustc-env=GLYPHCRAFT_CRATE_VERSIONS={versions}");
            }
        }
    }
}

/// `name version` pairs of [`CRATES`], `;`-separated, from the `[[package]]` entries of a lock file.
fn lock_versions(text: &str) -> String {
    let mut found = Vec::new();
    for block in text.split("[[package]]") {
        let field = |key: &str| block.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(" = \"")?.strip_suffix('"'));
        if let (Some(name), Some(version)) = (field("name"), field("version"))
            && CRATES.contains(&name)
        {
            found.push(format!("{name} {version}"));
        }
    }
    found.join(";")
}
