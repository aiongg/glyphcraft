use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, PerAxis, Snippet};

use super::*;
use crate::fea::layout_summary;

pub(crate) fn add_anchor(f: &mut Font, glyph: &str, name: &str, x: f64, y: f64) {
    f.glyph_mut(glyph).unwrap().layers[0].anchors.push(Anchor::new(name, x, y));
}

/// A font whose anchors the mark writer turns into mark, mkmk and ligature attachment.
pub(crate) fn marked() -> Font {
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

/// A nonspacing mark is compiled without a width, so a mark that has one must not come back as nonspacing.
#[test]
fn a_mark_with_a_width_keeps_it_when_exported_again() {
    let mut f = Font::new("Wide mark");
    f.add_glyph("zzmark", vec![], 262.0).unwrap();
    Arc::make_mut(&mut f.features).prefixes.push(entry("gdef", "table GDEF { GlyphClassDef , , [zzmark], ; } GDEF;"));
    let width = |bytes: &[u8]| {
        let d = crate::decompile(bytes, None).unwrap();
        d.font.glyphs.get("zzmark").unwrap().layers.first().unwrap().width
    };
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    assert_eq!(width(&bytes), 262.0);
    let d = crate::decompile(&bytes, None).unwrap();
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(width(&again), 262.0);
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

#[test]
fn a_variable_font_opens_with_each_masters_anchor_positions() {
    use glyphcraft_compile::var::{VariableOptions, compile_variable};
    use glyphcraft_model::{Axis, Glyph, GlyphTable, Layer, Master, Path, Shape};

    let mut f = Font::new("Var Anchors");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let layer = |master: &str, w: f64, anchors: Vec<Anchor>| {
        let mut l = Layer::new(master, 600.0);
        l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
        l.anchors = anchors;
        l
    };
    let mut a = Glyph::new("a");
    a.unicodes = vec![0x61];
    a.layers = vec![layer("thin", 300.0, vec![Anchor::new("top", 250.0, 500.0)]), layer("black", 500.0, vec![Anchor::new("top", 350.0, 520.0)])];
    let mut acute = Glyph::new("acutecomb");
    acute.unicodes = vec![0x0301];
    acute.layers = vec![layer("thin", 100.0, vec![Anchor::new("_top", 0.0, 500.0)]), layer("black", 120.0, vec![Anchor::new("_top", 0.0, 500.0)])];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a), Arc::new(acute)]);
    let bytes = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap().compiled.bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert_eq!(d.font.masters.len(), 2, "{:?}", d.warnings);
    let at = |glyph: &str, anchor: &str| -> Vec<(f64, f64)> {
        let g = d.font.glyphs.get(glyph).unwrap();
        d.font
            .masters
            .iter()
            .map(|m| {
                let l = g.layers.iter().find(|l| l.id == m.id).unwrap_or_else(|| panic!("{glyph} has no layer for {}", m.id));
                let a = l.anchors.iter().find(|a| a.name == anchor).unwrap_or_else(|| panic!("{glyph} {}: {:?}", m.id, l.anchors));
                (a.x, a.y)
            })
            .collect()
    };
    // The default master (wght 100) first, then the master at the other end of the axis.
    assert_eq!(at("a", "top"), [(250.0, 500.0), (350.0, 520.0)]);
    assert_eq!(at("acutecomb", "_top"), [(0.0, 500.0), (0.0, 500.0)]);
    assert!(!d.warnings.iter().any(|w| w.contains("anchor")), "{:?}", d.warnings);
}

#[test]
fn a_mark_shared_with_a_lookup_that_stays_code_still_gets_its_anchor() {
    let mut f = Font::new("Shared Mark");
    f.add_glyph("acutecomb", vec![], 0.0).unwrap();
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "shared",
        "markClass acutecomb <anchor 0 500> @TOP;\nlookup ONA { pos base a <anchor 250 500> mark @TOP; } ONA;\nlookup ONB { pos base b <anchor 260 510> mark @TOP; } ONB;",
    ));
    features.features.push(entry("mark", "lookup ONA;\nlookup ONB;"));
    // Another feature uses the first lookup, so it stays code; only the second becomes anchors.
    features.features.push(entry("ss01", "lookup ONA;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert!(anchors_of(&d, "a").is_empty());
    assert_eq!(anchors_of(&d, "b"), [("top".to_string(), 260.0, 510.0)]);
    assert_eq!(anchors_of(&d, "acutecomb"), [("_top".to_string(), 0.0, 500.0)]);
}

#[test]
fn a_left_to_right_cursive_lookup_on_a_glyph_without_a_code_point_stays_code() {
    let mut f = Font::new("Unencoded Joins");
    f.add_glyph("a.alt", vec![], 600.0).unwrap();
    let code = "lookupflag IgnoreMarks;\npos cursive a <anchor NULL> <anchor 500 100>;\npos cursive a.alt <anchor 0 100> <anchor NULL>;";
    Arc::make_mut(&mut f.features).features.push(entry("curs", code));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert!(anchors_of(&d, "a").is_empty());
    assert!(all_code(&d).contains("pos cursive"), "{}", all_code(&d));
    assert!(d.warnings.iter().any(|w| w.contains("mark attachment") && w.contains("no code point")), "{:?}", d.warnings);
}

/// `a` takes the acute only; as one anchor name the grave of the second lookup would reach it.
#[test]
fn a_lookup_that_shares_only_some_marks_with_another_stays_code() {
    let mut f = Font::new("Half Shared");
    for name in ["acutecomb", "gravecomb"] {
        f.add_glyph(name, vec![], 0.0).unwrap();
    }
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "classes",
        "markClass acutecomb <anchor 0 500> @ONE;\nmarkClass acutecomb <anchor 0 500> @TWO;\nmarkClass gravecomb <anchor 10 500> @TWO;",
    ));
    features.features.push(entry(
        "mark",
        "lookup FIRST { pos base a <anchor 250 500> mark @ONE; } FIRST;\nlookup SECOND { pos base b <anchor 300 520> mark @TWO; } SECOND;",
    ));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert_eq!(anchors_of(&d, "a"), [("top".to_string(), 250.0, 500.0)]);
    assert!(anchors_of(&d, "b").is_empty() && anchors_of(&d, "gravecomb").is_empty());
    assert!(all_code(&d).contains("<anchor 300 520>"), "{}", all_code(&d));
    assert!(d.warnings.iter().any(|w| w.contains("mark attachment") && w.contains("shares only some marks")), "{:?}", d.warnings);
}

#[test]
fn a_mark_lookup_of_one_language_stays_code() {
    let mut f = Font::new("One Language");
    f.add_glyph("acutecomb", vec![], 0.0).unwrap();
    f.add_glyph("gravecomb", vec![], 0.0).unwrap();
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "classes",
        "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlanguagesystem latn ROM;\nmarkClass acutecomb <anchor 0 500> @TOP;\nmarkClass gravecomb <anchor 0 510> @ROMANIAN;",
    ));
    features.features.push(entry(
        "mark",
        "lookup ALL { pos base a <anchor 250 500> mark @TOP; } ALL;\nscript latn;\nlanguage ROM;\nlookup SOME { pos base b <anchor 300 520> mark @ROMANIAN; } SOME;",
    ));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();

    assert_eq!(anchors_of(&d, "a"), [("top".to_string(), 250.0, 500.0)]);
    assert!(anchors_of(&d, "b").is_empty());
    assert!(all_code(&d).contains("<anchor 300 520>"), "{}", all_code(&d));
    assert!(d.warnings.iter().any(|w| w.contains("only some languages of a script")), "{:?}", d.warnings);
}

/// Latin `a` attached right to left: the mark writer would attach it left to right.
#[test]
fn a_cursive_lookup_against_its_glyphs_script_stays_code() {
    let direction = |flags: &str| {
        let mut f = Font::new("Against");
        let code = format!("lookupflag {flags};\npos cursive a <anchor NULL> <anchor 500 100>;\npos cursive b <anchor 0 100> <anchor NULL>;");
        Arc::make_mut(&mut f.features).features.push(entry("curs", &code));
        crate::decompile(&compile_ttf(&f, &Options::default()).unwrap().bytes, None).unwrap()
    };
    let against = direction("RightToLeft IgnoreMarks");
    assert!(anchors_of(&against, "a").is_empty());
    assert!(all_code(&against).contains("pos cursive"), "{}", all_code(&against));
    assert!(against.warnings.iter().any(|w| w.contains("right to left")), "{:?}", against.warnings);
    assert_eq!(anchors_of(&direction("IgnoreMarks"), "a"), [("exit".to_string(), 500.0, 100.0)]);
}

/// The anchor moves to 340 at wght 500, where the two masters give 300. `b` alone has an
/// intermediate layer there, so the location is no master.
#[test]
fn an_anchor_that_peaks_between_the_layers_is_warned_about() {
    use glyphcraft_compile::var::{VariableOptions, compile_variable};
    use glyphcraft_model::{Axis, Glyph, GlyphTable, Layer, Master, Path, Shape};

    let font = |anchor: &str| {
        let mut f = Font::new("Bent Anchor");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        f.masters = Arc::new(vec![
            Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
            Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
        ]);
        let glyph = |name: &str, unicode: u32| {
            let mut g = Glyph::new(name);
            g.unicodes = vec![unicode];
            g.layers = [("thin", 100.0), ("black", 300.0)]
                .map(|(master, w)| {
                    let mut l = Layer::new(master, 600.0);
                    l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
                    l
                })
                .to_vec();
            Arc::new(g)
        };
        let mut b = Glyph::clone(&glyph("b", 0x62));
        let mut brace = Layer::new("thin", 600.0);
        brace.id = "b-500".into();
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        brace.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 280.0, 700.0))];
        b.layers.push(brace);
        f.glyphs = GlyphTable::from_glyphs(vec![glyph("a", 0x61), Arc::new(b), glyph("acutecomb", 0x0301)]);
        let features = Arc::make_mut(&mut f.features);
        features.prefixes.push(entry("classes", "markClass acutecomb <anchor 0 500> @TOP;"));
        features.features.push(entry("mark", &format!("pos base a <anchor {anchor} 500> mark @TOP;")));
        crate::decompile(&compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap().compiled.bytes, None).unwrap()
    };
    let bent = font("(250 wght=500:340 wght=900:350)");
    assert_eq!(anchors_of(&bent, "a"), [("top".to_string(), 250.0, 500.0)]);
    assert!(bent.warnings.iter().any(|w| w.starts_with("1 anchor coordinate that also changes between")), "{:?}", bent.warnings);
    let straight = font("(250 wght=900:350)");
    assert!(!straight.warnings.iter().any(|w| w.contains("anchor coordinate")), "{:?}", straight.warnings);
}

/// `FIRST` attaches the acute to `a`, `SECOND` the acute and the grave to `b`: the grave must not
/// come to attach to `a`, which one anchor name for both would do.
#[test]
fn lookups_that_share_only_some_marks_keep_their_attachments_apart() {
    let mut f = Font::new("Some Marks");
    for name in ["acutecomb", "gravecomb"] {
        f.add_glyph(name, vec![], 0.0).unwrap();
    }
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "classes",
        "markClass acutecomb <anchor 0 500> @ONE;\nmarkClass acutecomb <anchor 0 500> @TWO;\nmarkClass gravecomb <anchor 10 500> @TWO;",
    ));
    features.features.push(entry(
        "mark",
        "lookup FIRST { pos base a <anchor 250 500> mark @ONE; } FIRST;\nlookup SECOND { pos base b <anchor 300 520> mark @TWO; } SECOND;",
    ));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();
    assert_eq!(anchors_of(&d, "a").len(), 1);

    // (mark, base) pairs that attach, whatever the lookups' order.
    let attached = |bytes: &[u8]| -> Vec<(String, String)> {
        let font = FontRef::new(bytes).unwrap();
        let names: Vec<String> = crate::decompile(bytes, None).unwrap().font.glyphs.iter().map(|g| g.name.clone()).collect();
        let list = font.gpos().unwrap().lookup_list().unwrap();
        let mut out = Vec::new();
        for lookup in list.lookups().iter() {
            let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() else { continue };
            for st in subtables.iter() {
                let st = st.unwrap();
                let bases = st.base_array().unwrap();
                for (mark, rec) in st.mark_coverage().unwrap().iter().zip(st.mark_array().unwrap().mark_records()) {
                    for (base, row) in st.base_coverage().unwrap().iter().zip(bases.base_records().iter()) {
                        if row.unwrap().base_anchors(bases.offset_data()).get(usize::from(rec.mark_class())).is_some() {
                            out.push((names[usize::from(mark.to_u16())].clone(), names[usize::from(base.to_u16())].clone()));
                        }
                    }
                }
            }
        }
        out.sort();
        out
    };
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert_eq!(attached(&bytes).len(), 3);
    assert_eq!(attached(&again), attached(&bytes));
}
