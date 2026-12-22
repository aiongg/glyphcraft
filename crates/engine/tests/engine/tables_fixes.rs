//! The repair commands for compiled fonts, one fault put into a font compiled in the test for
//! each: `tables.rebuildCmap`, `tables.recompileLayout`, `tables.cleanInstances`,
//! `tables.dropAxis`, `tables.recompileCff`, and the output parameters they share with
//! `tables.edit`, `tables.reorder` and `tables.extract`. Every output is read back with
//! `skrifa`; a refused call writes nothing.
//! (The seac and dotsection cases of `tables.recompileCff` are tested on the crate's own CFF
//! builder, in `glyphcraft_tables::patch::recompile_cff_tests`.)
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_tables::patch::{cff_top_ints, set_cff_top_ints};
use glyphcraft_tables::{SfntFont, TableOrder, WriteOptions};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};
use skrifa::raw::FontRead as _;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-tables-fixes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every file under `dir` with its bytes, by relative path.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().display().to_string(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// A refused call: the message, and the folder `dir` exactly as it was.
fn refused(s: &mut Session, dir: &Path, id: &str, p: Value) -> String {
    let before = tree(dir);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(tree(dir), before, "{id} {p} failed but wrote a file");
    e
}

fn read(path: &Path) -> SfntFont {
    glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap()
}

fn save(path: &Path, font: &SfntFont) {
    std::fs::write(path, glyphcraft_tables::write(font, &WriteOptions { order: TableOrder::Keep }).unwrap()).unwrap();
}

fn table(path: &Path, tag: &[u8; 4]) -> Option<Vec<u8>> {
    read(path).get(*tag).map(<[u8]>::to_vec)
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn u16s(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// A static TrueType font with glyphs A and B, compiled to `dir/<name>`.
fn static_font(dir: &Path, name: &str) -> (Session, PathBuf) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(80.0, 0.0, 500.0, 700.0)}));
    let ttf = dir.join(name);
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    (s, ttf)
}

/// A variable font (weight 400 to 700) compiled to `dir/TestSansVF.ttf`.
fn variable_font(dir: &Path) -> (Session, PathBuf) {
    let source = dir.join("TestSans.glyphs");
    std::fs::write(&source, crate::export::TWO_MASTERS).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": source}));
    run(&mut s, "file.exportVariable", json!({"destination": dir, "timestamp": 0}));
    (s, dir.join("TestSansVF.ttf"))
}

fn glyph_of(bytes: &[u8], c: char) -> Option<u32> {
    skrifa::MetadataProvider::charmap(&skrifa::FontRef::new(bytes).unwrap()).map(c).map(|g| g.to_u32())
}

// ── Fixtures ────────────────────────────────────────────────────────────────────────────────────

/// A `cmap` of format 6 subtables: Unicode (0, 3) maps A, B, C to glyphs 1, 2, 3; Windows (3, 1)
/// maps A and B to glyph 2 (so A conflicts); Macintosh (1, 0) maps D to glyph 4.
fn cmap_with_conflict() -> Vec<u8> {
    let format6 = |first: u16, glyphs: &[u16]| {
        let mut t = u16s(&[6, 10 + 2 * glyphs.len() as u16, 0, first, glyphs.len() as u16]);
        t.extend(u16s(glyphs));
        t
    };
    let mut mac = u16s(&[0, 262, 0]);
    let mut array = vec![0u8; 256];
    array[usize::from(b'D')] = 4;
    mac.extend(array);
    let subtables = [format6(0x41, &[1, 2, 3]), mac, format6(0x41, &[2, 2])];
    let platforms = [(0u16, 3u16), (1, 0), (3, 1)];
    let mut out = u16s(&[0, 3]);
    let mut offset = 4 + 8 * 3u32;
    for ((platform, encoding), sub) in platforms.iter().zip(&subtables) {
        out.extend(u16s(&[*platform, *encoding]));
        out.extend(offset.to_be_bytes());
        offset += sub.len() as u32;
    }
    for sub in subtables {
        out.extend(sub);
    }
    out
}

/// A `GPOS` with three lookups: 0 is contextual positioning (type 7, format 3) calling lookup 2,
/// 1 is the same inside an extension lookup (type 9), 2 is a single positioning of glyph 1.
fn gpos_with_contextual_lookups() -> Vec<u8> {
    let coverage = u16s(&[1, 1, 1]);
    let context = {
        let mut t = u16s(&[3, 1, 1, 12, 0, 2]);
        t.extend(&coverage);
        t
    };
    let lookup = |kind: u16, sub: &[u8]| {
        let mut t = u16s(&[kind, 0, 1, 8]);
        t.extend(sub);
        t
    };
    let extension = {
        let mut t = u16s(&[1, 7]);
        t.extend(8u32.to_be_bytes());
        t.extend(&context);
        t
    };
    let single = {
        let mut t = u16s(&[1, 6, 0]);
        t.extend(&coverage);
        t
    };
    let lookups = [lookup(7, &context), lookup(9, &extension), lookup(1, &single)];
    let mut list = u16s(&[3]);
    let mut offset = 2 + 2 * 3u16;
    for l in &lookups {
        list.extend(u16s(&[offset]));
        offset += l.len() as u16;
    }
    for l in &lookups {
        list.extend(l);
    }
    let mut gpos = u16s(&[1, 0, 10, 12, 14, 0, 0]);
    gpos.extend(list);
    gpos
}

/// The lookup type of each lookup of a `GPOS`, and for an extension lookup the type it wraps.
fn lookup_types(gpos: &[u8]) -> Vec<(u16, Option<u16>)> {
    let list = usize::from(be16(gpos, 8));
    (0..usize::from(be16(gpos, list)))
        .map(|i| {
            let lookup = list + usize::from(be16(gpos, list + 2 + 2 * i));
            let kind = be16(gpos, lookup);
            let wrapped = (kind == 9).then(|| be16(gpos, lookup + usize::from(be16(gpos, lookup + 6)) + 2));
            (kind, wrapped)
        })
        .collect()
}

/// `fvar` of `old` with its instances replaced by `(name ID, weight, PostScript name ID)`.
fn fvar_with_instances(old: &[u8], instances: &[(u16, f64, Option<u16>)]) -> Vec<u8> {
    let (axes_at, axis_count, axis_size) = (usize::from(be16(old, 4)), be16(old, 8), be16(old, 10));
    assert_eq!(axis_count, 1, "the fixture has one axis");
    let size = 4 + 4 * axis_count + 2;
    let mut out = u16s(&[1, 0, 16, 2, axis_count, axis_size, instances.len() as u16, size]);
    out.extend(&old[axes_at..axes_at + usize::from(axis_count * axis_size)]);
    for (name, weight, ps) in instances {
        out.extend(u16s(&[*name, 0]));
        out.extend(((weight * 65536.0) as i32).to_be_bytes());
        out.extend(u16s(&[ps.unwrap_or(0xFFFF)]));
    }
    out
}

/// The instances of an `fvar` as `(name ID, weight, PostScript name ID present)`.
fn instances(fvar: &[u8]) -> Vec<(u16, f64, bool)> {
    let (axes_at, axis_count, axis_size) = (usize::from(be16(fvar, 4)), usize::from(be16(fvar, 8)), usize::from(be16(fvar, 10)));
    let (count, size) = (usize::from(be16(fvar, 12)), usize::from(be16(fvar, 14)));
    (0..count)
        .map(|i| {
            let at = axes_at + axis_count * axis_size + i * size;
            let weight = f64::from(i32::from_be_bytes([fvar[at + 4], fvar[at + 5], fvar[at + 6], fvar[at + 7]])) / 65536.0;
            (be16(fvar, at), weight, size > 4 + 4 * axis_count)
        })
        .collect()
}

/// `fvar` with its only axis pinned: minimum and maximum equal the default.
fn pinned_axis(old: &[u8]) -> Vec<u8> {
    let at = usize::from(be16(old, 4));
    let mut out = old.to_vec();
    let default: [u8; 4] = old[at + 8..at + 12].try_into().unwrap();
    out[at + 4..at + 8].copy_from_slice(&default);
    out[at + 12..at + 16].copy_from_slice(&default);
    out
}

// ── The repairs ─────────────────────────────────────────────────────────────────────────────────

#[test]
fn rebuild_cmap_keeps_platform_3_in_a_conflict_and_leaves_out_other_subtables() {
    let dir = scratch("cmap");
    let (mut s, ttf) = static_font(&dir, "Font.ttf");
    let mut font = read(&ttf);
    font.insert(*b"cmap", cmap_with_conflict());
    save(&ttf, &font);
    let original = std::fs::read(&ttf).unwrap();

    let r = run(&mut s, "tables.rebuildCmap", json!({"font": ttf}));
    assert_eq!(r["output"], json!(dir.join("Font.fixed.ttf")));
    assert_eq!(r["mappings"], 3, "A, B and C: the Macintosh subtable is not part of the union: {r}");
    assert_eq!(r["conflicts"], json!([{"codepoint": 0x41, "kept": 2, "dropped": 1}]));
    assert_eq!(std::fs::read(&ttf).unwrap(), original, "the input is never changed");

    let out = std::fs::read(dir.join("Font.fixed.ttf")).unwrap();
    assert_eq!((glyph_of(&out, 'A'), glyph_of(&out, 'B'), glyph_of(&out, 'C'), glyph_of(&out, 'D')), (Some(2), Some(2), Some(3), None));
    let cmap = read(&dir.join("Font.fixed.ttf")).get(*b"cmap").unwrap().to_vec();
    let platforms: Vec<u16> = (0..usize::from(be16(&cmap, 2))).map(|i| be16(&cmap, 4 + 8 * i)).collect();
    assert_eq!(platforms, [0, 3], "format 4 for (0, 3) and (3, 1), none for the Macintosh subtable");
    assert_eq!(table(&dir.join("Font.fixed.ttf"), b"glyf"), table(&ttf, b"glyf"), "the other tables keep their bytes");

    let again = run(&mut s, "tables.rebuildCmap", json!({"font": dir.join("Font.fixed.ttf"), "output": dir.join("Again.ttf")}));
    assert_eq!((again["mappings"].clone(), again["conflicts"].clone()), (json!(3), json!([])));
    assert_eq!(table(&dir.join("Again.ttf"), b"cmap"), Some(cmap), "a rebuilt cmap is rebuilt to itself");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn recompile_layout_writes_contextual_positioning_as_chained_positioning() {
    let dir = scratch("layout");
    let (mut s, ttf) = static_font(&dir, "Font.ttf");
    let none = run(&mut s, "tables.recompileLayout", json!({"font": ttf, "output": dir.join("None.ttf")}));
    assert_eq!(none["converted"], json!([]), "a font without GPOS has nothing to convert: {none}");
    assert!(table(&dir.join("None.ttf"), b"GPOS").is_none());

    let mut font = read(&ttf);
    font.insert(*b"GPOS", gpos_with_contextual_lookups());
    save(&ttf, &font);
    assert_eq!(lookup_types(&table(&ttf, b"GPOS").unwrap()), [(7, None), (9, Some(7)), (1, None)]);

    let r = run(&mut s, "tables.recompileLayout", json!({"font": ttf}));
    assert_eq!(r["converted"], json!([0, 1]), "{r}");
    let out = dir.join("Font.fixed.ttf");
    let gpos = table(&out, b"GPOS").unwrap();
    assert_eq!(lookup_types(&gpos), [(8, None), (9, Some(8)), (1, None)], "lookup indices stay; the extension wraps type 8 now");
    skrifa::raw::tables::gpos::Gpos::read(skrifa::raw::FontData::new(&gpos)).expect("the GPOS reads back");
    assert_eq!(table(&out, b"glyf"), table(&ttf, b"glyf"));
    let again = run(&mut s, "tables.recompileLayout", json!({"font": out, "output": dir.join("Again.ttf")}));
    assert_eq!(again["converted"], json!([]));
    assert_eq!(table(&dir.join("Again.ttf"), b"GPOS"), Some(gpos));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clean_instances_removes_a_repeat_that_the_new_names_make() {
    let dir = scratch("instances-default");
    let (mut s, vf) = variable_font(&dir);
    let mut font = read(&vf);
    // Two names for the default location: both become the font's own subfamily name.
    let old = font.get(*b"fvar").unwrap().to_vec();
    let default = f64::from(i32::from_be_bytes(old[usize::from(be16(&old, 4)) + 8..][..4].try_into().unwrap())) / 65536.0;
    font.insert(*b"fvar", fvar_with_instances(&old, &[(257, default, None), (258, default, None)]));
    save(&vf, &font);
    let r = run(&mut s, "tables.cleanInstances", json!({"font": vf}));
    assert_eq!(r["removed"], json!(1), "{r}");
    let got = instances(&table(&dir.join("TestSansVF.fixed.ttf"), b"fvar").unwrap());
    assert_eq!(got.len(), 1, "{got:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clean_instances_removes_repeats_sorts_and_names_the_default() {
    let dir = scratch("instances");
    let (mut s, vf) = variable_font(&dir);
    let mut font = read(&vf);
    let fvar = fvar_with_instances(
        font.get(*b"fvar").unwrap(),
        &[(258, 700.0, Some(259)), (257, 400.0, Some(260)), (258, 700.0, Some(259)), (261, 100.0, None)],
    );
    font.insert(*b"fvar", fvar);
    save(&vf, &font);

    let r = run(&mut s, "tables.cleanInstances", json!({"font": vf}));
    assert_eq!((r["removed"].clone(), r["reordered"].clone(), r["droppedPostScriptNames"].clone()), (json!(1), json!(true), json!(true)), "{r}");
    let out = dir.join("TestSansVF.fixed.ttf");
    assert_eq!(r["output"], json!(out));
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(skrifa::MetadataProvider::axes(&skrifa::FontRef::new(&bytes).unwrap()).len(), 1, "the font reads back");
    let got = instances(&table(&out, b"fvar").unwrap());
    assert_eq!(got.iter().map(|i| i.1).collect::<Vec<_>>(), [100.0, 400.0, 700.0], "sorted by weight, the repeat gone");
    assert_eq!(got[0].0, 261);
    assert_eq!(got[2].0, 258);
    assert!([2, 17].contains(&got[1].0), "the default instance is named with ID 17 or 2: {got:?}");
    assert!(got.iter().all(|i| !i.2), "one record lacked a PostScript name, so none keeps one");

    let again = run(&mut s, "tables.cleanInstances", json!({"font": out, "output": dir.join("Again.ttf")}));
    assert_eq!(
        (again["removed"].clone(), again["reordered"].clone(), again["droppedPostScriptNames"].clone()),
        (json!(0), json!(false), json!(false))
    );
    assert_eq!(table(&dir.join("Again.ttf"), b"fvar"), table(&out, b"fvar"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn drop_axis_pins_an_axis_without_a_range_and_refuses_the_others() {
    let dir = scratch("axis");
    let (mut s, vf) = variable_font(&dir);

    let e = refused(&mut s, &dir, "tables.dropAxis", json!({"font": vf, "axis": "wght"}));
    assert!(e.contains("only an axis without a range"), "{e}");
    let e = refused(&mut s, &dir, "tables.dropAxis", json!({"font": vf, "axis": "wdth"}));
    assert!(e.contains("no `wdth` axis"), "{e}");
    refused(&mut s, &dir, "tables.dropAxis", json!({"font": vf, "axis": "weight"}));
    refused(&mut s, &dir, "tables.dropAxis", json!({"font": vf}));
    let (_, plain) = static_font(&dir, "Static.ttf");
    refused(&mut s, &dir, "tables.dropAxis", json!({"font": plain, "axis": "wght"}));

    let mut font = read(&vf);
    let fvar = pinned_axis(font.get(*b"fvar").unwrap());
    font.insert(*b"fvar", fvar);
    save(&vf, &font);
    let r = run(&mut s, "tables.dropAxis", json!({"font": vf, "axis": "wght"}));
    assert_eq!(r["axis"], "wght");
    let out = dir.join("TestSansVF.fixed.ttf");
    assert_eq!(r["output"], json!(out));
    let bytes = std::fs::read(&out).unwrap();
    let f = skrifa::FontRef::new(&bytes).unwrap();
    assert_eq!(skrifa::MetadataProvider::axes(&f).len(), 0, "the only axis leaves a static font");
    assert!(glyph_of(&bytes, 'A').is_some());
    let kept = read(&out);
    assert!(kept.get(*b"fvar").is_none() && kept.get(*b"gvar").is_none(), "no variation tables are left");
    assert!(kept.get(*b"glyf").is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn recompile_cff_removes_obsolete_keys_and_keeps_the_outlines() {
    let dir = scratch("cff");
    let mut s = Session::with_document();
    for (glyph, x) in [("A", 60.0), ("B", 80.0), ("C", 100.0)] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": rect(x, 0.0, 500.0, 700.0)}));
    }
    let otf = dir.join("Font.otf");
    run(&mut s, "file.exportStatic", json!({"outlines": "cff", "destination": otf, "timestamp": 0}));
    let clean = run(&mut s, "tables.recompileCff", json!({"font": otf, "output": dir.join("Clean.otf")}));
    assert_eq!((clean["glyphs"].clone(), clean["seacGlyphs"].clone(), clean["removedKeys"].clone()), (json!(0), json!(0), json!([])), "{clean}");

    let mut font = read(&otf);
    font = set_cff_top_ints(&font, 13, &[4_000_123]).unwrap();
    font = set_cff_top_ints(&font, 14, &[1, 2, 3]).unwrap();
    save(&otf, &font);
    let r = run(&mut s, "tables.recompileCff", json!({"font": otf}));
    let mut keys: Vec<&str> = r["removedKeys"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["UniqueID", "XUID"], "{r}");
    assert_eq!(r["seacGlyphs"], 0);
    assert!(r["bytesBefore"].as_u64().unwrap() > 0 && r["bytesAfter"].as_u64().unwrap() > 0, "{r}");
    let out = dir.join("Font.fixed.otf");
    assert_eq!(r["output"], json!(out));
    let fixed = read(&out);
    assert_eq!((cff_top_ints(&fixed, 13).unwrap(), cff_top_ints(&fixed, 14).unwrap()), (None, None));
    let bytes = std::fs::read(&out).unwrap();
    assert!(glyph_of(&bytes, 'A').is_some() && glyph_of(&bytes, 'C').is_some(), "the font reads back");
    assert_eq!(table(&out, b"glyf"), None);
    assert_eq!(table(&out, b"head").map(|h| h.len()), table(&otf, b"head").map(|h| h.len()));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ── The output parameters ───────────────────────────────────────────────────────────────────────

/// What a command that writes a font does with `output`, `outputDir`, `inPlace`, `noClobber`
/// and a `face` the file does not have, on `input` (a font the command changes).
fn output_parameters(s: &mut Session, dir: &Path, command: &str, input: &Path, extra: Value) {
    let name = input.file_name().unwrap().to_string_lossy().into_owned();
    let (stem, ext) = name.rsplit_once('.').unwrap();
    let with = |more: Value| {
        let mut p = json!({"font": input});
        for (k, v) in extra.as_object().unwrap().iter().chain(more.as_object().unwrap()) {
            p[k] = v.clone();
        }
        p
    };
    let original = std::fs::read(input).unwrap();

    let r = run(s, command, with(json!({})));
    let derived = dir.join(format!("{stem}.fixed.{ext}"));
    assert_eq!(r["output"], json!(derived), "{command}");
    assert_ne!(std::fs::read(&derived).unwrap(), original, "{command}: the fault is fixed in the output");
    assert_eq!(std::fs::read(input).unwrap(), original, "{command}: the input is never changed");

    let e = refused(s, dir, command, with(json!({"noClobber": true})));
    assert!(e.contains("noClobber"), "{command}: {e}");
    let first = std::fs::read(&derived).unwrap();
    let r = run(s, command, with(json!({})));
    assert_eq!(std::fs::read(r["output"].as_str().unwrap()).unwrap(), first, "{command}: without noClobber the output is replaced");

    // outputDir takes the derived name, not the input's.
    let folder = dir.join("made/by/the/command");
    let in_folder = folder.join(format!("{stem}.fixed.{ext}"));
    let r = run(s, command, with(json!({"outputDir": folder})));
    assert_eq!(r["output"], json!(in_folder), "{command}");
    assert_eq!(std::fs::read(&in_folder).unwrap(), first, "{command}");

    let exact = dir.join("Exact.out");
    let r = run(s, command, with(json!({"output": exact})));
    assert_eq!((r["output"].clone(), std::fs::read(&exact).unwrap()), (json!(exact), first.clone()), "{command}");

    for bad in [
        json!({"inPlace": true, "output": dir.join("X.out")}),
        json!({"inPlace": true, "outputDir": dir}),
        json!({"output": dir.join("X.out"), "outputDir": dir}),
    ] {
        refused(s, dir, command, with(bad));
    }
    let e = refused(s, dir, command, with(json!({"output": input})));
    assert!(e.contains("inPlace"), "{command}: {e}");
    let e = refused(s, dir, command, with(json!({"face": 3})));
    assert!(e.contains("holds one font"), "{command}: {e}");

    let r = run(s, command, with(json!({"inPlace": true})));
    assert_eq!(r["output"], json!(input), "{command}");
    assert_eq!(std::fs::read(input).unwrap(), first, "{command}: in place replaces the input with the fixed font");
    let no_temp = std::fs::read_dir(dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with('.'));
    assert!(no_temp, "{command}: no temporary file is left behind");
}

#[test]
fn every_repair_honours_output_output_dir_in_place_and_no_clobber() {
    let dir = scratch("options");
    let cases: [(&str, &str, Value); 5] = [
        ("tables.rebuildCmap", "cmap", json!({})),
        ("tables.recompileLayout", "layout", json!({})),
        ("tables.cleanInstances", "instances", json!({})),
        ("tables.dropAxis", "axis", json!({"axis": "wght"})),
        ("tables.recompileCff", "cff", json!({})),
    ];
    for (command, tag, extra) in cases {
        let sub = dir.join(tag);
        std::fs::create_dir_all(&sub).unwrap();
        let (mut s, input) = match tag {
            "cmap" | "layout" => {
                let (s, ttf) = static_font(&sub, "Font.ttf");
                let mut font = read(&ttf);
                if tag == "cmap" {
                    font.insert(*b"cmap", cmap_with_conflict());
                } else {
                    font.insert(*b"GPOS", gpos_with_contextual_lookups());
                }
                save(&ttf, &font);
                (s, ttf)
            }
            "instances" | "axis" => {
                let (s, vf) = variable_font(&sub);
                let mut font = read(&vf);
                let old = font.get(*b"fvar").unwrap().to_vec();
                let fvar = if tag == "axis" {
                    pinned_axis(&old)
                } else {
                    fvar_with_instances(&old, &[(258, 700.0, None), (257, 400.0, None), (258, 700.0, None)])
                };
                font.insert(*b"fvar", fvar);
                save(&vf, &font);
                (s, vf)
            }
            _ => {
                let mut s = Session::with_document();
                run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
                let otf = sub.join("Font.otf");
                run(&mut s, "file.exportStatic", json!({"outlines": "cff", "destination": otf, "timestamp": 0}));
                let font = set_cff_top_ints(&read(&otf), 13, &[4_000_123]).unwrap();
                save(&otf, &font);
                (s, otf)
            }
        };
        output_parameters(&mut s, &sub, command, &input, extra);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_or_unreadable_font_is_refused_by_every_repair() {
    let dir = scratch("missing");
    let mut s = Session::new();
    std::fs::write(dir.join("Not.ttf"), b"this is not a font").unwrap();
    for command in ["tables.rebuildCmap", "tables.recompileLayout", "tables.cleanInstances", "tables.recompileCff", "tables.dropAxis"] {
        for font in [dir.join("Missing.ttf"), dir.join("Not.ttf")] {
            refused(&mut s, &dir, command, json!({"font": font, "axis": "wght"}));
        }
        refused(&mut s, &dir, command, json!({}));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

// ── tables.edit, tables.reorder, tables.extract ─────────────────────────────────────────────────

#[test]
fn tables_edit_refuses_what_it_cannot_do_before_writing_anything() {
    let dir = scratch("edit");
    let (mut s, ttf) = static_font(&dir, "Font.ttf");
    let new = dir.join("new.bin");
    std::fs::write(&new, [9, 9, 9]).unwrap();

    let e = refused(&mut s, &dir, "tables.edit", json!({"font": ttf}));
    assert!(e.contains("extract"), "an edit that asks for nothing: {e}");
    refused(&mut s, &dir, "tables.edit", json!({"font": ttf, "add": ["toolong=x"]}));
    refused(&mut s, &dir, "tables.edit", json!({"font": ttf, "add": ["zzzz"]}));
    refused(&mut s, &dir, "tables.edit", json!({"font": ttf, "add": [format!("zzzz={}", dir.join("none.bin").display())]}));
    refused(&mut s, &dir, "tables.edit", json!({"font": ttf, "delete": ["glyf"], "inPlace": true, "output": dir.join("X.ttf")}));

    // noClobber on the output: the extracted file is not written either.
    let first = run(&mut s, "tables.edit", json!({"font": ttf, "add": [format!("zzzz={}", new.display())]}));
    let out = PathBuf::from(first["output"].as_str().unwrap());
    assert_eq!(out, dir.join("Font.edited.ttf"));
    let e = refused(
        &mut s,
        &dir,
        "tables.edit",
        json!({"font": ttf, "add": [format!("zzzz={}", new.display())], "extract": [format!("name={}", dir.join("saved.name").display())], "noClobber": true}),
    );
    assert!(e.contains("noClobber"), "{e}");

    // Extract only: no font is written.
    let before = tree(&dir);
    let r = run(&mut s, "tables.edit", json!({"font": ttf, "extract": [format!("name={}", dir.join("saved.name").display())]}));
    assert_eq!(r["output"], Value::Null, "{r}");
    let after = tree(&dir);
    let new_files: Vec<&str> = after.keys().filter(|k| !before.contains_key(*k)).map(String::as_str).collect();
    assert_eq!(new_files, ["saved.name"]);

    // A table replaced is reported as replaced, not added; in place, with the other tables kept.
    let r = run(&mut s, "tables.edit", json!({"font": out, "add": [format!("zzzz={}", new.display())], "inPlace": true}));
    assert_eq!((r["added"].clone(), r["replaced"].clone()), (json!([]), json!(["zzzz"])), "{r}");
    assert_eq!(table(&out, b"glyf"), table(&ttf, b"glyf"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tables_reorder_lays_the_tables_out_as_asked_or_in_the_recommended_order() {
    let dir = scratch("reorder");
    let (mut s, ttf) = static_font(&dir, "Font.ttf");
    let original = std::fs::read(&ttf).unwrap();

    let r = run(&mut s, "tables.reorder", json!({"font": ttf, "order": "post,name"}));
    let out = dir.join("Font.reordered.ttf");
    assert_eq!(r["output"], json!(out));
    let order: Vec<&str> = r["order"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    assert_eq!(&order[..2], ["post", "name"]);
    let all: Vec<String> = read(&ttf).tags().iter().map(|t| String::from_utf8_lossy(t).trim_end().to_string()).collect();
    let mut sorted: Vec<&str> = order.clone();
    sorted.sort_unstable();
    let mut want: Vec<&str> = all.iter().map(String::as_str).collect();
    want.sort_unstable();
    assert_eq!(sorted, want, "no table is lost or added");
    // head.checkSumAdjustment (bytes 8..12) covers the whole file, so it follows the new order.
    let without_adjustment = |tag: &[u8; 4], bytes: Option<Vec<u8>>| {
        bytes.map(|mut b| {
            if tag == b"head" {
                b.get_mut(8..12).unwrap().fill(0);
            }
            b
        })
    };
    for tag in &read(&ttf).tags() {
        assert_eq!(
            without_adjustment(tag, table(&out, tag)),
            without_adjustment(tag, table(&ttf, tag)),
            "{} keeps its bytes",
            String::from_utf8_lossy(tag)
        );
    }
    assert!(run(&mut s, "tables.checksum", json!({"font": out}))["ok"].as_bool().unwrap());
    skrifa::FontRef::new(&std::fs::read(&out).unwrap()).expect("the font reads back");

    let r = run(&mut s, "tables.reorder", json!({"font": out, "order": "recommended", "output": dir.join("Rec.ttf")}));
    let recommended: Vec<&str> = r["order"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    assert_ne!(recommended, order);
    assert_eq!(std::fs::read(dir.join("Rec.ttf")).unwrap().len(), original.len(), "same tables, same size");

    let e = refused(
        &mut s,
        &dir,
        "tables.reorder",
        json!({"font": ttf, "order": ["post"], "inPlace": true, "noClobber": true, "output": dir.join("X.ttf")}),
    );
    assert!(e.contains("inPlace"), "{e}");
    refused(&mut s, &dir, "tables.reorder", json!({"font": ttf, "order": ["toolong"]}));
    refused(&mut s, &dir, "tables.reorder", json!({"font": ttf, "output": ttf}));
    run(&mut s, "tables.reorder", json!({"font": ttf, "order": ["post"], "inPlace": true}));
    assert_ne!(std::fs::read(&ttf).unwrap(), original, "in place");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tables_extract_writes_every_table_or_the_named_ones_and_never_the_font_itself() {
    let dir = scratch("extract");
    let (mut s, ttf) = static_font(&dir, "Font.ttf");
    let font = read(&ttf);
    let out = dir.join("tables");

    let r = run(&mut s, "tables.extract", json!({"font": ttf, "tables": "all", "outputDir": out}));
    let files = r["files"].as_array().unwrap();
    assert_eq!(files.len(), font.tags().len(), "{r}");
    assert_eq!(r["warnings"], json!([]));
    for f in files {
        let tag: [u8; 4] = format!("{:<4}", f["tag"].as_str().unwrap()).as_bytes().try_into().unwrap();
        assert_eq!(std::fs::read(f["path"].as_str().unwrap()).unwrap(), font.get(tag).unwrap(), "{f}");
        assert_eq!(f["length"].as_u64().unwrap() as usize, font.get(tag).unwrap().len());
    }
    assert!(out.join("Font.OS_2").exists() && out.join("Font.head").exists());

    let before = tree(&dir);
    let e = refused(&mut s, &dir, "tables.extract", json!({"font": ttf, "tables": ["head", "name"], "outputDir": out, "noClobber": true}));
    assert!(e.contains("noClobber"), "no table is written when one would be clobbered: {e}");
    assert_eq!(tree(&dir), before);
    let e = refused(&mut s, &dir, "tables.extract", json!({"font": ttf, "tables": [format!("head={}", ttf.display())]}));
    assert!(e.contains("font itself"), "{e}");
    let spelled = out.join("..").join("Font.ttf");
    let e = refused(&mut s, &dir, "tables.extract", json!({"font": ttf, "tables": [format!("head={}", spelled.display())]}));
    assert!(e.contains("font itself"), "another spelling of the font's path: {e}");
    refused(&mut s, &dir, "tables.extract", json!({"font": ttf}));
    refused(&mut s, &dir, "tables.extract", json!({"font": ttf, "tables": "toolong"}));
    let r = run(&mut s, "tables.extract", json!({"font": ttf, "tables": ["GPOS"], "outputDir": dir.join("more")}));
    assert_eq!((r["files"].clone(), r["warnings"].as_array().unwrap().len()), (json!([]), 1), "a missing table is a warning");
    std::fs::remove_dir_all(&dir).unwrap();
}
