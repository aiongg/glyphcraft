#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_features::evaluate::PairEvaluator;
use glyphcraft_model::{Anchor, Component, Font, Path, PerAxis, Shape, Snippet};
use skrifa::FontRef;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::gpos::PositionSubtables;
use skrifa::raw::types::{GlyphId16, Tag};

use crate::{Compiled, Flavour, Options, compile_ttf, plan};

/// A base with a top anchor, a stacking mark, the composite of the two (whose anchors come from
/// propagation) and a kerned pair.
fn font() -> Font {
    let mut f = Font::new("Mark Sans");
    for (name, cps, width) in [("A", vec![0x41], 600.0), ("V", vec![0x56], 600.0), ("acutecomb", vec![0x301], 0.0), ("Aacute", vec![0xC1], 600.0)] {
        if f.glyph(name).is_none() {
            f.add_glyph(name, cps, width).unwrap();
        }
    }
    {
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 600.0, 700.0)));
        a.layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
    }
    f.glyph_mut("V").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 600.0, 700.0)));
    {
        let mut m = f.glyph_mut("acutecomb").unwrap();
        m.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 500.0, 150.0, 800.0)));
        m.layers[0].anchors.push(Anchor::new("_top", 100.0, 500.0));
        m.layers[0].anchors.push(Anchor::new("top", 100.0, 800.0));
    }
    {
        let mut c = f.glyph_mut("Aacute").unwrap();
        c.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        c.layers[0].shapes.push(Shape::Component(Component::new("acutecomb", 200.0, 200.0)));
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -50.0);
    f
}

/// Each language system's features and their lookups, then each lookup's type.
fn layout(out: &Compiled) -> (Vec<String>, Vec<&'static str>) {
    let font = FontRef::new(&out.bytes).unwrap();
    let gpos = font.gpos().unwrap();
    let scripts = gpos.script_list().unwrap();
    let features = gpos.feature_list().unwrap();
    let mut systems = Vec::new();
    for record in scripts.script_records() {
        let script = record.script(scripts.offset_data()).unwrap();
        let Some(lang_sys) = script.default_lang_sys().transpose().unwrap() else { continue };
        let mut feats = Vec::new();
        for index in lang_sys.feature_indices() {
            let f = &features.feature_records()[usize::from(index.get())];
            let lookups: Vec<String> = f.feature(features.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get().to_string()).collect();
            feats.push(format!("{}[{}]", f.feature_tag(), lookups.join(",")));
        }
        systems.push(format!("{}/dflt {}", record.script_tag(), feats.join(" ")));
    }
    let list = gpos.lookup_list().unwrap();
    let kinds = (0..usize::from(list.lookup_count()))
        .map(|i| match list.lookups().get(i).unwrap().subtables().unwrap() {
            PositionSubtables::Pair(_) => "pair",
            PositionSubtables::Cursive(_) => "curs",
            PositionSubtables::MarkToBase(_) => "base",
            PositionSubtables::MarkToLig(_) => "lig",
            PositionSubtables::MarkToMark(_) => "mkmk",
            _ => "other",
        })
        .collect();
    (systems, kinds)
}

fn gid(out: &Compiled, name: &str) -> GlyphId16 {
    GlyphId16::new(out.glyph_order.iter().position(|n| n == name).unwrap() as u16)
}

#[test]
fn a_compile_writes_mark_attachment_after_the_kerning_and_the_gdef_classes() {
    let f = font();
    let out = compile_ttf(&f, &Options::default()).unwrap();
    // U+0301's script extensions include abvm scripts, so its stacking also goes to abvm, as the
    // reference compilers write it. The marks are registered for the default language system, and the record the
    // kerning brings for Latin has them too.
    let (systems, kinds) = layout(&out);
    assert_eq!(systems, ["DFLT/dflt abvm[1] kern[0] mark[2] mkmk[3]", "latn/dflt abvm[1] kern[0] mark[2] mkmk[3]"], "{:?}", out.warnings);
    assert_eq!(kinds, ["pair", "mkmk", "base", "mkmk"]);

    let font = FontRef::new(&out.bytes).unwrap();
    let classes = font.gdef().unwrap().glyph_class_def().unwrap().unwrap();
    let class = |name: &str| classes.get(gid(&out, name));
    assert_eq!((class("A"), class("Aacute"), class("acutecomb"), class("V")), (1, 1, 3, 0));
    let eval = PairEvaluator::new(&out.bytes).unwrap();
    assert_eq!(eval.value(Tag::new(b"latn"), gid(&out, "A").to_u16(), gid(&out, "V").to_u16()), -50);

    let plan = plan::plan(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
    assert!(plan.tables.iter().any(|t| t == "GPOS") && plan.tables.iter().any(|t| t == "GDEF"), "{:?}", plan.tables);
}

#[test]
fn a_hand_written_mark_feature_keeps_only_the_generated_mark_feature_out() {
    let mut f = font();
    Arc::make_mut(&mut f.features).features.push(Snippet {
        name: "mark".into(),
        code: "markClass acutecomb <anchor 100 500> @TOP;\npos base A <anchor 300 700> mark @TOP;".into(),
        ..Default::default()
    });
    let out = compile_ttf(&f, &Options::default()).unwrap();
    // The code's mark lookup comes first; the generated lookups follow it, with no generated
    // mark feature.
    let (systems, kinds) = layout(&out);
    assert_eq!(systems, ["DFLT/dflt abvm[2] kern[1] mark[0] mkmk[3]", "latn/dflt abvm[2] kern[1] mark[0] mkmk[3]"]);
    assert_eq!(kinds, ["base", "pair", "mkmk", "mkmk"]);
}

#[test]
fn the_language_systems_of_the_feature_code_get_the_mark_features() {
    let mut f = font();
    Arc::make_mut(&mut f.features).prefixes.push(Snippet {
        name: "Languagesystems".into(),
        code: "languagesystem DFLT dflt;\n\nlanguagesystem latn dflt;\n".into(),
        ..Default::default()
    });
    let out = compile_ttf(&f, &Options::default()).unwrap();
    // With Latin declared, no glyph counts for abvm.
    let (systems, kinds) = layout(&out);
    assert_eq!(systems, ["DFLT/dflt kern[0] mark[1] mkmk[2]", "latn/dflt kern[0] mark[1] mkmk[2]"]);
    assert_eq!(kinds, ["pair", "base", "mkmk"]);
}

/// The glyphs a mark-to-base lookup attaches marks to.
fn mark_bases(out: &Compiled) -> Vec<String> {
    let font = FontRef::new(&out.bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    let mut bases = Vec::new();
    for lookup in list.lookups().iter() {
        if let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() {
            for t in subtables.iter() {
                bases.extend(t.unwrap().base_coverage().unwrap().iter().map(|g| out.glyph_order[usize::from(g.to_u16())].clone()));
            }
        }
    }
    bases.sort();
    bases
}

#[test]
fn of_two_anchors_of_one_name_the_last_counts_and_a_warning_names_glyph_and_master() {
    let mut f = font();
    f.source.format = glyphcraft_model::SourceFormat::Ufo;
    f.glyph_mut("A").unwrap().layers[0].anchors.push(Anchor::new("top", 310.0, 700.0));
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(base_anchor_xs(&out), [("A".to_string(), 310)]);
    let master = f.masters[0].name.clone();
    let said: Vec<_> = out.warnings.iter().filter(|w| w.contains(&format!("`top` of `A` in {master}"))).collect();
    assert_eq!(said.len(), 1, "{:?}", out.warnings);
}

/// A UFO source passes anchors on from components only when its ufo2ft filter list asks for it,
/// and then only for the glyphs the entry reaches, as both reference compilers do.
#[test]
fn a_ufo_source_propagates_anchors_only_when_its_filter_list_says_so() {
    use glyphcraft_model::plist::{Dict, openstep::parse_value};
    use glyphcraft_model::{SourceFormat, UserData};
    let mut f = font();
    f.source.format = SourceFormat::Ufo;
    assert_eq!(mark_bases(&compile_ttf(&f, &Options::default()).unwrap()), ["A"]);
    let with_filters = |text: &str| {
        let mut d = Dict::new();
        d.insert(crate::components_opt::FILTERS_KEY, parse_value(text).unwrap());
        UserData(d)
    };
    Arc::make_mut(&mut f.info).user_data = with_filters("({name = propagateAnchors;})");
    assert_eq!(mark_bases(&compile_ttf(&f, &Options::default()).unwrap()), ["A", "Aacute"]);
    Arc::make_mut(&mut f.info).user_data = with_filters("({name = propagateAnchors; exclude = (Aacute);})");
    assert_eq!(mark_bases(&compile_ttf(&f, &Options::default()).unwrap()), ["A"]);
}

/// The x of each base anchor of the mark-to-base lookups, by base glyph.
fn base_anchor_xs(out: &Compiled) -> Vec<(String, i16)> {
    let font = FontRef::new(&out.bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    let mut xs = Vec::new();
    for lookup in list.lookups().iter() {
        if let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() {
            for t in subtables.iter() {
                let t = t.unwrap();
                let bases = t.base_array().unwrap();
                for (g, record) in t.base_coverage().unwrap().iter().zip(bases.base_records().iter()) {
                    let anchor = record.unwrap().base_anchors(bases.offset_data()).get(0).unwrap().unwrap();
                    xs.push((out.glyph_order[usize::from(g.to_u16())].clone(), anchor.x_coordinate()));
                }
            }
        }
    }
    xs
}

/// A `*origin` anchor moves the outline when compiled, and the glyph's other anchors with it.
#[test]
fn an_origin_anchor_moves_the_anchors_of_mark_attachment() {
    let mut f = font();
    f.glyph_mut("A").unwrap().layers[0].anchors.push(Anchor::new("*origin", -20.0, 0.0));
    let out = compile_ttf(&f, &Options::default()).unwrap();
    // A's own anchor moves; Aacute's top comes from its acute, which overrides A's.
    assert_eq!(base_anchor_xs(&out), [("A".to_string(), 320), ("Aacute".to_string(), 300)]);
}

/// A glyph the substitutions reach from abvm glyphs joins the abvm attachment, as the reference
/// compilers close the abvm glyphs over the feature code's substitutions.
#[test]
fn a_ligature_of_abvm_marks_joins_the_abvm_mark_to_mark_lookup() {
    let mut f = font();
    f.add_glyph("acutecomb_acutecomb", vec![], 0.0).unwrap();
    {
        let mut m = f.glyph_mut("acutecomb_acutecomb").unwrap();
        m.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 500.0, 150.0, 1100.0)));
        m.layers[0].anchors.push(Anchor::new("_top", 100.0, 500.0));
        m.layers[0].anchors.push(Anchor::new("top", 100.0, 1100.0));
        m.info = glyphcraft_model::GlyphInfoBox::new(glyphcraft_model::GlyphInfo {
            category: Some("Mark".into()),
            sub_category: Some("Nonspacing".into()),
            ..Default::default()
        });
    }
    Arc::make_mut(&mut f.features).features.push(Snippet {
        name: "ccmp".into(),
        code: "sub acutecomb acutecomb by acutecomb_acutecomb;".into(),
        ..Default::default()
    });
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    // The first mark-to-mark lookup is abvm's: the ligature is one of its bases.
    let abvm = list.lookups().iter().find_map(|l| match l.unwrap().subtables().unwrap() {
        PositionSubtables::MarkToMark(subtables) => Some(subtables.get(0).unwrap()),
        _ => None,
    });
    let bases: Vec<String> = abvm.unwrap().mark2_coverage().unwrap().iter().map(|g| out.glyph_order[usize::from(g.to_u16())].clone()).collect();
    assert_eq!(bases, ["acutecomb", "acutecomb_acutecomb"], "{:?}", out.warnings);
}

/// A smart component passes on the anchors of its glyph: propagation reads the source, before
/// the smart component is drawn as contours.
#[test]
fn a_smart_component_passes_its_anchors_to_mark_attachment() {
    use glyphcraft_model::{
        ComponentInfo, ComponentInfoBox, Glyph, GlyphInfo, GlyphInfoBox, Layer, LayerAttrs, LayerInfo, LayerInfoBox, PartProperty, SmartPole,
        SmartValue,
    };
    let mut f = font();
    let mut part = Glyph::new("_part.bar");
    part.export = false;
    part.info = GlyphInfoBox::new(GlyphInfo {
        parts: vec![PartProperty {
            name: "Width".into(),
            bottom_value: 100.0,
            top_value: 300.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }],
        ..Default::default()
    });
    for (id, top, width) in [("m01", false, 100.0), ("wide", true, 300.0)] {
        let mut l = Layer::new("m01", 600.0);
        l.id = id.into();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
        l.anchors.push(Anchor::new("top", width / 2.0, 100.0));
        l.info = LayerInfoBox::new(LayerInfo {
            attrs: LayerAttrs { smart_poles: vec![SmartPole { property: "Width".into(), top }], ..Default::default() },
            ..Default::default()
        });
        part.layers.push(l);
    }
    f.glyphs.push(part);
    {
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].anchors.clear();
        a.layers[0].shapes.clear();
        let mut c = Component::new("_part.bar", 0.0, 0.0);
        c.info =
            ComponentInfoBox::new(ComponentInfo { smart_values: vec![SmartValue { property: "Width".into(), value: 200.0 }], ..Default::default() });
        a.layers[0].shapes.push(Shape::Component(c));
    }
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    let mut bases = Vec::new();
    for lookup in list.lookups().iter() {
        if let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() {
            for sub in subtables.iter() {
                bases.extend(sub.unwrap().base_coverage().unwrap().iter().map(|g| out.glyph_order[usize::from(g.to_u16())].clone()));
            }
        }
    }
    assert!(bases.iter().any(|b| b == "A"), "{bases:?} {:?}", out.warnings);
}

/// The anchors of `glyph` in the mark-to-base lookups, each as (x, y, x varies, y varies).
fn base_anchors(out: &Compiled, glyph: &str) -> Vec<(i16, i16, bool, bool)> {
    use skrifa::raw::tables::gpos::AnchorTable;
    let font = FontRef::new(&out.bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    let gid = gid(out, glyph);
    let mut found = Vec::new();
    for lookup in list.lookups().iter() {
        let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() else { continue };
        for sub in subtables.iter() {
            let sub = sub.unwrap();
            let Some(index) = sub.base_coverage().unwrap().get(gid) else { continue };
            let array = sub.base_array().unwrap();
            let record = array.base_records().get(usize::from(index)).unwrap();
            for anchor in record.base_anchors(array.offset_data()).iter().flatten() {
                found.push(match anchor.unwrap() {
                    AnchorTable::Format3(a) => (a.x_coordinate(), a.y_coordinate(), a.x_device().is_some(), a.y_device().is_some()),
                    AnchorTable::Format1(a) => (a.x_coordinate(), a.y_coordinate(), false, false),
                    AnchorTable::Format2(a) => (a.x_coordinate(), a.y_coordinate(), false, false),
                });
            }
        }
    }
    found
}

#[test]
fn a_variable_font_attaches_contextual_anchors_with_their_deltas() {
    use glyphcraft_model::plist::{Str, Value as PlistValue};
    let mut f = font();
    f.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let masters = Arc::make_mut(&mut f.masters);
    masters[0].location = PerAxis::as_read(vec![100.0]);
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    bold.location = PerAxis::as_read(vec![200.0]);
    masters.push(bold);
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        let mut layer = g.layers[0].clone();
        layer.id = "m02".into();
        layer.master = "m02".into();
        g.layers.push(layer);
    }
    // `*top` of A, after V: x 320 in the first master, 360 in the second.
    {
        let mut a = f.glyph_mut("A").unwrap();
        for (layer, x) in [(0, 320.0), (1, 360.0)] {
            let mut anchor = Anchor::new("*top", x, 700.0);
            anchor.info.user_data.0.insert(glyphcraft_features::marks::contextual::CONTEXT_KEY, PlistValue::String(Str::new("V *".to_string())));
            a.layers[layer].anchors.push(anchor);
        }
    }
    let var = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    let out = &var.compiled;
    assert!(!out.warnings.iter().any(|w| w.contains("contextual")), "{:?}", out.warnings);
    let anchors = base_anchors(out, "A");
    assert!(anchors.contains(&(320, 700, true, false)), "the contextual anchor varies in x only: {anchors:?}");
    assert!(anchors.contains(&(300, 700, false, false)), "the plain anchor stays: {anchors:?}");
}

/// The ligature caret positions of the font, by glyph name.
fn carets(out: &Compiled) -> Vec<(String, Vec<i16>)> {
    use skrifa::raw::tables::gdef::CaretValue;
    let font = FontRef::new(&out.bytes).unwrap();
    let Some(list) = font.gdef().unwrap().lig_caret_list().transpose().unwrap() else { return Vec::new() };
    let (coverage, glyphs) = (list.coverage().unwrap(), list.lig_glyphs());
    coverage
        .iter()
        .zip(glyphs.iter())
        .map(|(g, lig)| {
            let lig = lig.unwrap();
            let array = lig.caret_values();
            let values: Vec<i16> = array
                .iter()
                .map(|c| match c.unwrap() {
                    CaretValue::Format1(c) => c.coordinate(),
                    _ => i16::MIN,
                })
                .collect();
            (out.glyph_order[usize::from(g.to_u16())].clone(), values)
        })
        .collect()
}

fn with_prefix(f: &mut Font, code: &str) {
    Arc::make_mut(&mut f.features).prefixes.push(Snippet { name: "Tables".into(), code: code.into(), ..Default::default() });
}

/// As ufo2ft's `gdefFeatureWriter_test.py` has it (MIT License): a `table GDEF` block of the code
/// keeps the carets of the anchors out only when it states carets.
#[test]
fn anchor_carets_join_a_gdef_block_of_the_code_that_states_none() {
    let mut f = font();
    f.add_glyph("f_i", vec![], 600.0).unwrap();
    f.glyph_mut("f_i").unwrap().layers[0].anchors.push(Anchor::new("caret_1", 250.0, 0.0));

    let mut classes = f.clone();
    with_prefix(&mut classes, "table GDEF {\n  GlyphClassDef [A], [f_i], [acutecomb], ;\n} GDEF;\n");
    let out = compile_ttf(&classes, &Options::default()).unwrap();
    assert_eq!(carets(&out), [("f_i".to_string(), vec![250])], "{:?}", out.warnings);

    with_prefix(&mut f, "table GDEF {\n  LigatureCaretByPos f_i 100;\n} GDEF;\n");
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(carets(&out), [("f_i".to_string(), vec![100])], "{:?}", out.warnings);
}

/// The first base of each mark-to-base lookup of the default script's `mark` feature, in lookup order.
fn mark_feature_bases(out: &Compiled) -> Vec<String> {
    let font = FontRef::new(&out.bytes).unwrap();
    let gpos = font.gpos().unwrap();
    let features = gpos.feature_list().unwrap();
    let list = gpos.lookup_list().unwrap();
    let mark = features.feature_records().iter().find(|r| r.feature_tag() == Tag::new(b"mark")).unwrap();
    let feature = mark.feature(features.offset_data()).unwrap();
    feature
        .lookup_list_indices()
        .iter()
        .map(|i| {
            let PositionSubtables::MarkToBase(subtables) = list.lookups().get(usize::from(i.get())).unwrap().subtables().unwrap() else {
                panic!("mark-to-base");
            };
            let first = subtables.iter().next().unwrap().unwrap().base_coverage().unwrap().iter().next().unwrap();
            out.glyph_order[usize::from(first.to_u16())].clone()
        })
        .collect()
}

/// ufo2ft's marker cases (`markFeatureWriter_test.py`, MIT License): the generated lookups go
/// where `# Automatic Code` stands among the hand-written ones, and only that spelling counts.
#[test]
fn the_automatic_code_marker_places_the_generated_mark_lookups() {
    let hand = |name: &str, base: &str| format!("lookup {name} {{\n  pos base {base} <anchor 300 700> mark @HAND;\n}} {name};\n");
    let (first, second) = (hand("first", "V"), hand("second", "space"));
    let compiled = |body: String| {
        let mut f = font();
        let code = format!("markClass acutecomb <anchor 100 500> @HAND;\n{body}");
        Arc::make_mut(&mut f.features).features.push(Snippet { name: "mark".into(), code, ..Default::default() });
        compile_ttf(&f, &Options::default()).unwrap()
    };
    let marker = "# Automatic Code\n";
    assert_eq!(mark_feature_bases(&compiled(format!("{marker}{first}{second}"))), ["A", "V", "space"]);
    assert_eq!(mark_feature_bases(&compiled(format!("{first}{marker}{second}"))), ["V", "A", "space"]);
    assert_eq!(mark_feature_bases(&compiled(format!("{first}{second}{marker}"))), ["V", "space", "A"]);
    assert_eq!(mark_feature_bases(&compiled(format!("{first}# Automatic code\n{second}"))), ["V", "space"]);
}

/// In an exported instance a part pinned to a layer passes on the anchor of that layer, and an ordinary one that of its
/// glyph at the instance. Neither a backup nor a layer for a range the instance is
/// not in changes that.
#[test]
fn an_instance_attaches_marks_at_the_parts_that_are_drawn() {
    use glyphcraft_model::{Axis, AxisRule, Instance, Layer, Master};
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    let layer = |id: &str, master: &str, shapes: Vec<Shape>, anchors: &[(&str, f64, f64)]| {
        let mut l = Layer::new(master, 600.0);
        l.id = id.into();
        l.shapes = shapes;
        l.anchors = anchors.iter().map(|(name, x, y)| Anchor::new(*name, *x, *y)).collect();
        l
    };
    let rect = || vec![Shape::Path(Path::rect(0.0, 0.0, 400.0, 700.0))];
    let plain = || vec![Shape::Component(Component::new("A", 0.0, 0.0))];
    let pinned = || {
        let mut c = Component::new("A", 0.0, 0.0);
        c.info.master_id = Some("black".into());
        vec![Shape::Component(c)]
    };
    let ranged = || {
        ["thin", "black"].map(|m| {
            let mut l = layer(&format!("{m}-range"), m, pinned(), &[]);
            l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(700.0), max: None }]);
            l
        })
    };
    type Case = (&'static str, Vec<Shape>, Vec<Layer>, (i16, i16));
    let cases: [Case; 5] = [
        ("ordinary", plain(), vec![], (320, 760)),
        ("pinned", pinned(), vec![], (300, 740)),
        ("pinned, with a backup drawn as paths", pinned(), vec![layer("backup", "thin", rect(), &[])], (300, 740)),
        ("ordinary, with a pinned backup", plain(), vec![layer("backup", "thin", pinned(), &[])], (320, 760)),
        ("ordinary, pinned in a range", plain(), ranged().to_vec(), (320, 760)),
    ];
    for (case, shapes, others, want) in cases {
        let mut f = Font::new("Parts");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        f.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
        f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() }]);
        f.glyphs = glyphcraft_model::GlyphTable::from_glyphs(Vec::new());
        for (name, code) in [("A", 0x41), ("Adieresis", 0xC4), ("acutecomb", 0x301)] {
            f.add_glyph(name, vec![code], 600.0).unwrap();
        }
        let mut between = layer("between", "thin", rect(), &[("top", 320.0, 760.0)]);
        between.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        f.glyph_mut("A").unwrap().layers =
            vec![layer("thin", "thin", rect(), &[("top", 200.0, 700.0)]), layer("black", "black", rect(), &[("top", 300.0, 740.0)]), between];
        f.glyph_mut("Adieresis").unwrap().layers =
            [layer("thin", "thin", shapes.clone(), &[]), layer("black", "black", shapes, &[])].into_iter().chain(others).collect();
        f.glyph_mut("acutecomb").unwrap().layers = ["thin", "black"].map(|m| layer(m, m, rect(), &[("_top", 100.0, 500.0)])).to_vec();
        let out = crate::compile(&f, &crate::Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
        let places: Vec<(i16, i16)> = base_anchors(&out, "Adieresis").iter().map(|(x, y, ..)| (*x, *y)).collect();
        assert_eq!(places, [want], "{case}");
    }
}
