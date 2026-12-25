//! Writes `THIRD-PARTY-LICENSES.txt`: the licence and notice files of every package compiled into `glyphcraft` and
//! `glyphcraft-cli`, and of the data and vendored code in this repository.
//!
//! ```sh
//! cargo run --locked -p glyphcraft-licenses -- --platform x86_64-unknown-linux-gnu --out THIRD-PARTY-LICENSES.txt
//! ```
//!
//! `--platform` can be given more than once, for a file that holds the programs for several.
//!
//! The packages come from `cargo metadata`, so the list follows `Cargo.lock`. The texts are read from the sources Cargo
//! has downloaded. A package without a licence file is listed with the licence its manifest declares; one that declares
//! none either is an error.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::Value;

const ROOTS: [&str; 2] = ["glyphcraft", "glyphcraft-cli"];
/// How deep under a package's folder licence files are looked for: bundled fonts keep theirs beside the font.
const MAX_DEPTH: usize = 5;
/// Largest licence file read, in bytes. The largest known one is under 200 KB.
const MAX_TEXT: u64 = 2 << 20;

struct Package {
    name: String,
    version: String,
    license: Option<String>,
    repository: Option<String>,
    dir: PathBuf,
    /// Downloaded from a git repository, whose licence files may be in a folder above the package's.
    git: bool,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let (mut platforms, mut out) = (Vec::new(), None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--platform" => platforms.push(value()?),
            "--out" => out = Some(value()?),
            _ => return Err(format!("unknown argument `{arg}`; usage: [--platform TARGET]... --out FILE")),
        }
    }
    let out = out.ok_or("--out FILE is missing")?;
    // `--filter-platform` given twice resolves for both.
    let packages = shipped(&metadata(&platforms)?)?;
    let text = report(&packages)?;
    std::fs::write(&out, &text).map_err(|e| format!("{out}: {e}"))?;
    println!("wrote {out}: {} packages, {} KB", packages.len(), text.len() / 1024);
    Ok(())
}

fn metadata(platforms: &[String]) -> Result<Value, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["metadata", "--locked", "--format-version", "1"]);
    for platform in platforms {
        command.args(["--filter-platform", platform]);
    }
    let output = command.stderr(std::process::Stdio::inherit()).output().map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!("cargo metadata: {}", output.status));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata: {e}"))
}

/// Every package the release binaries are built from, by name and version. Dependencies of build scripts and tests are
/// left out: they are not in the binaries.
fn shipped(metadata: &Value) -> Result<Vec<Package>, String> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let text = |value: &Value| value.as_str().map(str::to_string);
    let packages: BTreeMap<String, Value> = list(&metadata["packages"]).into_iter().filter_map(|p| Some((text(&p["id"])?, p))).collect();
    let nodes: BTreeMap<String, Value> = list(&metadata["resolve"]["nodes"]).into_iter().filter_map(|n| Some((text(&n["id"])?, n))).collect();

    let mut queue: Vec<String> = Vec::new();
    for root in ROOTS {
        let id = packages.iter().find(|(_, p)| p["name"] == root && p["source"].is_null()).map(|(id, _)| id.clone());
        queue.push(id.ok_or_else(|| format!("no workspace package `{root}`"))?);
    }
    let mut seen = BTreeSet::new();
    while let Some(id) = queue.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let node = nodes.get(&id).ok_or_else(|| format!("cargo metadata does not resolve {id}"))?;
        for dep in list(&node["deps"]) {
            if list(&dep["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                queue.extend(text(&dep["pkg"]));
            }
        }
    }

    let mut found = Vec::new();
    for id in &seen {
        let p = packages.get(id).ok_or_else(|| format!("cargo metadata does not describe {id}"))?;
        let manifest = PathBuf::from(p["manifest_path"].as_str().unwrap_or_default());
        found.push(Package {
            name: text(&p["name"]).unwrap_or_default(),
            version: text(&p["version"]).unwrap_or_default(),
            license: text(&p["license"]),
            repository: text(&p["repository"]),
            dir: manifest.parent().map(Path::to_path_buf).unwrap_or_default(),
            git: p["source"].as_str().is_some_and(|s| s.starts_with("git+")),
        });
    }
    found.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(found)
}

fn report(packages: &[Package]) -> Result<String, String> {
    // Text to the packages that carry it, so that a text many packages share is printed once.
    let mut texts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut index = String::new();
    for p in packages {
        let label = format!("{} {}", p.name, p.version);
        let mut files = Vec::new();
        collect(&p.dir, 0, false, &mut files)?;
        if p.git {
            for dir in above(&p.dir) {
                collect(&dir, MAX_DEPTH, false, &mut files)?;
                for folder in LICENCE_FOLDERS {
                    collect(&dir.join(folder), 0, true, &mut files)?;
                }
            }
        }
        for file in &files {
            let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").trim().to_string();
            if !text.is_empty() {
                texts.entry(text).or_default().insert(label.clone());
            }
        }
        let license = match (&p.license, files.is_empty()) {
            (Some(license), _) => license.clone(),
            (None, false) => "see its text below".to_string(),
            (None, true) => return Err(format!("{label} has no licence file and declares no licence")),
        };
        let _ = write!(index, "{label}: {license}");
        if files.is_empty() {
            index.push_str(" (the package carries no licence file)");
        }
        if let Some(repository) = &p.repository {
            let _ = write!(index, " <{repository}>");
        }
        index.push('\n');
    }

    let mut ordered: Vec<(&String, &BTreeSet<String>)> = texts.iter().collect();
    ordered.sort_by(|a, b| (a.1.first(), a.0).cmp(&(b.1.first(), b.0)));
    let rule = "=".repeat(80);
    let mut out = format!(
        "GlyphCraft is built from the packages listed here, each under its own licence. The list is\n\
         followed by the licence and notice texts the packages carry.\n\n{index}"
    );
    for (text, users) in ordered {
        let users: Vec<&str> = users.iter().map(String::as_str).collect();
        let _ = write!(out, "\n{rule}\n{}\n{rule}\n\n{text}\n", users.join(", "));
    }
    Ok(out)
}

/// The folders above a git package's, up to its checkout's root.
fn above(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if dir.join(".cargo-ok").exists() || dir.join(".git").exists() {
        return found;
    }
    for parent in dir.ancestors().skip(1) {
        found.push(parent.to_path_buf());
        if parent.join(".cargo-ok").exists() || parent.join(".git").exists() {
            return found;
        }
    }
    // No checkout root: a vendored copy. Nothing above the package belongs to it.
    Vec::new()
}

/// Adds the licence files in `dir` and, to [`MAX_DEPTH`], in the folders under it. A folder with a manifest of its own is
/// another package. `licences` is for a folder of licence texts: there every file that is not code or data counts.
fn collect(dir: &Path, depth: usize, licences: bool, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let fonts = paths.iter().any(|p| [".ttf", ".otf", ".woff2"].iter().any(|e| lower(p).ends_with(e)));
    for path in &paths {
        let name = lower(path);
        if path.is_dir() {
            let skip = name.starts_with('.') || matches!(name.as_str(), "target" | "tests" | "benches" | "examples" | "fuzz");
            if depth < MAX_DEPTH && !skip && !path.join("Cargo.toml").exists() {
                collect(path, depth + 1, licences || LICENCE_FOLDERS.contains(&name.as_str()), files)?;
            }
        } else if is_licence(&name) || (licences && !is_code(&name)) || (fonts && name.ends_with(".txt")) {
            let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
            if size > MAX_TEXT {
                return Err(format!("{}: {size} bytes is no licence text", path.display()));
            }
            files.push(path.clone());
        }
    }
    Ok(())
}

/// Whether a file of this lowercase name is a licence or notice text. One of [`WORDS`] is a word of the name: at its
/// start whatever follows, because the end of `LICENSE.BSD-3-Clause` or `LICENSE-Apache-2.0_WITH_LLVM-exception` is no
/// file type; elsewhere (`one-dark-ui-LICENSE.txt`, `Apache-LICENSE`) in a name without a file type or with one of text.
/// Code and data never are.
fn is_licence(name: &str) -> bool {
    if is_code(name) {
        return false;
    }
    let is_word = |word: &str| WORDS.contains(&word) || word.strip_suffix('s').is_some_and(|w| WORDS.contains(&w));
    let mut words = name.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty());
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic()) && words.next().is_some_and(is_word);
    let third_party = ["third-party", "third_party", "thirdparty"].iter().any(|w| name.starts_with(w));
    let text = name.rsplit_once('.').is_none_or(|(_, e)| TEXT.contains(&e));
    starts || third_party || (text && words.any(is_word))
}

fn is_code(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| CODE.contains(&e))
}

const WORDS: [&str; 9] = ["license", "licence", "copying", "copyright", "notice", "unlicense", "ofl", "ufl", "attribution"];
const LICENCE_FOLDERS: [&str; 4] = ["license", "licenses", "licence", "licences"];
const TEXT: [&str; 7] = ["txt", "md", "markdown", "rst", "adoc", "html", "htm"];

/// Extensions of files that hold code or data, whatever they are called.
#[rustfmt::skip]
const CODE: &[&str] = &[
    "rs", "in", "py", "pm", "pl", "rb", "js", "ts", "c", "cc", "cpp", "h", "hpp", "m", "mm", "go", "java", "kt", "swift", "lua", "sh", "css",
    "gn", "gni", "tmpl", "hbs", "toml", "lock", "json", "yml", "yaml", "xml", "svg", "png", "jpg", "ico", "pdf", "ttf", "otf", "ttc", "woff",
    "woff2", "glif", "wasm", "bin", "gz", "zip",
];

#[cfg(test)]
mod tests {
    use super::{Package, collect, is_licence, report, shipped};

    #[test]
    #[rustfmt::skip]
    fn licence_files_are_told_from_code_by_name() {
        let taken = [
            // The word alone, in the plural, with a file type.
            "license", "licence.md", "copying", "copyright", "notice", "notices.md", "licenses", "licenses.txt", "unlicense", "ofl.txt",
            // With the licence's name behind it, whatever that looks like.
            "license-mit", "license.mit", "license_1.0", "license-apache-2.0", "license.bsd-3-clause", "license-apache-2.0_with_llvm-exception",
            // Behind another name.
            "one-dark-ui-license.txt", "apache-license", "firasans-license.txt", "ijg-notice.txt", "acadrust-third_party_notices.md",
            "third_party", "thirdpartynotices", "third-party-licenses.html",
        ];
        let left = [
            "license.rs", "license.rs.in", "third_party.rs", "third_party.gni", "notice.json", "notice.xml", "ofl.ttf", "copyright.glif",
            "my-license.toml", "x-license.dat", "readme.md", "licensing.md", "relicensed.md", "noticeboard.txt", "licensesmith.txt", "unnoticed.txt",
        ];
        let wrong: Vec<&str> = taken.into_iter().filter(|n| !is_licence(n)).chain(left.into_iter().filter(|n| is_licence(n))).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn a_folder_of_licences_gives_every_text_in_it() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-licenses-{}", std::process::id()));
        for file in ["LICENSES/BSD-2-Clause.txt", "LICENSES/theme/Zlib", "LICENSES/tool.py", "docs/guide.txt", "docs/theme-LICENSE.txt"] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let mut files = Vec::new();
        collect(&dir, 0, false, &mut files).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let names: Vec<_> = files.iter().filter_map(|f| f.file_name()?.to_str()).collect();
        assert_eq!(names, ["BSD-2-Clause.txt", "Zlib", "theme-LICENSE.txt"]);
    }

    #[test]
    fn build_and_test_dependencies_are_left_out() {
        let package = |name: &str, source: serde_json::Value| serde_json::json!({"id": name, "name": name, "version": "1.0.0", "source": source, "manifest_path": format!("/{name}/Cargo.toml"), "license": "MIT"});
        let dep = |name: &str, kind: serde_json::Value| serde_json::json!({"pkg": name, "dep_kinds": [{"kind": kind}]});
        let metadata = serde_json::json!({
            "packages": [package("glyphcraft", ().into()), package("glyphcraft-cli", ().into()), package("used", "registry+x".into()),
                         package("deep", "git+x".into()), package("built", "registry+x".into()), package("tested", "registry+x".into())],
            "resolve": {"nodes": [
                {"id": "glyphcraft", "deps": [dep("used", ().into()), dep("built", "build".into()), dep("tested", "dev".into())]},
                {"id": "glyphcraft-cli", "deps": []}, {"id": "used", "deps": [dep("deep", ().into())]}, {"id": "deep", "deps": []},
                {"id": "built", "deps": []}, {"id": "tested", "deps": []}]},
        });
        let names: Vec<String> = shipped(&metadata).unwrap().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["deep", "glyphcraft", "glyphcraft-cli", "used"]);
    }

    #[test]
    fn a_package_without_any_licence_stops_the_packaging() {
        let package = |license: Option<&str>| Package {
            name: "a".into(),
            version: "1.0.0".into(),
            license: license.map(str::to_string),
            repository: None,
            dir: "/nowhere".into(),
            git: false,
        };
        assert!(report(&[package(None)]).is_err_and(|e| e.contains("a 1.0.0")));
        assert!(report(&[package(Some("MIT"))]).is_ok_and(|t| t.contains("a 1.0.0: MIT (the package carries no licence file)")));
    }
}
