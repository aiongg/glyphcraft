//! The small layout and `cmap` fonts of fontTools' `Tests/ttLib/tables/tables_test.py` (MIT), read
//! from `corpus/fonttools` at the commit `xtask/corpus.toml` pins: `data/aots/` (built from
//! Adobe's annotated OpenType specification tests, Apache-2.0) and `data/graphite/`. Skipped
//! without the corpus. One test runs the whole set and lists every failure with its font.
//!
//! Each font's tables are dumped against the suite's expected text and compiled from it; the font
//! goes through `glyphs reorder` and back, through a subset that keeps everything, and through the
//! listings. Accepted differences:
//!
//! - The suite decodes the Graphite tables (`Silf`, `Glat`, `Feat`, `Sill`), which are dumped as hex
//!   here and must come back byte for byte.
//! - The character names after `cmap` mappings are not written: none are bundled (row `dump`,
//!   `--unicode-data`).
//!
//! Some fonts name glyphs past their glyph count, written `glyphNNNNN`; their own glyphs are all
//! called `gN`. A subset leaves out what needs such a glyph, as the reference's does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use read_fonts::tables::cmap::{Cmap, CmapSubtable};
use read_fonts::{FontData, FontRead};

use super::{DumpOptions, ImportOptions, dump, import};
use crate::fea_write::{DecompileOptions, decompile};
use crate::layout_rules::{Rules, layout_rules};
use crate::normalize::{NormalizeOptions, normalize};
use crate::reorder::{ReorderOptions, glyph_names, reorder_glyphs};
use crate::sfnt::{SfntFont, Tag, read, tag_str};
use crate::subset::{SubsetOptions, subset};
use crate::text::{ViewOptions, view};
use crate::ttx::core::cmap::wide_mappings;

/// Fonts and expected dumps in `data/aots`.
const FONTS: usize = 206;
const DUMPS: usize = 363;

const LAYOUT: [Tag; 3] = [*b"GDEF", *b"GSUB", *b"GPOS"];
const GRAPHITE: [Tag; 4] = [*b"Silf", *b"Glat", *b"Feat", *b"Sill"];

/// The table views of `dump` and the tables they list.
const VIEWS: [(&[u8; 4], &[&str]); 11] = [
    (b"cmap", &["raw", "hex-gid", "dec-gid", "hex-name", "dec-name", "summary"]),
    (b"hmtx", &["raw", "advances", "advances-lsb"]),
    (b"name", &["raw", "lines", "described"]),
    (b"GSUB", &["raw", "names", "features"]),
    (b"GPOS", &["features", "pairs"]),
    (b"CFF ", &["raw"]),
    (b"head", &["raw"]),
    (b"hhea", &["raw"]),
    (b"maxp", &["raw"]),
    (b"post", &["raw"]),
    (b"OS/2", &["raw"]),
];

fn data_dir() -> Option<PathBuf> {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = corpus.join("fonttools/Tests/ttLib/tables/data");
    if dir.join("aots").is_dir() {
        return Some(dir);
    }
    eprintln!("skipped: no fontTools tests at {}", dir.display());
    None
}

/// The failures of one run, each named by its font.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    /// Runs one check; an error or a panic is a failure of this font, and the run goes on.
    fn check(&mut self, font: &str, what: &str, run: impl FnOnce() -> Result<(), String>) {
        match catch_unwind(AssertUnwindSafe(run)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => self.0.push(format!("{font}: {what}: {e}")),
            Err(_) => self.0.push(format!("{font}: {what}: panicked")),
        }
    }
}

fn text<T>(result: crate::Result<T>) -> Result<T, String> {
    result.map_err(|e| e.to_string())
}

/// The first line that differs.
fn same(got: &[String], want: &[String]) -> Result<(), String> {
    if got == want {
        return Ok(());
    }
    let at = got.iter().zip(want).position(|(g, w)| g != w).unwrap_or_else(|| got.len().min(want.len()));
    let line = |l: &[String]| l.get(at).map_or("<end>", |s| s.trim()).to_string();
    Err(format!("line {}: got `{}`, expected `{}` ({} and {} lines)", at + 1, line(got), line(want), got.len(), want.len()))
}

/// The table lines of a TTX text: without the XML declaration, the root and blank lines.
fn body(ttx: &str) -> Vec<String> {
    ttx.lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty() && !l.starts_with("<?xml") && !l.starts_with("<ttFont") && *l != "</ttFont>")
        .map(str::to_string)
        .collect()
}

fn dumped(font: &SfntFont, tag: Tag) -> Result<Vec<String>, String> {
    let options = DumpOptions { tables: vec![tag], strict: true, ..DumpOptions::default() };
    Ok(body(&text(dump(font, &options))?))
}

/// The value of `attribute` cut out of the line.
fn without(line: &str, attribute: &str) -> String {
    let start = format!(" {attribute}=\"");
    if let Some((head, tail)) = line.split_once(&start)
        && let Some((_, tail)) = tail.split_once('"')
    {
        return format!("{head}{tail}");
    }
    line.to_string()
}

/// A dump without the storage format of coverage and class definition tables, which a rewrite may
/// choose again.
fn stored_alike(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|l| {
            let start = l.trim_start();
            if start.starts_with("<Coverage") || start.starts_with("<ClassDef ") || start.contains("ClassDef Format") {
                without(&l, "Format")
            } else {
                l
            }
        })
        .collect()
}

/// A layout table's dump in no particular order: its lines sorted, without record indexes and
/// comments. Another glyph order sorts coverage and its parallel arrays differently, and names
/// the same glyphs.
fn unordered(font: &SfntFont, tag: Tag) -> Result<Vec<String>, String> {
    let mut lines: Vec<String> =
        stored_alike(dumped(font, tag)?).iter().filter(|l| !l.trim_start().starts_with("<!--")).map(|l| without(l, "index")).collect();
    lines.sort_unstable();
    Ok(lines)
}

/// One `cmap` subtable: (code, variation selector or 0) to glyph name.
struct Mappings {
    platform: u16,
    encoding: u16,
    format: u16,
    map: BTreeMap<(u32, u32), String>,
}

fn mappings(font: &SfntFont) -> Result<Vec<Mappings>, String> {
    let Some(bytes) = font.get(*b"cmap") else { return Ok(Vec::new()) };
    let names = text(glyph_names(font))?;
    let name = |g: u32| names.get(g as usize).cloned().unwrap_or_else(|| format!("glyph{g:05}"));
    let cmap = Cmap::read(FontData::new(bytes)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for record in cmap.encoding_records() {
        let at = record.subtable_offset().to_u32() as usize;
        let sub = record.subtable(cmap.offset_data()).map_err(|e| e.to_string())?;
        let mut map = BTreeMap::new();
        match &sub {
            CmapSubtable::Format0(_) => {
                for (code, gid) in bytes.iter().skip(at + 6).take(256).enumerate().filter(|(_, g)| **g != 0) {
                    map.insert((code as u32, 0), name(u32::from(*gid)));
                }
            }
            CmapSubtable::Format2(_) | CmapSubtable::Format8(_) => {
                for (code, gid) in text(wide_mappings(bytes.get(at..).unwrap_or_default()))? {
                    map.insert((code, 0), name(gid));
                }
            }
            CmapSubtable::Format14(t) => {
                for selector in t.var_selector() {
                    let vs = selector.var_selector().to_u32();
                    if let Some(Ok(default)) = selector.default_uvs(t.offset_data()) {
                        for range in default.ranges() {
                            let start = range.start_unicode_value().to_u32();
                            for code in start..=start + u32::from(range.additional_count()) {
                                map.insert((code, vs), "<default>".to_string());
                            }
                        }
                    }
                    if let Some(Ok(listed)) = selector.non_default_uvs(t.offset_data()) {
                        for m in listed.uvs_mapping() {
                            map.insert((m.unicode_value().to_u32(), vs), name(u32::from(m.glyph_id())));
                        }
                    }
                }
            }
            _ => {
                // U+FFFF ends a format 4 subtable and is no character.
                let end = if sub.format() == 4 { 0xFFFF } else { u32::MAX };
                for (code, gid) in sub.iter().filter(|(c, g)| *c != end && g.to_u32() != 0) {
                    map.insert((code, 0), name(gid.to_u32()));
                }
            }
        }
        out.push(Mappings { platform: record.platform_id() as u16, encoding: record.encoding_id(), format: sub.format(), map });
    }
    Ok(out)
}

/// The expected dump of `tag` is what the font dumps, and what the table compiled from it dumps.
fn expected_dump(report: &mut Report, name: &str, font: &SfntFont, tag: Tag, expected: &str) {
    let mut want = body(expected);
    if tag == *b"cmap" {
        for line in want.iter_mut().filter(|l| l.trim_start().starts_with("<map ")) {
            if let Some((mapping, _)) = line.split_once("<!--") {
                *line = mapping.to_string();
            }
        }
    }
    let what = tag_str(tag);
    report.check(name, &format!("dump {what}"), || same(&dumped(font, tag)?, &want));
    report.check(name, &format!("compile {what}"), || {
        let mut base = font.clone();
        // The table comes from the text alone. `CFF ` and `maxp` stay: they give the glyph order.
        if tag != *b"CFF " && tag != *b"maxp" {
            base.remove(tag);
        }
        // Compiling `OS/2` takes the first and last character from the font's `cmap`; the suite
        // compiles it alone.
        if tag == *b"OS/2" {
            base.remove(*b"cmap");
        }
        let options = ImportOptions { keep_bounds: true, ..ImportOptions::default() };
        let compiled = text(import(base, expected, &options))?;
        same(&dumped(&compiled, tag)?, &want)
    });
}

/// The glyphs in reverse order and back: the same rules and mappings both times.
fn reordered(report: &mut Report, name: &str, font: &SfntFont) {
    report.check(name, "reorder", || {
        let names = text(glyph_names(font))?;
        let backwards: Vec<String> = names.iter().rev().cloned().collect();
        let reversed = text(reorder_glyphs(font.clone(), &ReorderOptions { order: backwards }))?;
        if names.len() > 2 && text(glyph_names(&reversed))? == names {
            return Err("the glyph order did not change".to_string());
        }
        if text(layout_rules(&reversed, true, true))? != text(layout_rules(font, true, true))? {
            return Err("reversed: the substitution or positioning rules differ".to_string());
        }
        for tag in LAYOUT.into_iter().filter(|t| font.get(*t).is_some()) {
            same(&unordered(&reversed, tag)?, &unordered(font, tag)?).map_err(|e| format!("reversed {}, lines sorted: {e}", tag_str(tag)))?;
        }
        let want = mappings(font)?;
        let got = mappings(&reversed)?;
        if got.len() != want.len() || got.iter().zip(&want).any(|(g, w)| g.map != w.map) {
            return Err("reversed: the cmap mappings differ".to_string());
        }
        let back = text(reorder_glyphs(reversed, &ReorderOptions { order: names }))?;
        for tag in LAYOUT.into_iter().filter(|t| font.get(*t).is_some()) {
            same(&stored_alike(dumped(&back, tag)?), &stored_alike(dumped(font, tag)?)).map_err(|e| format!("back again, {}: {e}", tag_str(tag)))?;
        }
        let got = mappings(&back)?;
        if got.len() != want.len() || got.iter().zip(&want).any(|(g, w)| g.map != w.map) {
            return Err("back again: the cmap mappings differ".to_string());
        }
        Ok(())
    });
}

/// Whether a rule names a glyph past the glyph count.
fn names_missing_glyph(rule: &str) -> bool {
    rule.split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter_map(|word| word.strip_prefix("glyph"))
        .any(|number| number.trim_start_matches('.').parse::<u32>().is_ok())
}

/// The rules between glyphs the font has.
fn between_own_glyphs(mut rules: Rules) -> Rules {
    rules.values_mut().for_each(|set| set.retain(|rule| !names_missing_glyph(rule)));
    rules.retain(|_, set| !set.is_empty());
    rules
}

/// Feature code with the body of each lookup in place of its name, and without the lookups no
/// feature reaches: a subset drops those and so numbers the others again.
fn reached_rules(code: &str) -> Vec<String> {
    fn written_out(line: &str, lookups: &HashMap<&str, String>) -> String {
        let (mut out, mut rest) = (String::new(), line);
        while let Some((before, after)) = rest.split_once("lookup ") {
            let end = after.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(after.len());
            let (name, tail) = after.split_at(end);
            out += before;
            match lookups.get(name) {
                Some(body) => out += &format!("{{ {body} }}"),
                None => out += &format!("lookup {name}"),
            }
            rest = tail;
        }
        out + rest
    }
    // A lookup is written before those that call it.
    let mut lookups: HashMap<&str, String> = HashMap::new();
    let mut out = Vec::new();
    let mut lines = code.lines().filter(|l| !l.is_empty());
    while let Some(line) = lines.next() {
        if let Some(name) = line.strip_prefix("lookup ").and_then(|l| l.strip_suffix(" {")) {
            let end = format!("}} {name};");
            let body: Vec<String> = lines.by_ref().take_while(|l| *l != end).map(|l| written_out(l.trim(), &lookups)).collect();
            lookups.insert(name, body.join(" "));
        } else {
            out.push(written_out(line, &lookups));
        }
    }
    out
}

/// A subset that keeps everything keeps every rule and every character.
fn subsetted(report: &mut Report, name: &str, font: &SfntFont) {
    report.check(name, "subset", || {
        let options = SubsetOptions {
            all_glyphs: true,
            all_unicodes: true,
            layout_features: Some(vec!["*".to_string()]),
            notdef_outline: true,
            glyph_names: true,
            legacy_cmap: true,
            symbol_cmap: true,
            ..SubsetOptions::default()
        };
        let kept = text(subset(font, &options))?.font;
        let (got, want) = (text(layout_rules(&kept, true, true))?, text(layout_rules(font, true, true))?);
        if got.substitutions != between_own_glyphs(want.substitutions) || got.positioning != between_own_glyphs(want.positioning) {
            return Err("the substitution or positioning rules differ".to_string());
        }
        // Feature code names the glyphs of contextual rules too, and no class numbers.
        let code = |f: &SfntFont| text(decompile(f, &DecompileOptions::default()));
        let (kept_code, all_code) = (code(&kept)?, code(font)?);
        if all_code.lines().any(names_missing_glyph) {
            if let Some(line) = kept_code.lines().find(|l| names_missing_glyph(l)) {
                return Err(format!("feature code: `{line}` names a glyph the font does not have"));
            }
        } else {
            if got.skipped != want.skipped {
                return Err(format!("{} contextual lookups, not {}", got.skipped, want.skipped));
            }
            same(&reached_rules(&kept_code), &reached_rules(&all_code)).map_err(|e| format!("feature code: {e}"))?;
        }
        let got = mappings(&kept)?;
        let own: BTreeSet<String> = text(glyph_names(font))?.into_iter().chain(["<default>".to_string()]).collect();
        let mut wanted = mappings(font)?;
        wanted.iter_mut().for_each(|w| w.map.retain(|_, glyph| own.contains(&*glyph)));
        // As the reference, the subsetter drops format 0, and a format 12 subtable that repeats
        // its BMP sibling.
        for w in wanted.iter().filter(|w| w.format != 0 && !w.map.is_empty()) {
            let own = got.iter().find(|g| (g.platform, g.encoding) == (w.platform, w.encoding));
            let found = match own {
                Some(g) => g.map == w.map,
                None => got.iter().any(|g| g.platform == w.platform && g.map == w.map),
            };
            if !found {
                return Err(format!(
                    "cmap ({}, {}) format {}: {} mappings, the subset has {:?}",
                    w.platform,
                    w.encoding,
                    w.format,
                    w.map.len(),
                    own.map(|g| g.map.len())
                ));
            }
        }
        Ok(())
    });
}

/// `dump --normalize`, the table views and `features decompile` finish.
fn listed(report: &mut Report, name: &str, font: &SfntFont) {
    report.check(name, "dump --normalize", || text(view(font, &ViewOptions { normalize: true, ..ViewOptions::default() })).map(drop));
    report.check(name, "normalized layout", || text(normalize(font, &NormalizeOptions::default())).map(drop));
    report.check(name, "features decompile", || text(decompile(font, &DecompileOptions::default())).map(drop));
    for (tag, views) in VIEWS {
        if font.get(*tag).is_none() {
            continue;
        }
        for wanted in views {
            // spot stops with an error on these formats, and so does the raw listing.
            let unlisted = *tag == *b"cmap" && *wanted == "raw" && mappings(font).is_ok_and(|m| m.iter().any(|s| matches!(s.format, 8 | 10 | 13)));
            if unlisted {
                continue;
            }
            report.check(name, &format!("dump {} {wanted}", tag_str(*tag)), || {
                let options = ViewOptions { view: wanted.to_string(), tables: vec![*tag], ..ViewOptions::default() };
                text(view(font, &options)).map(drop)
            });
        }
    }
}

fn open(path: &Path) -> Result<SfntFont, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    text(read(&bytes, 0))
}

/// The file names of `dir`.
fn files(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect()
}

/// The tag of an expected dump's file name, `font.ttx.<element>`.
fn tag_of(element: &str) -> Option<Tag> {
    match element {
        "CFF" => Some(*b"CFF "),
        "OS_2" => Some(*b"OS/2"),
        _ => element.as_bytes().try_into().ok(),
    }
}

#[test]
fn the_aots_and_graphite_fonts_dump_compile_reorder_subset_and_list() {
    let Some(data) = data_dir() else { return };
    let mut report = Report::default();

    let aots = data.join("aots");
    let names = files(&aots);
    let (mut fonts, mut dumps) = (0, 0);
    for file in names.iter().filter(|n| n.ends_with(".otf")) {
        fonts += 1;
        let font = match open(&aots.join(file)) {
            Ok(font) => font,
            Err(e) => {
                report.0.push(format!("{file}: read: {e}"));
                continue;
            }
        };
        let prefix = format!("{}.ttx.", file.trim_end_matches(".otf"));
        for expected in &names {
            let Some(tag) = expected.strip_prefix(&prefix).and_then(tag_of) else { continue };
            dumps += 1;
            let ttx = std::fs::read_to_string(aots.join(expected)).unwrap();
            expected_dump(&mut report, file, &font, tag, &ttx);
        }
        reordered(&mut report, file, &font);
        subsetted(&mut report, file, &font);
        listed(&mut report, file, &font);
    }
    if (fonts, dumps) != (FONTS, DUMPS) {
        report.0.push(format!("data/aots: {fonts} fonts and {dumps} expected dumps, not {FONTS} and {DUMPS}"));
    }

    let file = "graphite_tests.ttf";
    match open(&data.join("graphite").join(file)) {
        Err(e) => report.0.push(format!("{file}: read: {e}")),
        Ok(font) => {
            for tag in GRAPHITE {
                report.check(file, &format!("hex {}", tag_str(tag)), || {
                    let options = DumpOptions { tables: vec![tag], ..DumpOptions::default() };
                    let ttx = text(dump(&font, &options))?;
                    if !ttx.contains("raw=\"True\"") {
                        return Err("not dumped as hex".to_string());
                    }
                    let mut base = font.clone();
                    base.remove(tag);
                    let compiled = text(import(base, &ttx, &ImportOptions::default()))?;
                    if compiled.get(tag) != font.get(tag) {
                        return Err("the bytes differ".to_string());
                    }
                    Ok(())
                });
            }
            // `glyphs reorder` refuses Graphite tables and the subsetter drops them, as the
            // reference's does.
            listed(&mut report, file, &font);
        }
    }

    assert!(report.0.is_empty(), "{} failures:\n{}", report.0.len(), report.0.join("\n"));
}
