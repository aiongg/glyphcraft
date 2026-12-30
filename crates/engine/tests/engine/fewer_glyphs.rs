//! A font made with fewer glyphs than its source (R21, fault 44): the feature code loses the rules that need the others,
//! and what is left shapes the kept letters as the full font does.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_compile::layout::tells_rules_left_out;
use glyphcraft_compile::lost_kerning::tells_pairs_left_out;
use glyphcraft_compile::var::{VariableOptions, compile_variable, rules_left_out};
use glyphcraft_compile::{CompileError, Compiled, Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_features::left_out::take_out;
use glyphcraft_model::plist::{Array, Value as Plist};
use glyphcraft_model::{Axis, Features, Font, Layer, Master, Param, PerAxis, Snippet, Target};
use glyphcraft_shaping::{ShapeRequest, ShapingFont, Tag, shape};
use serde_json::{Value, json};

use crate::export::TWO_MASTERS;

const LETTERS: [char; 6] = ['a', 'b', 'c', 'f', 'i', '\u{301}'];
/// The glyphs the smaller fonts are made without.
const GONE: [&str; 2] = ["b.alt", "f_i"];

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

/// A light and a bold master, letters with alternates and ligatures, and code that needs them in every way: single
/// substitutions in pairs, ligatures, a lookup called in context, kerning and marks.
fn font() -> Font {
    let mut font = Font::new("Fewer");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let mut light = font.masters[0].clone();
    light.location = PerAxis::as_read(vec![100.0]);
    let bold = Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..light.clone() };
    let id = light.id.clone();
    font.masters = Arc::new(vec![light, bold]);
    font.glyphs = Default::default();
    let encoded = LETTERS.map(|c| (if c == '\u{301}' { "acutecomb".to_string() } else { c.to_string() }, vec![u32::from(c)]));
    let others = ["a.alt", "b.alt", "c.alt", "f_i", "f_f_i"].map(|name| (name.to_string(), Vec::new()));
    for (n, (name, unicodes)) in encoded.into_iter().chain(others).enumerate() {
        font.add_glyph(&name, unicodes, 400.0 + 10.0 * n as f64).unwrap();
        let mut glyph = font.glyph_mut(&name).unwrap();
        glyph.layers.retain(|l| l.id == id);
        let layer = glyph.layers[0].clone();
        glyph.layers.push(Layer { id: "bold".into(), master: "bold".into(), width: layer.width + 100.0, ..layer });
    }
    font.features = Arc::new(Features {
        prefixes: vec![entry(
            "Start",
            "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlookup swap {\n  sub b by b.alt;\n} swap;\nmarkClass acutecomb <anchor 100 500> @TOP;",
        )],
        classes: vec![entry("Lower", "a b c"), entry("Alt", "a.alt b.alt c.alt")],
        features: vec![
            entry("calt", "sub [a b]' lookup swap c;\nsub a' c by a.alt;"),
            entry("rclt", "sub @Lower' f by @Alt;"),
            entry("liga", "sub f f i by f_f_i;\nsub f i by f_i;"),
            entry("mark", "pos base [a b.alt] <anchor 200 520> mark @TOP;"),
            entry("kern", "pos [a b.alt] c -20;\npos f_i a 30;"),
        ],
    });
    font
}

fn made(font: &Font, flavour: Flavour) -> Result<Compiled, CompileError> {
    compile(font, &Target::Master(font.masters[0].id.clone()), flavour, &Options::default())
}

fn statically(font: &Font) -> Compiled {
    made(font, Flavour::TrueType).unwrap_or_else(|e| panic!("{e}"))
}

fn with_cubics(font: &Font) -> Compiled {
    made(font, Flavour::Cff).unwrap_or_else(|e| panic!("{e}"))
}

fn variable(font: &Font) -> Compiled {
    compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap_or_else(|e| panic!("{e}")).compiled
}

/// Each glyph `text` is shaped to at `wght`, by name with its advance and offsets.
fn shaped(font: &Compiled, wght: f32, text: &str) -> Vec<(String, [i32; 3])> {
    shaped_in(font, wght, text, None)
}

/// The same for text of a language.
fn shaped_in(font: &Compiled, wght: f32, text: &str, language: Option<&str>) -> Vec<(String, [i32; 3])> {
    let shaper = ShapingFont::new(Arc::from(font.bytes.as_slice()), &[]).unwrap().at_location(&[(Tag::new(b"wght"), wght)]);
    let request = ShapeRequest { script: Some(Tag::new(b"Latn")), language, ..ShapeRequest::new(text) };
    let glyphs = shape(&shaper, &request).unwrap();
    glyphs.iter().map(|g| (font.glyph_order[usize::from(g.glyph)].clone(), [g.x_advance, g.x_offset, g.y_offset])).collect()
}

/// Every text of up to three letters.
fn texts() -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    let mut from = 0;
    for _ in 0..3 {
        let to = out.len();
        for i in from..to {
            out.extend(LETTERS.map(|c| format!("{}{c}", out[i].clone())).to_vec());
        }
        from = to;
    }
    out.remove(0);
    out
}

/// Switched off, left out by Keep Glyphs, or removed with their rules: every font is made, without the glyphs, and shapes
/// each text whose glyphs are all kept as the full font does.
#[test]
fn a_font_with_fewer_glyphs_shapes_the_kept_letters_as_the_full_font() {
    let full = font();
    let gone = HashSet::from(GONE);
    let mut hidden = full.clone();
    let mut removed = full.clone();
    let taken = take_out(&full, None, &gone).unwrap();
    assert_eq!(taken.rules.len(), 4, "{:?}", taken.rules);
    removed.features = Arc::new(taken.features);
    for name in GONE {
        hidden.glyph_mut(name).unwrap().export = false;
        removed.remove_glyph(name).unwrap();
    }
    let mut kept = full.clone();
    let items = full.glyphs.iter().filter(|g| !gone.contains(g.name.as_str())).map(|g| Plist::String(g.name.clone().into())).collect();
    Arc::make_mut(&mut kept.info).params.0.push(Param::new("Keep Glyphs", Plist::Array(Array { items, ..Default::default() })));

    type Make = fn(&Font) -> Compiled;
    let kinds: [(&str, Make, Vec<f32>); 2] = [("static", statically, vec![100.0]), ("variable", variable, vec![100.0, 500.0, 900.0])];
    for (kind, make, places) in kinds {
        let whole = make(&full);
        assert!(!whole.warnings.iter().any(|w| tells_rules_left_out(w)), "{:?}", whole.warnings);
        for (way, font) in [("export off", &hidden), ("Keep Glyphs", &kept), ("removed", &removed)] {
            let fewer = make(font);
            assert_eq!(fewer.glyph_order.len() + GONE.len(), whole.glyph_order.len(), "{kind}, {way}");
            assert!(!fewer.glyph_order.iter().any(|name| gone.contains(name.as_str())), "{kind}, {way}");
            let told: Vec<&String> = fewer.warnings.iter().filter(|w| tells_rules_left_out(w)).collect();
            if way == "removed" {
                assert!(told.is_empty(), "{told:?}");
            } else {
                assert_eq!(told.len(), 1, "{kind}, {way}: {:?}", fewer.warnings);
                assert!(told[0].starts_with("4 rules left out: they need glyphs that aren't exported\n"), "{}", told[0]);
                assert!(told[0].contains("feature liga, line 2: sub f i by f_i; (f_i)"), "{}", told[0]);
            }
            let mut compared = 0;
            for &wght in &places {
                for text in texts() {
                    let want = shaped(&whole, wght, &text);
                    if want.iter().any(|(name, _)| gone.contains(name.as_str())) {
                        continue;
                    }
                    assert_eq!(shaped(&fewer, wght, &text), want, "{kind}, {way}, {wght}: {text:?}");
                    compared += 1;
                }
            }
            assert!(compared > 150 * places.len(), "{compared}");
        }
    }
    // The line stands before the export too.
    let before = rules_left_out(&kept, None, &Options::default()).unwrap();
    assert!(before.is_some_and(|w| variable(&kept).warnings.contains(&w)));
}

/// The pairs of a glyph or a whole group that is left out are listed; one glyph of a group that stays keeps the pair.
#[test]
fn an_export_lists_the_kerning_it_leaves_out() {
    let mut font = font();
    let master = font.masters[0].id.clone();
    for (glyph, group) in [("a", "a"), ("a.alt", "a"), ("b.alt", "alt")] {
        font.glyph_mut(glyph).unwrap().kern_groups.right = Some(group.into());
    }
    let kerning = &mut Arc::make_mut(&mut font.kerning).ltr;
    for (first, second) in [("@MMK_L_a", "c"), ("@MMK_L_alt", "c"), ("f_i", "c"), ("c", "c"), ("nowhere", "c")] {
        kerning.set(&master, first, second, -20.0);
    }
    let told = |font: &Font| statically(font).warnings.into_iter().find(|w| tells_pairs_left_out(w));
    assert_eq!(told(&font), None);
    for name in ["a.alt", "b.alt", "f_i"] {
        font.glyph_mut(name).unwrap().export = false;
    }
    let want = "2 kerning pairs left out: they need glyphs that aren't exported\n@alt: @alt c\nf_i: f_i c";
    assert_eq!(told(&font).as_deref(), Some(want));
}

/// An export writes the automatic classes anew, and one without the capitals has nothing for `Uppercase`; the code still names it.
#[test]
fn a_font_without_the_letters_of_an_automatic_class_loses_only_its_rules() {
    let mut font = font();
    font.add_glyph("A", vec![u32::from('A')], 500.0).unwrap();
    let mut glyph = font.glyph_mut("A").unwrap();
    let light = glyph.layers[0].clone();
    glyph.layers = vec![light.clone(), Layer { id: "bold".into(), master: "bold".into(), ..light }];
    glyph.export = false;
    drop(glyph);
    let features = Arc::make_mut(&mut font.features);
    features.classes.push(Snippet { automatic: true, ..entry("Uppercase", "A") });
    features.features = vec![entry("ccmp", "sub @Uppercase a' by a.alt;\nsub b by c;")];
    for made in [statically(&font).bytes, compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap().compiled.bytes] {
        let face = ShapingFont::new(Arc::from(made.as_slice()), &[]).unwrap();
        let first = |text: &str| shape(&face, &ShapeRequest::new(text)).unwrap()[0].glyph;
        assert_eq!(first("b"), first("c"));
    }
}

/// Each rule that stays acts on the glyphs that stay as in the full font, whatever stood between, before or around it.
#[test]
fn the_rules_left_act_as_in_the_full_font() {
    let cases = [
        // Two lookups that a rule kept apart.
        ("ccmp", "sub f i by a;\nsub b' c by b.alt;\nsub a c by c.alt;"),
        ("ccmp", "sub f i by f_i;\nsub a by b;\nsub b by c c;"),
        ("ccmp", "sub a by b;\nlookup l {\n  sub f i by f_i;\n} l;\nsub b by c;"),
        ("kern", "pos a 5;\npos a b.alt -10;\npos a 10;"),
        // One lookup that a rule held together.
        ("ccmp", "sub a by b;\nsub f by f_i i;\nsub b by NULL;"),
        // Two lookups of one block.
        ("ccmp", "lookup l {\n  sub a by f;\n  sub b by b.alt b;\n  sub f i by c;\n} l;"),
        // What a lookup block sets for the rules behind it.
        ("ccmp", "lookup l {\n  lookupflag IgnoreMarks;\n  sub f i by f_i;\n} l;\nsub a c by c.alt;"),
        ("ccmp", "lookup l {\n  script latn;\n  sub f i by f_i;\n} l;\nsub a c by c.alt;"),
        // Patterns that hold later rules off.
        ("calt", "except a b sub b by b.alt;\nsub b' by c;"),
        ("calt", "lookup l {\n  sub b by b.alt;\n} l;\nsub a' lookup l b;\nsub a' by c;"),
        // Kerned classes that overlap.
        ("kern", "pos [a b.alt] c 10;\npos [a] b 5;"),
        // The last rule keeps positioning in the font: a shaper places marks by itself in a font with none.
        ("kern", "pos [a] [b.alt] 10;\npos [a] [b.alt c] 5;\npos i i 1;"),
        ("kern", "pos [a b.alt] [c] 10;\npos [b a] [i] 5;\npos [b a] [c f] 7;"),
        ("kern", "pos [a] [b.alt] 10;\nsubtable;\npos a c 5;\npos b c 5;"),
    ];
    let gone = HashSet::from(GONE);
    for (tag, code) in cases {
        let mut full = font();
        full.features = Arc::new(Features {
            prefixes: vec![entry("Start", "languagesystem DFLT dflt;\nlanguagesystem latn dflt;")],
            features: vec![entry(tag, code)],
            ..Features::default()
        });
        let mut hidden = full.clone();
        let mut removed = full.clone();
        removed.features = Arc::new(take_out(&full, None, &gone).unwrap().features);
        for name in GONE {
            hidden.glyph_mut(name).unwrap().export = false;
            removed.remove_glyph(name).unwrap();
        }
        let whole = statically(&full);
        for (way, font) in [("export off", &hidden), ("removed", &removed)] {
            let fewer = statically(font);
            let mut compared = 0;
            for text in texts() {
                let want = shaped(&whole, 100.0, &text);
                if want.iter().any(|(name, _)| gone.contains(name.as_str())) {
                    continue;
                }
                assert_eq!(shaped(&fewer, 100.0, &text), want, "{way}, {text:?}: {code}\n{:?}", font.features.features);
                compared += 1;
            }
            assert!(compared > 50, "{way}, {compared}: {code}");
        }
    }
}

/// A language has a record of its own by a rule that goes. Its text still does not get the ligatures of the default
/// language, in a font of either kind of outline and in a variable one.
#[test]
fn a_language_without_its_rules_does_not_get_those_of_the_default_one() {
    let mut full = font();
    full.features = Arc::new(Features {
        prefixes: vec![entry("Start", "languagesystem latn dflt;")],
        features: vec![entry("liga", "sub f i by c.alt;"), entry("locl", "script latn;\nlanguage TRK;\nsub a by b.alt;")],
        ..Features::default()
    });
    let mut hidden = full.clone();
    let mut removed = full.clone();
    removed.features = Arc::new(take_out(&full, None, &HashSet::from(GONE)).unwrap().features);
    for name in GONE {
        hidden.glyph_mut(name).unwrap().export = false;
        removed.remove_glyph(name).unwrap();
    }
    type Make = fn(&Font) -> Compiled;
    let kinds: [(&str, Make); 3] = [("static", statically), ("CFF", with_cubics), ("variable", variable)];
    for (kind, make) in kinds {
        let whole = make(&full);
        for (way, font) in [("export off", &hidden), ("removed", &removed)] {
            let fewer = make(font);
            let names = |text: &str, language| shaped_in(&fewer, 100.0, text, language).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
            assert_eq!((names("fi", None), names("fi", Some("tr"))), (vec!["c.alt".to_string()], vec!["f".into(), "i".into()]), "{kind}, {way}");
            for text in texts().iter().filter(|text| !text.contains('a')) {
                for language in [None, Some("tr")] {
                    assert_eq!(
                        shaped_in(&fewer, 100.0, text, language),
                        shaped_in(&whole, 100.0, text, language),
                        "{kind}, {way}, {language:?}: {text:?}"
                    );
                }
            }
        }
    }
}

/// The code is compiled as it is written: a mistake in a rule stops the export also when the rule goes for a glyph.
#[test]
fn a_mistake_in_a_rule_that_goes_stops_the_export() {
    let mut font = font();
    font.features = Arc::new(Features { features: vec![entry("liga", "sub f i by f_i;\nsub f nothere by f_i;")], ..Features::default() });
    font.glyph_mut("f_i").unwrap().export = false;
    let error = made(&font, Flavour::TrueType).unwrap_err().to_string();
    assert!(error.contains("nothere"), "{error}");
    assert!(compile_variable(&font, None, &Options::default(), &VariableOptions::default()).is_err());
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A name no glyph has is one error for all the rules that use it, at the first; the styles without those rules are made.
#[test]
fn a_missing_name_stops_only_the_files_that_need_it_and_is_told_once() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-fewer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, TWO_MASTERS).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub A by nothere;\nsub nothere by A;"}));
    let mut free = String::new();
    s.edit("one style without it", |font| {
        let style = &mut Arc::make_mut(&mut font.instances)[0];
        style.params.0.push(Param::new("Remove Features", Plist::String("ss01".into())));
        free.clone_from(&style.name);
        Ok(())
    })
    .unwrap();
    let check = run(&mut s, "file.exportCheck", json!({}));
    let [error] = check["errors"].as_array().unwrap().as_slice() else { panic!("{check}") };
    assert!(error["message"].as_str().unwrap().ends_with("glyph not in font: nothere, in 2 places"), "{error}");
    assert_eq!((&error["entry"]["name"], &error["line"]), (&json!("ss01"), &json!(1)));
    assert!(!error["instances"].as_array().unwrap().contains(&json!(free)), "{error}");

    let reply = run(&mut s, "file.exportStatic", json!({ "destination": dir.join("out"), "timestamp": 0 }));
    let made: Vec<&str> = reply["fonts"].as_array().unwrap().iter().map(|f| f["instance"].as_str().unwrap()).collect();
    assert!(!made.is_empty() && made.iter().all(|name| *name == free), "{reply}");
    let skipped = reply["skipped"].as_array().unwrap();
    assert!(!skipped.is_empty() && skipped.iter().all(|f| f["error"] == true && f["reason"].as_str().unwrap().contains("nothere")), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Remove Glyphs takes the rules written by hand out with the glyph, when asked to, and one undo brings both back.
#[test]
fn removing_a_glyph_takes_its_rules_out_in_the_same_step() {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
    let code = |s: &Session, name: &str| s.font().unwrap().features.features.iter().find(|f| f.name == name).map(|f| f.code.clone());
    let before = s.font().unwrap().features.clone();
    let remove = |clean: &str| json!({"glyphs": ["f_i", "b.alt"], "featureCode": clean});
    let asked = run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["f_i"], "confirm": false}));
    assert_eq!(asked["usedInCode"][0]["place"], "feature `liga`, line 2", "{asked}");

    let reply = run(&mut s, "glyph.removeGlyph", remove("remove"));
    assert_eq!(reply["rulesRemoved"].as_array().unwrap().len(), 4, "{reply}");
    assert_eq!(code(&s, "liga").as_deref(), Some("sub f f i by f_f_i;"));
    assert_eq!(code(&s, "calt").as_deref(), Some("ignore sub [a b]' c;\nsub a' c by a.alt;"));
    assert_eq!(code(&s, "rclt").as_deref(), Some("sub [a c]' f by @Alt; ignore sub b' f;"));
    assert_eq!(code(&s, "kern").as_deref(), Some("pos [a] c -20;"));
    assert!(s.font().unwrap().features.classes.iter().any(|c| c.name == "Alt" && c.code == "a.alt c.alt"));
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("f_i").is_some());
    assert_eq!(s.font().unwrap().features, before);

    run(&mut s, "glyph.removeGlyph", remove("keep"));
    assert_eq!(s.font().unwrap().features, before);
}
