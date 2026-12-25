//! `glyph.addMark` on made-up fonts, the same ones in every run: opened as they are, so that parts and widths need not be
//! where alignment would have them. What a letter holds before and after is compared here part by part.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::components::align::{Hold, align_layer, held_by, holds_in_place};
use glyphcraft_engine::components::compose::composite_glyph;
use glyphcraft_engine::components::first_places::said_marks;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Glyph, Layer, Shape};
use serde_json::{Value, json};

const FONTS: u64 = 1500;
const LETTERS: [(&str, u32, &[&str]); 4] = [
    ("eacute", 0xE9, &["e", "acutecomb"]),
    ("udieresis", 0xFC, &["u", "dieresiscomb"]),
    ("udieresismacron", 0x1D6, &["u", "dieresiscomb", "macroncomb"]),
    ("sdotbelowdotaccent", 0x1E69, &["s", "dotbelowcomb", "dotaccentcomb"]),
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
    for name in ["hat", "zz", "eacute.ss01"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": []}));
    }
    for (name, code, _) in LETTERS {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    let mut font = Font::clone(s.font().unwrap());
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    for name in names {
        font.glyph_mut(&name).unwrap().layers.iter_mut().for_each(|l| l.anchors.clear());
    }
    font
}

/// Puts components of `names` on layer `i` of `glyph` where alignment has them, then moves some of them, the width too.
fn build(font: &mut Font, rng: &mut Rng, glyph: &str, i: usize, names: &[String]) {
    let id = {
        let mut g = font.glyph_mut(glyph).unwrap();
        g.layers[i].shapes = names.iter().map(|n| Shape::Component(Component::new(n.as_str(), 0.0, 0.0))).collect();
        g.layers[i].id.clone()
    };
    if let Some(aligned) = align_layer(font, glyph, &id).unwrap() {
        font.glyph_mut(glyph).unwrap().layers[i] = aligned;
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
    }
    if rng.chance(25) {
        layer.width += rng.off(5);
    }
}

/// A font, the letter that is to get a mark, and the mark.
fn font(template: &Font, seed: u64) -> (Font, usize, &'static str) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut f = template.clone();
    let letter = rng.below(LETTERS.len() as u64) as usize;
    let (name, _, recipe) = LETTERS[letter];
    let mark = recipe[1 + rng.below(recipe.len() as u64 - 1) as usize];
    let anchor = |f: &mut Font, glyph: &str, i: usize, name: &str, x: f64, y: f64| {
        f.glyph_mut(glyph).unwrap().layers[i].anchors.push(Anchor::new(name, x, y));
    };
    for i in 0..2 {
        for base in ["e", "u", "s"] {
            f.glyph_mut(base).unwrap().layers[i].width = 560.0 + 20.0 * i as f64;
            if rng.chance(20) {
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
    for (other, _, parts) in LETTERS {
        for i in 0..2 {
            let holds: Vec<String> = match rng.below(4) {
                0 => Vec::new(),
                1 => parts.iter().filter(|p| **p != mark).map(|p| p.to_string()).collect(),
                2 => parts.iter().map(|p| if *p == mark { format!("{p}.alt") } else { p.to_string() }).collect(),
                _ => parts.iter().map(|p| p.to_string()).collect(),
            };
            build(&mut f, &mut rng, other, i, &holds);
        }
    }
    for i in 0..2 {
        build(&mut f, &mut rng, "zz", i, &[name.to_string(), "hat".to_string()]);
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
        let mut g = f.glyph_mut(name).unwrap();
        let mut kept = g.layers[0].clone();
        (kept.id, kept.info.name) = ("kept".to_string(), Some("kept".to_string()));
        kept.master.clone_from(&g.layers[1].master);
        g.layers.push(kept);
    }
    if rng.chance(20) {
        Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
    }
    (f, letter, mark)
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
    let mut holds = holds_in_place(&on, glyph, layer).unwrap();
    holds.retain(|h| {
        let (_, x, y) = part(layer, h.shape);
        near((x, y), (h.at.x, h.at.y), 0.02)
    });
    holds
}

/// Every fault of the letter after the command, by kind; and on how many layers something waited.
fn faults(
    s: &mut Session,
    before: &Font,
    letter: usize,
    mark: &str,
    out: &Value,
    found: &mut BTreeMap<&'static str, Vec<String>>,
    seed: u64,
) -> usize {
    let (name, _, recipe) = LETTERS[letter];
    let after = Font::clone(s.font().unwrap());
    let mut fault = |kind: &'static str, what: String| found.entry(kind).or_default().push(format!("font {seed}, {name} + {mark}: {what}"));
    let (old, new) = (before.glyph(name).unwrap(), after.glyph(name).unwrap());
    let user = |f: &Font, i: usize| held_by(f, f.glyph("zz").unwrap(), &f.glyph("zz").unwrap().layers[i]).unwrap_or_default();
    for i in 0..2 {
        if user(before, i).iter().any(|h| h.shape == 1) && !user(&after, i).iter().any(|h| h.shape == 1) {
            fault("a user lost its hold", format!("layer {i}"));
        }
    }
    // Where a letter built anew has the mark, when other letters say it.
    let mut apart = after.clone();
    *apart.glyph_mut(name).unwrap() = Glyph::clone(old);
    let parts: Vec<String> = recipe.iter().map(|p| p.to_string()).collect();
    let data = s.glyph_data().unwrap();
    let slot = recipe.iter().position(|p| *p == mark).unwrap();
    let said = said_marks(&apart, &data, name, &parts)[slot];
    let anew = composite_glyph(&apart, &data, name, &parts).unwrap();
    let mut waiting: Vec<(usize, usize)> = Vec::new();
    for (l, (was, now)) in old.layers.iter().zip(&new.layers).enumerate() {
        let at = standing(&after, new, now);
        let on = |shape: usize| at.iter().find(|h| h.shape == shape);
        let grown = now.shapes.len() - was.shapes.len();
        let mark_at = (0..now.shapes.len()).find(|k| part(now, *k).0 == mark);
        let inserted = if grown > 0 && !was.shapes.is_empty() { mark_at } else { None };
        let mut moved: Vec<usize> = Vec::new();
        let held = held_by(before, old, was).unwrap();
        for k in 0..was.shapes.len() {
            let here = k + usize::from(inserted.is_some_and(|i| i <= k));
            let ((a, x, y), (b, nx, ny)) = (part(was, k), part(now, here));
            let hold = held.iter().find(|h| h.shape == k);
            let same = near((x, y), (nx, ny), 1.0);
            if a != b {
                moved.push(k);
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
                waiting.push((l, here));
            }
        }
        if !was.shapes.is_empty() && (was.width - now.width).abs() > 1.0 {
            fault("the width changed", format!("layer {l}, {} to {}", was.width, now.width));
        }
        let given = if was.shapes.is_empty() { mark_at } else { inserted };
        if let Some(k) = given.filter(|k| on(*k).is_none() && !is_said(said, &anew, now, *k, slot)) {
            waiting.push((l, k));
        }
    }
    if waiting.is_empty() {
        return 0;
    }
    if out["waiting"].as_array().unwrap().is_empty() {
        fault("the mark stands on nothing", format!("{waiting:?}"));
        return 0;
    }
    // What waits has to arrive once the base is drawn.
    let base = recipe[0];
    for layer in after.glyph(base).unwrap().layers.iter().filter(|l| l.shapes.is_empty()) {
        run(s, "path.addRectangle", json!({"glyph": base, "layer": layer.id, "x": 70, "y": 0, "width": 380, "height": 500}));
    }
    let drawn = s.font().unwrap();
    let letter = drawn.glyph(name).unwrap();
    for (l, k) in &waiting {
        if !standing(drawn, letter, &letter.layers[*l]).iter().any(|h| h.shape == *k) {
            found.entry("it waits for nothing").or_default().push(format!("font {seed}, {name} + {mark}: layer {l}"));
        }
    }
    waiting.len()
}

/// Whether the mark `shape` of `layer` is as far from its letter as in one built anew, where other letters say so.
fn is_said(said: bool, anew: &Glyph, layer: &Layer, shape: usize, slot: usize) -> bool {
    let Some(built) = anew.layer(&layer.master) else { return false };
    let ((base, x, y), (_, bx, by)) = (part(layer, shape), part(built, slot));
    let (first, ox, oy) = part(built, 0);
    let seat = (0..layer.shapes.len()).find(|k| part(layer, *k).0 == first);
    said && base != first && seat.is_some_and(|k| near((x - part(layer, k).1, y - part(layer, k).2), (bx - ox, by - oy), 0.02))
}

#[test]
fn a_letter_gets_the_mark_and_nothing_else_changes_or_stays_as_it_was() {
    let template = template();
    let mut found: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let (mut changed, mut skipped, mut waited) = (0, 0, 0);
    for seed in 1..=FONTS {
        let (font, letter, mark) = font(&template, seed);
        let name = LETTERS[letter].0;
        let mut s = Session::new();
        s.add_document(font.clone(), None).unwrap();
        assert_eq!(s.font().unwrap(), &font, "opening aligns nothing");
        let out = run(&mut s, "glyph.addMark", json!({"mark": mark, "glyphs": [name]}));
        if out["changed"] == json!([name]) {
            changed += 1;
            waited += usize::from(faults(&mut s, &font, letter, mark, &out, &mut found, seed) > 0);
        } else {
            skipped += 1;
            if s.font().unwrap() != &font {
                found.entry("a skipped letter changed").or_default().push(format!("font {seed}: {out}"));
            }
        }
    }
    let told: Vec<String> = found.iter().map(|(kind, all)| format!("{kind}: {}, first {}", all.len(), all[..all.len().min(3)].join("; "))).collect();
    assert!(told.is_empty(), "{changed} changed, {skipped} skipped, {waited} waited\n{}", told.join("\n"));
    // Fonts of every kind are among them.
    assert!(changed > 300 && skipped > 300 && waited > 20, "{changed} changed, {skipped} skipped, {waited} waited");
}
