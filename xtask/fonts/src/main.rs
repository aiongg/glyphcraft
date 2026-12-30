//! `cargo fonts [folder]`: fetches the fonts of `xtask/fonts/fonts.toml`, each checked against its SHA-256, with their
//! licences, and writes `characters.tsv`, by which the window finds the file of a character. Without a folder they go
//! where a build of one's own looks for them. A file that is there and right is not fetched again.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use skrifa::{FontRef, MetadataProvider};

#[path = "../../../crates/kit/src/faces/home.rs"]
mod home;

const LIST: &str = include_str!("../fonts.toml");
/// How many files are fetched at the same time.
const AT_ONCE: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    font: Vec<File>,
    licence: Vec<File>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    file: String,
    url: String,
    sha256: String,
    /// The characters for which this file goes before all others, as `1100-11ff,2e80-9fff`.
    #[serde(default)]
    first: String,
    /// The characters it is taken for, in the same form; without it for all it has.
    #[serde(default)]
    only: String,
    #[serde(default)]
    han: bool,
}

fn main() -> ExitCode {
    let folder = std::env::args_os().nth(1).map(PathBuf::from).or_else(home::own);
    let made = folder.ok_or_else(|| "name a folder: cargo fonts FOLDER".to_owned()).and_then(|folder| run(&folder));
    match made {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("cargo fonts: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(folder: &Path) -> Result<String, String> {
    let list: List = toml::from_str(LIST).map_err(|e| format!("fonts.toml: {e}"))?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let files: Vec<&File> = list.font.iter().chain(&list.licence).collect();
    let (next, fetched, wrong) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match fetch(folder, file) {
                        Ok(new) => _ = fetched.fetch_add(usize::from(new), Ordering::Relaxed),
                        Err(why) => wrong.lock().unwrap_or_else(PoisonError::into_inner).push(why),
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap_or_else(PoisonError::into_inner);
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    let (table, characters, bytes) = table(folder, &list.font)?;
    write(&folder.join("characters.tsv"), table.as_bytes())?;
    let fetched = fetched.into_inner();
    Ok(format!("{characters} characters in {} fonts, {} MB, {fetched} files fetched: {}", list.font.len(), bytes / 1_000_000, folder.display()))
}

fn sum(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Whether the file had to be fetched.
fn fetch(folder: &Path, file: &File) -> Result<bool, String> {
    let path = folder.join(&file.file);
    if std::fs::read(&path).is_ok_and(|bytes| sum(&bytes) == file.sha256) {
        return Ok(false);
    }
    let part = folder.join(format!("{}.part", file.file));
    let done = Command::new("curl").args(["-fsSL", "--retry", "3", "--proto", "=https", "-o"]).arg(&part).arg(&file.url).status();
    if !done.map_err(|e| format!("curl: {e}"))?.success() {
        return Err(format!("{}: {} can't be fetched", file.file, file.url));
    }
    let got = std::fs::read(&part).map_err(|e| format!("{}: {e}", part.display())).map(|bytes| sum(&bytes))?;
    if got != file.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(format!("{}: the checksum is {got}, not {}", file.file, file.sha256));
    }
    std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// No letter of a script: controls, and the private codes, which every font uses in its own way.
fn left_out(code: u32) -> bool {
    char::from_u32(code).is_none_or(char::is_control) || matches!(code, 0xE000..=0xF8FF | 0xF_0000..)
}

/// One line per font: its name, its length in bytes, `han` or `-`, and the characters it draws. With it the number of
/// characters, and the bytes of all fonts.
fn table(folder: &Path, fonts: &[File]) -> Result<(String, usize, u64), String> {
    let mut sizes = Vec::new();
    let mut sets = Vec::new();
    for font in fonts {
        let bytes = std::fs::read(folder.join(&font.file)).map_err(|e| format!("{}: {e}", font.file))?;
        let face = FontRef::new(&bytes).map_err(|e| format!("{}: {e}", font.file))?;
        let mut codes: Vec<u32> = face.charmap().mappings().filter(|(_, glyph)| glyph.to_u32() != 0).map(|(code, _)| code).collect();
        let only = ranges(&font.only).ok_or_else(|| format!("{}: `only` is not a list of ranges", font.file))?;
        codes.retain(|code| !left_out(*code) && (only.is_empty() || holds(&only, *code)));
        codes.sort_unstable();
        codes.dedup();
        sizes.push(bytes.len() as u64);
        sets.push(codes);
    }
    let mut owner: Vec<Option<usize>> = vec![None; 0x11_0000];
    let mut take = |at: usize, code: u32| {
        if let Some(slot) = owner.get_mut(code as usize) {
            slot.get_or_insert(at);
        }
    };
    for (at, (font, codes)) in fonts.iter().zip(&sets).enumerate() {
        let first = ranges(&font.first).ok_or_else(|| format!("{}: `first` is not a list of ranges", font.file))?;
        codes.iter().filter(|code| holds(&first, **code)).for_each(|code| take(at, *code));
    }
    for (at, codes) in sets.iter().enumerate() {
        codes.iter().for_each(|code| take(at, *code));
    }
    let mut spans: Vec<Vec<(usize, usize)>> = vec![Vec::new(); fonts.len()];
    for (code, at) in owner.iter().enumerate().filter_map(|(code, at)| Some((code, (*at)?))) {
        if let Some(spans) = spans.get_mut(at) {
            match spans.last_mut() {
                Some((_, to)) if *to + 1 == code => *to = code,
                _ => spans.push((code, code)),
            }
        }
    }
    let mut text = String::new();
    for ((font, size), spans) in fonts.iter().zip(&sizes).zip(&spans) {
        let _ = write!(text, "{}\t{size}\t{}\t", font.file, if font.han { "han" } else { "-" });
        for (nth, (from, to)) in spans.iter().enumerate() {
            let _ = write!(text, "{}{from:X}", if nth > 0 { " " } else { "" });
            if to > from {
                let _ = write!(text, "-{to:X}");
            }
        }
        text.push('\n');
    }
    Ok((text, owner.iter().flatten().count(), sizes.iter().sum()))
}

fn ranges(text: &str) -> Option<Vec<(u32, u32)>> {
    let range = |text: &str| {
        let (from, to) = text.split_once('-')?;
        Some((u32::from_str_radix(from, 16).ok()?, u32::from_str_radix(to, 16).ok()?))
    };
    text.split(',').filter(|part| !part.is_empty()).map(range).collect()
}

fn holds(ranges: &[(u32, u32)], code: u32) -> bool {
    ranges.iter().any(|(from, to)| (*from..=*to).contains(&code))
}
