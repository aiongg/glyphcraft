//! Build metadata for `--version -v`: the commit comes from `GLYPHCRAFT_BUILD_COMMIT` (never from
//! git, so the build works without it) and the versions of the font-handling crates from the
//! workspace's `Cargo.lock`. Anything missing is left out. It also writes `commands_index.json`
//! into `OUT_DIR`: the `[[command]]` rows of `spec/inventory`, which give `commands` the kind (engine
//! or ui) and parity area of each command and the whole list of the window's shell commands.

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
    write_command_index();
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

/// Writes `commands_index.json`: `[{id, label, menu, shortcut, kind, area, params, summary}]`, empty
/// when the inventory is not there (a build outside the workspace).
fn write_command_index() {
    let (Some(manifest), Some(out)) = (std::env::var_os("CARGO_MANIFEST_DIR"), std::env::var_os("OUT_DIR")) else { return };
    let dir = Path::new(&manifest).join("../../spec/inventory");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut rows = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    for file in files.iter().filter(|f| f.extension().is_some_and(|e| e == "toml")) {
        println!("cargo:rerun-if-changed={}", file.display());
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        let Ok(doc) = text.parse::<toml::Table>() else { continue };
        for row in doc.get("command").and_then(toml::Value::as_array).into_iter().flatten().filter_map(toml::Value::as_table) {
            let text = |key: &str| row.get(key).and_then(toml::Value::as_str).unwrap_or_default();
            let menu: Vec<&str> = row.get("menu").and_then(toml::Value::as_array).into_iter().flatten().filter_map(toml::Value::as_str).collect();
            rows.push(serde_json::json!({
                "id": text("id"), "label": text("label"), "menu": menu, "shortcut": text("shortcut"),
                "kind": text("kind"), "area": text("area"), "params": text("params"), "summary": text("summary"),
            }));
        }
    }
    let json = serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into());
    let _ = std::fs::write(Path::new(&out).join("commands_index.json"), json);
}
