//! `glyph.addMark` on made-up fonts, the same ones in every run: opened as they are, so that parts and widths need not be
//! where alignment would have them. What a letter holds before and after is compared here part by part.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::components::align::{Hold, align_layer, held_by, holds_in_place};
use glyphcraft_engine::components::auto_layer::set_layer_recipe;
use glyphcraft_engine::components::compose::composite_glyph;
use glyphcraft_engine::components::first_places::{Pairs, said_marks};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Glyph, GlyphTable, Layer, Shape, Transform};
use serde_json::{Value, json};

/// How many fonts each of the tests makes; they run beside each other.
const FONTS: u64 = 375;
const LETTERS: [(&str, u32, &[&str]); 8] = [
    ("eacute", 0xE9, &["e", "acutecomb"]),
    ("uacute", 0xFA, &["u", "acutecomb"]),
    ("edieresis", 0xEB, &["e", "dieresiscomb"]),
    ("udieresis", 0xFC, &["u", "dieresiscomb"]),
    ("udieresismacron", 0x1D6, &["u", "dieresiscomb", "macroncomb"]),
    ("emacron", 0x113, &["e", "macroncomb"]),
    ("sdotbelowdotaccent", 0x1E69, &["s", "dotbelowcomb", "dotaccentcomb"]),
    ("edotaccent", 0x117, &["e", "dotaccentcomb"]),
];
const MARKS: [(&str, u32, f64); 5] = [
    ("acutecomb", 0x301, 560.0),
    ("dieresiscomb", 0x308, 560.0),
    ("macroncomb", 0x304, 570.0),
    ("dotbelowcomb", 0x323, -190.0),
    ("dotaccentcomb", 0x307, 580.0),
];

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    /// Between `least` and `least + 60`, to either side.
    fn off(&mut self, least: u64) -> f64 {
        let by = (least + self.below(60)) as f64;
        if self.chance(50) { by } else { -by }
    }
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters with every glyph drawn, no anchors, and the letters empty.
fn template() -> Font {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let mut draw = |glyph: &str, x: f64, y: f64, width: f64, height: f64| {
        for (i, id) in ids.iter().enumerate() {
            let at = json!({"glyph": glyph, "layer": id, "x": x + 10.0 * i as f64, "y": y, "width": width, "height": height});
            run(&mut s, "path.addRectangle", at);
        }
    };
    for base in ["e", "u", "s"] {
        draw(base, 50.0, 0.0, 400.0, 500.0);
    }
    for (name, code, y) in MARKS {
        for (name, unicodes) in [(name.to_string(), vec![code]), (format!("{name}.alt"), vec![])] {
            run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": unicodes}));
            for (i, id) in ids.iter().enumerate() {
                let at = json!({"glyph": name, "layer": id, "x": 150 + 10 * i, "y": y, "width": 100, "height": 90});
                run(&mut s, "path.addRectangle", at);
            }
        }
    }
    for name in ["hat", "zz", "mm", "eacute.ss01", "e.alt", "u.alt", "flag", "nn", "ww"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": []}));
    }
    for (name, code, _) in LETTERS {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    let mut font = Font::clone(s.font().unwrap());
    for (master, at) in Arc::make_mut(&mut font.masters).iter_mut().zip([100.0, 900.0]) {
        master.location = PerAxis::as_read(vec![at]);
    }
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    for name in names {
        font.glyph_mut(&name).unwrap().layers.iter_mut().for_each(|l| l.anchors.clear());
    }
    font
}

/// Puts components of `names` on layer `i` of `glyph` where alignment has them, and with `moves` then moves some of them, the width too.
fn build(font: &mut Font, rng: &mut Rng, glyph: &str, i: usize, names: &[String], moves: bool) {
    let id = {
        let mut g = font.glyph_mut(glyph).unwrap();
        g.layers[i].shapes = names.iter().map(|n| Shape::Component(Component::new(n.as_str(), 0.0, 0.0))).collect();
        g.layers[i].id.clone()
    };
    if let Some(aligned) = align_layer(font, &GlyphData::new().unwrap(), glyph, &id).unwrap() {
        font.glyph_mut(glyph).unwrap().layers[i] = aligned;
    }
    if !moves {
        return;
    }
    let mut g = font.glyph_mut(glyph).unwrap();
    let layer = &mut g.layers[i];
    for shape in &mut layer.shapes {
        let Shape::Component(c) = shape else { continue };
        if rng.chance(20) {
            let t = c.affine().as_coeffs();
            c.transform = Component::new("x", t[4] + rng.off(5), t[5] + rng.off(5)).transform;
        }
        if rng.chance(15) {
            c.info.alignment = Alignment::Disabled;
        }
        if rng.chance(4) {
            let t = c.affine().as_coeffs();
            c.transform = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, t[4], t[5]]);
        }
    }
    if rng.chance(25) {
        layer.width += rng.off(5);
    }
}

/// A font, the letters that are to get a mark, and the mark. One letter or more, in any order.
fn font(template: &Font, seed: u64) -> (Font, Vec<usize>, &'static str) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut f = template.clone();
    let mark = MARKS[rng.below(MARKS.len() as u64) as usize].0;
    let mut letters: Vec<usize> = (0..LETTERS.len()).filter(|l| LETTERS[*l].2.contains(&mark)).collect();
    if rng.chance(50) {
        letters.reverse();
    }
    let all = letters.clone();
    if rng.chance(40) {
        letters.truncate(1);
    }
    let anchor = |f: &mut Font, glyph: &str, i: usize, name: &str, x: f64, y: f64| {
        f.glyph_mut(glyph).unwrap().layers[i].anchors.push(Anchor::new(name, x, y));
    };
    for i in 0..2 {
        for base in ["e", "u", "s"] {
            f.glyph_mut(base).unwrap().layers[i].width = 560.0 + 20.0 * i as f64;
            if rng.chance(10) {
                f.glyph_mut(base).unwrap().layers[i].shapes.clear();
                if rng.chance(70) {
                    continue;
                }
            }
            for (side, y) in [("top", 500.0), ("bottom", 0.0)] {
                if rng.chance(85) {
                    let x = 230.0 + rng.below(60) as f64;
                    anchor(&mut f, base, i, side, x, y);
                }
            }
        }
        for (mark, _, y) in MARKS {
            for form in [mark.to_string(), format!("{mark}.alt")] {
                let (side, plain, out) = if y < 0.0 { ("_bottom", "bottom", y) } else { ("_top", "top", y + 100.0) };
                if rng.chance(92) {
                    let x = 190.0 + rng.below(40) as f64;
                    anchor(&mut f, &form, i, side, x, if y < 0.0 { 0.0 } else { 500.0 });
                }
                if rng.chance(75) {
                    let up = rng.below(50) as f64;
                    anchor(&mut f, &form, i, plain, 200.0, out + up);
                }
            }
        }
        anchor(&mut f, "hat", i, "_top", 0.0, 0.0);
    }
    let first = f.masters[0].id.clone();
    let (moves_letters, moves_others) = (rng.chance(70), rng.chance(35));
    for (name, _, parts) in LETTERS {
        let mut layers = 2;
        if rng.chance(20) {
            let mut between = Layer::new(first.as_str(), 570.0);
            between.id = "between".to_string();
            between.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
            f.glyph_mut(name).unwrap().layers.push(between);
            layers = 3;
        }
        for i in 0..layers {
            let holds: Vec<String> = match rng.below(4) {
                0 => Vec::new(),
                1 => parts.iter().filter(|p| **p != mark).map(|p| p.to_string()).collect(),
                2 => parts.iter().map(|p| if *p == mark { format!("{p}.alt") } else { p.to_string() }).collect(),
                _ => parts.iter().map(|p| p.to_string()).collect(),
            };
            build(&mut f, &mut rng, name, i, &holds, moves_letters);
            // An automatic layer, whose recipe says what is on it or something else.
            if rng.chance(6) {
                let recipe = if holds.is_empty() || rng.chance(50) { parts.join("+") } else { holds.join("+") };
                set_layer_recipe(&mut f.glyph_mut(name).unwrap().layers[i], Some(&recipe));
            }
        }
    }
    // Numbers of their own, so that what is made with the others stays as it is.
    let mut extra = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    // A letter without a layer for a master, or for any.
    if extra.chance(15) {
        let (all, second) = (extra.chance(20), f.masters[1].id.clone());
        let lacks = LETTERS[letters[extra.below(letters.len() as u64) as usize]].0;
        f.glyph_mut(lacks).unwrap().layers.retain(|l| !all && l.id != second);
    }
    let used = LETTERS[letters[0]].0;
    for i in 0..2 {
        build(&mut f, &mut rng, "zz", i, &[used.to_string(), "hat".to_string()], moves_others);
        build(&mut f, &mut rng, "mm", i, &[used.to_string(), "u".to_string()], moves_others);
        for base in ["e", "u"] {
            if rng.chance(30) {
                build(&mut f, &mut rng, &format!("{base}.alt"), i, &[base.to_string()], moves_others);
            }
        }
    }
    // The flag stands on an anchor that only some forms of the marks have, on a letter, on two of them or on a glyph made of
    // one; the masters have different letters.
    for i in 0..2 {
        anchor(&mut f, "flag", i, "_topright", 0.0, 0.0);
        for form in MARKS.iter().flat_map(|(mark, ..)| [mark.to_string(), format!("{mark}.alt")]) {
            if extra.chance(60) {
                anchor(&mut f, &form, i, "topright", 320.0, 700.0);
            }
        }
        build(&mut f, &mut extra, "nn", i, &[used.to_string()], false);
        let mut letter = || LETTERS[all[extra.below(all.len() as u64) as usize]].0.to_string();
        let mut holds = vec![letter(), letter()];
        match extra.below(3) {
            0 => holds.truncate(1),
            1 => holds = vec!["nn".to_string()],
            _ => {}
        }
        holds.push("flag".to_string());
        build(&mut f, &mut extra, "ww", i, &holds, moves_others);
    }
    if rng.chance(25) {
        let (x, y) = (rng.off(40), rng.off(5));
        for layer in f.glyph_mut("eacute.ss01").unwrap().layers.iter_mut() {
            let place = |(name, x, y)| {
                let mut c = Component::new(name, x, y);
                c.info.alignment = Alignment::Disabled;
                Shape::Component(c)
            };
            layer.shapes = [("e", 0.0, 0.0), ("acutecomb", x, y)].map(place).to_vec();
        }
    }
    if rng.chance(20) {
        let second = f.masters[1].id.clone();
        let mut g = f.glyph_mut(used).unwrap();
        if let Some(mut kept) = g.layers.first().cloned() {
            (kept.id, kept.info.name, kept.master) = ("kept".to_string(), Some("kept".to_string()), second);
            g.layers.push(kept);
        }
    }
    // A letter the font does not have.
    if let Some(l) = all.get(1).filter(|_| rng.chance(25)) {
        let rest: Vec<Arc<Glyph>> = f.glyphs.iter().filter(|g| g.name != LETTERS[*l].0).cloned().collect();
        f.glyphs = GlyphTable::from_glyphs(rest);
    }
    if rng.chance(15) {
        Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
    }
    (f, letters, mark)
}

fn part(layer: &Layer, shape: usize) -> (&str, f64, f64) {
    let Shape::Component(c) = &layer.shapes[shape] else { panic!("a path") };
    let t = c.affine().as_coeffs();
    (c.glyph.as_str(), t[4], t[5])
}

fn near(a: (f64, f64), b: (f64, f64), by: f64) -> bool {
    (a.0 - b.0).abs() <= by && (a.1 - b.1).abs() <= by
}

/// The holds of the parts of `layer` that stand on their anchors, wherever alignment is on or off.
fn standing(font: &Font, glyph: &Glyph, layer: &Layer) -> Vec<Hold> {
    let mut on = font.clone();
    Arc::make_mut(&mut on.info).settings.disables_automatic_alignment = None;
    let mut holds = holds_in_place(&on, &GlyphData::new().unwrap(), glyph, layer).unwrap();
    holds.retain(|h| {
        let (_, x, y) = part(layer, h.shape);
        near((x, y), (h.at.x, h.at.y), 0.02)
    });
    holds
}

type Found = BTreeMap<&'static str, Vec<String>>;

fn is_between(layer: &Layer) -> bool {
    !layer.info.attrs.coordinates.is_empty()
}

fn names(layer: &Layer) -> Vec<&str> {
    (0..layer.shapes.len()).map(|k| part(layer, k).0).collect()
}

/// `after` with the letters `given` the mark as they were in `before`: they say nothing of each other's marks. One that was not there
/// is empty.
fn as_asked(before: &Font, after: &Font, given: &[&str]) -> Font {
    let mut out = after.clone();
    for name in given {
        *out.glyph_mut(name).unwrap() = before.glyph(name).map_or_else(|| Glyph::new(*name), |g| Glyph::clone(g));
    }
    out
}

/// Every fault of a letter that got the mark, by kind; and the layers and shapes where something waits. `asked` is [`as_asked`].
fn faults(
    (before, after, asked): (&Font, &Font, &Font),
    data: &GlyphData,
    letter: usize,
    mark: &str,
    found: &mut Found,
    seed: u64,
) -> Vec<(String, usize)> {
    let (name, _, recipe) = LETTERS[letter];
    let mut fault = |kind: &'static str, what: String| found.entry(kind).or_default().push(format!("font {seed}, {name} + {mark}: {what}"));
    let new = after.glyph(name).unwrap();
    // A letter that was not there had nothing, as one without a layer for a master has nothing there.
    let mut old = before.glyph(name).map_or_else(|| Glyph::new(name), |g| Glyph::clone(g));
    for layer in &new.layers {
        if !old.layers.iter().any(|l| l.id == layer.id) {
            let mut nothing = layer.clone();
            nothing.shapes.clear();
            old.layers.push(nothing);
        }
    }
    let old = &old;
    for master in after.masters.iter().filter(|m| !new.layer(&m.id).is_some_and(|l| names(l).contains(&mark))) {
        fault("a master is without the mark", master.id.clone());
    }
    // Where a letter built anew has the mark, when other letters say it.
    let mut apart = asked.clone();
    *apart.glyph_mut(name).unwrap() = Glyph::clone(old);
    let parts: Vec<String> = recipe.iter().map(|p| p.to_string()).collect();
    let slot = recipe.iter().position(|p| *p == mark).unwrap();
    let said = said_marks(&Pairs::of(&apart), data, name, &parts)[slot];
    let anew = composite_glyph(&apart, data, name, &parts).unwrap();
    let mut waiting: Vec<(String, usize)> = Vec::new();
    for (was, now) in old.layers.iter().zip(&new.layers) {
        let l = &was.id;
        let said = said && !is_between(now);
        if was.is_source_layer() && !names(now).contains(&mark) {
            fault("the mark is not there", format!("layer {l} holds {:?}", names(now)));
            continue;
        }
        let at = standing(after, new, now);
        let on = |shape: usize| at.iter().find(|h| h.shape == shape);
        let mark_at = (0..now.shapes.len()).find(|k| part(now, *k).0 == mark);
        let grown = now.shapes.len() > was.shapes.len();
        let inserted = if grown && !was.shapes.is_empty() { mark_at } else { None };
        let mut moved: Vec<usize> = Vec::new();
        let held = held_by(before, &GlyphData::new().unwrap(), old, was).unwrap();
        for k in 0..was.shapes.len() {
            let here = k + usize::from(inserted.is_some_and(|i| i <= k));
            if here >= now.shapes.len() {
                fault("a part is gone", format!("layer {l} holds {:?}", names(now)));
                break;
            }
            let ((a, x, y), (b, nx, ny)) = (part(was, k), part(now, here));
            let hold = held.iter().find(|h| h.shape == k);
            let same = near((x, y), (nx, ny), 1.0);
            if a != b {
                moved.push(k);
                if b != mark {
                    fault("another part was exchanged", format!("layer {l}, {a} is {b}"));
                }
                // One that a person placed, or that no anchor held, may stay.
                if same && hold.is_none() {
                    continue;
                }
            } else if hold.is_some_and(|h| h.by.first().is_some_and(|step| moved.contains(&step.shape))) {
                moved.push(k);
                let first = |h: &Hold| h.by.first().map(|step| step.shape);
                if on(here).map(first) != hold.map(first) {
                    fault("a part does not follow the new form", format!("layer {l}, {b} at {nx}, {ny}"));
                }
                continue;
            } else {
                if !same {
                    fault("another part moved", format!("layer {l}, {b} from {x}, {y} to {nx}, {ny}"));
                }
                continue;
            }
            if on(here).is_none() && !is_said(said, &anew, now, here, slot) {
                waiting.push((l.clone(), here));
            }
        }
        if !was.shapes.is_empty() && (was.width - now.width).abs() > 1.0 {
            fault("the width changed", format!("layer {l}, {} to {}", was.width, now.width));
        }
        let given = if was.shapes.is_empty() { mark_at } else { inserted };
        if let Some(k) = given.filter(|k| on(*k).is_none() && !is_said(said, &anew, now, *k, slot)) {
            waiting.push((l.clone(), k));
        }
    }
    waiting
}

/// Whether `part` draws in `master` with a letter among those `given` the mark that had nothing there.
fn was_empty(before: &Font, given: &[&str], part: &str, master: &str) -> bool {
    let layer = before.glyph(part).and_then(|g| g.layer(master));
    let parts = layer.iter().flat_map(|l| &l.shapes).filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None });
    given.contains(&part) && layer.is_none_or(|l| l.shapes.is_empty()) || parts.into_iter().any(|p| was_empty(before, given, p, master))
}

/// Every fault of the glyphs that are not among the letters `given` the mark: something on them is otherwise than before,
/// and does not stand on the same anchor of such a letter, or beside one that had nothing.
fn other_faults(before: &Font, after: &Font, given: &[&str], found: &mut Found, seed: u64) {
    for old in before.glyphs.iter().filter(|g| !given.contains(&g.name.as_str())) {
        let mut fault = |kind: &'static str, what: String| found.entry(kind).or_default().push(format!("font {seed}, {}: {what}", old.name));
        let Some(new) = after.glyph(&old.name) else {
            fault("a glyph is gone", String::new());
            continue;
        };
        for (was, now) in old.layers.iter().zip(&new.layers) {
            let l = &was.id;
            for a in &was.anchors {
                if !now.anchors.iter().any(|b| a.name == b.name && near((a.x, a.y), (b.x, b.y), 1.0)) {
                    fault("an anchor of another glyph moved", format!("layer {l}, {}", a.name));
                }
            }
            if was.shapes.iter().any(|s| !matches!(s, Shape::Component(_))) || was.shapes.is_empty() {
                if was.shapes != now.shapes || was.width != now.width {
                    fault("another drawing changed", format!("layer {l}"));
                }
                continue;
            }
            if names(was) != names(now) {
                fault("another glyph has other parts", format!("layer {l}, {:?} for {:?}", names(now), names(was)));
                continue;
            }
            // What stands beside a letter that had nothing follows its advance.
            let empty = |part: &str| was_empty(before, given, part, &was.master);
            let filled = names(was).into_iter().any(empty);
            let (held, holds) = (standing(before, old, was), standing(after, new, now));
            for k in 0..was.shapes.len() {
                let ((name, x, y), (_, nx, ny)) = (part(was, k), part(now, k));
                let on = |all: &[Hold]| all.iter().find(|h| h.shape == k).map(|h| h.anchor.clone());
                // It goes on an anchor of such a letter only, not of one beside it that had its parts.
                let by_empty = holds.iter().any(|h| h.shape == k && h.by.first().is_some_and(|step| empty(&step.glyph)));
                let beside = filled && on(&holds).is_none() && (y - ny).abs() <= 1.0;
                let follows = by_empty || beside || on(&holds).is_some() && on(&held) == on(&holds);
                if !near((x, y), (nx, ny), 1.0) && !follows {
                    fault("a part of another glyph moved", format!("layer {l}, {name} from {x}, {y} to {nx}, {ny}"));
                }
            }
            if (was.width - now.width).abs() > 1.0 && !filled {
                fault("the width of another glyph changed", format!("layer {l}, {} to {}", was.width, now.width));
            }
            let lost = |k: &usize| {
                let held =
                    |f: &Font, g: &Glyph, l: &Layer| held_by(f, &GlyphData::new().unwrap(), g, l).unwrap_or_default().iter().any(|h| h.shape == *k);
                held(before, old, was) && !held(after, new, now)
            };
            if (0..was.shapes.len()).any(|k| lost(&k)) {
                fault("a part of another glyph lost its hold", format!("layer {l}"));
            }
        }
    }
}

/// Whether the mark `shape` of `layer` is as far from its letter as in one built anew, where other letters say so.
fn is_said(said: bool, anew: &Glyph, layer: &Layer, shape: usize, slot: usize) -> bool {
    let Some(built) = anew.layer(&layer.master) else { return false };
    let ((base, x, y), (_, bx, by)) = (part(layer, shape), part(built, slot));
    let (first, ox, oy) = part(built, 0);
    let seat = (0..layer.shapes.len()).find(|k| part(layer, *k).0 == first);
    said && base != first && seat.is_some_and(|k| near((x - part(layer, k).1, y - part(layer, k).2), (bx - ox, by - oy), 0.02))
}

/// Letters get the mark and nothing else changes, or they stay as they were: on the fonts of one of the tests, `part`.
fn check(part: u64) {
    let template = template();
    let data = Session::with_document().glyph_data().unwrap();
    let mut found = Found::new();
    let (mut changed, mut skipped, mut waited, mut several, mut refused) = (0, 0, 0, 0, Vec::new());
    // The flag would lose its anchor, or go on one; a letter had no layer for a master.
    let (mut loses, mut goes, mut grown) = (0, 0, 0);
    for seed in part * FONTS + 1..=(part + 1) * FONTS {
        let (font, letters, mark) = font(&template, seed);
        let wanted: Vec<&str> = letters.iter().map(|l| LETTERS[*l].0).collect();
        let mut s = Session::new();
        s.add_document(font.clone(), None).unwrap();
        assert_eq!(s.font().unwrap(), &font, "opening aligns nothing");
        let out = match s.execute("glyph.addMark", &json!({"mark": mark, "glyphs": wanted})) {
            Ok(out) => out,
            Err(e) => {
                refused.push(format!("font {seed}: {e}"));
                assert_eq!(s.font().unwrap(), &font);
                continue;
            }
        };
        let list = |key: &str| -> Vec<String> { out[key].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect() };
        let given: Vec<String> = [list("added"), list("changed")].concat();
        let given: Vec<&str> = given.iter().map(String::as_str).collect();
        changed += given.len();
        skipped += out["skipped"].as_array().unwrap().len();
        several += usize::from(given.len() > 1);
        let whole = |name: &str| font.glyph(name).is_none_or(|g| font.masters.iter().all(|m| g.layer(&m.id).is_some()));
        grown += given.iter().filter(|name| !whole(name)).count();
        let told = out["skipped"].to_string();
        loses += usize::from(told.contains("`flag` in `ww`"));
        goes += usize::from(told.contains("the place of `flag` of `ww`"));
        let after = Font::clone(s.font().unwrap());
        if given.is_empty() && after != font {
            found.entry("nothing was given and the font changed").or_default().push(format!("font {seed}: {out}"));
        }
        other_faults(&font, &after, &given, &mut found, seed);
        let asked = as_asked(&font, &after, &given);
        for letter in letters.into_iter().filter(|l| given.contains(&LETTERS[*l].0)) {
            let (name, _, recipe) = LETTERS[letter];
            let waiting = faults((&font, &after, &asked), &data, letter, mark, &mut found, seed);
            let told = out["waiting"].as_array().unwrap().iter().any(|w| w["glyph"] == name);
            if !told && !waiting.is_empty() {
                found.entry("what waits is not told").or_default().push(format!("font {seed}, {name} + {mark}: {waiting:?}, {out}"));
            }
            if !told || waiting.is_empty() {
                continue;
            }
            waited += 1;
            // What waits has to arrive once the base is drawn.
            let empty: Vec<String> = after.glyph(recipe[0]).unwrap().layers.iter().filter(|l| l.shapes.is_empty()).map(|l| l.id.clone()).collect();
            let mut s = Session::new();
            s.add_document(after.clone(), None).unwrap();
            for layer in empty {
                run(&mut s, "path.addRectangle", json!({"glyph": recipe[0], "layer": layer, "x": 70, "y": 0, "width": 380, "height": 500}));
            }
            let drawn = s.font().unwrap();
            let glyph = drawn.glyph(name).unwrap();
            for (l, k) in &waiting {
                let layer = glyph.layers.iter().find(|layer| layer.id == *l).unwrap();
                if !standing(drawn, glyph, layer).iter().any(|h| h.shape == *k) {
                    found.entry("it waits for nothing").or_default().push(format!("font {seed}, {name} + {mark}: layer {l}"));
                }
            }
        }
    }
    let told: Vec<String> = found.iter().map(|(kind, all)| format!("{kind}: {}, first {}", all.len(), all[..all.len().min(3)].join("; "))).collect();
    let counts = format!(
        "{changed} changed, {skipped} skipped, {waited} waited, {several} times several, {} refused; the flag loses {loses}, goes {goes}; {grown} grown",
        refused.len()
    );
    assert!(told.is_empty(), "{counts}\n{}", told.join("\n"));
    // Fonts of every kind are among them.
    assert!(changed > 150 && skipped > 75 && waited > 2 && several > 30, "{counts}");
    assert!(loses > 0 && goes > 0 && grown > 0, "{counts}");
    eprintln!("{counts}");
    assert!(refused.len() <= FONTS as usize / 100, "{counts}\n{}", refused.join("\n"));
}

#[test]
fn nothing_else_changes_in_the_first_fonts() {
    check(0);
}

#[test]
fn nothing_else_changes_in_the_second_fonts() {
    check(1);
}

#[test]
fn nothing_else_changes_in_the_third_fonts() {
    check(2);
}

#[test]
fn nothing_else_changes_in_the_fourth_fonts() {
    check(3);
}
