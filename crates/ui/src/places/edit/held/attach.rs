//! The font's own corners, caps, segments and brushes at the held points: which one, and how it sits. They show only in a
//! font that has such glyphs, or where one hangs already.

use std::rc::Rc;

use egui::Ui;
use glyphcraft_model::attach::{BRUSH_PREFIX, CAP_PREFIX, SEGMENT_PREFIX};
use glyphcraft_model::{Font, Hint, Layer, LayerSide};
use serde_json::{Map, Value, json};

use super::point::{Points, is_end};
use super::{Held, HeldWords, Here, batch, choice, number_row, step};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::shared::order::Order;
use crate::places::tokens::gap;

/// How the names of corner glyphs begin.
const CORNER_PREFIX: &str = "_corner.";
/// Most glyphs of a kind that are listed.
const MOST: usize = 500;

/// A kind of glyph that hangs on the outline.
struct Sort {
    prefix: &'static str,
    name: fn(&HeldWords) -> &str,
    /// The parameters that list the ones that hang, and that name the glyph.
    list: &'static str,
    glyph: &'static str,
    add: &'static str,
    set: &'static str,
    /// The commands that scale and turn it.
    shape: Option<(&'static str, &'static str)>,
}

static SORTS: [Sort; 4] = [
    Sort {
        prefix: CORNER_PREFIX,
        name: |w| w.own_corner.as_str(),
        list: "corners",
        glyph: "corner",
        add: "cornerComponent.add",
        set: "cornerComponent.setGlyph",
        shape: Some(("cornerComponent.setScale", "cornerComponent.setAlignment")),
    },
    Sort {
        prefix: CAP_PREFIX,
        name: |w| w.own_cap.as_str(),
        list: "caps",
        glyph: "cap",
        add: "capComponent.add",
        set: "capComponent.setGlyph",
        shape: Some(("capComponent.setScale", "capComponent.setAlignment")),
    },
    Sort {
        prefix: SEGMENT_PREFIX,
        name: |w| w.own_segment.as_str(),
        list: "segmentComponents",
        glyph: "segmentGlyph",
        add: "segmentComponent.add",
        set: "segmentComponent.setGlyph",
        shape: None,
    },
    Sort {
        prefix: BRUSH_PREFIX,
        name: |w| w.own_brush.as_str(),
        list: "brushes",
        glyph: "brush",
        add: "brush.add",
        set: "brush.setGlyph",
        shape: None,
    },
];

/// The glyphs of the four kinds, and the order of the letters they were read with.
pub struct Kin {
    order: Rc<Order>,
    names: [Vec<String>; 4],
}

impl Kin {
    fn read(font: &Font, order: &Rc<Order>) -> Kin {
        let of = |sort: &Sort| {
            let named = font.glyphs.iter().filter(|g| g.name.len() > sort.prefix.len() && g.name.starts_with(sort.prefix));
            named.take(MOST).map(|g| g.name.clone()).collect::<Vec<String>>()
        };
        Kin { order: Rc::clone(order), names: [0, 1, 2, 3].map(|i| SORTS.get(i).map(of).unwrap_or_default()) }
    }
}

/// What hangs at the held points, of one kind.
struct Hung<'a> {
    hints: &'a [usize],
    /// `None` when they differ.
    name: Option<&'a String>,
    exists: bool,
    scale: [Option<f64>; 2],
    mode: Option<&'a String>,
    /// Only caps have it.
    fit: Option<Option<bool>>,
}

/// What hangs at the held points, by the place of its kind in [`SORTS`].
fn hung<'a>(here: &Here<'a>, sort: usize) -> Option<Hung<'a>> {
    let info = here.info;
    let plain = |hints: &'a [usize], name: &'a Option<String>, exists: bool| Hung {
        hints,
        name: name.as_ref(),
        exists,
        scale: [None, None],
        mode: None,
        fit: None,
    };
    match sort {
        0 => info.corner.as_ref().map(|b| Hung { scale: b.scale, mode: b.mode.as_ref(), ..plain(&b.corners, &b.name, b.exists) }),
        1 => info.cap.as_ref().map(|b| Hung { scale: b.scale, mode: b.mode.as_ref(), fit: Some(b.fit), ..plain(&b.caps, &b.name, b.exists) }),
        2 => info.segment.as_ref().map(|b| plain(&b.hints, &b.name, b.exists)),
        _ => info.brush.as_ref().map(|b| plain(&b.hints, &b.name, b.exists)),
    }
}

/// Where one of a kind can be hung: the parameters that say so.
fn room(here: &Here<'_>, points: &Points, sort: usize) -> Option<Value> {
    let whole = || points.segs.iter().filter(|s| s.whole);
    match sort {
        0 => {
            let inner = |(shape, node): &&(usize, usize)| here.path(*shape).is_some_and(|path| !is_end(path, *node));
            let list: Vec<[usize; 2]> = points.on.iter().filter(inner).map(|(shape, node)| [*shape, *node]).collect();
            (!list.is_empty()).then(|| json!({ "points": list }))
        }
        1 => {
            let one = points.one_segment()?;
            Some(json!({ "points": [[one.shape, one.start], [one.shape, one.end]] }))
        }
        _ => {
            let list: Vec<[usize; 2]> = whole().map(|s| [s.shape, s.end]).collect();
            (!list.is_empty()).then(|| json!({ "segments": list }))
        }
    }
}

/// Whether two hints are the same thing on two drawings: their kind, their glyph and their place.
fn same(a: &Hint, b: &Hint) -> bool {
    let key = |hint: &'_ Hint, key: &str| hint.value.as_dict().and_then(|d| d.get(key)).cloned();
    ["type", "name", "origin"].iter().all(|k| key(a, k) == key(b, k))
}

/// The hints of `layer` that are those of `here` listed in `hints`.
fn there(here: &Here<'_>, layer: &Layer, hints: &[usize]) -> Vec<usize> {
    let own = hints.iter().filter_map(|i| here.layer.info.hints.get(*i));
    own.filter_map(|hint| layer.info.hints.iter().position(|other| same(hint, other))).collect()
}

impl Held {
    pub(super) fn attached(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
        if here.side != LayerSide::Foreground {
            return;
        }
        let order = Rc::clone(&cx.view.doc.order);
        if self.kin.as_ref().is_none_or(|kin| !Rc::ptr_eq(&kin.order, &order)) {
            self.kin = Some(Kin::read(here.font, &order));
        }
        let Some(kin) = &self.kin else { return };
        let shows: Vec<(usize, &Sort, &Vec<String>)> = SORTS
            .iter()
            .zip(&kin.names)
            .enumerate()
            .filter(|(i, (_, names))| hung(here, *i).is_some() || (!names.is_empty() && room(here, points, *i).is_some()))
            .map(|(i, (sort, names))| (i, sort, names))
            .collect();
        if shows.is_empty() {
            return;
        }
        cx.section(ui, "attached", here.words.font_parts.as_str(), None, false, |ui, cx| {
            for (at, sort, names) in shows {
                ui.push_id(sort.list, |ui| show(ui, cx, here, points, (at, sort), names));
            }
        });
    }
}

fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points, (at, sort): (usize, &Sort), names: &[String]) {
    let words = here.words;
    let title = (sort.name)(words);
    let hung = hung(here, at);
    let none = String::new();
    let now = hung.as_ref().map_or(Some(&none), |hung| hung.name);
    let mut choices = vec![(String::new(), words.none.as_str().to_string())];
    let short = |name: &String| name.strip_prefix(sort.prefix).unwrap_or(name).to_string();
    choices.extend(names.iter().map(|name| (name.clone(), short(name))));
    // One whose glyph is gone keeps its name.
    if let Some(name) = now.filter(|name| !name.is_empty() && !names.contains(name)) {
        choices.push((name.clone(), short(name)));
    }
    let every = |mut extra: Map<String, Value>| {
        if here.every() {
            extra.insert("matchLayers".into(), json!(true));
        }
        here.own(&Value::Object(extra))
    };
    let of = |pairs: Vec<(&str, Value)>| pairs.into_iter().map(|(key, value)| (key.to_string(), value)).collect::<Map<String, Value>>();
    if let Some(name) = choice(ui, title, now, choices) {
        match &hung {
            Some(hung) if name.is_empty() => {
                let layers = here.drawings(|layer| !there(here, layer, hung.hints).is_empty());
                let steps = layers.iter().map(|layer| {
                    let hints = if layer.id == here.layer.id { hung.hints.to_vec() } else { there(here, layer, hung.hints) };
                    step("edit.delete", here.on(&layer.id, &json!({ "hints": hints })))
                });
                cx.edit(batch(title, steps.collect()));
            }
            Some(hung) => cx.run(sort.set, every(of(vec![(sort.list, json!(hung.hints)), (sort.glyph, json!(name))]))),
            None => {
                if let Some(Value::Object(mut place)) = room(here, points, at).filter(|_| !name.is_empty()) {
                    place.insert(sort.glyph.into(), json!(name));
                    cx.run(sort.add, every(place));
                }
            }
        }
    }
    let Some(hung) = hung else { return };
    let list = |key: &str, value: Value| of(vec![(sort.list, json!(hung.hints)), (key, value)]);
    if let Some((scale, turn)) = sort.shape {
        let fitted = hung.fit == Some(Some(true));
        let [across, down] = hung.scale;
        for (name, key, now, free) in [(words.scale_across.as_str(), "scaleX", across, !fitted), (words.scale_down.as_str(), "scaleY", down, true)] {
            if !free {
                super::point::fixed(ui, name, now, "");
            } else if let Some(to) = number_row(ui, cx, name, now, "", here) {
                cx.run(scale, here.own(&Value::Object(list(key, json!(to)))));
            }
        }
        if let Some(fit) = hung.fit
            && kit::switch(ui, words.fit.as_str(), fit == Some(true))
        {
            cx.run("capComponent.setFit", every(list("fit", json!(fit != Some(true)))));
        }
        let ways = [("left", &words.next_side), ("both", &words.both_sides), ("right", &words.side_before), ("none", &words.no_side)];
        let choices = ways.map(|(mode, words)| (mode.to_string(), words.as_str().to_string())).to_vec();
        if let Some(mode) = choice(ui, words.turns_with.as_str(), hung.mode, choices) {
            cx.run(turn, every(list("mode", json!(mode))));
        }
    }
    if hung.exists
        && let Some(name) = hung.name
    {
        ui.add_space(gap::XS);
        if kit::button(ui, &here.draw.open_part.as_str().replace("{name}", &short(name)), true, true).clicked() {
            cx.hold(name);
        }
        ui.add_space(gap::S);
    }
}
