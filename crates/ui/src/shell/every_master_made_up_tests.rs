//! What the window says after a command for all masters, on fonts made up from a number: each sentence is true of the fonts before
//! and after it. A failure names its number.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Layer, Path, Shape};
use serde_json::{Value, json};

use super::made_up::{self, Rng};
use super::{BATCH, layer_at, message};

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
    let mut s = Session::with_document();
    s.edit("Case", |own| {
        *own = Font::clone(font);
        Ok(())
    })
    .unwrap();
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
    let told = message((&before, &after), None, &command, &reply);
    let words = told.as_ref().map(|told| told.words.clone()).unwrap_or_default();
    let changed = changed(&before, &after);
    let fail = |why: &str| Err(format!("seed {seed}, {id} at {hand} of {glyphs:?}: {why}: \"{words}\"; changed {changed:?}; {reply}"));

    if ["1 masters", " 0 of", "1 glyphs", "in 0 "].iter().any(|wrong| words.contains(wrong)) {
        return fail("a number that doesn't go with its word");
    }
    if changed.is_empty() && !words.is_empty() && !words.starts_with("Nothing changed.") {
        return fail("nothing changed");
    }
    if !changed.is_empty() && (words.is_empty() || words.starts_with("Nothing changed.")) && id == "path.correctPathDirection" {
        return fail("something changed");
    }
    if id == "path.correctPathDirection" && words.is_empty() {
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
            for layer in glyph.layers.iter().filter(|layer| layer.is_source_layer()) {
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
    let blanks = [made_up::blank(1), made_up::blank(2), made_up::blank(3), made_up::blank(3)];
    let count = number("GLYPHCRAFT_SYNC_CASES").unwrap_or(CASES);
    let first = number("GLYPHCRAFT_SYNC_FIRST").unwrap_or(1);
    let seeds = number("GLYPHCRAFT_SYNC_SEED").map_or(first..first + count, |seed| seed..seed + 1);
    let wrong: Vec<String> = seeds.filter_map(|seed| check(seed, &blanks).err()).collect();
    assert!(wrong.is_empty(), "{} are wrong:\n{}", wrong.len(), wrong.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}
