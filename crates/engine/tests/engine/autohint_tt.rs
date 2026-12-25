//! TrueType autohinting (M10.21): `autohint.tt.run`, `hint.tt.autohintGlyph` and the
//! `autohint` option of `file.exportStatic` for TrueType outlines.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as Plist;
use glyphcraft_engine::model::{Axis, Instance, Layer, Node, NodeKind, Param, Path, Shape};
use serde_json::{Value, json};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as RawGlyph;
use skrifa::raw::types::Tag;
use skrifa::{FontRef, MetadataProvider as _};

/// `l`: a stem from x 100 to 180, 0 to 700 high, on master `m01`, whose metrics give zones at
/// the baseline and the cap height. `H` is drawn 700 high too: the autohinter keeps only the
/// zones that drawn letters define, and the cap height is measured on capitals.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let stem = Shape::Path(Path::new(true, vec![n(100.0, 0.0), n(180.0, 0.0), n(180.0, 700.0), n(100.0, 700.0)]));
        font.glyph_mut("l")?.layer_mut("m01").unwrap().shapes = vec![stem];
        font.glyph_mut("H")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 550.0, 700.0))];
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn hint_count(s: &Session, glyph: &str) -> usize {
    s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap().info.hints.len()
}

/// The glyph program of `l` in a TrueType export of the session's font.
fn exported_program(s: &mut Session, autohint: bool) -> (Vec<u8>, Value) {
    let r = run(s, "file.exportStatic", json!({"outlines": "truetype", "autohint": autohint, "timestamp": 0}));
    let bytes = base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let font = FontRef::new(&bytes).unwrap();
    let gid = font.charmap().map('l').unwrap();
    let (glyf, loca) = (font.glyf().unwrap(), font.loca(None).unwrap());
    let program = match loca.get_glyf(gid, &glyf).unwrap() {
        Some(RawGlyph::Simple(g)) => g.instructions().to_vec(),
        _ => Vec::new(),
    };
    assert_eq!(font.table_data(Tag::new(b"fpgm")).is_some(), !program.is_empty());
    (program, r["fonts"][0]["warnings"].clone())
}

#[test]
fn export_static_autohints_truetype_glyphs() {
    let mut s = session();
    assert!(exported_program(&mut s, false).0.is_empty(), "no manual instructions, no program");
    let (program, warnings) = exported_program(&mut s, true);
    assert!(!program.is_empty(), "{warnings}");
}

#[test]
fn hint_tt_autohint_glyph_stores_instructions_in_one_undo_step() {
    let mut s = session();
    let before = s.font().unwrap().clone();
    for bad in [json!({}), json!({"glyphs": ["nope"]}), json!({"glyphs": ["l"], "layer": "nope"})] {
        assert!(s.execute("hint.tt.autohintGlyph", &bad).is_err(), "{bad}");
    }
    assert_eq!(*s.font().unwrap(), before, "a refusal changes nothing");

    let r = run(&mut s, "hint.tt.autohintGlyph", json!({"glyphs": ["l"]}));
    assert_eq!(r["hinted"][0]["glyph"], json!("l"), "{r}");
    // Both nodes at the baseline and both at the cap height; only heights are hinted.
    assert_eq!(hint_count(&s, "l"), 4, "{r}");
    // Stored instructions are manual ones: the export compiles them with autohinting off.
    assert!(!exported_program(&mut s, false).0.is_empty());
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(hint_count(&s, "l"), 0, "one undo step");
}

#[test]
fn autohint_tt_run_reads_options_and_control_instructions_and_refuses_bad_ones() {
    let mut s = session();
    let before = s.font().unwrap().clone();
    for bad in [
        json!({"instance": "nope"}),
        json!({"glyphs": ["l"], "options": "--hinting-limit=lots"}),
        json!({"glyphs": ["l"], "controlInstructions": "l frobnicate 1"}),
    ] {
        assert!(s.execute("autohint.tt.run", &bad).is_err(), "{bad}");
    }
    assert_eq!(*s.font().unwrap(), before, "a refusal changes nothing");

    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "options": "--dehint"}));
    assert_eq!(hint_count(&s, "l"), 0, "dehint stores nothing: {r}");
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "options": "--stem-width-mode=nnn --hinting-limit=100"}));
    assert_eq!(r["ignoredOptions"], json!(["stem-width-mode"]), "{r}");
    let plain = hint_count(&s, "l");
    assert_eq!(plain, 4);
    // A `touch` correction adds a Delta; `nodir` keeps a point out of the instructions.
    run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "controlInstructions": "l touch 2 yshift 1 @ 12"}));
    assert_eq!(hint_count(&s, "l"), plain + 1);
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "controlInstructions": "l nodir 0, 1, 2, 3"}));
    assert_eq!(hint_count(&s, "l"), 0, "{r}");

    // The instance's parameters are read when no option is given.
    s.edit("instance", |font| {
        let mut inst = Instance { name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() };
        inst.params.0.push(Param::new("TTFAutohint options", Plist::String("--dehint".into())));
        Arc::make_mut(&mut font.instances).push(inst);
        Ok(())
    })
    .unwrap();
    run(&mut s, "hint.tt.autohintGlyph", json!({"glyphs": ["l"]}));
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "instance": "Regular"}));
    assert_eq!(hint_count(&s, "l"), 0, "{r}");
}

/// Sets the TTFAutohint binary path on the font.
fn set_binary(s: &mut Session, path: &str) {
    s.edit("binary", |font| {
        let params = &mut Arc::make_mut(&mut font.info).params.0;
        params.retain(|p| p.name != "TTFAutohint binary path");
        params.push(Param::new("TTFAutohint binary path", Plist::String(path.into())));
        Ok(())
    })
    .unwrap();
}

/// Names `path` as the user's trusted ttfautohint program.
fn trust(s: &mut Session, path: &str) {
    run(s, "settings.set", json!({"id": "export.ttfAutohintBinary", "value": path}));
}

#[test]
fn a_missing_or_failing_external_autohinter_keeps_the_built_in_result_with_a_warning() {
    let mut s = session();
    let (built_in, _) = exported_program(&mut s, true);
    trust(&mut s, "/nonexistent/glyphcraft-test/ttfautohint");
    set_binary(&mut s, "/nonexistent/glyphcraft-test/ttfautohint");
    let (program, warnings) = exported_program(&mut s, true);
    assert_eq!(program, built_in);
    assert!(warnings.to_string().contains("TTFAutohint binary path"), "{warnings}");
    #[cfg(unix)]
    {
        trust(&mut s, "/bin/false");
        set_binary(&mut s, "/bin/false");
        let (program, warnings) = exported_program(&mut s, true);
        assert_eq!(program, built_in);
        assert!(warnings.to_string().contains("failed"), "{warnings}");
        // A program that hands the font back unchanged: the export writes what it returns.
        trust(&mut s, "/bin/cat");
        set_binary(&mut s, "/bin/cat");
        let (program, warnings) = exported_program(&mut s, true);
        assert_eq!(program, built_in);
        assert!(!warnings.to_string().contains("TTFAutohint binary path"), "{warnings}");
        // Without Autohint the program does not run.
        trust(&mut s, "/bin/false");
        set_binary(&mut s, "/bin/false");
        let (_, warnings) = exported_program(&mut s, false);
        assert!(!warnings.to_string().contains("TTFAutohint binary path"), "{warnings}");
    }
}

#[test]
fn a_document_naming_an_untrusted_program_or_file_arguments_runs_nothing() {
    let mut s = session();
    let (built_in, _) = exported_program(&mut s, true);
    // No trusted program: the document's binary is never started (`/bin/false` would fail).
    set_binary(&mut s, "/bin/false");
    let (program, warnings) = exported_program(&mut s, true);
    assert_eq!(program, built_in);
    let text = warnings.to_string();
    assert!(text.contains("no trusted autohinter") && !text.contains("failed"), "{text}");
    // A trusted program the document does not name is not run either.
    trust(&mut s, "/bin/true");
    let (_, warnings) = exported_program(&mut s, true);
    let text = warnings.to_string();
    assert!(text.contains("not the trusted autohinter") && !text.contains("failed"), "{text}");
    // Words that are not ttfautohint options never reach the program as file names.
    trust(&mut s, "/bin/false");
    s.edit("options", |font| {
        Arc::make_mut(&mut font.info).params.0.push(Param::new("TTFAutohint options", Plist::String("--dehint in.ttf out.ttf".into())));
        Ok(())
    })
    .unwrap();
    let (program, warnings) = exported_program(&mut s, true);
    assert_eq!(program, built_in);
    let text = warnings.to_string();
    assert!(text.contains("cannot be passed to it") && !text.contains("failed"), "{text}");
}

#[test]
fn autohint_tt_run_skips_a_locked_glyph_named_or_not() {
    let mut s = session();
    s.edit("lock", |font| {
        font.glyph_mut("l")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "autohint.tt.run", json!({}));
    assert!(r["skipped"].as_array().unwrap().iter().any(|k| k["glyph"] == "l"), "{r}");
    assert_eq!(hint_count(&s, "l"), 0);
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"]}));
    assert_eq!(r["skipped"], json!([{"glyph": "l", "reason": "the glyph is locked"}]), "{r}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a run over locked glyphs changes nothing");
}

/// A glyph of a script that has zones of its own is hinted against them, not the master's: three
/// Oriya letters 640 high (no master zone holds that) get snaps at the top as well as the baseline.
#[test]
fn hint_tt_autohint_glyph_uses_the_zones_of_the_glyphs_script() {
    use glyphcraft_engine::model::{Glyph, Layer};
    let mut s = session();
    s.edit("setup", |font| {
        for cp in [0xB05u32, 0xB06, 0xB07] {
            let mut g = Glyph::new(format!("uni{cp:04X}"));
            g.unicodes.push(cp);
            let mut layer = Layer::new("m01", 600.0);
            layer.shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, 640.0))];
            g.layers.push(layer);
            font.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "hint.tt.autohintGlyph", json!({"glyphs": ["uni0B05", "l"]}));
    let snaps = |name: &str| {
        let font = s.font().unwrap();
        font.glyph(name).unwrap().layer("m01").unwrap().info.hints.iter().filter(|h| h.kind() == Some("TTSnap")).count()
    };
    // Every node of an extreme in a zone is snapped: two at each edge.
    assert_eq!(snaps("uni0B05"), 4, "baseline and its script's top zone");
    assert_eq!(snaps("l"), 4, "baseline and cap height");
}

#[test]
fn hint_tt_autohint_glyph_hints_a_special_layer_and_leaves_the_master_layers() {
    let mut s = session();
    s.edit("special layers", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let mut bold = masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![900.0]);
        masters.push(bold);
        let mut g = font.glyph_mut("l")?;
        let layer = |id: &str| {
            let mut l = Layer::new("m01", 300.0);
            l.id = id.into();
            l.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 220.0, 700.0))];
            l
        };
        let mut brace = layer("brace");
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        g.layers.push(brace);
        g.layers.push(layer("backup"));
        Ok(())
    })
    .unwrap();
    let count = |s: &Session, id: &str| s.font().unwrap().glyph("l").unwrap().layers.iter().find(|l| l.id == id).unwrap().info.hints.len();
    let before = s.font().unwrap().clone();
    assert!(s.execute("hint.tt.autohintGlyph", &json!({"glyphs": ["l"], "layer": "nope"})).is_err());
    assert_eq!(*s.font().unwrap(), before, "a refusal changes nothing");

    for id in ["brace", "backup"] {
        let r = run(&mut s, "hint.tt.autohintGlyph", json!({"glyphs": ["l"], "layer": id}));
        assert_eq!(r["hinted"][0]["layer"], json!(id), "{r}");
        assert!(count(&s, id) > 0, "{id}");
    }
    assert_eq!(count(&s, "m01"), 0, "the master layer is unchanged");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&s, "backup"), 0, "one undo step");
    assert!(count(&s, "brace") > 0);
}

/// `autohint.tt.run` with an instance at another value of a discrete axis hints the layers whose
/// instructions that instance exports.
#[test]
fn autohinting_for_an_italic_instance_hints_the_italic_hint_master() {
    let mut s = session();
    s.edit("italic", |font| {
        font.axes = vec![Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![0.0]);
        let mut italic = masters[0].clone();
        (italic.id, italic.name, italic.location) = ("m02".into(), "Italic".into(), PerAxis::as_read(vec![1.0]));
        masters.push(italic);
        for name in ["l", "H"] {
            let mut g = font.glyph_mut(name)?;
            let mut layer = g.layer("m01").unwrap().clone();
            (layer.id, layer.master) = ("m02".into(), "m02".into());
            g.layers.push(layer);
        }
        let instance = |name: &str, at: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![at]), ..Instance::default() };
        font.instances = Arc::new(vec![instance("Regular", 0.0), instance("Italic", 1.0)]);
        Ok(())
    })
    .unwrap();
    let counts = |s: &Session| ["m01", "m02"].map(|m| s.font().unwrap().glyph("l").unwrap().layer(m).unwrap().info.hints.len());
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "instance": "Italic"}));
    assert_eq!(counts(&s), [0, 4], "{r}");
    // `hintAll` false looks at the same layers.
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "instance": "Italic", "hintAll": false}));
    assert_eq!(r["skipped"][0]["glyph"], json!("l"), "{r}");
    let r = run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "instance": "Regular", "hintAll": false}));
    assert_eq!(counts(&s), [4, 4], "{r}");
    // Without an instance or a layer every hint master is hinted, in one step.
    for (command, params) in [("autohint.tt.run", json!({"glyphs": ["l"]})), ("hint.tt.autohintGlyph", json!({"glyphs": ["l"]}))] {
        run(&mut s, "hint.tt.removeHints", json!({"glyphs": ["l"]}));
        assert_eq!(counts(&s), [0, 0], "{command}");
        let r = run(&mut s, command, params);
        assert_eq!((counts(&s), &r["hinted"][1]["layer"]), ([4, 4], &json!("m02")), "{command}: {r}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(counts(&s), [0, 0], "{command}");
    }
}

/// A brace layer halfway between masters whose top zones start at 700 and 600 is drawn 650 high: it
/// reaches the top zone only when the zones are interpolated.
#[test]
fn hint_tt_autohint_glyph_interpolates_zones_only_between_masters_that_state_as_many() {
    use glyphcraft_engine::model::plist::{Array, Dict, Number, Str};
    let zones = |list: &[(&str, i64, i64)]| {
        let items = list
            .iter()
            .map(|(name, position, size)| {
                let mut d = Dict::new();
                d.insert("name", Plist::String(Str::new(*name)));
                d.insert("position", Plist::Number(Number::int(*position)));
                d.insert("size", Plist::Number(Number::int(*size)));
                Plist::Dict(d)
            })
            .collect();
        Param::new("TTFZones", Plist::Array(Array { items, ..Default::default() }))
    };
    let (base, light_top, bold_top) = (("base", 0, -16), ("top", 700, 16), ("top", 600, 16));
    for (bold_zones, snaps, warned) in [(vec![base, bold_top], 4, 0), (vec![base, bold_top, ("extra", 300, 10)], 2, 1)] {
        let mut s = session();
        s.edit("masters", |font| {
            font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
            let masters = Arc::make_mut(&mut font.masters);
            masters[0].location = PerAxis::as_read(vec![100.0]);
            let mut bold = masters[0].clone();
            bold.id = "m02".into();
            bold.name = "Bold".into();
            bold.location = PerAxis::as_read(vec![900.0]);
            masters[0].params.0.push(zones(&[base, light_top]));
            bold.params.0.push(zones(&bold_zones));
            masters.push(bold);
            let mut brace = Layer::new("m01", 300.0);
            brace.id = "brace".into();
            brace.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 220.0, 650.0))];
            brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
            font.glyph_mut("l")?.layers.push(brace);
            Ok(())
        })
        .unwrap();
        let r = run(&mut s, "hint.tt.autohintGlyph", json!({"glyphs": ["l"], "layer": "brace"}));
        let about =
            r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("TTFZones and TTFStems differ in number")).count();
        assert_eq!(about, warned, "{r}");
        let glyph = s.font().unwrap().glyph("l").unwrap();
        let hints = &glyph.layers.iter().find(|l| l.id == "brace").unwrap().info.hints;
        // Two nodes at each edge that lies in a zone.
        assert_eq!(hints.iter().filter(|h| h.kind() == Some("TTSnap")).count(), snaps, "{r}");
    }
}

/// An index in control instructions is a glyph's place in the exported font, whatever the parameters leave out or rename
/// there, for the masters and for an instance with parameters of its own.
#[test]
fn control_instructions_count_glyphs_as_the_export_does() {
    use glyphcraft_compile::{Flavour, Options, compile};
    use glyphcraft_engine::model::Target;
    use glyphcraft_engine::model::plist::Array;
    let list = |name: &str, item: &str| Param::new(name, Plist::Array(Array { items: vec![Plist::String(item.into())], ..Array::default() }));
    let index = |s: &Session, target: &Target, name: &str| {
        let made = compile(s.font().unwrap(), target, Flavour::TrueType, &Options::default()).unwrap();
        made.glyph_order.iter().position(|g| g == name).unwrap()
    };
    let master = Target::Master("m01".into());
    for (param, name) in [(list("Remove Glyphs", "H"), "l"), (list("Rename Glyphs", "l=ell"), "ell"), (list("Keep Glyphs", "l"), "l")] {
        let what = param.name.clone();
        let mut s = session();
        let before = index(&s, &master, "l");
        s.edit("parameter", |font| {
            Arc::make_mut(&mut font.info).params.0.push(param);
            Ok(())
        })
        .unwrap();
        let at = index(&s, &master, name);
        assert!(at != before || name != "l", "{what} moves the glyph");
        run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "controlInstructions": format!("{at} nodir 0, 1, 2, 3")}));
        assert_eq!(hint_count(&s, "l"), 0, "{what}: glyph {at} is `l`");
        run(&mut s, "autohint.tt.run", json!({"glyphs": ["l"], "controlInstructions": format!("{name} nodir 0, 1, 2, 3")}));
        assert_eq!(hint_count(&s, "l"), 0, "{what}: `{name}` is `l`");
    }

    let mut s = session();
    let before = index(&s, &master, "l");
    let param = list("Remove Glyphs", "H");
    s.edit("instance", |font| {
        let mut inst = Instance { name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() };
        inst.params.0.push(param);
        Arc::make_mut(&mut font.instances).push(inst);
        Ok(())
    })
    .unwrap();
    let last = s.font().unwrap().instances.len() - 1;
    let at = index(&s, &Target::Instance(last), "l");
    assert_ne!(at, before);
    let control = json!({"glyphs": ["l"], "instance": "Regular", "controlInstructions": format!("{at} nodir 0, 1, 2, 3")});
    run(&mut s, "autohint.tt.run", control);
    assert_eq!(hint_count(&s, "l"), 0, "the instance's own parameters count");
}
