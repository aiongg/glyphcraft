use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, Snippet};

use super::*;
use crate::fea::layout_summary;

fn add_anchor(f: &mut Font, glyph: &str, name: &str, x: f64, y: f64) {
    f.glyph_mut(glyph).unwrap().layers[0].anchors.push(Anchor::new(name, x, y));
}

/// A font whose anchors the mark writer turns into mark, mkmk and ligature attachment.
fn marked() -> Font {
    let mut f = Font::new("Anchors Back");
    for name in ["f_i", "acutecomb"] {
        f.add_glyph(name, vec![], 600.0).unwrap();
    }
    add_anchor(&mut f, "a", "top", 250.0, 500.0);
    add_anchor(&mut f, "acutecomb", "_top", 0.0, 500.0);
    add_anchor(&mut f, "acutecomb", "top", 0.0, 700.0);
    add_anchor(&mut f, "f_i", "top_1", 150.0, 700.0);
    add_anchor(&mut f, "f_i", "top_2", 450.0, 700.0);
    f
}

/// Each master layer's anchors of `glyph`, sorted by name.
fn anchors_of(d: &Decompiled, glyph: &str) -> Vec<(String, f64, f64)> {
    let g = d.font.glyphs.get(glyph).unwrap_or_else(|| panic!("no glyph {glyph}"));
    let mut out: Vec<(String, f64, f64)> = g.layers[0].anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn summary(bytes: &[u8]) -> crate::fea::LayoutSummary {
    let names: Vec<String> = crate::decompile(bytes, None).unwrap().font.glyphs.iter().map(|g| g.name.clone()).collect();
    layout_summary(bytes, &names, &[]).unwrap()
}

fn all_code(d: &Decompiled) -> String {
    let f = &d.font.features;
    f.classes.iter().chain(&f.prefixes).chain(&f.features).map(|s| format!("{}:\n{}\n", s.name, s.code)).collect()
}

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Default::default() }
}

#[test]
fn mark_attachment_opens_as_anchors_and_compiles_back_to_the_same_positions() {
    let bytes = compile_ttf(&marked(), &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert_eq!(anchors_of(&d, "a"), [("top".to_string(), 250.0, 500.0)]);
    assert_eq!(anchors_of(&d, "acutecomb"), [("_top".to_string(), 0.0, 500.0), ("top".to_string(), 0.0, 700.0)]);
    assert_eq!(anchors_of(&d, "f_i"), [("top_1".to_string(), 150.0, 700.0), ("top_2".to_string(), 450.0, 700.0)]);
    // The lookups the anchors give back are not feature code as well.
    let code = all_code(&d);
    assert!(!code.contains("pos base") && !code.contains("pos mark") && !code.contains("pos ligature") && !code.contains("markClass"), "{code}");
    assert!(!d.warnings.iter().any(|w| w.contains("mark attachment")), "{:?}", d.warnings);
    assert_eq!(d.font.info.params.get(PROPAGATE_ANCHORS), Some(&Value::Bool(false)));

    // Compiled again, the mark writer makes the same lookups from the anchors.
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(summary(&again), summary(&bytes));
}

#[test]
fn a_base_with_two_positions_for_one_class_keeps_that_lookup_as_code() {
    let mut f = Font::new("Two Positions");
    f.add_glyph("acutecomb", vec![], 0.0).unwrap();
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry("classes", "markClass acutecomb <anchor 0 500> @TOP;"));
    features.features.push(entry(
        "mark",
        "lookup FIRST { pos base a <anchor 250 500> mark @TOP; } FIRST;\nlookup SECOND { pos base a <anchor 300 520> mark @TOP; } SECOND;",
    ));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    // The first lookup comes back as anchors, the second stays code after the generated part.
    assert_eq!(anchors_of(&d, "a"), [("top".to_string(), 250.0, 500.0)]);
    assert_eq!(anchors_of(&d, "acutecomb"), [("_top".to_string(), 0.0, 500.0)]);
    let mark = d.font.features.features.iter().find(|s| s.name == "mark").map(|s| s.code.clone()).unwrap_or_default();
    let (marker, rule) = (mark.find("# Automatic Code"), mark.find("<anchor 300 520>"));
    assert!(marker.is_some() && rule > marker, "{mark}");
    assert!(!mark.contains("<anchor 250 500>"), "{mark}");
    assert!(d.warnings.iter().any(|w| w.contains("mark attachment") && w.contains("two positions")), "{:?}", d.warnings);

    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    let positions = |bytes: &[u8]| -> Vec<String> {
        let s = summary(bytes);
        let mut lines: Vec<String> =
            s.tables.iter().flat_map(|t| t.lookups.values()).flat_map(|l| l.lines.clone()).filter(|l| l.contains("anchor")).collect();
        lines.sort();
        lines
    };
    assert_eq!(positions(&again), positions(&bytes));
}

#[test]
fn a_mark_to_base_lookup_with_a_filtering_set_stays_code() {
    let mut f = Font::new("Filtered");
    f.add_glyph("acutecomb", vec![], 0.0).unwrap();
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry("classes", "markClass acutecomb <anchor 0 500> @TOP;"));
    features.features.push(entry("mark", "lookupflag UseMarkFilteringSet [acutecomb];\npos base a <anchor 250 500> mark @TOP;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert!(anchors_of(&d, "a").is_empty());
    assert!(all_code(&d).contains("<anchor 250 500> mark @"), "{}", all_code(&d));
    assert!(d.warnings.iter().any(|w| w.contains("mark attachment") && w.contains("lookup flag")), "{:?}", d.warnings);
    assert_eq!(d.font.info.params.get(PROPAGATE_ANCHORS), None);
}

#[test]
fn cursive_attachment_opens_as_entry_and_exit_anchors() {
    let mut f = Font::new("Joined");
    add_anchor(&mut f, "a", "exit", 500.0, 100.0);
    add_anchor(&mut f, "b", "entry", 0.0, 100.0);
    add_anchor(&mut f, "b", "exit", 550.0, 120.0);
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert_eq!(anchors_of(&d, "a"), [("exit".to_string(), 500.0, 100.0)]);
    assert_eq!(anchors_of(&d, "b"), [("entry".to_string(), 0.0, 100.0), ("exit".to_string(), 550.0, 120.0)]);
    assert!(!all_code(&d).contains("pos cursive"), "{}", all_code(&d));
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(summary(&again), summary(&bytes));
}

#[test]
fn reading_stops_at_the_record_cap_and_keeps_the_rest_as_code() {
    let bytes = compile_ttf(&marked(), &Options::default()).unwrap().bytes;
    let font = FontRef::new(&bytes).unwrap();
    let count = usize::from(font.maxp().unwrap().num_glyphs());
    let found = read_capped(&font, count, 3);
    assert!(found.lookups.len() < 3, "{:?}", found.lookups.iter().map(|l| l.index).collect::<Vec<_>>());
    assert!(found.kept.iter().any(|(_, reason)| reason.contains("more than 3 anchor records")), "{:?}", found.kept);
    // Every mark lookup is either given back or kept.
    let all = read(&font, count);
    assert_eq!(found.lookups.len() + found.kept.len(), all.lookups.len() + all.kept.len());
    assert!(all.kept.is_empty(), "{:?}", all.kept);
}

#[test]
fn ligature_carets_open_as_caret_anchors_and_the_gdef_block_goes() {
    let mut f = Font::new("Carets");
    f.add_glyph("f_i", vec![], 600.0).unwrap();
    add_anchor(&mut f, "f_i", "caret_1", 300.0, 0.0);
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert_eq!(anchors_of(&d, "f_i"), [("caret_1".to_string(), 300.0, 0.0)]);
    assert!(!all_code(&d).contains("GDEF"), "{}", all_code(&d));
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(summary(&again).gdef, summary(&bytes).gdef);
    assert!(summary(&bytes).gdef.iter().any(|l| l.contains("LigatureCaretByPos")), "{:?}", summary(&bytes).gdef);
}

#[test]
fn a_gdef_mark_class_the_glyph_data_does_not_give_becomes_a_category() {
    let mut f = Font::new("Classed");
    f.add_glyph("zzmark", vec![], 0.0).unwrap();
    Arc::make_mut(&mut f.features).prefixes.push(entry("gdef", "table GDEF { GlyphClassDef , , [zzmark], ; } GDEF;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    let g = d.font.glyphs.get("zzmark").unwrap();
    assert_eq!((g.info.category.as_deref(), g.info.sub_category.as_deref()), (Some("Mark"), Some("Nonspacing")));
    // The categories give the same classes, so the block is not code as well.
    assert!(!all_code(&d).contains("GDEF"), "{}", all_code(&d));
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(summary(&again).gdef, summary(&bytes).gdef);
}

#[test]
fn a_gdef_base_class_the_anchors_do_not_give_stays_code() {
    let mut f = Font::new("Bases");
    Arc::make_mut(&mut f.features).prefixes.push(entry("gdef", "table GDEF { GlyphClassDef [a b], , , ; } GDEF;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    // Without anchors the mark writer would class neither glyph, so the statement stays.
    assert!(all_code(&d).contains("GlyphClassDef"), "{}", all_code(&d));
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(summary(&again).gdef, summary(&bytes).gdef);
}
