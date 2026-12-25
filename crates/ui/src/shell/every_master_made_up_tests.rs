//! What the window says after a command for all masters, on fonts made up from a number: each sentence is true of the fonts before
//! and after it. A failure names its number.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::every_master::unlike;
use glyphcraft_engine::model::{Font, Layer, Path, Shape};
use serde_json::{Value, json};

use super::made_up::{self, Rng};
use super::{BATCH, Open, layer_at, message};
use crate::app::font_view::locked_notice;
use crate::app::tongue::Tongue;

const CASES: u64 = 120;

const COMMANDS: &[(&str, &str)] = &[
    ("path.correctPathDirection", "{}"),
    ("glyph.decomposeGlyph", "{}"),
    ("component.flatten", "{}"),
    ("component.decompose", "{}"),
    ("transform.mirrorHorizontal", "{}"),
    ("path.addExtremes", "{}"),
    ("path.simplify", r#"{"smoothing": 30}"#),
    ("filter.roundCorners", r#"{"radius": 10}"#),
];

fn is_locked(shape: &Shape) -> bool {
    match shape {
        Shape::Path(path) => path.info.locked,
        Shape::Component(component) => component.info.locked,
        _ => false,
    }
}

/// Runs `command` on `font`, and gives the font before, the one after and the reply; `None` when it is refused.
fn ran(font: &Arc<Font>, command: &CommandRef) -> Option<(Arc<Font>, Font, Value)> {
    let mut s = Session::new();
    s.add_document(Font::clone(font), None).unwrap();
    let before = Arc::new(s.font().unwrap().clone());
    let reply = s.execute(&command.id, &command.params).ok()?;
    let after = s.font().unwrap().clone();
    Some((before, after, reply))
}

/// The layers that differ between the two fonts, by glyph and id.
fn changed(before: &Font, after: &Font) -> BTreeSet<(String, String)> {
    let all = after.glyphs.iter().flat_map(|glyph| glyph.layers.iter().map(|layer| (glyph.name.clone(), layer.id.clone())));
    all.filter(|(glyph, id)| layer_at(before, glyph, id) != layer_at(after, glyph, id)).collect()
}

/// Which way the closed paths of `layer` run, in no order.
fn ways(layer: &Layer) -> Vec<i64> {
    let area = |path: &Path| {
        let next = path.nodes.iter().cycle().skip(1);
        path.nodes.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>().round() as i64
    };
    let mut out: Vec<i64> =
        layer.shapes.iter().filter_map(|s| if let Shape::Path(path) = s { path.closed.then(|| area(path)) } else { None }).collect();
    out.sort_unstable();
    out
}

fn check(seed: u64, blanks: &[Arc<Font>]) -> Result<(), String> {
    let mut rng = Rng(seed);
    let blank = rng.pick(blanks).unwrap();
    let (font, mut glyphs) = made_up::font(&mut rng, &blank);
    let font = Arc::new(font);
    let (id, params) = rng.pick(COMMANDS).unwrap();
    let hands: Vec<String> = font.glyph(&glyphs[0]).unwrap().layers.iter().filter(|l| l.is_source_layer()).map(|l| l.id.clone()).collect();
    let hand = rng.pick(&hands).unwrap();
    let mut params: Value = serde_json::from_str(params).unwrap();
    params["layer"] = json!(hand);
    if matches!(id, "component.flatten" | "component.decompose") {
        glyphs.truncate(1);
        params["glyph"] = json!(glyphs[0]);
    } else {
        params["glyphs"] = json!(glyphs);
    }
    let command = CommandRef::with_params(BATCH, json!({"label": "Test", "steps": [{"command": id, "params": params}], "everyMaster": true}));
    let Some((before, after, reply)) = ran(&font, &command) else { return Ok(()) };
    let told = message((&before, &after), None, &Open::default(), &command, &reply);
    let words = told.as_ref().map(|told| told.words.clone()).unwrap_or_default();
    let changed = changed(&before, &after);
    let fail = |why: &str| Err(format!("seed {seed}, {id} at {hand} of {glyphs:?}: {why}: \"{words}\"; changed {changed:?}; {reply}"));

    if ["1 masters", "in 1 master", " 0 of", "1 glyphs", "in 0 "].iter().any(|wrong| words.contains(wrong)) {
        return fail("a number that doesn't go with its word");
    }
    if changed.is_empty() && !words.is_empty() && !words.starts_with("Nothing changed.") {
        return fail("nothing changed");
    }
    if !changed.is_empty() && (words.is_empty() || words.starts_with("Nothing changed.")) && id == "path.correctPathDirection" {
        return fail("something changed");
    }
    // Of a glyph that is locked as a whole the window speaks by itself.
    let locked = || locked_notice(&Tongue::default(), &after, &reply);
    if id == "path.correctPathDirection" && words.is_empty() && locked().is_none() {
        return fail("it says nothing");
    }
    // The masters, an alternate as the one it is drawn for.
    let masters: BTreeSet<&str> = changed
        .iter()
        .filter_map(|(glyph, id)| layer_at(&after, glyph, id))
        .filter(|layer| layer.is_master_layer() || !layer.info.attrs.axis_rules.is_empty())
        .map(|layer| layer.master.as_str())
        .collect();
    if !changed.is_empty() && !words.is_empty() && !words.contains(" of ") && words.contains(" only") != (masters.len() < 2) {
        return fail("\"only\" is for one master");
    }
    if words.contains("All paths run the right way.") && !words.contains("Not checked") {
        for glyph in glyphs.iter().filter_map(|name| after.glyph(name)).filter(|glyph| !glyph.info.locked) {
            // The paths of a master that matches the one in use run as they do there.
            let unlike = unlike(&after, &glyph.name, &hand);
            let own = |layer: &&Layer| layer.id == hand || unlike.iter().any(|(id, ..)| *id == layer.id);
            for layer in glyph.layers.iter().filter(|layer| layer.is_source_layer()).filter(own) {
                let alone = CommandRef::with_params(id, json!({"glyphs": [glyph.name], "layers": [layer.id]}));
                let wrong = |now: &Font| layer_at(now, &glyph.name, &layer.id).is_some_and(|now| ways(now) != ways(layer));
                if ran(&Arc::new(after.clone()), &alone).is_some_and(|(_, now, _)| wrong(&now)) {
                    return fail(&format!("a path of {} {} runs the other way", glyph.name, layer.id));
                }
            }
        }
    }
    if changed.is_empty() && (words.contains("locked in") || words.contains("are locked") || words.contains("is locked")) {
        let mut free = Font::clone(&font);
        for name in &glyphs {
            for shape in free.glyph_mut(name).unwrap().layers.iter_mut().flat_map(|layer| &mut layer.shapes) {
                match shape {
                    Shape::Path(path) => path.info.locked = false,
                    Shape::Component(component) => component.info.locked = false,
                    _ => {}
                }
            }
        }
        if ran(&Arc::new(free), &command).is_some_and(|(was, now, _)| self::changed(&was, &now).is_empty()) {
            return fail("a lock is blamed, and nothing changes without locks either");
        }
    }
    for command in told.and_then(|told| told.button).into_iter().flat_map(|(_, commands)| commands) {
        let Some(rows) = command.params.get("rows") else { continue };
        let shapes = &layer_at(&after, command.params["glyph"].as_str().unwrap(), rows["layer"].as_str().unwrap()).unwrap().shapes;
        let lit: Vec<usize> = rows["shapes"].as_array().unwrap().iter().map(|at| at.as_u64().unwrap() as usize).collect();
        if lit.is_empty() || !lit.iter().all(|at| shapes.get(*at).is_some_and(is_locked)) {
            return fail(&format!("the button lights rows that are not locked: {lit:?}"));
        }
    }
    Ok(())
}

/// Numbers go with their words, "only" is said of one master, "Nothing changed" when that is so, a lock is blamed only when it was in
/// the way, and a button lights what is locked.
#[test]
fn what_is_said_is_true_of_the_fonts() {
    let number = |key: &str| std::env::var(key).ok().and_then(|text| text.parse::<u64>().ok());
    let blanks = [made_up::blank(2), made_up::blank(3), made_up::blank(3)];
    let count = number("GLYPHCRAFT_SYNC_CASES").unwrap_or(CASES);
    let first = number("GLYPHCRAFT_SYNC_FIRST").unwrap_or(1);
    let seeds = number("GLYPHCRAFT_SYNC_SEED").map_or(first..first + count, |seed| seed..seed + 1);
    let wrong: Vec<String> = seeds.filter_map(|seed| check(seed, &blanks).err()).collect();
    assert!(wrong.is_empty(), "{} are wrong:\n{}", wrong.len(), wrong.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}

/// `blank` with three masters, changed by `change`, after `steps`; and what is said.
fn said_after(change: impl FnOnce(&mut Font), steps: Value) -> (String, Font) {
    let mut font = Font::clone(&made_up::blank(3));
    change(&mut font);
    let command = CommandRef::with_params(BATCH, json!({"label": "Test", "steps": steps, "everyMaster": true}));
    let (before, after, reply) = ran(&Arc::new(font), &command).unwrap();
    (message((&before, &after), None, &Open::default(), &command, &reply).map(|told| told.words).unwrap_or_default(), after)
}

/// Correct Path Direction says something of a background, of a glyph of components, and of layers it did not look at.
#[test]
fn correct_path_direction_always_says_something() {
    let correct =
        |glyph: &str, side: &str| json!([{"command": "path.correctPathDirection", "params": {"glyph": glyph, "layer": "m01", "side": side}}]);
    let behind = |turned: bool| {
        move |font: &mut Font| {
            let mut glyph = font.glyph_mut("part").unwrap();
            let mut shapes = glyph.layers[0].shapes.clone();
            if let (true, Shape::Path(path)) = (turned, &mut shapes[0]) {
                path.reverse();
            }
            glyph.layers[0].info.background = Some(glyphcraft_engine::model::Background { shapes, ..Default::default() });
        }
    };
    assert_eq!(said_after(behind(false), correct("part", "background")).0, "Nothing changed. All paths run the right way in the background.");
    assert_eq!(said_after(behind(true), correct("part", "background")).0, "Path direction corrected in the background");
    assert_eq!(said_after(|_| (), correct("nested", "foreground")).0, "Nothing changed. There are no paths.");
    let other = |font: &mut Font| {
        let mut glyph = font.glyph_mut("part").unwrap();
        let mut layer = glyph.layers[1].clone();
        (layer.id, layer.master) = ("other".into(), "m02".into());
        layer.info.attrs.axis_rules = glyphcraft_model::PerAxis::as_read(vec![glyphcraft_engine::model::AxisRule { min: Some(180.0), max: None }]);
        glyph.layers.push(layer);
    };
    let words = said_after(other, correct("part", "foreground")).0;
    assert!(words.starts_with("Nothing changed. All paths run the right way. Not checked: "), "{words}");
}

/// Several glyphs that got a composite in one master alone are counted with its name.
#[test]
fn composites_in_one_master_are_said_so() {
    let accents = |font: &mut Font| {
        let drawn = font.glyph("part").unwrap().layers.clone();
        for name in ["A", "E", "acutecomb", "Aacute", "Eacute"] {
            if font.glyph(name).is_none() {
                font.add_glyph(name, Vec::new(), 500.0).unwrap();
            }
            font.glyph_mut(name).unwrap().layers = drawn.clone();
        }
        for anchor in font.glyph_mut("acutecomb").unwrap().layers.iter_mut().flat_map(|layer| &mut layer.anchors) {
            (anchor.name, anchor.y) = ("_top".into(), 0.0);
        }
        for name in ["Aacute", "Eacute"] {
            let base = name.trim_end_matches("acute").to_string();
            for layer in font.glyph_mut(name).unwrap().layers.iter_mut().skip(1) {
                layer.shapes =
                    [base.as_str(), "acutecomb"].map(|part| Shape::Component(glyphcraft_engine::model::Component::new(part, 0.0, 0.0))).to_vec();
            }
        }
    };
    let make = json!([{"command": "glyph.createComposite", "params": {"glyphs": ["Aacute", "Eacute"], "layer": "m01"}}]);
    let (words, after) = said_after(accents, make.clone());
    // Placed by the command, so that only the first master is another one the second time.
    let again = |font: &mut Font| {
        *font = after;
        for name in ["Aacute", "Eacute"] {
            font.glyph_mut(name).unwrap().layers[0].shapes.clear();
        }
    };
    assert!(!words.is_empty());
    let (words, _) = said_after(again, make);
    assert!(words.starts_with("2 composites created in Regular only"), "{words}");
}

/// Flatten that is given components lists those with nothing to flatten, which no lock has kept.
#[test]
fn flattening_a_plain_component_blames_no_lock() {
    let locked = |font: &mut Font| {
        for layer in &mut font.glyph_mut("nested").unwrap().layers {
            if let Shape::Component(component) = &mut layer.shapes[0] {
                component.info.locked = layer.id == "m02";
            }
        }
    };
    let flatten = json!([{"command": "component.flatten", "params": {"glyph": "nested", "layer": "m01", "components": [0]}}]);
    let words = said_after(locked, flatten).0;
    assert!(!words.contains("locked"), "{words}");
}
