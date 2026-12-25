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
//! has downloaded: files that are licence texts by their name or by what they say. For a package without any, the
//! folder `texts` beside this program has those of its repository. One that has none there either gives a warning, and
//! one that declares no licence either is an error. Notices that stand only in the comments of source files are not
//! found.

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
    /// Part of GlyphCraft, whose licence files stand beside the list.
    own: bool,
}

/// A licence file and what it says.
type Text = (PathBuf, String);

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
            own: p["source"].is_null() && p["name"].as_str().is_some_and(|n| n.starts_with("glyphcraft")),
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
                for folder in licence_folders(&dir) {
                    collect(&folder, 0, true, &mut files)?;
                }
            }
        }
        let mut note = "";
        if files.is_empty() && !p.own {
            if let Some(dir) = p.repository.as_deref().and_then(repository_texts) {
                collect(&dir, 0, true, &mut files)?;
            }
            note = if files.is_empty() { " (without a licence text)" } else { " (its texts are from its repository)" };
        }
        let license = match (&p.license, files.is_empty()) {
            (Some(license), _) => license.clone(),
            (None, false) => "see its text below".to_string(),
            (None, true) => return Err(format!("{label} has no licence file and declares no licence")),
        };
        if files.is_empty() && !p.own {
            eprintln!("warning: {label} has no licence text: see packaging/licenses/texts/README.md");
        }
        for (_, text) in files {
            texts.entry(text).or_default().insert(label.clone());
        }
        let _ = write!(index, "{label}: {license}{note}");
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
         followed by the licence and notice texts of the packages. Those of GlyphCraft's own packages\n\
         are in LICENSE-MIT, LICENSE-APACHE and NOTICE.\n\n{index}"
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

/// The folders of licence texts in `dir`, however their names are capitalised.
fn licence_folders(dir: &Path) -> Vec<PathBuf> {
    children(dir).into_iter().filter(|p| LICENCE_FOLDERS.contains(&lower(p).as_str()) && p.is_dir()).collect()
}

/// The folder beside this program for the texts of a GitHub repository. `None` for an address of another kind.
fn repository_texts(repository: &str) -> Option<PathBuf> {
    let mut path = repository.split_once("github.com/")?.1.split('/');
    let (owner, name) = (path.next()?, path.next()?);
    let name = name.strip_suffix(".git").unwrap_or(name);
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (plain(owner) && plain(name)).then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("texts").join(owner).join(name))
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    paths
}

fn lower(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Adds the licence files in `dir` and, to [`MAX_DEPTH`], in the folders under it. A folder with a manifest of its own is
/// another package. `licences` is for a folder of licence texts: there every text counts.
fn collect(dir: &Path, depth: usize, licences: bool, files: &mut Vec<Text>) -> Result<(), String> {
    let paths = children(dir);
    let fonts = paths.iter().any(|p| [".ttf", ".otf", ".woff2"].iter().any(|e| lower(p).ends_with(e)));
    for path in paths {
        let name = lower(&path);
        if path.is_dir() {
            let skip = name.starts_with('.') || matches!(name.as_str(), "target" | "tests" | "benches" | "examples" | "fuzz");
            if depth < MAX_DEPTH && !skip && !path.join("Cargo.toml").exists() {
                collect(&path, depth + 1, licences || LICENCE_FOLDERS.contains(&name.as_str()), files)?;
            }
            continue;
        }
        if is_code(&name) {
            continue;
        }
        let named = licences || is_licence(&name) || (fonts && name.ends_with(".txt"));
        if !named && !is_text(&name) {
            continue;
        }
        match read_text(&path)? {
            Content::Text(text) if named || grants(&text) => files.push((path, text)),
            Content::TooLong if named => return Err(format!("{}: over {MAX_TEXT} bytes is no licence text", path.display())),
            _ => {}
        }
    }
    Ok(())
}

enum Content {
    Text(String),
    /// Binary, or nothing but spaces.
    None,
    TooLong,
}

fn read_text(path: &Path) -> Result<Content, String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.take(MAX_TEXT + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let utf16 = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| unit(*b)).collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes.as_slice() {
        [0xff, 0xfe, ..] => utf16(u16::from_le_bytes),
        [0xfe, 0xff, ..] => utf16(u16::from_be_bytes),
        _ if bytes.contains(&0) => return Ok(Content::None),
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    };
    if bytes.len() as u64 > MAX_TEXT {
        return Ok(Content::TooLong);
    }
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").trim().to_string();
    Ok(if text.is_empty() { Content::None } else { Content::Text(text) })
}

/// Whether a text holds the words by which a licence of the MIT, BSD, ISC, zlib or Boost kind gives its permission.
/// Line breaks, capitals and comment marks between the words don't matter.
fn grants(text: &str) -> bool {
    let words: Vec<String> = text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase).collect();
    let text = words.join(" ");
    [
        "permission is hereby granted",
        "permission to use copy",
        "redistribution and use in source",
        "this software is provided as is without any express",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

/// Whether a file of this lowercase name, which is not code, is a licence or notice text by its name: a word of it is one
/// of [`WORDS`] (`LICENSE.BSD-3-Clause`, `one-dark-ui-LICENSE.txt`), or it starts with "third party".
fn is_licence(name: &str) -> bool {
    let is_word = |word: &str| WORDS.contains(&word) || word.strip_suffix('s').is_some_and(|w| WORDS.contains(&w));
    let third_party = ["third-party", "third_party", "thirdparty"].iter().any(|w| name.starts_with(w));
    !is_code(name) && (third_party || name.split(|c: char| !c.is_ascii_alphabetic()).any(is_word))
}

/// Whether a file of this name is read to see if it holds a licence: a document, by its extension or for want of one.
fn is_text(name: &str) -> bool {
    name.rsplit_once('.').is_none_or(|(_, e)| TEXT.contains(&e))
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
    use super::{MAX_TEXT, Package, collect, is_licence, report, repository_texts, shipped};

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
            // Dots that start no file type, and types nobody uses for code.
            "apache-2.0-license", "one-dark-1.2-license", "x.license", "x-license.rtf",
        ];
        let left = [
            "license.rs", "license.rs.in", "third_party.rs", "third_party.gni", "notice.json", "notice.xml", "ofl.ttf", "copyright.glif",
            "my-license.toml", "readme.md", "licensing.md", "relicensed.md", "noticeboard.txt", "licensesmith.txt", "unnoticed.txt",
        ];
        let wrong: Vec<&str> = taken.into_iter().filter(|n| !is_licence(n)).chain(left.into_iter().filter(|n| is_licence(n))).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// The names of the files `collect` takes from a folder with `files`.
    fn taken(test: &str, files: &[(&str, &[u8])]) -> Result<Vec<String>, String> {
        let dir = std::env::temp_dir().join(format!("glyphcraft-licenses-{test}-{}", std::process::id()));
        for (file, content) in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let mut found = Vec::new();
        let result = collect(&dir, 0, false, &mut found);
        std::fs::remove_dir_all(&dir).unwrap();
        result.map(|()| found.iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect())
    }

    #[test]
    fn a_folder_of_licences_gives_every_text_in_it() {
        let files: [(&str, &[u8]); 6] = [
            ("LICENSES/BSD-2-Clause.txt", b"x"),
            ("LICENSES/logo", b"\x89PNG\0"),
            ("LICENSES/theme/Zlib", b"x"),
            ("LICENSES/tool.py", b"x"),
            ("docs/guide.txt", b"x"),
            ("docs/theme-LICENSE.txt", b"x"),
        ];
        assert_eq!(taken("folder", &files).unwrap(), ["BSD-2-Clause.txt", "Zlib", "theme-LICENSE.txt"]);
    }

    #[test]
    fn a_document_that_holds_a_licence_is_taken_whatever_its_name() {
        let utf16: Vec<u8> = "\u{feff}Permission is hereby granted".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let long = vec![b'a'; MAX_TEXT as usize + 1];
        let files: [(&str, &[u8]); 9] = [
            ("ACKNOWLEDGEMENTS.md", b"Parts are from Go.\n\n> Redistribution and\r\n> use in source and binary forms"),
            ("README", b"This software is provided 'as-is', without any express or implied warranty."),
            ("changes.txt", b"The licence file moved."),
            ("glyphs.txt", b"# Permission is hereby\n# granted, free of charge"),
            ("isc.txt", b"Permission to use, copy, modify, and/or distribute"),
            ("lib.rs", b"// Permission is hereby granted"),
            ("long.txt", &long),
            ("windows.txt", &utf16),
            ("words.bin", b"Permission is hereby granted"),
        ];
        assert_eq!(taken("content", &files).unwrap(), ["ACKNOWLEDGEMENTS.md", "README", "glyphs.txt", "isc.txt", "windows.txt"]);
        assert!(taken("long", &[("LICENSE", &long)]).is_err());
    }

    #[test]
    fn a_package_without_a_licence_file_has_the_texts_of_its_repository() {
        let accesskit = repository_texts("https://github.com/AccessKit/accesskit.git").unwrap();
        assert!(accesskit.join("LICENSE.chromium").is_file());
        assert_eq!(repository_texts("https://github.com/AccessKit/accesskit/tree/main/common"), Some(accesskit));
        for address in ["https://github.com/../x", "https://github.com/x", "https://example.org/a/b"] {
            assert_eq!(repository_texts(address), None, "{address}");
        }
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
            own: false,
        };
        assert!(report(&[package(None)]).is_err_and(|e| e.contains("a 1.0.0")));
        assert!(report(&[package(Some("MIT"))]).is_ok_and(|t| t.contains("a 1.0.0: MIT (without a licence text)")));
    }
}
