//! The glyph set: glyph.addGlyphs, glyph.duplicateGlyph, glyph.makeAlternate, glyph.removeGlyph with its answers,
//! glyphInfo.addToFont, whole glyphs through edit.copy and edit.paste, and edit.pasteSpecial.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Component, Glyph, Layer, Localized, Master, Path, Review, Shape, Snippet, Transform};
use glyphcraft_testkit::{Fixture, rect};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn names(s: &Session) -> Vec<String> {
    s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect()
}

fn glyph(s: &Session, name: &str) -> Arc<Glyph> {
    s.font().unwrap().glyph(name).unwrap_or_else(|| panic!("no glyph {name}")).clone()
}

/// The x of every node of the glyph's first layer, and its width.
fn xs(s: &Session, name: &str) -> (Vec<f64>, f64) {
    let g = glyph(s, name);
    let layer = &g.layers[0];
    let xs =
        layer.shapes.iter().filter_map(|sh| if let Shape::Path(p) = sh { Some(p) } else { None }).flat_map(|p| p.nodes.iter().map(|n| n.x)).collect();
    (xs, layer.width)
}

fn min_max(v: &[f64]) -> (f64, f64) {
    (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

#[test]
fn add_glyphs_takes_every_item_kind() {
    let mut s = Session::with_document();
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "Ccedilla ä\tuni00E4\ndotlessi uni0218:uni021B myGlyph x+acutecomb=xacute 1abc 1xyz"}));
    let added = [
        "Ccedilla",
        "adieresis",
        "idotless",
        "Scommaaccent",
        "scommaaccent",
        "Tcommaaccent",
        "tcommaaccent",
        "myGlyph",
        "doubleparentabovecomb",
        "xacute",
    ];
    assert_eq!(strings(&r["added"]), added);
    let skipped: Vec<&str> = r["skipped"].as_array().unwrap().iter().map(|k| k["item"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["1xyz"], "the name is invalid");
    // Code points come from the glyph data; a name it does not know gets none.
    assert_eq!(glyph(&s, "Ccedilla").unicodes, [0xC7]);
    assert_eq!(glyph(&s, "idotless").unicodes, [0x131]);
    assert!(glyph(&s, "myGlyph").unicodes.is_empty());
    // Letters go among those of their script in sort order, a name the data does not know to the end.
    let order = names(&s);
    let at = |name: &str| order.iter().position(|n| n == name).unwrap();
    for (before, new, after) in [("C", "Ccedilla", "D"), ("a", "adieresis", "b"), ("S", "Scommaaccent", "T"), ("t", "tcommaaccent", "u")] {
        assert!(at(before) < at(new) && at(new) < at(after), "{new}: {order:?}");
    }
    assert!(at("xacute") < at("acutecomb"), "a built glyph stands among the letters, as its base does: {order:?}");
    assert_eq!(order.last().map(String::as_str), Some("myGlyph"));
    // One undo step for the lot.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("Ccedilla").is_none() && s.font().unwrap().glyph("myGlyph").is_none());

    // Use Custom Naming keeps typed names.
    s.edit("custom naming", |f| {
        Arc::make_mut(&mut f.info).settings.disables_nice_names = Some(true);
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "uni00E4 dotlessi"}));
    assert_eq!(strings(&r["added"]), ["uni00E4", "dotlessi"]);
    assert_eq!(glyph(&s, "uni00E4").unicodes, [0xE4]);
}

/// The component names on the glyph's first layer, in order.
fn components(s: &Session, name: &str) -> Vec<String> {
    glyph(s, name).layers[0].shapes.iter().filter_map(|sh| if let Shape::Component(c) = sh { Some(c.glyph.clone()) } else { None }).collect()
}

#[test]
fn add_glyphs_builds_recipes_and_composes_database_composites() {
    let mut s = Session::with_document();
    let text = "acutecomb eacute Eth Adieresis x+acutecomb=xacute Eth=Dtail d+e=de q+nothing=qnothing a=b a_zork";
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": text}));
    assert_eq!(strings(&r["added"]), ["acutecomb", "eacute", "Eth", "Adieresis", "a_zork", "xacute", "Dtail", "de"]);
    assert_eq!(strings(&r["existing"]), ["b"], "a recipe for a glyph the font has is kept by default");
    let mut composed = strings(&r["composed"]);
    composed.sort();
    assert_eq!(composed, ["Adieresis", "Dtail", "de", "eacute", "xacute"]);
    // The parts may be glyphs the same text adds; marks and bases keep the recipe's order.
    assert_eq!(components(&s, "eacute"), ["e", "acutecomb"], "built from the database's decomposition");
    assert_eq!(components(&s, "xacute"), ["x", "acutecomb"]);
    assert_eq!(components(&s, "Dtail"), ["Eth"]);
    assert_eq!(components(&s, "de"), ["d", "e"]);
    // Two bases stand side by side and the composite is as wide as both.
    let de = glyph(&s, "de");
    let d_width = glyph(&s, "d").layers[0].width;
    let Shape::Component(e) = &de.layers[0].shapes[1] else { panic!("de holds a component of e") };
    assert_eq!(e.transform.affine().as_coeffs()[4], d_width);
    assert_eq!(de.layers[0].width, d_width + glyph(&s, "e").layers[0].width);
    // A part the font lacks is added with its code point and its anchors, on which the letter is built.
    assert_eq!(strings(&r["parts"]), ["dieresiscomb"]);
    assert_eq!(components(&s, "Adieresis"), ["A", "dieresiscomb"]);
    for (mark, code) in [("acutecomb", 0x301), ("dieresiscomb", 0x308)] {
        let mark = glyph(&s, mark);
        let anchors: Vec<_> = mark.layers[0].anchors.iter().map(|a| (a.name.as_str(), a.x)).collect();
        assert_eq!((mark.unicodes[0], anchors), (code, vec![("_top", 300.0), ("top", 300.0)]));
    }
    // A composite with a part that nobody knows is added empty and listed, and so is none of its parts.
    assert!(glyph(&s, "a_zork").layers.iter().all(|l| l.shapes.is_empty()));
    assert!(s.font().unwrap().glyph("zork").is_none());
    let not_composed = r["notComposed"].as_array().unwrap();
    assert_eq!(not_composed.len(), 1, "{not_composed:?}");
    assert_eq!(not_composed[0]["glyph"], "a_zork");
    assert!(not_composed[0]["reason"].as_str().unwrap().contains("zork"));
    // A recipe with a missing part adds nothing.
    let skipped = r["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0]["item"], "q+nothing=qnothing");
    assert!(skipped[0]["reason"].as_str().unwrap().contains("nothing"));
    assert!(s.font().unwrap().glyph("qnothing").is_none());
    // Code points come from the glyph data; one undo step for everything.
    assert_eq!(glyph(&s, "eacute").unicodes, [0xE9]);
    run(&mut s, "edit.undo", json!({}));
    assert!(["acutecomb", "dieresiscomb", "eacute", "xacute", "de"].iter().all(|n| s.font().unwrap().glyph(n).is_none()));
    run(&mut s, "edit.redo", json!({}));

    // Replace rebuilds a glyph from its recipe; keep leaves it.
    let before = glyph(&s, "xacute");
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "e+acutecomb=xacute"}));
    assert_eq!(strings(&r["existing"]), ["xacute"]);
    assert!(Arc::ptr_eq(&before, &glyph(&s, "xacute")));
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "e+acutecomb=xacute", "onExisting": "replace"}));
    assert_eq!(strings(&r["replaced"]), ["xacute"]);
    assert_eq!(components(&s, "xacute"), ["e", "acutecomb"]);
    // Bad recipes are listed with a reason and change nothing.
    let font = s.doc().unwrap().font.clone();
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "a+b=a +=x a+=y a+b=c=d"}));
    assert_eq!(r["skipped"].as_array().unwrap().len(), 4, "{r}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &font));
    // A helper glyph, named with a leading underscore, does not export.
    run(&mut s, "glyph.addGlyphs", json!({"text": "_part.stem x=_part.x"}));
    assert!(!glyph(&s, "_part.stem").export && !glyph(&s, "_part.x").export);
    assert!(glyph(&s, "xacute").export);
}

/// `fontView.paste.componentsRelink`: components of pasted glyphs name glyphs, so they draw the
/// target font's glyphs; those it lacks come along, with what they are drawn with themselves.
#[test]
fn pasted_composites_draw_the_target_fonts_glyphs() {
    let mut source = Session::with_document();
    run(&mut source, "glyph.addGlyphs", json!({"text": "acutecomb x+acutecomb=xacute"}));
    run(&mut source, "glyph.newGlyph", json!({"name": "stroke"}));
    run(&mut source, "path.addRectangle", json!({"glyph": "stroke", "x": 0, "y": 600, "width": 40, "height": 90}));
    run(&mut source, "glyph.addComponent", json!({"glyph": "acutecomb", "component": "stroke"}));
    run(&mut source, "path.addRectangle", json!({"glyph": "x", "x": 0, "y": 0, "width": 100, "height": 100}));
    let copied = run(&mut source, "edit.copy", json!({"glyphs": ["xacute"]}));
    let mut target = Session::with_document();
    run(&mut target, "path.addRectangle", json!({"glyph": "x", "x": 50, "y": 0, "width": 300, "height": 500}));
    let before = target.font().unwrap().clone();
    for (command, more) in [("edit.paste", json!({})), ("edit.pasteSpecial", json!({"mode": "sameName"}))] {
        let mut params = more;
        params["json"] = copied["json"].clone();
        let r = run(&mut target, command, params);
        assert_eq!(strings(&r["baseGlyphs"]), ["acutecomb", "stroke"], "{command}: {r}");
        assert!(r.get("warnings").is_none(), "{command}: {r}");
        assert_eq!(components(&target, "xacute"), ["x", "acutecomb"]);
        assert_eq!((xs(&target, "x"), xs(&target, "stroke")), ((vec![50.0, 350.0, 350.0, 50.0], 600.0), xs(&source, "stroke")), "the target's own x");
        assert!(target.font().unwrap().outline("xacute", "m01").is_ok());
        run(&mut target, "edit.undo", json!({}));
        assert_eq!(target.font().unwrap(), &before, "one step");
    }

    // Without it, or in a letter of the font, a base glyph comes along or is named.
    let both = run(&mut source, "edit.copy", json!({"glyphs": ["xacute", "acutecomb"]}));
    let r = run(&mut target, "edit.pasteSpecial", json!({"mode": "selected", "targets": ["a"], "json": both["json"]}));
    assert_eq!(strings(&r["baseGlyphs"]), ["acutecomb", "stroke"], "{r}");
    run(&mut target, "edit.undo", json!({}));
    let r = run(&mut target, "edit.pasteSpecial", json!({"mode": "sameName", "parts": ["width"], "json": copied["json"]}));
    assert_eq!(strings(&r["baseGlyphs"]), ["acutecomb", "stroke"], "{r}");
    run(&mut target, "edit.undo", json!({}));
    let mut old: Value = serde_json::from_str(copied["json"].as_str().unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("parts").unwrap();
    for (command, params) in [
        ("edit.pasteSpecial", json!({"mode": "sameName", "json": old.to_string()})),
        ("edit.paste", json!({"glyph": "a", "intoGlyph": true, "json": copied["json"]})),
    ] {
        let r = run(&mut target, command, params);
        assert!(r["warnings"].to_string().contains("`acutecomb`"), "{command}: {r}");
        run(&mut target, "edit.undo", json!({}));
    }
    assert_eq!(target.font().unwrap(), &before);

    // The code point of another glyph stays with it.
    run(&mut target, "glyph.newGlyph", json!({"name": "mark", "unicodes": ["0301"]}));
    let r = run(&mut target, "edit.paste", json!({"json": copied["json"]}));
    assert!(glyph(&target, "acutecomb").unicodes.is_empty());
    assert!(r["warnings"].to_string().contains("`mark`"), "{r}");
}

/// A master without a partner in the other font is named, on either side.
#[test]
fn pasting_names_the_masters_without_a_partner() {
    let mut source = weights(&[("a", "Light", 100.0), ("b", "Regular", 400.0), ("c", "Poster", 900.0)]);
    let copied = run(&mut source, "edit.copy", json!({"glyphs": ["A"]}));
    let mut target = weights(&[("a", "Light", 100.0), ("b", "Regular", 400.0), ("d", "Bold", 700.0)]);
    let r = run(&mut target, "edit.paste", json!({"json": copied["json"]}));
    let said = r["warnings"].to_string();
    assert!(said.contains("`Poster`") && said.contains("`Bold`") && !said.contains("`Regular`"), "{r}");
}

#[test]
fn new_glyphs_take_the_default_layer_width() {
    use glyphcraft_engine::model::Param;
    use glyphcraft_engine::model::plist::{Number, Value as PValue};
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        m.params.0.push(Param::new("Default Layer Width", PValue::String("cyrillic: 430".into())));
        Arc::make_mut(&mut font.masters).push(m);
        let params = &mut Arc::make_mut(&mut font.info).params;
        params.0.push(Param::new("Default Layer Width", PValue::Number(Number::int(520))));
        params.0.push(Param::new("Default Layer Width", PValue::String("cyrillic: 400".into())));
        Ok(())
    })
    .unwrap();
    let widths = |s: &Session, name: &str| glyph(s, name).layers.iter().map(|l| (l.id.clone(), l.width)).collect::<Vec<_>>();
    let both = |a: f64, b: f64| vec![("m01".to_string(), a), ("m02".to_string(), b)];
    run(&mut s, "glyph.addGlyphs", json!({"text": "be-cy eth uni4E00"}));
    assert_eq!(widths(&s, "be-cy"), both(400.0, 430.0), "the script's entry, the master's first");
    assert_eq!(widths(&s, "eth"), both(520.0, 520.0), "the entry without a script");
    run(&mut s, "glyph.newGlyph", json!({"name": "ve-cy"}));
    assert_eq!(widths(&s, "ve-cy"), both(400.0, 430.0));
    run(&mut s, "glyph.newGlyph", json!({"name": "ge-cy", "width": 250}));
    assert_eq!(widths(&s, "ge-cy"), both(250.0, 250.0), "a stated width wins");
    // Without the parameter, the built-in widths.
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.serif"}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "uni4E00 be-cy A.full wavedash u20000 a-kata.half"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "A.full.alt"}));
    let first = |s: &Session, name: &str| glyph(s, name).layers[0].width;
    let east_asian = ["A.full", "wavedash", "u20000", "A.full.alt", "a-kata.half"].map(|name| first(&s, name));
    assert_eq!(east_asian, [1000.0, 1000.0, 1000.0, 1000.0, 500.0], "full and half width forms, whatever their script");
    assert_eq!([first(&s, "_corner.serif"), first(&s, "uni4E00"), first(&s, "be-cy")], [200.0, 1000.0, 600.0]);
}

/// Every way a letter comes in empty gives it the built-in width in the font's units; a stated width and the parameter
/// stay as they are given.
#[test]
fn the_width_of_a_new_glyph_follows_the_units_per_em() {
    use glyphcraft_engine::model::Param;
    use glyphcraft_engine::model::plist::{Number, Value as PValue};
    for (units, letter, han, corner) in
        [(1000, 600.0, 1000.0, 200.0), (2000, 1200.0, 2000.0, 400.0), (2048, 1229.0, 2048.0, 410.0), (16, 10.0, 16.0, 3.0)]
    {
        let font_of = |param: Option<i64>| {
            let mut s = Session::with_document();
            s.edit("setup", |font| {
                font.units_per_em = units;
                let params = &mut Arc::make_mut(&mut font.info).params;
                params.0.extend(param.map(|width| Param::new("Default Layer Width", PValue::Number(Number::int(width)))));
                Ok(())
            })
            .unwrap();
            s
        };
        let width = |s: &Session, name: &str| glyph(s, name).layers[0].width;
        let mut s = font_of(None);
        run(&mut s, "glyph.addGlyphs", json!({"text": "Bhook uni4E00 acutecomb"}));
        run(&mut s, "glyph.newGlyph", json!({"name": "bhook"}));
        run(&mut s, "glyph.newGlyph", json!({"name": "_corner.serif"}));
        run(&mut s, "glyph.newGlyph", json!({"name": "stated", "width": 250}));
        let all = ["Bhook", "bhook", "acutecomb", "uni4E00", "_corner.serif", "stated"].map(|name| width(&s, name));
        assert_eq!(all, [letter, letter, letter, han, corner, 250.0], "{units} units per em");
        let mut s = font_of(Some(520));
        run(&mut s, "glyph.addGlyphs", json!({"text": "Bhook"}));
        assert_eq!(width(&s, "Bhook"), 520.0, "the parameter, {units} units per em");
    }
}

#[test]
fn add_glyphs_existing_names_ask_keep_replace_cancel() {
    let mut s = Fixture::Drawn.session();
    let before = s.doc().unwrap().font.clone();
    for answer in ["ask", "cancel"] {
        let r = run(&mut s, "glyph.addGlyphs", json!({"text": "A Ccedilla", "onExisting": answer}));
        assert_eq!((strings(&r["added"]), strings(&r["existing"])), (vec![], vec!["A".to_string()]), "{answer}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{answer} changes nothing");
    }
    // Without a clash, ask adds as usual.
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "Eth", "onExisting": "ask"}));
    assert_eq!(strings(&r["added"]), ["Eth"]);
    run(&mut s, "edit.undo", json!({}));

    let a_before = glyph(&s, "A");
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "A Ccedilla"}));
    assert_eq!((strings(&r["added"]), strings(&r["existing"])), (vec!["Ccedilla".to_string()], vec!["A".to_string()]), "keep is the default");
    assert!(Arc::ptr_eq(&a_before, &glyph(&s, "A")));
    run(&mut s, "edit.undo", json!({}));

    let at = names(&s).iter().position(|n| n == "A").unwrap();
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "A Ccedilla", "onExisting": "replace"}));
    assert_eq!((strings(&r["added"]), strings(&r["replaced"])), (vec!["Ccedilla".to_string()], vec!["A".to_string()]));
    let a = glyph(&s, "A");
    assert!(a.layers.iter().all(|l| l.shapes.is_empty()), "a fresh empty glyph");
    assert_eq!((a.unicodes.as_slice(), a.layers[0].width), (&[0x41][..], 600.0));
    assert_eq!(names(&s).iter().position(|n| n == "A"), Some(at), "in the old glyph's place");
}

#[test]
fn add_glyphs_ranges_at_the_cap_and_hostile_text() {
    let mut s = Session::with_document();
    let before = s.font().unwrap().glyphs.len();
    // Plane 14 spans exactly 65,536 code points; only the assigned ones become glyphs.
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "uE0000:uEFFFF"}));
    let added = r["added"].as_array().unwrap().len();
    assert!(added > 300 && added < 400, "{added}");
    assert_eq!(s.font().unwrap().glyphs.len(), before + added);

    let font = s.doc().unwrap().font.clone();
    for text in ["uE0000:uF0000".to_string(), "uni0000:u10FFFF".to_string(), "a ".repeat(500_000), "a ".repeat(70_000)] {
        let e = s.execute("glyph.addGlyphs", &json!({"text": text})).unwrap_err().to_string();
        assert!(e.contains("limit"), "{e}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &font));
    }
    assert!(s.execute("glyph.addGlyphs", &json!({"text": " \n\t"})).is_err());
    assert!(s.execute("glyph.addGlyphs", &json!({"text": "A", "onExisting": "merge"})).is_err());
}

#[test]
fn duplicate_glyph_names_copies_with_counter_suffixes() {
    let mut s = Fixture::Drawn.session();
    let r = run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["A", "O"]}));
    assert_eq!(strings(&r["glyphs"]), ["A.001", "O.001"]);
    let r = run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["A"]}));
    assert_eq!(strings(&r["glyphs"]), ["A.002"]);
    let order = names(&s);
    let a = order.iter().position(|n| n == "A").unwrap();
    assert_eq!(order[a + 1..a + 3], ["A.002".to_string(), "A.001".to_string()], "each copy right after its original");
    let copy = glyph(&s, "A.001");
    assert!(copy.unicodes.is_empty(), "the copy has no code points");
    assert_eq!(copy.layers, glyph(&s, "A").layers, "and the same drawing");
    let r = run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["A"], "suffix": "ss01"}));
    assert_eq!(strings(&r["glyphs"]), ["A.ss01"]);
    let r = run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["A"], "suffix": ".ss01"}));
    assert_eq!(strings(&r["glyphs"]), ["A.ss01.001"]);
    assert!(s.execute("glyph.duplicateGlyph", &json!({"glyphs": ["A"], "suffix": "a b"})).is_err());
}

fn feature(s: &Session, tag: &str) -> String {
    s.font().unwrap().features.features.iter().filter(|e| e.name == tag).map(|e| e.code.clone()).collect()
}

/// A letter and its form are one step: the glyph, and the feature that changes the letter into it. The next form of the
/// letter takes the next set, one of a form is one more of the letter.
#[test]
fn an_alternate_is_a_glyph_and_the_feature_that_switches_it_on() {
    let mut s = Fixture::Drawn.session();
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "glyph.makeAlternate", json!({"glyphs": ["O"]}));
    assert_eq!((strings(&r["glyphs"]), &r["feature"], &r["added"]), (vec!["O.ss01".to_string()], &json!("ss01"), &json!(true)));
    assert_eq!((glyph(&s, "O.ss01").layers.clone(), feature(&s, "ss01").trim()), (glyph(&s, "O").layers.clone(), "sub O by O.ss01;"));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo takes the glyph and the feature back");

    run(&mut s, "edit.redo", json!({}));
    let r = run(&mut s, "glyph.makeAlternate", json!({"glyphs": ["O.ss01"]}));
    assert_eq!((strings(&r["glyphs"]), feature(&s, "ss02").trim()), (vec!["O.ss02".to_string()], "sub O by O.ss02;"));
    run(&mut s, "glyph.makeAlternate", json!({"glyphs": ["A"]}));
    let both = feature(&s, "ss01");
    assert!(both.contains("sub O by O.ss01;") && both.contains("sub A by A.ss01;"), "{both}");
    assert!(s.execute("glyph.makeAlternate", &json!({"glyphs": ["O", "O.ss01"]})).is_err(), "two forms of one letter at once");
}

/// A form is read by its rule: what it stands for, and the set that would hide it. salt repeats the first set and is not named.
#[test]
fn an_alternate_is_read_by_its_glyph_and_by_its_letter() {
    let mut s = Fixture::Drawn.session();
    for glyph in ["O", "O.ss01"] {
        run(&mut s, "glyph.makeAlternate", json!({"glyphs": [glyph]}));
    }
    run(&mut s, "font.features.addFeature", json!({"tag": "salt", "code": "sub O by O.ss01;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": "sub A by O;"}));
    let first = json!({"glyph": "O.ss01", "of": "O", "feature": "ss01", "over": []});
    let second = json!({"glyph": "O.ss02", "of": "O", "feature": "ss02", "over": ["ss01"]});
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O.ss01"})), json!({"alternate": first, "forms": []}));
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O.ss02"})), json!({"alternate": second, "forms": []}));
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O"})), json!({"alternate": null, "forms": [first, second]}), "calt is no choice");
    assert!(s.execute("glyph.alternate", &json!({"glyph": "nothing"})).is_err());
}

/// Of rules by hand only those count that show a form wherever the letter stands: not the second glyph of a choice, nor a rule for
/// one script. A set hides another by where its rule stands, not by its number.
#[test]
fn an_alternate_is_read_from_rules_written_by_hand() {
    let mut s = Fixture::Drawn.session();
    for name in ["O.x", "O.y", "O.z", "A.x"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    for (tag, code) in
        [("ss05", "script cyrl; sub O by O.z;"), ("ss02", "sub [A O] by [A.x O.x];"), ("ss01", "sub O by O.z;"), ("salt", "sub O from [O.x O.y];")]
    {
        run(&mut s, "font.features.addFeature", json!({"tag": tag, "code": code}));
    }
    let x = json!({"glyph": "O.x", "of": "O", "feature": "ss02", "over": []});
    let z = json!({"glyph": "O.z", "of": "O", "feature": "ss01", "over": ["ss02"]});
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O.x"}))["alternate"], x);
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O.y"}))["alternate"], Value::Null, "salt shows O.x");
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O"}))["forms"], json!([x, z]));
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "A.x"}))["alternate"]["of"], "A");
}

/// The lookups of one feature apply one after the other: what stands at the end is the form, and what stands between shows nowhere.
#[test]
fn an_alternate_is_what_the_last_lookup_of_its_set_makes() {
    let mut s = Fixture::Drawn.session();
    for name in ["O.x", "O.y"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    let code = "lookup one { sub O by O.x; } one;\nlookup two { sub O.x by O.y; } two;";
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": code}));
    let y = json!({"glyph": "O.y", "of": "O", "feature": "ss01", "over": []});
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O"}))["forms"], json!([y]));
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O.y"}))["alternate"], y);
    assert_eq!(run(&mut s, "glyph.alternate", json!({"glyph": "O.x"}))["alternate"], Value::Null);
}

/// A letter that very many features change is told of with a part of them.
#[test]
fn the_forms_of_a_letter_have_a_limit() {
    let mut s = Fixture::Drawn.session();
    s.edit("features", |f| {
        let one = |at: usize| Snippet {
            name: format!("x{at:03}"),
            code: format!("sub A by {};", if at.is_multiple_of(2) { "O" } else { "H" }),
            ..Default::default()
        };
        Arc::make_mut(&mut f.features).features.extend((0..900).map(one));
        Ok(())
    })
    .unwrap();
    let read = run(&mut s, "glyph.alternate", json!({"glyph": "A"}));
    let forms = read["forms"].as_array().unwrap();
    assert_eq!(forms.len(), 64);
    assert!(forms.iter().all(|form| form["over"].as_array().unwrap().len() <= 64));
}

/// A set written by hand keeps its code and gets a rule; one that has a rule for the letter, one that is turned off and
/// one with a name of its own are left alone.
#[test]
fn an_alternate_goes_into_the_first_set_that_is_free_for_it() {
    let mut s = Fixture::Drawn.session();
    for name in ["O.round", "B.wide"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    for (tag, code) in
        [("ss01", "sub O by O.round;"), ("ss02", "sub B by B.wide;"), ("ss03", "sub B by B.wide;"), ("ss04", "# mine\nsub B by B.wide;")]
    {
        run(&mut s, "font.features.addFeature", json!({"tag": tag, "code": code}));
    }
    s.edit("a set turned off and one with a name", |f| {
        for entry in &mut Arc::make_mut(&mut f.features).features {
            entry.disabled = entry.name == "ss02";
            if entry.name == "ss03" {
                entry.labels.push(Localized { language: "dflt".into(), value: "Wide".into(), extra: Default::default() });
            }
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.makeAlternate", json!({"glyphs": ["O", "A"]}));
    assert_eq!((strings(&r["glyphs"]), &r["added"]), (vec!["O.ss04".to_string(), "A.ss04".to_string()], &json!(false)));
    let code = feature(&s, "ss04");
    assert!(code.starts_with("# mine\nsub B by B.wide;") && code.contains("sub [O A] by [O.ss04 A.ss04];"), "{code}");
    let e = s.execute("glyph.makeAlternate", &json!({"glyphs": ["O"], "set": 1})).unwrap_err().to_string();
    assert!(e.contains("already changes `O`"), "{e}");
    let r = run(&mut s, "glyph.makeAlternate", json!({"glyphs": ["O"], "set": 3}));
    assert_eq!(strings(&r["glyphs"]), ["O.ss03"], "a set with a name is used when it is asked for");
}

/// A font where B uses A as a component (moved 10 units right) and C's left metrics key is `=A`.
fn font_with_references() -> Session {
    let mut s = Fixture::Drawn.session();
    s.edit("references", |f| {
        f.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(Component::new("A", 10.0, 0.0)));
        f.glyph_mut("C")?.info.metrics_keys.left = Some("=A".into());
        f.glyph_mut("D")?.info.metrics_keys.right = Some("=O-4".into());
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn remove_glyph_asks_about_components_and_metrics_keys() {
    let mut s = font_with_references();
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("glyph.removeGlyph", &json!({"glyphs": ["A"]})).unwrap_err().to_string();
    assert!(e.contains("`components`") && e.contains("`metricsKeys`") && e.contains("`B`") && e.contains("`C`"), "{e}");
    let e = s.execute("glyph.removeGlyph", &json!({"glyphs": ["A"], "components": "remove"})).unwrap_err().to_string();
    assert!(!e.contains("`components`") && e.contains("`metricsKeys`"), "{e}");
    let r = run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "confirm": false}));
    assert_eq!(r["needs"], json!(["components", "metricsKeys"]));
    assert_eq!(r["usedAsComponent"], json!([{"glyph": "B", "layer": "m01", "component": "A"}]));
    assert_eq!(r["metricsKeys"], json!([{"glyph": "C", "key": "left", "value": "=A"}]));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

    // Remove and keep.
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "components": "remove", "metricsKeys": "keep"}));
    assert!(s.font().unwrap().glyph("A").is_none());
    assert!(glyph(&s, "B").layers[0].shapes.is_empty());
    assert_eq!(glyph(&s, "C").info.metrics_keys.left.as_deref(), Some("=A"));
    run(&mut s, "edit.undo", json!({}));

    // Decompose and dissolve.
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "components": "decompose", "metricsKeys": "dissolve"}));
    let (b, _) = xs(&s, "B");
    assert_eq!(min_max(&b), (70.0, 570.0), "A's outline, moved with the component");
    assert!(!glyph(&s, "B").layers[0].shapes.iter().any(|sh| matches!(sh, Shape::Component(_))));
    assert_eq!(glyph(&s, "C").info.metrics_keys.left, None);

    // A key with arithmetic names its glyph too.
    let r = run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["O"], "confirm": false}));
    assert_eq!(r["metricsKeys"], json!([{"glyph": "D", "key": "right", "value": "=O-4"}]));
    // Nothing to ask: no answer needed.
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["Z"]}));
    assert!(s.font().unwrap().glyph("Z").is_none());
}

/// The rules written by hand that name a letter are told before it goes, wherever they stand; automatic ones are written
/// again without it.
#[test]
fn remove_glyph_names_the_rules_that_use_it() {
    let mut s = Fixture::Drawn.session();
    s.edit("rules", |f| {
        let code = |name: &str, code: &str, automatic| Snippet { name: name.into(), code: code.into(), automatic, ..Snippet::default() };
        let features = Arc::make_mut(&mut f.features);
        features.prefixes.push(code("Languages", "# A\nlanguagesystem DFLT dflt;", false));
        features.classes.push(code("Round", "O C", false));
        features.features.push(code("liga", "sub B by C;\nsub A by O;", false));
        features.features.push(code("ss01", "sub A by B;", true));
        Ok(())
    })
    .unwrap();
    let before = s.doc().unwrap().font.clone();
    for (glyphs, told) in [
        (vec!["A"], vec![("A", "feature `liga`, line 2")]),
        (vec!["O"], vec![("O", "class `Round`, line 1"), ("O", "feature `liga`, line 2")]),
        (vec!["A", "B"], vec![("B", "feature `liga`, line 1"), ("A", "feature `liga`, line 2")]),
        (vec!["Z"], vec![]),
    ] {
        let r = run(&mut s, "glyph.removeGlyph", json!({"glyphs": glyphs, "confirm": false}));
        let told: Vec<Value> = told.into_iter().map(|(name, place)| json!({"name": name, "place": place})).collect();
        assert_eq!(r["usedInCode"], json!(told), "{glyphs:?}");
    }
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "asking changes nothing");
}

#[test]
fn remove_glyph_keeps_the_kerning_pairs_that_name_it() {
    let mut s = Fixture::Drawn.session();
    s.edit("kerning", |f| {
        let k = Arc::make_mut(&mut f.kerning);
        k.ltr.set("m01", "A", "V", -40.0);
        k.ltr.set("m01", "@MMK_L_T", "A", -30.0);
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().kerning.clone();
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "components": "remove", "metricsKeys": "keep"}));
    assert!(s.font().unwrap().glyph("A").is_none());
    assert_eq!(s.font().unwrap().kerning, before, "pairs naming A stay as obsolete pairs");
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("A").is_some());
}

/// Twice the signed area of each path of `name`'s first layer (positive: counter-clockwise).
fn path_areas(s: &Session, name: &str) -> Vec<f64> {
    let g = glyph(s, name);
    g.layers[0]
        .shapes
        .iter()
        .filter_map(|sh| if let Shape::Path(p) = sh { Some(p) } else { None })
        .map(|p| {
            let n = &p.nodes;
            (0..n.len()).map(|i| n[i].x * n[(i + 1) % n.len()].y - n[(i + 1) % n.len()].x * n[i].y).sum()
        })
        .collect()
}

#[test]
fn decomposing_a_mirrored_component_keeps_the_outline_direction() {
    let mut s = Fixture::Drawn.session();
    s.edit("mirrored", |f| {
        let mut mirrored = Component::new("A", 0.0, 0.0);
        mirrored.transform = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 600.0, 0.0]);
        f.glyph_mut("E")?.layers[0].shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(mirrored)];
        Ok(())
    })
    .unwrap();
    let a = path_areas(&s, "A");
    assert!(!a.is_empty());
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "components": "decompose"}));
    let e = path_areas(&s, "E");
    assert_eq!(e.len(), 2 * a.len());
    for (area, original) in e.iter().zip(a.iter().chain(a.iter())) {
        assert!(area.signum() == original.signum() && (area.abs() - original.abs()).abs() < 1e-6, "{e:?} from {a:?}");
    }
}

/// A new mark is as wide as the marks of the font are, and stands on its letter when it is drawn there.
#[test]
fn a_new_mark_takes_the_width_of_the_marks_of_the_font() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb", "width": 0}));
    run(&mut s, "path.addPath", json!({"glyph": "acutecomb", "nodes": [{"x": -50, "y": 550}, {"x": 50, "y": 550}, {"x": 0, "y": 700}]}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "gravecomb dotbelowcomb.case acute iacute"}));
    let of = |name: &str| {
        let layer = glyph(&s, name).layers[0].clone();
        (layer.width, layer.anchors.iter().map(|a| (a.name.clone(), a.x)).collect::<Vec<_>>())
    };
    assert_eq!(of("gravecomb"), (0.0, vec![("_top".to_string(), 0.0), ("top".to_string(), 0.0)]));
    assert_eq!(of("dotbelowcomb.case"), (0.0, vec![("_bottom".to_string(), 0.0), ("bottom".to_string(), 0.0)]));
    assert_eq!(of("acute"), (600.0, vec![]), "it stands by itself");
    assert_eq!(components(&s, "iacute"), ["idotless", "acutecomb"]);
}

#[test]
fn add_to_font_adds_database_names() {
    let mut s = Session::with_document();
    let r = run(&mut s, "glyphInfo.addToFont", json!({"names": ["Ccedilla", "A", "Ccedilla"]}));
    assert_eq!((strings(&r["added"]), strings(&r["existing"])), (vec!["Ccedilla".to_string()], vec!["A".to_string()]));
    assert_eq!(glyph(&s, "Ccedilla").unicodes, [0xC7]);
    assert!(s.execute("glyphInfo.addToFont", &json!({"names": ["bad name"]})).is_err());
    // A composite whose parts the font has is built from them.
    run(&mut s, "glyphInfo.addToFont", json!({"names": ["acutecomb"]}));
    let r = run(&mut s, "glyphInfo.addToFont", json!({"names": ["aacute"]}));
    assert_eq!(strings(&r["composed"]), ["aacute"]);
    assert_eq!(components(&s, "aacute"), ["a", "acutecomb"]);
}

#[test]
fn copy_and_paste_whole_glyphs_into_a_font_that_has_the_names() {
    let mut source = Fixture::Drawn.session();
    let copied = run(&mut source, "edit.copy", json!({"glyphs": ["A", "extra"]}));
    let text = copied["json"].as_str().unwrap().to_string();
    assert_eq!(strings(&copied["glyphs"]), ["A", "extra"]);

    let mut s = Session::with_document();
    let r = run(&mut s, "edit.paste", json!({"json": text}));
    assert_eq!(r["flavour"], "glyphs");
    assert_eq!(strings(&r["glyphs"]), ["A.001", "extra"]);
    assert_eq!(r["renamed"], json!([{"from": "A", "to": "A.001"}]));
    assert!(glyph(&s, "A").layers[0].shapes.is_empty(), "the glyph already there is untouched");
    let pasted = glyph(&s, "A.001");
    assert!(pasted.unicodes.is_empty(), "a renamed glyph drops its code points");
    assert_eq!(xs(&s, "A.001"), xs(&source, "A"));
    assert_eq!(glyph(&s, "extra").unicodes, [0xE000]);
    // One undo step.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("A.001").is_none() && s.font().unwrap().glyph("extra").is_none());
    // The same text through `text`, pasted twice: A.001, then A.002.
    run(&mut s, "edit.paste", json!({"text": text}));
    let r = run(&mut s, "edit.paste", json!({"text": text}));
    assert_eq!(strings(&r["glyphs"]), ["A.002", "extra.001"]);
    // Damaged text is refused.
    let broken = text.replace("\"glyphs\":[", "\"glyphs\":7,\"x\":[");
    assert!(s.execute("edit.paste", &json!({"json": broken})).is_err());
}

/// A font with these masters, (id, name, place on the weight axis), in which the A of each is a bar as wide as its place.
fn weights(masters: &[(&str, &str, f64)]) -> Session {
    let mut s = Session::with_document();
    s.edit("masters", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.default_master()?.clone();
        let axes = font.axes.clone();
        let master =
            |(id, name, at): &(&str, &str, f64)| Master { id: (*id).into(), name: (*name).into(), location: axes.at([*at]), ..first.clone() };
        *Arc::make_mut(&mut font.masters) = masters.iter().map(master).collect();
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            g.layers = masters.iter().map(|(id, ..)| Layer::new(*id, 600.0)).collect();
            if g.name == "A" {
                for (layer, (.., at)) in g.layers.iter_mut().zip(masters) {
                    layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, *at, 700.0))];
                }
            }
        }
        Ok(())
    })
    .unwrap();
    s
}

/// How wide the first shape is on the layer of each master of the font; 0 where there is none.
fn bars(s: &Session, name: &str) -> Vec<(String, f64)> {
    let g = glyph(s, name);
    let wide = |id: &str| match g.layers.iter().find(|l| l.id == id).and_then(|l| l.shapes.first()) {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(0.0, f64::max),
        _ => 0.0,
    };
    s.font().unwrap().masters.iter().map(|m| (m.name.clone(), wide(&m.id))).collect()
}

/// Fonts that have nothing to do with each other all call their masters m01, m02 and so on.
#[test]
fn a_glyph_from_another_font_goes_by_the_place_and_name_of_the_masters_and_not_by_their_ids() {
    let copy = |s: &mut Session| run(s, "edit.copy", json!({"glyphs": ["A"]}))["json"].clone();
    let text = copy(&mut weights(&[("m01", "Light", 100.0), ("m02", "Bold", 700.0)]));
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str, f64)], &'a [(&'a str, f64)]);
    let cases: [Case; 6] = [
        ("the other order", &[("m01", "Bold", 700.0), ("m02", "Light", 100.0)], &[("Bold", 700.0), ("Light", 100.0)]),
        ("the same places under other names", &[("m01", "Fat", 700.0), ("m02", "Fine", 100.0)], &[("Fat", 700.0), ("Fine", 100.0)]),
        ("the same names at other places", &[("m01", "Bold", 720.0), ("m02", "Light", 90.0)], &[("Bold", 700.0), ("Light", 100.0)]),
        ("one of them alone", &[("m01", "Bold", 700.0)], &[("Bold", 700.0)]),
        ("a place that means another weight there", &[("m01", "Light", 700.0), ("m02", "Bold", 1300.0)], &[("Light", 100.0), ("Bold", 700.0)]),
        ("nothing in common", &[("a", "Thin", 50.0), ("b", "Black", 900.0)], &[("Thin", 100.0), ("Black", 700.0)]),
    ];
    for (what, masters, expected) in cases {
        let expected: Vec<(String, f64)> = expected.iter().map(|(name, wide)| (name.to_string(), *wide)).collect();
        let mut s = weights(masters);
        let r = run(&mut s, "edit.paste", json!({"json": text}));
        assert_eq!(bars(&s, r["glyphs"][0].as_str().unwrap()), expected, "Paste: {what}");
        run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "selected", "targets": ["B"]}));
        assert_eq!(bars(&s, "B"), expected, "Paste Special: {what}");
    }

    // Paste After gives one layer its own.
    let mut s = weights(&[("m01", "Bold", 700.0), ("m02", "Light", 100.0)]);
    run(&mut s, "edit.pasteAfter", json!({"glyph": "B", "layer": "m02", "json": text}));
    run(&mut s, "edit.pasteAfter", json!({"glyph": "C", "layer": "m01", "json": text}));
    let right = |s: &Session, name: &str, nth: usize| bars(s, name)[nth].1 - 600.0;
    assert_eq!((right(&s, "B", 1), right(&s, "C", 0)), (100.0, 700.0));

    // In the document it was copied in a master is the same one wherever it stands and whatever it is called by now.
    let mut s = weights(&[("m01", "Light", 100.0), ("m02", "Bold", 700.0)]);
    let text = copy(&mut s);
    s.edit("swap", |font| {
        let axes = font.axes.clone();
        for (master, (name, at)) in Arc::make_mut(&mut font.masters).iter_mut().zip([("Bold", 700.0), ("Light", 100.0)]) {
            (master.name, master.location) = (name.into(), axes.at([at]));
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "selected", "targets": ["B"]}));
    assert_eq!(bars(&s, "B"), bars(&s, "A"));
}

#[test]
fn paste_special_modes_and_parts() {
    let mut source = Fixture::Drawn.session();
    source
        .edit("groups and keys", |f| {
            let mut a = f.glyph_mut("A")?;
            a.kern_groups.left = Some("A".into());
            a.info.metrics_keys.right = Some("=H".into());
            Ok(())
        })
        .unwrap();
    let text = run(&mut source, "edit.copy", json!({"glyphs": ["A", "O", "extra"]}))["json"].as_str().unwrap().to_string();
    let special = |s: &mut Session, p: Value| {
        let mut p = p;
        p["json"] = json!(text);
        run(s, "edit.pasteSpecial", p)
    };

    // Glyphs With Same Name: A and O overwritten whole (names and code points kept), extra added.
    let mut s = Session::with_document();
    let r = special(&mut s, json!({"mode": "sameName"}));
    assert_eq!((strings(&r["glyphs"]), strings(&r["added"])), (vec!["A".to_string(), "O".to_string()], vec!["extra".to_string()]));
    assert_eq!(xs(&s, "A"), xs(&source, "A"));
    assert_eq!(glyph(&s, "A").unicodes, [0x41]);
    assert_eq!(glyph(&s, "A").kern_groups.left.as_deref(), Some("A"));

    // Selected Glyphs: targets in glyph order (B before Q) take A then O; extra is left over.
    let mut s = Session::with_document();
    let r = special(&mut s, json!({"mode": "selected", "targets": ["Q", "B"]}));
    assert_eq!(strings(&r["glyphs"]), ["B", "Q"]);
    assert_eq!(r["skipped"].as_array().unwrap().len(), 1);
    assert_eq!(xs(&s, "B"), xs(&source, "A"));
    assert_eq!(xs(&s, "Q"), xs(&source, "O"));
    assert!(s.font().unwrap().glyph("A").unwrap().layers[0].shapes.is_empty());

    // Parts: width alone; kerning groups; metrics keys; the active layer.
    let mut s = Session::with_document();
    special(&mut s, json!({"mode": "selected", "targets": ["H"], "parts": ["width"]}));
    assert_eq!(xs(&s, "H"), (vec![], 620.0));
    special(&mut s, json!({"mode": "selected", "targets": ["H"], "parts": ["kerningGroups", "metricsKeys"]}));
    let h = glyph(&s, "H");
    assert_eq!((h.kern_groups.left.as_deref(), h.info.metrics_keys.right.as_deref()), (Some("A"), Some("=H")));
    assert!(h.layers[0].shapes.is_empty());
    special(&mut s, json!({"mode": "selected", "targets": ["H"], "parts": ["activeLayer"]}));
    assert_eq!(xs(&s, "H"), xs(&source, "A"));

    // Side bearings: A has 60 on both sides; H is drawn from 100 to 500 in a 600 advance.
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": rect(100.0, 0.0, 500.0, 700.0)}));
    special(&mut s, json!({"mode": "selected", "targets": ["H"], "parts": ["lsb"]}));
    let (h, width) = xs(&s, "H");
    assert_eq!((min_max(&h), width), ((60.0, 460.0), 560.0), "moved left by 40, right side bearing kept");
    special(&mut s, json!({"mode": "selected", "targets": ["H"], "parts": ["rsb", "width"]}));
    assert_eq!(xs(&s, "H").1, 520.0, "the right side bearing wins over the width");

    // As Components: each copied glyph becomes a component of each target.
    let mut s = Session::with_document();
    let r = special(&mut s, json!({"mode": "asComponents", "targets": ["B", "A"]}));
    assert_eq!(strings(&r["glyphs"]), ["B", "A"]);
    let comps = |s: &Session, g: &str| -> Vec<String> {
        glyph(s, g).layers[0].shapes.iter().filter_map(|sh| if let Shape::Component(c) = sh { Some(c.glyph.clone()) } else { None }).collect()
    };
    assert_eq!(comps(&s, "B"), ["A", "O", "extra"]);
    assert_eq!(comps(&s, "A"), ["O", "extra"], "A does not get a component of itself");

    // A target without a layer for the master gets nothing, and the report says so.
    let mut s = Session::with_document();
    s.edit("no layer", |f| {
        f.glyph_mut("B")?.layers.clear();
        Ok(())
    })
    .unwrap();
    let r = special(&mut s, json!({"mode": "asComponents", "targets": ["B", "A"]}));
    assert_eq!(strings(&r["glyphs"]), ["A"], "{r}");
    assert!(r["skipped"].as_array().unwrap().iter().any(|k| k["glyph"] == "B" && k["reason"].as_str().unwrap().contains("no layer")), "{r}");

    // Refusals change nothing.
    let mut s = Session::with_document();
    let before = s.doc().unwrap().font.clone();
    for p in [
        json!({"mode": "selected"}),
        json!({"mode": "other"}),
        json!({"mode": "sameName", "parts": ["everything"]}),
        json!({"mode": "sameName", "parts": []}),
        json!({"mode": "asComponents"}),
    ] {
        let mut p = p;
        p["json"] = json!(text);
        assert!(s.execute("edit.pasteSpecial", &p).is_err(), "{p}");
    }
    assert!(s.execute("edit.pasteSpecial", &json!({"mode": "sameName", "json": "{}"})).is_err());
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

#[test]
fn removing_nested_glyphs_decomposes_them_with_their_corner_components() {
    use glyphcraft_engine::model::{Node, NodeKind, Path};
    let mut s = Fixture::Drawn.session();
    s.edit("corner and nesting", |f| {
        f.add_glyph("_corner.x", Vec::new(), 0.0)?;
        let corner = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)];
        f.glyph_mut("_corner.x")?.layers[0].shapes =
            vec![Shape::Path(Path::new(false, corner.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))];
        f.glyph_mut("A")?.layers[0].shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 400.0, 500.0))];
        f.glyph_mut("B")?.layers[0].shapes = vec![Shape::Component(Component::new("A", 10.0, 0.0))];
        f.glyph_mut("E")?.layers[0].shapes = vec![Shape::Component(Component::new("B", 0.0, 0.0)), Shape::Component(Component::new("O", 0.0, 0.0))];
        Ok(())
    })
    .unwrap();
    run(&mut s, "cornerComponent.add", json!({"glyph": "A", "points": [[0, 0]], "corner": "_corner.x"}));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A", "B"], "components": "decompose", "metricsKeys": "keep"}));
    let shapes = &glyph(&s, "E").layers[0].shapes;
    // B and, inside it, A are drawn as paths; O stays a component.
    assert!(matches!(shapes.last(), Some(Shape::Component(c)) if c.glyph == "O"), "{shapes:?}");
    let paths: Vec<&Path> = shapes.iter().filter_map(|sh| if let Shape::Path(p) = sh { Some(p) } else { None }).collect();
    assert_eq!(paths.len(), 1);
    assert!(paths[0].nodes.len() > 4, "the corner component is part of the outline: {:?}", paths[0].nodes);
    assert!(paths[0].nodes.iter().all(|n| n.x >= 50.0), "moved with B's component");
}

#[test]
fn paste_special_can_leave_the_background_out() {
    let mut source = Fixture::Drawn.session();
    run(&mut source, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 10.0, 10.0), "side": "background"}));
    let text = run(&mut source, "edit.copy", json!({"glyphs": ["A"]}))["json"].as_str().unwrap().to_string();
    let target = || {
        let mut s = Session::with_document();
        run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": rect(0.0, 0.0, 30.0, 30.0), "side": "background"}));
        s
    };
    let background = |s: &Session, g: &str| glyph(s, g).layers[0].info.background.clone();
    let own = background(&target(), "H");
    let copied = background(&source, "A");
    assert!(own.is_some() && copied.is_some() && own != copied);

    for parts in ["all", "activeLayer"] {
        let mut s = target();
        let p = json!({"json": text, "mode": "selected", "targets": ["H"], "parts": [parts], "background": false});
        run(&mut s, "edit.pasteSpecial", p);
        assert_eq!(background(&s, "H"), own, "{parts}");
        assert_eq!(xs(&s, "H"), xs(&source, "A"), "{parts}: the outline is still pasted");

        let mut s = target();
        run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "selected", "targets": ["H"], "parts": [parts]}));
        assert_eq!(background(&s, "H"), copied, "{parts}: pasted by default");
    }
    let mut s = target();
    run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "selected", "targets": ["H"], "parts": ["width"], "background": false}));
    assert_eq!(background(&s, "H"), own);

    // The glyph's own background moves with its outline when the paste changes the LSB.
    let mut s = target();
    run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": rect(200.0, 0.0, 260.0, 30.0)}));
    let left = |s: &Session| {
        let layer = &glyph(s, "H").layers[0];
        let min = |shapes: &[Shape]| {
            let paths = shapes.iter().filter_map(|shape| if let Shape::Path(p) = shape { Some(p) } else { None });
            paths.flat_map(|p| p.nodes.iter().map(|n| n.x)).fold(f64::INFINITY, f64::min)
        };
        (min(&layer.shapes), min(&layer.info.background.as_ref().unwrap().shapes))
    };
    let before = left(&s);
    run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "selected", "targets": ["H"], "parts": ["lsb"], "background": false}));
    let after = left(&s);
    assert_ne!(after.0, before.0, "the outline moved");
    assert_eq!(after.1 - after.0, before.1 - before.0, "and the background with it");

    // An added glyph gets none.
    let mut s = target();
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"]}));
    run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "sameName", "background": false}));
    assert_eq!(background(&s, "A"), None);
}

#[test]
fn paste_special_refuses_more_components_than_an_outline_may_have() {
    let mut s = Session::with_document();
    s.edit("many glyphs", |f| {
        for i in 0..710 {
            f.add_glyph(&format!("g{i}"), Vec::new(), 600.0)?;
        }
        Ok(())
    })
    .unwrap();
    let many: Vec<String> = (0..710).map(|i| format!("g{i}")).collect();
    let text = run(&mut s, "edit.copy", json!({"glyphs": many}))["json"].clone();
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("edit.pasteSpecial", &json!({"mode": "asComponents", "json": text, "targets": many})).unwrap_err();
    assert!(e.to_string().contains("components"), "{e}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

/// The fonts of a paste that would make a glyph a component of itself: `B` is built on `A`.
#[test]
fn paste_special_leaves_out_a_glyph_whose_components_would_refer_back_to_it() {
    let mut source = Session::with_document();
    source
        .edit("B on A", |f| {
            f.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
            Ok(())
        })
        .unwrap();
    let text = run(&mut source, "edit.copy", json!({"glyphs": ["B"]}))["json"].as_str().unwrap().to_string();
    let bases = |s: &Session, name: &str| -> Vec<String> {
        let g = glyph(s, name);
        g.layers[0].shapes.iter().filter_map(|sh| if let Shape::Component(c) = sh { Some(c.glyph.clone()) } else { None }).collect()
    };
    for parts in [json!(null), json!(["activeLayer"])] {
        let mut p = json!({"mode": "selected", "targets": ["A"], "json": text});
        if !parts.is_null() {
            p["parts"] = parts;
        }
        let mut s = Session::with_document();
        let r = run(&mut s, "edit.pasteSpecial", p.clone());
        assert_eq!((strings(&r["glyphs"]), r["skipped"][0]["glyph"].as_str()), (Vec::new(), Some("A")), "{r}");
        assert!(bases(&s, "A").is_empty());
        // Another target takes it.
        p["targets"] = json!(["C"]);
        assert_eq!(strings(&run(&mut s, "edit.pasteSpecial", p)["glyphs"]), ["C"]);
        assert_eq!(bases(&s, "C"), ["A"]);
    }

    // Same names: `A` on `B` here, `B` on `A` there. With `A` copied too, plain, the two fit.
    let both = run(&mut source, "edit.copy", json!({"glyphs": ["A", "B"]}))["json"].as_str().unwrap().to_string();
    for (json, pasted) in [(text, vec![]), (both, vec!["A".to_string(), "B".to_string()])] {
        let mut s = Session::with_document();
        s.edit("A on B", |f| {
            f.glyph_mut("A")?.layers[0].shapes.push(Shape::Component(Component::new("B", 0.0, 0.0)));
            Ok(())
        })
        .unwrap();
        let r = run(&mut s, "edit.pasteSpecial", json!({"mode": "sameName", "json": json}));
        assert_eq!(strings(&r["glyphs"]), pasted, "{r}");
    }
}

#[test]
fn built_characters_are_marked_to_review_in_the_step_that_builds_them() {
    let mut s = Session::with_document();
    let mark = |s: &Session, name: &str| glyph(s, name).info.review();
    run(&mut s, "glyph.addGlyphs", json!({"text": "acutecomb eacute myGlyph"}));
    assert_eq!(mark(&s, "eacute"), Some(Review::ToReview));
    assert_eq!(mark(&s, "myGlyph"), None, "an empty glyph is no proposal");
    // The same components again propose nothing new.
    run(&mut s, "glyph.setReview", json!({"glyphs": ["eacute"], "review": "reviewed"}));
    run(&mut s, "glyph.createComposite", json!({"glyph": "eacute"}));
    assert_eq!(mark(&s, "eacute"), Some(Review::Reviewed));
    // A component placed by hand is none.
    run(&mut s, "glyph.addComponent", json!({"glyph": "myGlyph", "component": "e"}));
    assert_eq!(mark(&s, "myGlyph"), None);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("eacute").is_none());
}

#[test]
fn paste_can_keep_the_glyphs_the_font_has() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "one.kept two.new"}));
    let copied = run(&mut s, "edit.copy", json!({"glyphs": ["one.kept", "two.new"]}));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["two.new"]}));
    let before = names(&s);
    let r = run(&mut s, "edit.paste", json!({"json": copied["json"], "onExisting": "keep"}));
    assert_eq!((strings(&r["glyphs"]), strings(&r["kept"])), (vec!["two.new".to_string()], vec!["one.kept".to_string()]));
    assert_eq!(names(&s).len(), before.len() + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), before);
}

/// A glyph with a name nobody knows is of the kind of the letter it is built of, so that it stands with the letters, and one
/// nothing is known of is found under Other.
#[test]
fn a_built_glyph_with_an_unknown_name_is_of_the_kind_of_its_base() {
    let mut s = Session::with_document();
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "acutecomb verticallineabovecomb A+verticallineabovecomb=Avlineabove"}));
    assert_eq!(strings(&r["added"]), ["acutecomb", "verticallineabovecomb", "Avlineabove"], "{r}");
    let under = |s: &mut Session, entry: &str| strings(&run(s, "fontView.queryGlyphs", json!({"entries": [entry]}))["glyphs"]);
    let upper = |s: &mut Session, name: &str| under(s, "categories/Letter/Uppercase").contains(&name.to_string());
    let latin = |s: &Session, name: &str| glyph(s, name).info.script.as_deref() == Some("latin");
    assert!(upper(&mut s, "Avlineabove") && latin(&s, "Avlineabove"));

    // A copy keeps it, also one that loses the character that told it.
    run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["Avlineabove"]}));
    assert!(upper(&mut s, "Avlineabove.001"));
    s.edit("coded", |font| {
        let mut coded = Glyph::clone(font.glyph("A").unwrap());
        (coded.name, coded.unicodes) = ("mine".into(), vec![0x0041]);
        font.glyph_mut("A")?.unicodes.clear();
        font.glyphs.push(coded);
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["mine"]}));
    assert!(upper(&mut s, "mine.001") && latin(&s, "mine.001"));

    let made = run(&mut s, "glyph.makeLigature", json!({"letters": ["Avlineabove", "mine"]}));
    let ligature = glyph(&s, made["glyph"].as_str().unwrap());
    assert_eq!((ligature.info.category.as_deref(), ligature.info.sub_category.as_deref()), (Some("Letter"), Some("Ligature")), "{made}");

    // What a person said stays, and Other has what nothing is known of.
    assert!(under(&mut s, "categories/Other").is_empty());
    run(&mut s, "glyph.addGlyphs", json!({"text": "nobodyknows"}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["Avlineabove"], "category": "Symbol"}));
    run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["Avlineabove"]}));
    assert_eq!(glyph(&s, "Avlineabove.002").info.category.as_deref(), Some("Symbol"));
    assert_eq!(under(&mut s, "categories/Other"), ["nobodyknows"]);
}
