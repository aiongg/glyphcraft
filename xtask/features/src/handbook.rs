//! `cargo handbook <folder>`: builds the handbook (docs/handbook) with mdBook into `<folder>/handbook`, where the app looks
//! for it beside itself. The pages of another language stand in `docs/handbook/<code>` with a `SUMMARY.md` of their own, as the
//! English ones in `src`, and go to `handbook/<code>`. mdBook empties the folder it writes to.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The faces of the app, from the checkout of craft-fonts that `CRAFT_FONTS_DIR` names.
const FACES: [&str; 2] = ["SourceSans3-Regular.ttf", "SourceSans3-Semibold.ttf"];

pub fn build(root: &Path, args: &[&str]) -> Result<(), String> {
    let [folder] = args else { return Err("usage: cargo handbook <folder>: the folder the app is in".to_owned()) };
    let out = std::path::absolute(folder).map_err(|e| format!("{folder}: {e}"))?.join("handbook");
    let book = root.join("docs/handbook");
    // English first: mdBook empties the folder that holds the others.
    write(&book, "src", "en", &out)?;
    for code in languages(&book)? {
        write(&book, &code, &code, &out.join(&code))?;
    }
    println!("handbook: {}", out.display());
    Ok(())
}

/// The languages besides English that have pages, by code.
fn languages(book: &Path) -> Result<Vec<String>, String> {
    let fail = |e: std::io::Error| format!("{}: {e}", book.display());
    let mut codes = Vec::new();
    for entry in std::fs::read_dir(book).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "src" && entry.path().join("SUMMARY.md").is_file() {
            codes.push(name);
        }
    }
    codes.sort();
    Ok(codes)
}

/// Builds the pages in the folder `source` of the book. mdBook turns the pages round by the language.
fn write(book: &Path, source: &str, language: &str, out: &Path) -> Result<(), String> {
    let mut mdbook = Command::new("mdbook");
    mdbook.arg("build").arg(book).arg("--dest-dir").arg(out).env("MDBOOK_BOOK__SRC", source).env("MDBOOK_BOOK__LANGUAGE", language);
    match mdbook.status() {
        Ok(status) if status.success() => {}
        Ok(status) => return Err(format!("mdbook: {status}")),
        Err(e) => return Err(format!("mdbook did not start ({e}): install it with `cargo install mdbook`")),
    }
    match std::env::var_os("CRAFT_FONTS_DIR") {
        Some(fonts) => {
            for face in FACES {
                let from = Path::new(&fonts).join("fonts/source-sans-3").join(face);
                std::fs::copy(&from, out.join("fonts").join(face)).map_err(|e| format!("{}: {e}", from.display()))?;
            }
        }
        None => println!("handbook: without CRAFT_FONTS_DIR the pages are in the browser's own face"),
    }
    let licenses = out.join("LICENSES.txt");
    std::fs::copy(book.join("LICENSES.txt"), &licenses).map_err(|e| format!("{}: {e}", licenses.display()))?;
    list_headings(&book.join(source), out)
}

/// The pages in the order of the contents.
fn contents(source: &Path) -> Result<Vec<String>, String> {
    let path = source.join("SUMMARY.md");
    let summary = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(summary.lines().filter_map(|line| Some(line.split_once("](")?.1.split_once(".md)")?.0.to_owned())).collect())
}

/// `headings.txt`, which the search of the menu Help reads: a line for each page with its name, title and headings.
fn list_headings(source: &Path, out: &Path) -> Result<(), String> {
    let mut list = String::new();
    for page in contents(source)? {
        let path = source.join(format!("{page}.md"));
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        list.push_str(&page);
        for line in text.lines() {
            if let Some(heading) = line.strip_prefix("# ").or_else(|| line.strip_prefix("## ")) {
                list.push('\t');
                list.push_str(heading.split(" {#").next().unwrap_or(heading).trim());
            }
        }
        list.push('\n');
    }
    let path = out.join("headings.txt");
    std::fs::write(&path, list).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every page that `pages.toml` names is in the contents and has its file, and every number in it is one of the list's.
pub(crate) fn check(root: &Path, numbers: &BTreeSet<String>) -> Result<usize, Vec<String>> {
    let book = root.join("docs/handbook");
    let fail = |e: String| vec![e];
    let pages: BTreeSet<String> = contents(&book.join("src")).map_err(fail)?.into_iter().collect();
    let path = book.join("pages.toml");
    let table: toml::Table = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| text.parse().map_err(|e| format!("{e}")))
        .map_err(|e| vec![format!("{}: {e}", path.display())])?;
    let mut wrong = Vec::new();
    for (id, page) in &table {
        let page = page.as_str().unwrap_or_default();
        if !pages.contains(page) || !book.join("src").join(format!("{page}.md")).is_file() {
            wrong.push(format!("docs/handbook/pages.toml: {id} names the page `{page}`, which the handbook has not"));
        }
        if id.starts_with(|first: char| first.is_ascii_digit()) && !numbers.contains(id) {
            wrong.push(format!("docs/handbook/pages.toml: {id} is no number of the feature list"));
        }
    }
    if wrong.is_empty() { Ok(table.len()) } else { Err(wrong) }
}
