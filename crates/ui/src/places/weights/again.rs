//! Beginning a drawing again from the other masters of its letter.
//!
//! Where the others reach the place of the drawing, the engine blends them. Past the last of them it could only carry them
//! on in a straight line, which the letters of a font seldom follow to its ends, or copy one. So the drawing is made from the
//! nearest weight, and gets the strokes, the sides and the width that the letters most like it have there ([`super::aim`]).
//! It has to stand in the order of the weights: a letter whose Regular is as thin as its Light gets no Bold from them, and
//! the reason names the two.
//!
//! Where no letter says how the font changes there, or the drawing differs in more than its weight, the copy is all there
//! is: [`Again::Copy`], which is said before anything happens. A copy into an empty weight is made without asking: nothing
//! is lost.

use std::collections::HashSet;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::special_layers::{Begins, begins_from, keeps_its_parts};
use glyphcraft_engine::components::align::aligned_components_with;
use glyphcraft_engine::interp::instance::is_drawn;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Shape, axes};
use glyphcraft_spacing::measure::slant_at;
use glyphcraft_spacing::{Field, derives_metrics_with, effective_key, metrics_source};
use serde_json::{Value, json};

use super::add::LEVEL;
use super::aim::{Aim, aim, stem};
use super::axis::APART;
use super::edit::{batch, step};
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::store::Drawn;

/// The tag of the command that begins a drawing again.
pub(super) const AGAIN: &str = "again";
/// The thickest a stroke gets or loses, as the engine takes it.
const MOST: f64 = 1000.0;
/// The least by which one weight is bolder than the one before it, in units.
const LEAST_STEP: f64 = 0.5;
/// The least change of a width that is made, as a factor.
const LEAST_SCALE: f64 = 0.0005;

/// How a drawing begins again.
#[derive(Clone, Debug, PartialEq)]
pub enum Again {
    /// Blended from the others, or carried on from one of them as the font does: the steps.
    Follows(Vec<Value>),
    /// As a plain copy of this drawing, a layer id. `asks`: something is drawn there, which the copy takes the place of.
    Copy { of: String, steps: Vec<Value>, asks: bool },
    /// It cannot, and why.
    Not(Why),
}

/// Why a drawing cannot begin again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// The letter has no other drawing.
    Alone,
    /// The other drawings do not blend with each other.
    Apart,
    /// Of two that are drawn, layer ids, the heavier one is not bolder. `part`: in the letter of this name, which it is made of.
    Order { light: String, heavy: String, part: Option<String> },
    /// The new one would not be bolder than the one before it, or the next one not bolder than it.
    Would { light: String, heavy: String },
    /// The letters that blend say nothing of one like this.
    Unlike,
    /// A letter it is made of, by name, is not drawn in this weight, a layer id.
    Part { part: String, weight: String },
    /// A copy of this drawing, a layer id, is all there is, and something is drawn that it would take the place of. Said
    /// where many are redrawn at once, which asks for no glyph by itself.
    CopyOnly { of: String },
}

impl Why {
    /// It with what `name` says in the place of the layer ids.
    pub fn with_names(self, name: impl Fn(&str) -> String) -> Why {
        match self {
            Why::Order { light, heavy, part } => Why::Order { light: name(&light), heavy: name(&heavy), part },
            Why::Would { light, heavy } => Why::Would { light: name(&light), heavy: name(&heavy) },
            Why::Part { part, weight } => Why::Part { part, weight: name(&weight) },
            Why::CopyOnly { of } => Why::CopyOnly { of: name(&of) },
            why @ (Why::Alone | Why::Apart | Why::Unlike) => why,
        }
    }
}

impl Again {
    pub fn command(&self, label: &str) -> Option<CommandRef> {
        match self {
            Again::Follows(steps) | Again::Copy { steps, .. } => Some(batch(label, steps.clone())),
            Again::Not(_) => None,
        }
    }
}

/// How the drawing `layer` of `glyph` begins again.
pub fn of(doc: &Doc, glyph: &Glyph, layer: &str) -> Again {
    let font = &*doc.font;
    let name = glyph.name.as_str();
    let mut steps = vec![step("layers.reInterpolate", json!({ "glyph": name, "layer": layer }))];
    let (parts, copied) = match begins_from(font, glyph, layer) {
        Begins::Copy(from) => (vec![from.clone()], Some(from)),
        Begins::Beyond(parts) => (parts.into_iter().map(|(id, _)| id).collect(), None),
        Begins::Blend => return Again::Follows(steps),
        Begins::Nothing => return Again::Not(Why::Alone),
        Begins::Not => return Again::Not(Why::Apart),
    };
    let Some(there) = glyph.layers.iter().find(|l| l.id == layer) else { return Again::Not(Why::Apart) };
    // A sign may be as thick in every weight. A letter is not, and one that is was not drawn for its weight yet.
    let sign = is_sign(doc, name) || doc.order.entry(name).is_some_and(|e| e.kind == Kind::Other);
    let as_it_is = |steps| match &copied {
        Some(from) => Again::Copy { of: from.clone(), steps, asks: !there.shapes.is_empty() },
        None => match no_bolder(font, glyph, &parts).filter(|_| !sign) {
            Some(why) => Again::Not(why),
            None => Again::Follows(steps),
        },
    };
    // Carried on in weight, it goes on from a drawing that differs from it in nothing else, whatever others have a part in it.
    let in_weight = copied.is_some() || parts.iter().any(|a| parts.iter().any(|b| heavier_only(font, a, b)));
    let others = glyph.layers.iter().filter(|l| l.is_master_layer() && l.id != layer && is_drawn(l) && heavier_only(font, &l.id, layer));
    let near: Vec<String> = others.map(|l| l.id.clone()).filter(|id| in_weight && copied.as_ref().is_none_or(|from| from == id)).collect();
    let Some((from, own)) = nearest(font, &near, layer).and_then(|id| Some((id, glyph.layer(id)?))) else { return as_it_is(steps) };
    // A bar or an accent among the parts says nothing of the weight and the room of a letter.
    let part =
        parts_of(font, own).find(|part| !is_sign(doc, &part.name) && !is_blank(font, part)).or_else(|| parts_of(font, own).next().filter(|_| sign));
    // Parts bring the weight of their own letters; only the room they stand in is the other drawing's.
    if !own.shapes.iter().any(|s| matches!(s, Shape::Path(_))) {
        if copied.is_some()
            && (!derives_metrics_with(font, doc.data.as_deref(), glyph, own)
                || doc.data.as_deref().is_some_and(|data| keeps_its_parts(font, data, glyph, own)))
        {
            if let Some(why) = undrawn_part(font, own, from, layer) {
                return Again::Not(why);
            }
            let Some(more) = part.or_else(|| parts_of(font, own).next()).and_then(|part| wider(part, from, layer)) else {
                return Again::Follows(steps);
            };
            steps.push(step("spacing.setWidth", json!({ "glyphs": [name], "layer": layer, "value": (own.width + more).max(0.0).round() })));
        }
        return Again::Follows(steps);
    }
    let mut made = Making { font, data: doc.data.as_deref(), glyph, own, there, steps: vec![begin_at(font, name, from, layer, copied.is_none())] };
    if own.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
        if let Some(why) = undrawn_part(font, own, from, layer) {
            return Again::Not(why);
        }
        let changes = part.and_then(|part| Some((part, stem(font, part, from)?, stem(font, part, layer)?, wider(part, from, layer)?)));
        let Some((part, was, is, more)) = changes else { return as_it_is(steps) };
        if !is_sign(doc, &part.name)
            && let Some(Why::Order { light, heavy, .. } | Why::Would { light, heavy }) = out_of_order(font, part, (from, layer), Some(is))
        {
            return Again::Not(Why::Order { light, heavy, part: Some(part.name.to_string()) });
        }
        made.around_parts(is - was, (own.width + more).max(0.0));
        return made.done();
    }
    let Some(aim) = aim(doc, glyph, from, layer) else { return as_it_is(steps) };
    if let Some(why) = out_of_order(font, glyph, (from, layer), aim.to.stem) {
        return if sign { as_it_is(steps) } else { Again::Not(why) };
    }
    if !aim.is_sane() {
        return if copied.is_some() { as_it_is(steps) } else { Again::Not(Why::Unlike) };
    }
    made.drawn(&aim);
    made.done()
}

/// The step that puts the drawing `from` in the place of `layer`. Where the engine would carry several on, it is asked for the
/// place of that one.
fn begin_at(font: &Font, name: &str, from: &str, layer: &str, several: bool) -> Value {
    let mut params = json!({ "glyph": name, "layer": layer });
    if let (true, Some(at), Some(params)) = (several, weight_of(font, from), params.as_object_mut()) {
        params.insert("location".into(), json!({ "wght": at }));
    }
    step("layers.reInterpolate", params)
}

/// The place of a master on the weight axis, as it is stored.
fn weight_of(font: &Font, id: &str) -> Option<f64> {
    let i = font.axes.iter().position(|axis| axis.tag == "wght")?;
    Some(font.master(id).ok()?.location.design(&font.axes, i))
}

/// The number apps know the weight of a master by.
fn number_of(font: &Font, id: &str) -> Option<f64> {
    let i = font.axes.iter().position(|axis| axis.tag == "wght")?;
    Some(axes::mapping(font, i).to_user(weight_of(font, id)?))
}

/// The one of `parts` that is nearest to `layer` in weight.
fn nearest<'a>(font: &Font, parts: &'a [String], layer: &str) -> Option<&'a str> {
    let at = weight_of(font, layer)?;
    let off = |id: &str| weight_of(font, id).map_or(f64::MAX, |v| (v - at).abs());
    parts.iter().map(String::as_str).min_by(|a, b| off(a).total_cmp(&off(b)))
}

/// Whether `name` is a sign, whose strokes may be as thick in every weight.
fn is_sign(doc: &Doc, name: &str) -> bool {
    let kind = doc.order.entry(name).map(|e| e.kind.plain());
    matches!(kind, Some(Kind::Punctuation | Kind::Symbol | Kind::Mark))
}

/// Whether nothing is drawn for `glyph` in any weight, as for a space.
fn is_blank(font: &Font, glyph: &Glyph) -> bool {
    !font.masters.iter().any(|m| shows(font, glyph, &m.id))
}

fn shows(font: &Font, glyph: &Glyph, id: &str) -> bool {
    Drawn::of(font, glyph, id).bounds.is_some()
}

/// The names of the glyphs `layer` is made of.
fn part_names(layer: &Layer) -> impl Iterator<Item = &str> {
    layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None })
}

/// Those of them that the font has.
fn parts_of<'a>(font: &'a Font, layer: &'a Layer) -> impl Iterator<Item = &'a Glyph> {
    part_names(layer).filter_map(|name| font.glyph(name).map(|glyph| &**glyph))
}

/// How much wider `part` is in `to` than in `from`.
fn wider(part: &Glyph, from: &str, to: &str) -> Option<f64> {
    Some(part.layer(to)?.width - part.layer(from)?.width)
}

/// The first glyph `own` is made of, in however many steps, that the font lacks or that has nothing to show in the weight `from` or
/// `to`. One that is drawn in no weight, as a space is, lacks nothing.
fn undrawn_part(font: &Font, own: &Layer, from: &str, to: &str) -> Option<Why> {
    let mut todo: Vec<(String, [&str; 2])> = part_names(own).map(|name| (name.to_string(), [to, from])).collect();
    todo.reverse();
    let mut seen = HashSet::new();
    while let Some((name, weights)) = todo.pop() {
        for weight in weights {
            if !seen.insert((name.clone(), weight)) {
                continue;
            }
            let missing = || Some(Why::Part { part: name.clone(), weight: weight.to_string() });
            let Some(part) = font.glyph(&name) else { return missing() };
            if is_blank(font, part) {
                continue;
            }
            let Some(layer) = part.layer(weight).filter(|_| shows(font, part, weight)) else { return missing() };
            todo.extend(part_names(layer).map(|name| (name.to_string(), [weight, weight])));
        }
    }
    None
}

/// Of the drawings `parts`, two that differ in their weight alone and of which the heavier one is not bolder: what is carried on
/// from them has no weight of its own.
fn no_bolder(font: &Font, glyph: &Glyph, parts: &[String]) -> Option<Why> {
    let mut row: Vec<(f64, f64, &str)> = parts.iter().filter_map(|id| Some((number_of(font, id)?, stem(font, glyph, id)?, id.as_str()))).collect();
    row.sort_by(|a, b| a.0.total_cmp(&b.0));
    row.iter().enumerate().find_map(|(i, (_, a, light))| {
        let (_, _, heavy) = row.iter().skip(i + 1).find(|(_, b, heavy)| b - a < LEAST_STEP && heavier_only(font, light, heavy))?;
        Some(Why::Order { light: (*light).to_string(), heavy: (*heavy).to_string(), part: None })
    })
}

/// Why the drawing `layer`, made from `from` with strokes of `made`, would not stand in the order of the weights: `from` does
/// not stand in it itself, or the new drawing does not.
fn out_of_order(font: &Font, glyph: &Glyph, (from, layer): (&str, &str), made: Option<f64>) -> Option<Why> {
    let others = glyph.layers.iter().filter(|l| l.is_master_layer() && l.id != layer && is_drawn(l) && heavier_only(font, &l.id, layer));
    let mut row: Vec<(f64, f64, &str)> = others.filter_map(|l| Some((number_of(font, &l.id)?, stem(font, glyph, &l.id)?, l.id.as_str()))).collect();
    let wrong = |row: &mut Vec<(f64, f64, &str)>, held: &str| {
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        row.windows(2).find_map(|pair| match pair {
            [(_, a, light), (_, b, heavy)] if (*light == held || *heavy == held) && b - a < LEAST_STEP => {
                Some(((*light).to_string(), (*heavy).to_string()))
            }
            _ => None,
        })
    };
    if let Some((light, heavy)) = wrong(&mut row, from) {
        return Some(Why::Order { light, heavy, part: None });
    }
    row.push((number_of(font, layer)?, made?, layer));
    wrong(&mut row, layer).map(|(light, heavy)| Why::Would { light, heavy })
}

/// The steps that make the drawing `there` of a letter from its drawing `own`.
struct Making<'a> {
    font: &'a Font,
    data: Option<&'a GlyphData>,
    glyph: &'a Glyph,
    own: &'a Layer,
    there: &'a Layer,
    steps: Vec<Value>,
}

impl Making<'_> {
    fn done(self) -> Again {
        Again::Follows(self.steps)
    }

    /// The measure `field` follows another letter.
    fn follows(&self, field: Field) -> bool {
        effective_key(self.glyph, self.there, field).is_some()
    }

    /// How far a stroke that stands leans to the right for every unit up.
    fn lean(&self) -> f64 {
        let at = |y| slant_at(self.font, self.glyph, self.own, y);
        at(1.0) - at(0.0)
    }

    /// Makes what `targets` names, or the whole drawing, wider by `factor`. A letter that leans does so as much as before.
    fn widen(&mut self, factor: f64, targets: &Value) {
        if (factor - 1.0).abs() < LEAST_SCALE {
            return;
        }
        let turn = |command: &str, own: Value| {
            let mut params = json!({ "glyph": self.glyph.name, "layer": self.there.id, "origin": [0, 0], "matchLayers": false });
            if let Some(params) = params.as_object_mut() {
                params.extend([&own, targets].into_iter().filter_map(Value::as_object).flatten().map(|(key, value)| (key.clone(), value.clone())));
            }
            step(command, params)
        };
        let scale = turn("transform.scale", json!({ "x": factor * 100.0, "y": 100 }));
        let lean = (self.lean() * (1.0 - factor)).atan().to_degrees();
        let back = (lean != 0.0).then(|| turn("transform.slantRight", json!({ "angle": lean })));
        self.steps.push(scale);
        self.steps.extend(back);
    }

    /// Gives the upright strokes `amount` and the level ones their part of `thicker`.
    fn thicken(&mut self, amount: f64, thicker: f64) {
        let (amount, level) = (amount.round().clamp(-MOST, MOST), (thicker * LEVEL).round().clamp(-MOST, MOST));
        if amount != 0.0 || level != 0.0 {
            let params = json!({ "glyph": self.glyph.name, "layer": self.there.id, "amount": amount, "horizontal": level, "counters": "squish" });
            self.steps.push(step("filter.changeWeight", params));
        }
    }

    fn set(&mut self, command: &str, value: f64) {
        let params = json!({ "glyphs": [self.glyph.name], "layer": self.there.id, "value": value.round(), "keepComposites": true });
        self.steps.push(step(command, params));
    }

    /// A letter of paths alone.
    fn drawn(&mut self, aim: &Aim) {
        // A mark that takes no room keeps none.
        let wide = self.own.width != 0.0;
        if wide {
            self.widen(aim.scale, &Value::Null);
        }
        self.thicken(if wide { aim.after_scale() } else { aim.thicker }, aim.thicker);
        if !wide {
            return;
        }
        // A side that follows another letter would no longer do so once it got a number: it follows it again.
        let [left, right, width] = [Field::Left, Field::Right, Field::Width].map(|field| self.follows(field));
        if !left {
            self.set("spacing.setLeftSidebearing", aim.to.left);
        }
        if !width && !right && aim.one_width {
            self.set("spacing.setWidth", aim.to.width);
        } else if !width && !right {
            self.set("spacing.setRightSidebearing", aim.to.right);
        }
        self.follow();
    }

    /// Takes the measures that follow another letter from it.
    fn follow(&mut self) {
        let follows = [Field::Left, Field::Right, Field::Width].into_iter().any(|field| self.follows(field));
        let shows_its_own = metrics_source(self.font, &self.there.master).is_none_or(|m| m.id == self.there.master);
        if follows && shows_its_own {
            let params = json!({ "glyphs": [self.glyph.name], "layer": self.there.id, "keepComposites": true });
            self.steps.push(step("glyph.updateMetrics", params));
        }
    }

    /// A letter that is made of another one and of paths, such as Ø: the other one brings its weight and the room, and the paths
    /// go along with it.
    fn around_parts(&mut self, thicker: f64, width: f64) {
        let factor = if self.own.width > 0.0 && width > 0.0 { width / self.own.width } else { 1.0 };
        let paths: Vec<usize> = self.own.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Path(_))).map(|(i, _)| i).collect();
        let anchors: Vec<&str> = self.own.anchors.iter().filter(|a| !a.info.locked).map(|a| a.name.as_str()).collect();
        self.widen(factor, &json!({ "shapes": paths, "anchors": anchors }));
        let aligned: Vec<usize> = aligned_components_with(self.font, self.data, &self.glyph.name, self.own).into_iter().map(|(i, _)| i).collect();
        let lean = self.lean();
        for (i, shape) in self.own.shapes.iter().enumerate() {
            let Shape::Component(part) = shape else { continue };
            let [.., x, y] = part.affine().as_coeffs();
            let more = ((x - lean * y) * (factor - 1.0)).round();
            if more != 0.0 && !part.info.locked && !aligned.contains(&i) {
                self.steps.push(step("component.move", json!({ "glyph": self.glyph.name, "layer": self.there.id, "components": [i], "dx": more })));
            }
        }
        self.thicken(thicker, thicker);
        if !self.follows(Field::Width) {
            self.set("spacing.setWidth", width);
        }
        self.follow();
    }
}

/// Whether the master `a` is bolder than `b`; `None` where they differ in something else, or not in their weight.
pub fn bolder(font: &Font, a: &str, b: &str) -> Option<bool> {
    if !heavier_only(font, a, b) {
        return None;
    }
    Some(number_of(font, a)? > number_of(font, b)?)
}

/// Whether two masters differ in their weight and in nothing else.
fn heavier_only(font: &Font, a: &str, b: &str) -> bool {
    let (Ok(a), Ok(b)) = (font.master(a), font.master(b)) else { return false };
    let apart = |i: usize| (a.location.design(&font.axes, i) - b.location.design(&font.axes, i)).abs() >= APART;
    font.axes.iter().enumerate().all(|(i, axis)| apart(i) == (axis.tag == "wght"))
}
