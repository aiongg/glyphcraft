//! The second row of the section Spacing: the height and the vertical origin of glyphs that are set from top to bottom.
//! Where a glyph has none of its own the field shows the default in gray, and Reset goes back to it.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui};
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_spacing::{Field, effective_key, glyph_metric};
use serde_json::{Value, json};

use super::GlyphFormWords;
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Entered, Links};
use crate::places::glyphs::GlyphsWords;
use crate::places::glyphs::fields::{batch, label_of, same, step};
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, Number, Turn, follow, linked, pair};
use crate::places::shared::line::Side;
use crate::places::shared::store::WeightKey;
use crate::places::shared::weights::Weight;

const FIELDS: [Field; 2] = [Field::VertWidth, Field::VertOrigin];
/// The scripts that are set from top to bottom, always or beside lines that run across.
const DOWN: [&str; 8] = ["han", "kana", "hiragana", "katakana", "hangul", "bopomofo", "mongolian", "phagspa"];
/// The endings of the forms a glyph has in a line from top to bottom.
const FORMS: [&str; 2] = [".vert", ".vrt2"];

fn command_of(field: Field) -> &'static str {
    if field == Field::VertWidth { "spacing.setVerticalWidth" } else { "spacing.setVerticalOrigin" }
}

/// Whether `layer` or its glyph says what `field` is.
fn has_own(glyph: &Glyph, layer: &Layer, field: Field) -> bool {
    let number = if field == Field::VertWidth { layer.info.vert_width } else { layer.info.vert_origin };
    number.is_some() || effective_key(glyph, layer, field).is_some()
}

/// The drawings of `name` that count at `weight`, each with its part.
fn drawings<'f>(font: &'f Font, weight: &Weight, name: &str) -> Vec<(&'f Layer, f64)> {
    let Some(glyph) = font.glyph(name) else { return Vec::new() };
    links::drawings(font, weight, name).iter().filter_map(|(id, part)| Some((links::layer(glyph, id)?, *part))).collect()
}

fn metric(font: &Font, name: &str, layer: &Layer, field: Field) -> Option<f64> {
    glyph_metric(font, font.glyph(name)?, layer, field).ok().flatten()
}

/// `field` of `name` at `weight`; `None` without a drawing there.
fn value_of(font: &Font, weight: &Weight, name: &str, field: Field) -> Option<f64> {
    let there: Vec<(f64, f64)> =
        drawings(font, weight, name).into_iter().filter_map(|(layer, part)| Some((metric(font, name, layer, field)?, part))).collect();
    // A weight without a place lists drawings that need not agree.
    same(there.iter().map(|(value, _)| *value))
        .or_else(|| (!there.is_empty() && !weight.location.is_empty()).then(|| there.iter().map(|(value, part)| value * part).sum()))
}

/// What one field shows for the glyphs.
#[derive(Default)]
struct One {
    value: Option<f64>,
    /// None of them has a number or a key here: the value is the default.
    usual: bool,
    /// What all of them follow; empty where that is nothing or they differ.
    follows: String,
}

impl One {
    fn of(font: &Font, weight: &Weight, names: &[Arc<str>], field: Field) -> One {
        let mut keys: Vec<&str> = Vec::new();
        let mut usual = true;
        for (glyph, name) in names.iter().filter_map(|name| Some((font.glyph(name)?, name))) {
            for (layer, _) in drawings(font, weight, name) {
                usual &= !has_own(glyph, layer, field);
                keys.push(effective_key(glyph, layer, field).map_or("", |(_, key)| key));
            }
        }
        let follows = same(keys.into_iter()).unwrap_or_default().trim_start_matches('=').trim().to_string();
        let values = names.iter().filter(|name| !drawings(font, weight, name).is_empty());
        One { value: same(values.map(|name| value_of(font, weight, name, field).map(f64::round))).flatten(), usual, follows }
    }
}

struct Shown {
    font: Arc<Font>,
    names: Vec<Arc<str>>,
    weight: WeightKey,
    /// The height and the vertical origin; `None` where the row does not show.
    fields: Option<[One; 2]>,
    /// None of the glyphs has a drawing here.
    off: bool,
}

/// What a change is made to, as it was when it began: each value of a drag states the whole change from it.
struct Start {
    font: Arc<Font>,
    weight: Weight,
    names: Vec<Arc<str>>,
}

impl Start {
    fn of(names: &[Arc<str>], cx: &PlaceCx<'_>) -> Option<Start> {
        Some(Start { font: Arc::clone(&cx.view.doc.font), weight: cx.view.weight()?.clone(), names: names.to_vec() })
    }

    /// Gives `field` of the glyphs the number `value` at the weight. Between drawings each of them changes by as much.
    fn put(&self, field: Field, value: f64, label: &str) -> CommandRef {
        let (low, high) = field.range().into_inner();
        let kept = |value: f64| (value.clamp(low, high) * 100.0).round() / 100.0;
        let drawn = self.weight.drawn.is_some();
        let mut steps = Vec::new();
        let mut at_once: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for name in &self.names {
            let name: &str = name;
            let now = value_of(&self.font, &self.weight, name, field);
            for (layer, _) in drawings(&self.font, &self.weight, name) {
                match (now, metric(&self.font, name, layer, field)) {
                    (Some(now), Some(own)) if !drawn => {
                        steps.push(step(command_of(field), json!({ "glyphs": [name], "layer": layer.id, "value": kept(own + value - now) })));
                    }
                    _ => at_once.entry(&layer.id).or_default().push(name),
                }
            }
        }
        steps.extend(at_once.iter().map(|(layer, names)| step(command_of(field), json!({ "glyphs": names, "layer": layer, "value": kept(value) }))));
        batch(label, &steps)
    }

    /// Gives the glyphs that have a height or an origin of their own at the weight the default again.
    fn reset(&self, label: &str) -> CommandRef {
        let mut steps = Vec::new();
        for field in FIELDS {
            let mut own: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (glyph, name) in self.names.iter().filter_map(|name| Some((self.font.glyph(name)?, name))) {
                for (layer, _) in drawings(&self.font, &self.weight, name).into_iter().filter(|(layer, _)| has_own(glyph, layer, field)) {
                    own.entry(&layer.id).or_default().push(name);
                }
            }
            steps.extend(own.iter().map(|(layer, names)| step(command_of(field), json!({ "glyphs": names, "layer": layer, "reset": true }))));
        }
        batch(label, &steps)
    }
}

/// What the row keeps from pass to pass.
#[derive(Default)]
pub(super) struct Tall {
    shown: Option<Rc<Shown>>,
    drag: Option<Start>,
}

/// Whether the row shows for `glyphs`: one has a height or an origin of its own at any weight, or is set from top to bottom.
fn shows(glyphs: &[&Arc<Glyph>], cx: &mut PlaceCx<'_>) -> bool {
    let own = |glyph: &Glyph| glyph.layers.iter().any(|layer| FIELDS.iter().any(|field| has_own(glyph, layer, *field)));
    let formed = |glyph: &Glyph| FORMS.iter().any(|form| glyph.name.ends_with(form));
    if glyphs.iter().any(|glyph| own(glyph) || formed(glyph)) {
        return true;
    }
    let Ok(props) = cx.old_window().session.effective_props() else { return false };
    let down = |script: &str| DOWN.contains(&script.to_lowercase().replace(['-', '_', ' '], "").as_str());
    glyphs
        .iter()
        .filter_map(|glyph| props.get(glyph))
        .any(|props| props.direction.value.as_deref().is_some_and(|way| way.starts_with("VT")) || props.script.value.as_deref().is_some_and(down))
}

impl Tall {
    fn shown(&mut self, cx: &mut PlaceCx<'_>, names: &[Arc<str>]) -> Rc<Shown> {
        let (font, weight) = (Arc::clone(&cx.view.doc.font), cx.view.key());
        if let Some(shown) = &self.shown
            && Arc::ptr_eq(&shown.font, &font)
            && shown.weight == weight
            && shown.names == names
        {
            return Rc::clone(shown);
        }
        let glyphs: Vec<&Arc<Glyph>> = names.iter().filter_map(|name| font.glyph(name)).collect();
        // While one drags the row stays, also at the value it began from.
        let shows = self.drag.is_some() || shows(&glyphs, cx);
        let held = cx.view.weight().filter(|_| shows);
        let off = held.is_none_or(|weight| names.iter().all(|name| drawings(&font, weight, name).is_empty()));
        let fields = held.map(|weight| FIELDS.map(|field| One::of(&font, weight, names, field)));
        let shown = Rc::new(Shown { font: Arc::clone(&font), names: names.to_vec(), weight, fields, off });
        self.shown = Some(Rc::clone(&shown));
        shown
    }

    /// The row for `names`; what is typed goes to `to`. Gives a text that is no number, and the field it is for: [`typed`].
    pub fn row(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], to: &[Arc<str>]) -> Option<(Field, String)> {
        let shown = self.shown(cx, names);
        let [height, origin] = shown.fields.as_ref()?;
        let form = Env::of(ui).words::<GlyphFormWords>();
        let ([at_height, at_origin], slot) = pair(ui);
        let rows: [(Field, &str, Icon, &One, Rect); 2] = [
            (Field::VertWidth, form.height.as_str(), Icon::Heights, height, at_height),
            (Field::VertOrigin, form.vertical_origin.as_str(), Icon::OriginPoint, origin, at_origin),
        ];
        let mut entered = None;
        for (field, name, icon, one, rect) in rows {
            let number = Number::new(name, one.value).icon(icon).range(field.range()).usual(one.usual).off(shown.off);
            let (turn, text) = number.show_text(ui, rect);
            entered = text.map(|text| (field, text)).or(entered);
            if let Some(turn) = turn {
                self.turned(cx, field, turn, (names, to));
            }
        }
        let reset = IconButton::new(Icon::Reset, form.reset_vertical.as_str()).off(shown.off || (height.usual && origin.usual));
        if reset.show(ui, slot).clicked()
            && let Some(start) = Start::of(names, cx)
        {
            let label = label_of(names, &cx.view.doc, &GlyphsWords::english());
            cx.edit(start.reset(&label));
        }
        let said: Vec<(Rect, &str)> = rows.iter().map(|(.., one, at)| (*at, one.follows.as_str())).filter(|(_, from)| !from.is_empty()).collect();
        if !said.is_empty() {
            linked(ui, &said);
        }
        entered
    }

    fn turned(&mut self, cx: &mut PlaceCx<'_>, field: Field, turn: Turn<f64>, (names, to): (&[Arc<str>], &[Arc<str>])) {
        let start = match (turn, self.drag.take()) {
            (Turn::Begin, _) => Start::of(names, cx),
            (Turn::Put(_), _) => Start::of(to, cx),
            (_, drag) => drag,
        };
        let Some(start) = start else { return };
        let label = label_of(&start.names, &cx.view.doc, &GlyphsWords::english());
        follow(cx, &label, turn, |value| start.put(field, value, &label));
        if matches!(turn, Turn::Begin | Turn::To(_)) {
            self.drag = Some(start);
        }
    }
}

/// Gives `field` of `names` what was typed when that is no plain number: a sum at the held weight, or `= n`, `= n + 10` and any
/// other key the engine reads at every weight.
pub(super) fn typed(cx: &mut PlaceCx<'_>, names: &[Arc<str>], field: Field, text: &str, all: &Links, words: &GlyphsWords) {
    let doc = Rc::clone(&cx.view.doc);
    let font = &doc.font;
    let label = label_of(names, &doc, &GlyphsWords::english());
    let letter = |n: &str| -> Option<Arc<str>> {
        let one = n.chars().next().filter(|_| n.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
        one.or_else(|| font.glyph(n).map(|g| g.name.as_str().into()))
    };
    let read = links::read_width(text, letter);
    if let Some(Entered::Value(value)) = read {
        if let Some(start) = Start::of(names, cx) {
            cx.edit(start.put(field, value, &label));
        }
        return;
    }
    let link = read.as_ref().and_then(|read| read.link(Side::Right));
    let key = match &link {
        Some((_, key)) => key.clone(),
        None if text.trim().starts_with('=') => text.split_whitespace().collect(),
        None => return cx.say(words.bad_number.as_str()),
    };
    // A glyph cannot follow itself. When it is the only one, the command says so.
    let others: Vec<&Arc<str>> = names.iter().filter(|name| link.as_ref().is_none_or(|(to, _)| to.0 != **name)).collect();
    let others = if others.is_empty() { names.iter().collect() } else { others };
    let mut there: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for name in others {
        for id in links::keyable(font, all, name, field, &key) {
            there.entry(id).or_default().push(name);
        }
    }
    let steps: Vec<Value> =
        there.iter().map(|(layer, names)| step(command_of(field), json!({ "glyphs": names, "layer": layer, "value": key }))).collect();
    if steps.is_empty() {
        return;
    }
    cx.edit(batch(&label, &steps));
    if let Some((to, _)) = link {
        cx.say(craft::i18n::fmt(words.follows.as_str(), &[("letter", &doc.show(&to.0))]));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use glyphcraft_spacing::Field;

    use super::{One, Start};
    use crate::places::shared::weights::Weight;
    use crate::places::testing::masters;

    /// Between two drawings the height is what they give there, and a change moves both by as much.
    #[test]
    fn a_height_between_two_drawings_moves_both() {
        let mut s = crate::places::testing::font();
        let ids = masters(&s);
        let default =
            s.font().unwrap().glyph("n").unwrap().layer(&ids[1]).and_then(|l| super::metric(s.font().unwrap(), "n", l, Field::VertWidth)).unwrap();
        s.execute("spacing.setVerticalWidth", &serde_json::json!({ "glyphs": ["n"], "layer": ids[1], "value": default + 200.0 })).unwrap();
        let weight = Weight { location: vec![500.0], blend: ids.iter().map(|id| (id.clone(), 0.5)).collect(), ..Weight::default() };
        let names: Vec<Arc<str>> = vec!["n".into()];
        let font = Arc::new(s.font().unwrap().clone());
        let one = One::of(&font, &weight, &names, Field::VertWidth);
        let now = one.value.unwrap();
        assert!(now > default && now < default + 200.0 && !one.usual, "{now}");
        let put = Start { font, weight, names }.put(Field::VertWidth, now + 50.0, "Height");
        let steps = put.params["steps"].as_array().unwrap().clone();
        let values: Vec<f64> = steps.iter().map(|step| step["params"]["value"].as_f64().unwrap()).collect();
        assert_eq!(values.len(), 2, "{steps:?}");
        assert!(values.iter().any(|v| (v - default - 50.0).abs() < 0.6) && values.iter().any(|v| (v - default - 250.0).abs() < 0.6), "{values:?}");
    }
}
