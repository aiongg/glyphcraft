//! Contextual kerning (6.2.10): the command with Undo, and what the text line and the exported fonts kern.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Target;
use glyphcraft_model::{Axis, AxisRule, Font, Instance, KernContext, Layer, Master, PerAxis};
use glyphcraft_shaping::{Direction, ShapeRequest, ShapingFont, Tag, shape};
use glyphcraft_spacing::kerning::{self, KernIndex};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A light and a bold master; the right group O (O D), the left group V (V W); the pairs @O @V and, as an exception, D V.
fn font() -> Session {
    let mut s = Session::with_document();
    s.edit("masters", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let light = masters[0].id.clone();
        masters.push(Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..masters[0].clone() });
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&light).unwrap().clone();
            glyph.layers.push(Layer { id: "bold".into(), master: "bold".into(), ..layer });
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["O", "D"], "group": "O"}));
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["V", "W"], "group": "V"}));
    for (master, left, right, value) in [("m01", "@O", "@V", -50), ("bold", "@O", "@V", -60), ("m01", "D", "V", -32), ("bold", "D", "V", -30)] {
        run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value, "master": master}));
    }
    s
}

#[test]
fn a_context_is_set_shortened_and_deleted_and_undo_brings_it_back() {
    let mut s = font();
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T", "C"], "value": -10}));
    let made = run(&mut s, "kerning.contexts", json!({}));
    assert_eq!(
        made["contexts"],
        json!([{"context": "@MMK_L_O @MMK_R_V | T C", "direction": "ltr", "first": "@O", "second": "@V", "before": [], "after": ["T", "C"], "value": -10.0}])
    );
    run(&mut s, "editView.setText", json!({"glyphs": ["O", "V", "T", "C"]}));
    let kern = |s: &mut Session| {
        let text = s.query("editView.getText", &json!({"layout": true})).unwrap();
        let v = &text["layout"]["placed"][1];
        (v["kern"].as_f64().unwrap(), v["contextual"].as_bool().unwrap())
    };
    assert_eq!(kern(&mut s), (-10.0, true));
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T"], "from": {"after": ["T", "C"]}}));
    run(&mut s, "glyph.rename", json!({"glyph": "T", "newName": "T.alt"}));
    assert_eq!(run(&mut s, "kerning.contexts", json!({}))["contexts"][0]["after"], json!(["T.alt"]));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T"], "value": null}));
    assert_eq!(kern(&mut s), (-50.0, false));
    for _ in 0..2 {
        run(&mut s, "edit.undo", json!({}));
    }
    assert_eq!(run(&mut s, "kerning.contexts", json!({}))["contexts"], made["contexts"]);
}

/// The advance of the glyph at `at` in `text` less the one it has alone.
fn kern_of(font: &ShapingFont, text: &str, at: usize) -> i32 {
    let advance = |text: &str, at: usize| {
        let request = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Direction::LeftToRight, ..ShapeRequest::new(text) };
        shape(font, &request).unwrap()[at].x_advance
    };
    advance(text, at) - advance(&text[at..=at], 0)
}

#[test]
fn exported_fonts_kern_a_context_instead_of_the_pair() {
    let mut s = font();
    for (master, value) in [("m01", -10), ("bold", -20)] {
        run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T"], "value": value, "master": master}));
    }
    // Longer, so it goes first; the bold has only the shorter one.
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "before": ["C"], "after": ["T"], "value": 5}));
    let font = Arc::clone(&s.doc().unwrap().font);

    let made = compile(&font, &Target::Master("m01".into()), Flavour::TrueType, &Options::default()).unwrap();
    assert!(!made.warnings.iter().any(|w| w.contains("kerning")), "{:?}", made.warnings);
    let light = ShapingFont::new(Arc::from(made.bytes.as_slice()), &[]).unwrap();
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let var = ShapingFont::new(Arc::from(var.compiled.bytes.as_slice()), &[]).unwrap();
    let [thin, bold] = [100.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
    for (text, at, in_light, in_bold) in [
        ("OV", 0, -50, -60),
        ("DV", 0, -32, -30),
        ("OVC", 0, -50, -60),
        ("OVT", 0, -10, -20),
        ("DVT", 0, -10, -20),
        ("DWT", 0, -10, -20),
        ("CDVT", 1, 5, -20),
    ] {
        assert_eq!([&light, &thin, &bold].map(|f| kern_of(f, text, at)), [in_light, in_light, in_bold], "{text}");
    }
}

fn set_contexts(s: &mut Session, contexts: &[(&str, &str, &str, &[&str], f64)]) {
    for (master, first, second, after, value) in contexts {
        run(s, "kerning.setContext", json!({"first": first, "second": second, "after": after, "value": value, "master": master}));
    }
}

fn variable(font: &Font) -> ShapingFont {
    let made = compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap();
    assert!(!made.compiled.warnings.iter().any(|w| w.contains("kerning")), "{:?}", made.compiled.warnings);
    ShapingFont::new(Arc::from(made.compiled.bytes.as_slice()), &[]).unwrap()
}

/// A master without a context counts with what its text line shows there: another context that fits beside the same
/// letters and holds the two glyphs, else their own ordinary kerning, and so does an instance.
#[test]
fn a_master_without_a_context_has_what_its_text_line_shows_there() {
    let mut s = font();
    set_contexts(
        &mut s,
        &[
            ("m01", "O", "V", &["T"], -10.0),
            ("m01", "@O", "@V", &["T"], 70.0),
            ("bold", "@O", "@V", &["T"], 100.0),
            ("m01", "@O", "@V", &["T", "C"], 6.0),
            ("bold", "D", "@V", &["T"], 40.0),
            ("m01", "@O", "@V", &["C"], -20.0),
        ],
    );
    s.edit("instance", |font| {
        let middle = Instance { name: "Middle".into(), location: PerAxis::as_read(vec![500.0]), exports: true, ..Instance::default() };
        font.instances = Arc::new(vec![middle]);
        Ok(())
    })
    .unwrap();
    let font = Arc::clone(&s.doc().unwrap().font);
    let var = variable(&font);
    let [thin, middle, bold] = [100.0, 500.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
    let made = compile(&font, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
    let instance = ShapingFont::new(Arc::from(made.bytes.as_slice()), &[]).unwrap();
    let mut shown = |master: &str, text: &str| {
        run(&mut s, "editView.setText", json!({"chars": text}));
        let text = s.query("editView.getText", &json!({"layout": true, "master": master})).unwrap();
        text["layout"]["placed"][1]["kern"].as_f64().unwrap() as i32
    };
    for (text, in_light, in_bold) in [
        ("OVT", -10, 100),
        ("OWT", 70, 100),
        ("DVT", 70, 40),
        ("OVTC", 6, 100),
        ("DVTC", 6, 40),
        ("OVC", -20, -60),
        ("DVC", -20, -30),
        ("DWC", -20, -60),
    ] {
        assert_eq!([shown("m01", text), shown("bold", text)], [in_light, in_bold], "the text line of {text}");
        let kerned = [&thin, &middle, &bold, &instance].map(|f| kern_of(f, text, 0));
        assert_eq!(kerned, [in_light, (in_light + in_bold) / 2, in_bold, (in_light + in_bold) / 2], "{text}");
    }
}

/// O, T and D have alternate layers from the weight 500 up, which are glyphs of their own in the variable font. A context
/// that names their glyph counts for them too, on either side of the pair, beside it, and by its group.
#[test]
fn contexts_hold_where_a_variable_font_shows_alternate_layers() {
    let mut s = font();
    for (master, value) in [("m01", -10.0), ("bold", -20.0)] {
        set_contexts(
            &mut s,
            &[
                (master, "O", "V", &["T"], value),
                (master, "T", "V", &["A"], value * 2.0),
                (master, "@O", "@V", &["C", "T", "T"], value * 3.0),
                (master, "A", "T", &["O"], value * 4.0),
            ],
        );
    }
    s.edit("alternates", |font| {
        for name in ["O", "T", "D"] {
            let mut glyph = font.glyph_mut(name)?;
            for master in ["m01", "bold"] {
                let mut layer = glyph.layer(master).unwrap().clone();
                layer.id = format!("{name} {master} heavy");
                layer.width = 1234.0;
                layer.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
                glyph.layers.push(layer);
            }
        }
        Ok(())
    })
    .unwrap();
    let var = variable(&s.doc().unwrap().font);
    let [thin, bold] = [100.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
    let request = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Direction::LeftToRight, ..ShapeRequest::new("T") };
    assert_eq!(shape(&bold, &request).unwrap()[0].x_advance, 1234, "the alternate is shown");
    for (text, in_light, in_bold) in
        [("OVT", -10, -20), ("OVA", -50, -60), ("TVA", -20, -40), ("OVCTT", -30, -60), ("DWCTT", -30, -60), ("ATO", -40, -80)]
    {
        assert_eq!([&thin, &bold].map(|f| kern_of(f, text, 0)), [in_light, in_bold], "{text}");
    }
}

/// What the text line kerns between the two glyphs in the middle of texts of up to five letters, in both masters.
fn text_line(font: &Font) -> Vec<(String, f64)> {
    let index = KernIndex::new(font);
    let id = |name: &str| index.glyph_id(name).unwrap();
    let mut out = Vec::new();
    for master in ["m01", "bold"] {
        let table = index.table(kerning::Direction::Ltr, master).unwrap();
        for before in ["", "C", "T"] {
            for first in ["O", "D", "C", "G"] {
                for second in ["V", "W", "T"] {
                    for after in [&[][..], &["T"], &["C"], &["T", "C"]] {
                        let at = |i: usize| after.get(i).map(|n| id(n));
                        let left = |i: usize| (i == 0 && !before.is_empty()).then(|| id(before));
                        let contextual = table.contextual(id(first), id(second), &left, &at).map(|c| c.value);
                        let value = contextual.or_else(|| table.lookup(id(first), id(second)).map(|p| p.value)).unwrap_or(0.0);
                        out.push((format!("{master}: {before} ({first} {second}) {}", after.join(" ")), value));
                    }
                }
            }
        }
    }
    out
}

/// Contexts of groups, of single glyphs that differ from them, of glyphs beside groups on either side, before and after
/// the pair, some in one master alone.
fn many_contexts() -> Session {
    let mut s = font();
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["C", "G"], "group": "C"}));
    type Context<'a> = (&'a str, &'a str, &'a str, &'a [&'a str], &'a [&'a str], i32);
    let contexts: [Context; 11] = [
        ("m01", "@O", "@V", &[], &["T"], 5),
        ("bold", "@O", "@V", &[], &["T"], 7),
        ("m01", "O", "@V", &[], &["T"], 9),
        ("m01", "@O", "V", &[], &["T"], 11),
        ("m01", "@O", "@V", &["C"], &[], 13),
        ("bold", "@O", "V", &["C"], &[], 15),
        ("bold", "O", "@V", &[], &["C"], 17),
        ("m01", "@C", "@V", &[], &["T"], 19),
        ("bold", "@C", "@V", &[], &["T"], 7),
        ("bold", "@C", "T", &["T"], &["C"], 21),
        ("bold", "G", "@V", &[], &["T"], 23),
    ];
    for (master, first, second, before, after, value) in contexts {
        run(
            &mut s,
            "kerning.setContext",
            json!({"first": first, "second": second, "before": before, "after": after, "value": value, "master": master}),
        );
    }
    s
}

#[test]
fn glyphs_keep_their_contextual_kerning_when_their_group_is_deleted_or_joined() {
    for (command, params) in [
        ("kerning.deleteGroup", json!({"side": "right", "group": "O"})),
        ("kerning.deleteGroup", json!({"side": "left", "group": "V"})),
        ("kerning.joinGroups", json!({"side": "right", "into": "O", "from": "C"})),
        ("kerning.joinGroups", json!({"side": "right", "into": "O", "from": "C", "values": "from"})),
        ("kerning.joinGroups", json!({"side": "right", "into": "C", "from": "O"})),
    ] {
        let mut s = many_contexts();
        let before = Arc::clone(&s.doc().unwrap().font);
        // The place of the pair in each.
        let texts = [("OVT", 0), ("DVT", 0), ("DWT", 0), ("GWT", 0), ("COV", 1), ("CDWC", 1), ("TCTC", 1)];
        let kerned = |font: &Font| {
            let var = variable(font);
            let at = [100.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
            texts.map(|(text, place)| at.each_ref().map(|f| kern_of(f, text, place)))
        };
        let out = run(&mut s, command, params.clone());
        assert!(!out["contexts"].is_null(), "{command} {params}: {out}");
        let after = Arc::clone(&s.doc().unwrap().font);
        for (was, is) in text_line(&before).into_iter().zip(text_line(&after)) {
            assert_eq!(was, is, "{command} {params}");
        }
        assert_eq!(kerned(&before), kerned(&after), "{command} {params}");
        let gone = params["group"].as_str().or(params["from"].as_str()).unwrap();
        let of_side = if params["side"] == "left" { format!("@MMK_R_{gone}") } else { format!("@MMK_L_{gone}") };
        assert!(!after.kerning.context.iter().any(|c| c.context.split(' ').any(|side| side == of_side)), "{:?}", after.kerning.context);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(s.doc().unwrap().font.kerning, before.kerning);
    }
}

#[test]
fn a_group_goes_with_its_contexts_or_takes_those_of_the_other() {
    let mut s = many_contexts();
    let out =
        run(&mut s, "kerning.joinGroups", json!({"side": "right", "into": "O", "from": "C", "values": "from", "keepOthers": false, "apply": false}));
    let differences = out["contexts"]["differences"].as_array().unwrap();
    assert!(differences.contains(&json!({"context": "@MMK_L_O @MMK_R_V | T", "master": "m01", "into": 5.0, "from": 19.0, "value": 19.0})), "{out}");
    assert_eq!(out["contexts"]["written"], 0);
    run(&mut s, "kerning.deleteGroup", json!({"side": "right", "group": "O", "keepKerning": false}));
    let contexts = &s.font().unwrap().kerning.context;
    assert!(contexts.iter().any(|c| c.context == "O @MMK_R_V | T"), "a glyph keeps its own: {contexts:?}");
    assert!(!contexts.iter().any(|c| c.context.contains("@MMK_L_O")), "{contexts:?}");
}

/// The contexts of the glyphs would not fit in the font, so nothing changes.
#[test]
fn a_group_whose_glyphs_need_too_many_contexts_stays() {
    let mut s = many_contexts();
    s.edit("contexts", |font| {
        let letters = &('A'..='Z').map(String::from).collect::<Vec<String>>();
        let after = letters.iter().flat_map(|a| letters.iter().flat_map(move |b| letters.iter().map(move |c| format!("{a} {b} {c}"))));
        let contexts = &mut Arc::make_mut(&mut font.kerning).context;
        let more = after.take(kerning::MAX_CONTEXTS - contexts.len());
        contexts.extend(more.map(|after| KernContext { context: format!("@MMK_L_O A | {after}"), values: vec![("m01".into(), 1.0)] }));
        Ok(())
    })
    .unwrap();
    let before = Arc::clone(&s.doc().unwrap().font);
    let refused = s.execute("kerning.deleteGroup", &json!({"side": "right", "group": "O"})).unwrap_err().to_string();
    assert!(refused.contains("kerning contexts"), "{refused}");
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font));
}

/// The place of the middle master, 0.3, is no whole number of the font's steps.
#[test]
fn a_context_replaces_the_pair_at_a_master_in_the_middle_of_the_axis_too() {
    let mut s = font();
    s.edit("middle master", |font| {
        let light = font.masters[0].clone();
        let id = light.id.clone();
        Arc::make_mut(&mut font.masters).push(Master { id: "mid".into(), name: "Middle".into(), location: PerAxis::as_read(vec![340.0]), ..light });
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&id).unwrap().clone();
            glyph.layers.push(Layer { id: "mid".into(), master: "mid".into(), ..layer });
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "kerning.setPair", json!({"left": "D", "right": "V", "value": -95, "master": "mid"}));
    for (master, value) in [("m01", -10), ("mid", 25), ("bold", -20)] {
        run(&mut s, "kerning.setContext", json!({"first": "D", "second": "V", "after": ["T"], "value": value, "master": master}));
    }
    let font = Arc::clone(&s.doc().unwrap().font);
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let var = ShapingFont::new(Arc::from(var.compiled.bytes.as_slice()), &[]).unwrap();
    let middle = var.at_location(&[(Tag::new(b"wght"), 340.0)]);
    assert_eq!([kern_of(&middle, "DV", 0), kern_of(&middle, "DVT", 0)], [-95, 25]);
}

/// A context of right-to-left text is stored apart from one of left-to-right text and kerns its own pair in the font: the
/// letters in reading order, before and after the pair, with a point between them, by a group and in one letter's place.
#[test]
fn a_context_of_hebrew_kerns_the_pair_it_is_for() {
    let mut s = Session::with_document();
    s.edit("hebrew", |font| {
        for (name, cp, width) in [
            ("alef-hb", 0x05D0, 600.0),
            ("bet-hb", 0x05D1, 550.0),
            ("gimel-hb", 0x05D2, 400.0),
            ("dalet-hb", 0x05D3, 500.0),
            ("patah-hb", 0x05B7, 0.0),
        ] {
            font.add_glyph(name, vec![cp], width)?;
        }
        Ok(())
    })
    .unwrap();
    // The first letter stands at the right and meets the pair with its left side.
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["alef-hb"], "group": "alef"}));
    run(&mut s, "kerning.setPair", json!({"left": "@alef", "right": "bet-hb", "value": -50, "direction": "rtl"}));
    let context = |before: &[&str], after: &[&str], value: i32| json!({"first": "@alef", "second": "bet-hb", "before": before, "after": after, "value": value, "direction": "rtl"});
    run(&mut s, "kerning.setContext", context(&[], &["gimel-hb"], -10));
    run(&mut s, "kerning.setContext", context(&["dalet-hb"], &[], 20));
    let stored: Vec<String> = s.font().unwrap().kerning.context.iter().map(|c| c.context.clone()).collect();
    assert_eq!(stored, ["< @MMK_R_alef bet-hb | gimel-hb", "< dalet-hb | @MMK_R_alef bet-hb |"]);
    let left = s.execute("kerning.setContext", &json!({"first": "@alef", "second": "bet-hb", "after": ["gimel-hb"], "value": null}));
    assert!(left.is_err(), "left-to-right text has no such context");

    let font = Arc::clone(&s.doc().unwrap().font);
    let made = compile(&font, &Target::Master("m01".into()), Flavour::TrueType, &Options::default()).unwrap();
    assert!(!made.warnings.iter().any(|w| w.contains("kerning")), "{:?}", made.warnings);
    let shaper = ShapingFont::new(Arc::from(made.bytes.as_slice()), &[]).unwrap();
    let alef = shaper.nominal("\u{05D0}".chars())[0].unwrap();
    for (text, kern) in [
        ("\u{05D0}\u{05D1}", -50),
        ("\u{05D0}\u{05D1}\u{05D3}", -50),
        ("\u{05D0}\u{05D1}\u{05D2}", -10),
        ("\u{05D0}\u{05B7}\u{05D1}\u{05D2}", -10),
        ("\u{05D3}\u{05D0}\u{05B7}\u{05D1}", 20),
        ("\u{05D2}\u{05D0}\u{05D1}", -50),
    ] {
        let request = ShapeRequest { script: Some(Tag::new(b"Hebr")), direction: Direction::RightToLeft, ..ShapeRequest::new(text) };
        let glyphs = shape(&shaper, &request).unwrap();
        let found = glyphs.iter().find(|g| g.glyph == alef).unwrap();
        assert_eq!((found.x_advance - 600, found.x_offset), (kern, kern), "{text}");
    }
}
