//! The work on the pages of Trace Pages, in every way a font keeps it, through what a person does with such a font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine_base::kept_pages;
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_model::{PageOf, ScanPage};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

use crate::traced::{files_below, run};

/// The scans, with the page that is used of each. `a` and `b` lie on the first one, `c` on the third. The second was read together with
/// the first and has no letter.
const SCANS: [(&str, u32); 3] = [("one.png", 1), ("two.pdf", 2), ("three.png", 1)];
/// A number of each page that is found in the text of every format.
const MARKS: [f64; 3] = [0.4321, 0.5432, 0.6543];

fn empty(name: &str) -> PathBuf {
    let dir = temp_dir("traced-sequences").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_all(from: &Path, to: &Path) {
    for (file, bytes) in files_below(from) {
        let file = to.join(file.strip_prefix(from).unwrap());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
}

/// A block of ink on paper of this grey.
fn picture(paper: u8) -> Vec<u8> {
    let inked = |x: u32, y: u32| (20..60).contains(&x) && (15..45).contains(&y);
    let pixels = (0..60).flat_map(|y| (0..80).map(move |x| (x, y)));
    let pixels = pixels.flat_map(|(x, y)| if inked(x, y) { [20, 20, 20, 255] } else { [paper, paper, paper, 255] }).collect();
    to_png(&Rgba8 { width: 80, height: 60, pixels }).unwrap()
}

/// A PDF of two pages.
fn book() -> Vec<u8> {
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 60] /Contents 5 0 R >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        page,
        page,
        "<< /Length 17 >>\nstream\n20 15 40 30 re f \nendstream",
    ];
    let mut out = b"%PDF-1.5\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (n, body) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", n + 1).as_bytes());
    }
    let at = out.len();
    out.extend_from_slice(format!("{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn write_scans(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for ((name, _), bytes) in SCANS.iter().zip([picture(230), book(), picture(210)]) {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
}

fn work(page: usize) -> Value {
    json!({
        "kind": "print", "script": "latin", "threshold": MARKS[page],
        "lines": [{"x": 0.5, "y": 0.7, "typed": format!("page {page}")}],
        "changes": [{"x": 0.3, "y": 0.2, "change": "leaveOut"}],
        "letters": [{"name": "a", "average": false, "examples": [{"x": 0.5, "y": 0.5}]}],
        "outlines": {"all": {"offset": 2.0}},
    })
}

/// The parameters that add `letters`, each with its place in `pages`, from these of the [`SCANS`] in `dir`.
fn adding(dir: &Path, letters: &[(&str, usize)], pages: &[usize]) -> Value {
    let drawing = |(name, page): &(&str, usize)| {
        json!({
            "name": name, "outline": "M-100 0 L100 0 L100 150 L-100 150 Z",
            "scan": {"page": page, "position": [-200, -75], "scale": 5, "pivot": [0, 75], "mask": "M-110 -10 L110 -10 L110 160 L-110 160 Z"},
        })
    };
    let page = |at: &usize| {
        let (name, page) = SCANS[*at];
        json!({"file": dir.join(name), "page": page, "work": work(*at), "adjustments": [{"kind": "straighten", "angle": 1.0 + *at as f64}]})
    };
    json!({"drawings": letters.iter().map(drawing).collect::<Vec<_>>(), "pages": pages.iter().map(page).collect::<Vec<_>>()})
}

/// A font with the three pages, saved as `path`.
fn made(scans: &Path, path: &Path, folder: bool) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addTraced", adding(scans, &[("a", 0), ("b", 0)], &[0, 1]));
    run(&mut s, "glyph.addTraced", adding(scans, &[("c", 0)], &[2]));
    let format = if folder { json!("glyphcraftfolder") } else { Value::Null };
    run(&mut s, "file.saveAs", json!({"path": path, "format": format}));
    s
}

fn open(path: &Path) -> (Session, Value) {
    let mut s = Session::new();
    let reply = run(&mut s, "file.open", json!({"path": path}));
    (s, reply)
}

/// The font keeps the work of these pages and of no other, once each, and finds the scan of each. No page has two records with the same
/// adjustments.
fn check(s: &Session, want: &[usize], why: &str) {
    let font = s.font().unwrap();
    let mut found = kept_pages::all(font);
    found.sort_by(|(a, _), (b, _)| a.work.threshold.partial_cmp(&b.work.threshold).unwrap());
    let works: Vec<Value> = found.iter().map(|(page, _)| serde_json::to_value(&*page.work).unwrap()).collect();
    assert_eq!(works, want.iter().map(|page| work(*page)).collect::<Vec<_>>(), "{why}");
    let scans = [picture(230), book(), picture(210)];
    for ((page, glyphs), at) in found.iter().zip(want) {
        let read = s.assets().read(&page.file).unwrap_or_else(|e| panic!("{why}: {}: {e}", page.file));
        assert!(read[..] == scans[*at][..], "{why}: {} is another file", page.file);
        assert_eq!((page.page, glyphs.is_empty()), (SCANS[*at].1, *at == 1), "{why}: {} {glyphs:?}", page.file);
    }
    for (at, (page, of)) in font.scans.iter().zip(font.scanned()).enumerate() {
        let again = |(other, there): (&ScanPage, Option<PageOf>)| {
            there == of && other.file.is_some() == page.file.is_some() && other.adjustments == page.adjustments
        };
        assert!(!font.scans.iter().zip(font.scanned()).skip(at + 1).any(again), "{why}: two records of {of:?}: {:?}", font.scans);
    }
    assert_eq!(font.pages_at_rest().filter(|page| page.work.is_some()).count(), usize::from(want.contains(&1)), "{why}");
}

/// [`check`] now, after saving and opening, and after another save, which writes the same files.
fn check_saved(mut s: Session, dir: &Path, path: &Path, want: &[usize], why: &str) {
    check(&s, want, why);
    run(&mut s, "file.save", json!({}));
    check(&s, want, &format!("{why}, saved"));
    let (mut s, _) = open(path);
    check(&s, want, &format!("{why}, opened"));
    assert!(!s.active().unwrap().modified(), "{why}: opening changes nothing");
    let files = files_below(dir);
    run(&mut s, "file.save", json!({"force": true}));
    let (again, _) = open(path);
    check(&again, want, &format!("{why}, saved and opened twice"));
    let now = files_below(dir);
    let other: Vec<_> = now.iter().filter(|(file, bytes)| files.get(*file) != Some(*bytes)).map(|(file, _)| file).collect();
    assert!(other.is_empty() && now.len() == files.len(), "{why}: a save without a change writes other files: {other:?}");
}

/// Puts `to` in the place of `from` in the one file below `dir` that has it.
fn rewrite(dir: &Path, from: &str, to: &str) -> PathBuf {
    let has = files_below(dir).into_iter().filter_map(|(file, bytes)| Some((file, String::from_utf8(bytes).ok()?)));
    let all: Vec<_> = has.filter(|(_, text)| text.contains(from)).collect();
    let [(file, text)] = all.as_slice() else { panic!("{from} stands in {:?}", all.iter().map(|one| &one.0).collect::<Vec<_>>()) };
    std::fs::write(file, text.replace(from, to)).unwrap();
    file.clone()
}

/// The ways a font keeps its pages.
const WAYS: [(&str, &str); 5] =
    [("folder", "Font.glyphcraft"), ("held", "Font.glyphcraft"), ("linked", "Font.glyphcraft"), ("glyphs", "Font.glyphs"), ("ufo", "Font.ufo")];

type Step = fn(&str, &Path, &Path);

fn nothing(way: &str, dir: &Path, path: &Path) {
    let (s, reply) = open(path);
    assert!(reply["warnings"].as_array().is_none_or(Vec::is_empty), "{way}: {reply}");
    assert!(!s.active().unwrap().modified(), "{way}: opening changes nothing");
    check_saved(s, dir, path, &[0, 1, 2], &format!("{way}: nothing done"));
}

/// Into the font or its folder; out of a font that holds them, into the folder of another.
fn copied(way: &str, dir: &Path, path: &Path) {
    let (mut s, _) = open(path);
    let why = format!("{way}: scans copied");
    match way {
        // A save puts the images into it.
        "ufo" => return,
        "held" => {
            let folder = dir.join("out/Folder.glyphcraft");
            std::fs::create_dir_all(dir.join("out")).unwrap();
            run(&mut s, "file.saveAs", json!({"path": folder, "format": "glyphcraftfolder"}));
            std::fs::remove_file(path).unwrap();
            return check_saved(s, dir, &folder, &[0, 1, 2], &why);
        }
        _ => {}
    }
    run(&mut s, "links.copyToFontFolder", json!({}));
    std::fs::remove_dir_all(dir.join("scans")).unwrap();
    check_saved(s, dir, path, &[0, 1, 2], &why);
}

fn relinked(way: &str, dir: &Path, path: &Path) {
    let (mut s, _) = open(path);
    write_scans(&dir.join("moved"));
    for name in ["one.png", "two.pdf"] {
        run(&mut s, "links.relink", json!({"link": name, "to": dir.join("moved").join(name)}));
        let _ = std::fs::remove_file(dir.join("scans").join(name));
    }
    check_saved(s, dir, path, &[0, 1, 2], &format!("{way}: linked anew"));
}

fn deleted_and_back(way: &str, dir: &Path, path: &Path) {
    let (mut s, _) = open(path);
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a"]}));
    check(&s, &[0, 1, 2], &format!("{way}: one of two letters deleted"));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["b"]}));
    check(&s, &[2], &format!("{way}: both letters deleted"));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    check_saved(s, dir, path, &[0, 1, 2], &format!("{way}: deleted, then Undo"));
}

fn deleted(way: &str, dir: &Path, path: &Path) {
    let (mut s, _) = open(path);
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a", "b"]}));
    check_saved(s, dir, path, &[2], &format!("{way}: letters deleted"));
    let (mut s, _) = open(path);
    let links = s.query("links.list", &json!({})).unwrap();
    let names: Vec<&str> = links["links"].as_array().unwrap().iter().filter_map(|link| link["name"].as_str()).collect();
    assert!(names.iter().any(|name| name.ends_with(".png")) && !names.iter().any(|name| ["one.png", "two.pdf"].contains(name)), "{way}: {names:?}");
}

fn damaged(way: &str, dir: &Path, path: &Path) {
    let file = rewrite(dir, &MARKS[0].to_string(), "-5");
    let text = std::fs::read(&file).unwrap();
    let (mut s, reply) = open(path);
    assert!(!reply["warnings"].as_array().unwrap().is_empty(), "{way}: {reply}");
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["b"]}));
    check_saved(s, dir, path, &[1, 2], &format!("{way}: the work of page 1 damaged"));
    assert!(way != "folder" || std::fs::read(&file).unwrap() == text, "a file that cannot be read stays as it is");
}

fn to_another_font_and_back(way: &str, dir: &Path, path: &Path) {
    let (mut s, _) = open(path);
    let text = run(&mut s, "edit.copy", json!({"glyphs": ["a"]}))["json"].clone();
    run(&mut s, "file.new", json!({}));
    let pasted = run(&mut s, "edit.paste", json!({"json": text}))["glyphs"].clone();
    check(&s, &[0], &format!("{way}: in another font"));
    let text = run(&mut s, "edit.copy", json!({"glyphs": pasted}))["json"].clone();
    // That it is open already brings it to the front.
    run(&mut s, "file.open", json!({"path": path}));
    let glyphs = s.font().unwrap().glyphs.len();
    run(&mut s, "edit.paste", json!({"json": text}));
    assert_eq!(s.font().unwrap().glyphs.len(), glyphs + 1, "{way}");
    check_saved(s, dir, path, &[0, 1, 2], &format!("{way}: a letter that came back"));
}

fn changed_by_another_program(way: &str, dir: &Path, path: &Path) {
    let ((mut here, _), (mut there, _)) = (open(path), open(path));
    run(&mut there, "glyph.newGlyph", json!({"name": "zz.new"}));
    run(&mut there, "file.save", json!({}));
    run(&mut here, "file.reviewExternalChanges", json!({"accept": "all"}));
    assert!(here.font().unwrap().glyph("zz.new").is_some(), "{way}");
    check_saved(here, dir, path, &[0, 1, 2], &format!("{way}: a glyph of another program accepted"));
}

/// If this breaks, what somebody typed and corrected on a page is lost, or its scan is not found, after one of these steps in one of the
/// formats.
#[test]
fn the_work_on_every_page_stays_through_all_that_is_done_with_the_font() {
    let steps: [(&str, Step); 8] = [
        ("nothing", nothing),
        ("copied", copied),
        ("relinked", relinked),
        ("deleted-and-back", deleted_and_back),
        ("deleted", deleted),
        ("damaged", damaged),
        ("another-font", to_another_font_and_back),
        ("another-program", changed_by_another_program),
    ];
    std::thread::scope(|scope| {
        for (way, name) in WAYS {
            scope.spawn(move || {
                let root = empty(way);
                // The folder is renamed: paths that are told from the root of the disk lead nowhere.
                let (first, base) = (root.join("first"), root.join("base"));
                write_scans(&first.join("scans"));
                let mut s = made(&first.join("scans"), &first.join(name), way == "folder");
                if way == "held" {
                    run(&mut s, "links.copyToFontFolder", json!({}));
                    run(&mut s, "file.save", json!({}));
                    std::fs::remove_dir_all(first.join("scans")).unwrap();
                }
                drop(s);
                std::fs::rename(&first, &base).unwrap();
                for (step, take) in steps {
                    let dir = root.join(step);
                    copy_all(&base, &dir);
                    take(way, &dir, &dir.join(name));
                }
            });
        }
    });
}

/// Takes the work out of the file of a font that is open elsewhere, and leaves its letters.
fn without_work(path: &Path) {
    if path.extension().is_some_and(|kind| kind == "glyphs") {
        rewrite(path.parent().unwrap(), kept_pages::KEY, "com.example.other");
        return;
    }
    let mut file: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for page in file["font"]["scans"].as_array_mut().unwrap() {
        assert!(page.as_object_mut().unwrap().remove("work").is_some());
    }
    // A file says its format first.
    std::fs::write(path, format!("{{\"format\": \"glyphcraft\", \"version\": {}, \"font\": {}}}", file["version"], file["font"])).unwrap();
}

/// A font with the three pages that is open, and its folder; another program can change its file.
fn shared(test: &str, name: &str) -> (Session, PathBuf, PathBuf) {
    let dir = empty(&format!("{test}-{}", name.replace('.', "-")));
    let path = dir.join(name);
    write_scans(&dir.join("scans"));
    drop(made(&dir.join("scans"), &path, false));
    (open(&path).0, dir, path)
}

/// Types something else on the first two pages.
fn type_on(s: &mut Session, dir: &Path, text: &str) {
    let mut params = adding(&dir.join("scans"), &[("a", 0)], &[0, 1]);
    for page in 0..2 {
        params["pages"][page]["work"]["lines"][0]["typed"] = json!(text);
    }
    run(s, "glyph.addTraced", params);
}

/// What was typed on each page, in the order of the pages, and where the scans are.
fn typed(s: &Session) -> Vec<(String, String)> {
    let mut all: Vec<_> = kept_pages::all(s.font().unwrap()).into_iter().map(|(page, _)| page).collect();
    all.sort_by(|a, b| a.work.threshold.partial_cmp(&b.work.threshold).unwrap());
    all.into_iter().map(|page| (page.work.lines[0].typed.clone().unwrap(), page.file)).collect()
}

const SHARED: [&str; 2] = ["Font.glyphcraft", "Font.glyphs"];

/// If this breaks, accepting the changes of another program deletes what was typed and corrected here because its file has it no longer,
/// has it damaged, or has no letter of that page.
#[test]
fn work_that_the_file_lacks_stays_here() {
    for name in SHARED {
        for what in ["work", "damaged", "letters"] {
            let (mut here, dir, path) = shared(&format!("lacks-{what}"), name);
            match what {
                "work" => without_work(&path),
                "damaged" => _ = rewrite(&dir, &MARKS[0].to_string(), "-5"),
                _ => {
                    let (mut there, _) = open(&path);
                    run(&mut there, "glyph.removeGlyph", json!({"glyphs": ["a", "b"]}));
                    run(&mut there, "file.save", json!({}));
                }
            }
            // All but the letters that were deleted there.
            let changes = run(&mut here, "file.reviewExternalChanges", json!({}));
            let parts: Vec<Value> = changes["parts"].as_array().unwrap().iter().map(|one| json!({"part": one["part"]})).collect();
            run(&mut here, "file.reviewExternalChanges", json!({"accept": parts}));
            check(&here, &[0, 1, 2], &format!("{name}, {what}"));
            run(&mut here, "file.save", json!({"force": true}));
            check(&open(&path).0, &[0, 1, 2], &format!("{name}, {what}, saved"));
        }
    }
}

/// If this breaks, newer work in the file is not taken, lands on the old place of a scan that was linked anew here, or writes over what was
/// typed here without a word.
#[test]
fn newer_work_in_the_file_is_taken() {
    for name in SHARED {
        for linked_anew in [true, false] {
            let (mut here, dir, path) = shared(&format!("newer-{linked_anew}"), name);
            if linked_anew {
                write_scans(&dir.join("moved"));
                for scan in ["one.png", "two.pdf"] {
                    run(&mut here, "links.relink", json!({"link": scan, "to": dir.join("moved").join(scan)}));
                }
            } else {
                type_on(&mut here, &dir, "typed here");
            }
            let (mut there, _) = open(&path);
            type_on(&mut there, &dir, "typed there");
            run(&mut there, "file.save", json!({}));
            let reply = run(&mut here, "file.reviewExternalChanges", json!({"accept": "all"}));
            let now = typed(&here);
            let texts: Vec<&str> = now.iter().map(|(text, _)| text.as_str()).collect();
            assert_eq!(texts, ["typed there", "typed there", "page 2"], "{name} {linked_anew}: {reply}");
            assert!(now[..2].iter().all(|(_, file)| file.contains("moved") == linked_anew), "{name}: {now:?}");
            let told = reply["warnings"].to_string().matches("changed here and in the file").count();
            assert_eq!(told, if linked_anew { 0 } else { 2 }, "{name}: {reply}");
        }
    }
}

/// If this breaks, the work on a page without a letter is gone when the last letter of the pages it was read with is cut and pasted again.
#[test]
fn a_page_at_rest_comes_back_with_a_letter_that_was_cut() {
    for name in SHARED {
        let (mut s, _, _) = shared("cut", name);
        let layer = |s: &Session, glyph: &str| {
            let layers = &s.font().unwrap().glyph(glyph).unwrap().layers;
            layers.iter().find(|layer| layer.info.image.is_some()).unwrap().id.clone()
        };
        let (from, onto) = (layer(&s, "b"), layer(&s, "c"));
        let picture = run(&mut s, "edit.copy", json!({"glyph": "b", "layer": from, "image": true}))["json"].clone();
        let letter = run(&mut s, "edit.copy", json!({"glyphs": ["b"]}))["json"].clone();
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["a", "b"]}));
        check(&s, &[2], &format!("{name}: cut"));
        run(&mut s, "edit.paste", json!({"json": letter}));
        check(&s, &[0, 1, 2], &format!("{name}: pasted"));
        // The picture alone, in the place of that of another page.
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "image.unlock", json!({"glyph": "c", "layer": onto}));
        run(&mut s, "edit.paste", json!({"glyph": "c", "layer": onto, "json": picture}));
        check(&s, &[0, 1], &format!("{name}: the picture pasted"));
    }
}

/// If this breaks, a letter copied from a font that holds its scans comes without its own, or shows another one of that name.
#[test]
fn a_scan_the_font_holds_goes_along_with_a_copied_letter() {
    let (mut s, dir, _) = shared("held-copy", "Font.glyphs");
    // The letters lie on finished pictures: only the records of the pages name the scans.
    run(&mut s, "file.saveAs", json!({"path": dir.join("Single.glyphcraft"), "format": "glyphcraft"}));
    run(&mut s, "links.copyToFontFolder", json!({}));
    std::fs::remove_dir_all(dir.join("scans")).unwrap();
    let text = run(&mut s, "edit.copy", json!({"glyphs": ["a"]}))["json"].clone();

    // The other font holds another scan of the same name.
    run(&mut s, "file.new", json!({}));
    let mut params = adding(&dir, &[("c", 0)], &[2]);
    std::fs::write(dir.join("one.png"), picture(210)).unwrap();
    params["pages"][0]["file"] = json!(dir.join("one.png"));
    run(&mut s, "glyph.addTraced", params);
    run(&mut s, "links.copyToFontFolder", json!({}));
    run(&mut s, "edit.paste", json!({"json": text}));
    check(&s, &[0, 2], "pasted");
    assert!(kept_pages::all(s.font().unwrap()).iter().all(|(page, _)| page.file.starts_with("packed images/")));
}

/// If this breaks, a page whose adjustments were changed here has two records after changes of another program were accepted, and the next
/// adjustment reaches half of its letters.
#[test]
fn a_page_changed_here_alone_has_one_record_after_accepting() {
    let dir = empty("one-record");
    let path = dir.join("Font.glyphcraft");
    write_scans(&dir.join("scans"));
    drop(made(&dir.join("scans"), &path, false));
    let ((mut here, _), (mut there, _)) = (open(&path), open(&path));
    let layers = here.font().unwrap().glyph("a").unwrap().layers.clone();
    let layer = layers.iter().find(|layer| layer.info.image.is_some()).unwrap().id.clone();
    run(&mut here, "image.addAdjustment", json!({"glyph": "a", "layer": layer, "kind": "invert"}));
    let scans = here.font().unwrap().scans.clone();
    run(&mut there, "glyph.newGlyph", json!({"name": "zz.new"}));
    run(&mut there, "file.save", json!({}));
    run(&mut here, "file.reviewExternalChanges", json!({"accept": "all"}));
    assert!(here.font().unwrap().glyph("zz.new").is_some());
    assert_eq!(here.font().unwrap().scans, scans);
}

/// If this breaks, pages that were open together at Add are not opened together the next time, and the averages of their letters are made
/// from some of their examples only.
#[test]
fn two_sets_that_are_open_at_add_become_one() {
    let dir = empty("two-sets");
    write_scans(&dir);
    let mut s = Session::with_document();
    // The second page has no letter, and is not open at the last Add.
    run(&mut s, "glyph.addTraced", adding(&dir, &[("a", 0)], &[0, 1]));
    run(&mut s, "glyph.addTraced", adding(&dir, &[("c", 0)], &[2]));
    let sets = |s: &Session| s.font().unwrap().scans.iter().map(|page| page.set.clone()).collect::<Vec<_>>();
    let before = sets(&s);
    assert_eq!(before.len(), 3);
    assert!(before[0].is_some() && before[0] == before[1] && before[2] != before[0], "{before:?}");
    run(&mut s, "glyph.addTraced", adding(&dir, &[("d", 0)], &[0, 2]));
    let after = sets(&s);
    assert!(after.len() == 3 && after[0].is_some() && after.iter().all(|set| *set == after[0]), "{after:?}");
    check(&s, &[0, 1, 2], "after the last Add");
}
