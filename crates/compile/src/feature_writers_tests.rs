//! The source's `com.github.googlei18n.ufo2ft.featureWriters` setting at compile: the generated
//! kerning's mode, quantization and presence, and the writers the setting names that have no
//! generator.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_features::FEATURE_WRITERS_KEY;
use glyphcraft_features::evaluate::PairEvaluator;
use glyphcraft_model::{Font, Path, Shape, Snippet};
use skrifa::FontRef;
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;

use crate::{Compiled, Options, compile_ttf};

/// `A`, `V` and `T` with kerning, and the setting `text` (an old-style property list) in the
/// font's user data.
fn font(setting: Option<&str>) -> Font {
    let mut f = Font::new("Writers");
    for (name, cp) in [("A", 0x41), ("V", 0x56), ("T", 0x54)] {
        if f.glyph(name).is_none() {
            f.add_glyph(name, vec![cp], 600.0).unwrap();
        }
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 600.0, 700.0)));
    }
    let kerning = Arc::make_mut(&mut f.kerning);
    kerning.ltr.set("m01", "A", "V", -54.0);
    kerning.ltr.set("m01", "V", "A", -55.0);
    kerning.ltr.set("m01", "A", "T", -56.0);
    if let Some(text) = setting {
        let value = glyphcraft_model::plist::openstep::parse_value(text).unwrap();
        Arc::make_mut(&mut f.info).user_data.0.insert(FEATURE_WRITERS_KEY, value);
    }
    f
}

/// The kerning of a pair, `None` when the compile wrote no pair lookup.
fn kern(out: &Compiled, first: &str, second: &str) -> Option<i16> {
    let font = FontRef::new(&out.bytes).unwrap();
    font.gpos().ok()?;
    let gid = |name: &str| out.glyph_order.iter().position(|n| n == name).unwrap() as u16;
    Some(PairEvaluator::new(&out.bytes).unwrap().value(Tag::new(b"latn"), gid(first), gid(second)) as i16)
}

fn pair_lookups(out: &Compiled) -> usize {
    use skrifa::raw::tables::gpos::PositionSubtables;
    let font = FontRef::new(&out.bytes).unwrap();
    let Ok(gpos) = font.gpos() else { return 0 };
    let list = gpos.lookup_list().unwrap();
    (0..usize::from(list.lookup_count()))
        .filter(|&i| matches!(list.lookups().get(i).unwrap().subtables().unwrap(), PositionSubtables::Pair(_)))
        .count()
}

#[test]
fn without_the_setting_the_kerning_is_written_and_an_empty_list_turns_it_off() {
    let out = compile_ttf(&font(None), &Options::default()).unwrap();
    assert_eq!(kern(&out, "A", "V"), Some(-54));
    let off = compile_ttf(&font(Some("()")), &Options::default()).unwrap();
    assert_eq!(pair_lookups(&off), 0, "an empty writer list generates no kern lookups: {:?}", off.warnings);
    let only_marks = compile_ttf(&font(Some("({class = MarkFeatureWriter;})")), &Options::default()).unwrap();
    assert_eq!(pair_lookups(&only_marks), 0, "a list without the kern writer generates no kerning");
}

#[test]
fn quantization_rounds_the_generated_kerning_to_a_multiple_halves_up() {
    let setting = "({class = KernFeatureWriter; options = {quantization = 10;};})";
    let out = compile_ttf(&font(Some(setting)), &Options::default()).unwrap();
    assert_eq!((kern(&out, "A", "V"), kern(&out, "V", "A"), kern(&out, "A", "T")), (Some(-50), Some(-50), Some(-60)), "{:?}", out.warnings);
    assert!(out.warnings.is_empty(), "the option is applied, not warned about: {:?}", out.warnings);
}

#[test]
fn append_mode_writes_the_generated_kerning_after_the_hand_written_kern_feature() {
    // The kern feature sits in a prefix, as a UFO's features.fea is read, so it has no marker.
    let code = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nfeature kern { pos T V -30; } kern;\n";
    let with_code = |setting: Option<&str>| {
        let mut f = font(setting);
        Arc::make_mut(&mut f.features).prefixes.push(Snippet { code: code.into(), ..Default::default() });
        compile_ttf(&f, &Options::default()).unwrap()
    };
    // Skip mode (the default): the code declares kern, so no kerning is generated.
    let skipped = with_code(None);
    assert_eq!((pair_lookups(&skipped), kern(&skipped, "T", "V"), kern(&skipped, "A", "V")), (1, Some(-30), Some(0)), "{:?}", skipped.warnings);
    let appended = with_code(Some("({class = KernFeatureWriter; options = {mode = append;};})"));
    assert_eq!(pair_lookups(&appended), 2, "hand-written lookup, then the generated ones: {:?}", appended.warnings);
    assert_eq!((kern(&appended, "T", "V"), kern(&appended, "A", "V")), (Some(-30), Some(-54)));
    // An entry the kern writer does not take leaves the one before it in force, its mode included.
    for dropped in ["{class = KernFeatureWriter; module = example.writers;}", "{class = KernFeatureWriter; options = {features = (nope);};}"] {
        let out = with_code(Some(&format!("({{class = KernFeatureWriter; options = {{mode = append;}};}}, {dropped})")));
        assert_eq!((pair_lookups(&out), kern(&out, "A", "V")), (2, Some(-54)), "{dropped}: {:?}", out.warnings);
    }
    // The hand-written lookup is first in the lookup list.
    let font = FontRef::new(&appended.bytes).unwrap();
    let lookups = font.gpos().unwrap().lookup_list().unwrap();
    let skrifa::raw::tables::gpos::PositionSubtables::Pair(subtables) = lookups.lookups().get(0).unwrap().subtables().unwrap() else {
        panic!("a pair lookup first")
    };
    let t = appended.glyph_order.iter().position(|n| n == "T").unwrap() as u16;
    let covered = subtables.iter().any(|sub| {
        use skrifa::raw::tables::gpos::PairPos;
        let coverage = match sub.unwrap() {
            PairPos::Format1(p) => p.coverage(),
            PairPos::Format2(p) => p.coverage(),
        };
        coverage.unwrap().iter().any(|g| g.to_u16() == t)
    });
    assert!(covered, "the first lookup is the hand-written one");
}

#[test]
fn a_writer_without_a_generator_is_reported_and_left_out() {
    let setting = "({class = KernFeatureWriter;}, {class = FooFeatureWriter; module = example.writers;})";
    let out = compile_ttf(&font(Some(setting)), &Options::default()).unwrap();
    assert_eq!(kern(&out, "A", "V"), Some(-54), "the known writer still runs");
    assert!(out.warnings.iter().any(|w| w.contains("example.writers.FooFeatureWriter")), "{:?}", out.warnings);
    // The default list has nothing to report.
    let out = compile_ttf(&font(Some("({class = KernFeatureWriter;}, {class = MarkFeatureWriter;})")), &Options::default()).unwrap();
    assert!(!out.warnings.iter().any(|w| w.contains("no generator")), "{:?}", out.warnings);
}
