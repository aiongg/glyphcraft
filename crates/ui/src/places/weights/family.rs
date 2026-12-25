//! The styles of the font: the ones it exports and the ones that are drawn, joined by their place on the axes, and the
//! commands that name them, link the bold ones, and take an axis out.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::interp::instance::master_weights;
use glyphcraft_engine::interp::{Designspace, InterpOptions, Location};
use glyphcraft_model::{Font, Instance, Master, axes, is_ufo_family};
use serde_json::{Value, json};

use super::axis::APART;
use super::edit::{batch, step};
use super::{WeightsWords, ends, fill};
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::weights::Weight;

/// Most styles the list shows.
const MAX_STYLES: usize = 400;

/// A style.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// Its name, its place on the axes, the master drawn there, and the masters it blends.
    pub weight: Weight,
    /// Its place among the font's instances; `None` for a drawing that no style is made of.
    pub instance: Option<usize>,
    /// The number apps know the weight by.
    pub class: f64,
    /// Its place in the row of weights; `None` for one beside it, of another width or size.
    pub row: Option<usize>,
}

/// Every style of a font, those of one line together, lightest first.
#[derive(Debug, Default)]
pub struct Family {
    pub styles: Vec<Style>,
    /// The axis a line runs along.
    pub along: Option<usize>,
}

/// The font and the row of weights a family was read from, and the family.
type Reading = (Arc<Font>, Rc<Vec<Weight>>, Rc<Family>);

/// The styles of the font as it is now, read again when the font changes or the row of weights goes elsewhere.
#[derive(Default)]
pub struct Kept(Option<Reading>);

impl Kept {
    pub fn of(&mut self, doc: &Doc) -> Rc<Family> {
        match &self.0 {
            Some((font, row, family)) if Arc::ptr_eq(font, &doc.font) && Rc::ptr_eq(row, &doc.weights) => Rc::clone(family),
            _ => {
                let family = Rc::new(Family::read(doc));
                self.0 = Some((Arc::clone(&doc.font), Rc::clone(&doc.weights), Rc::clone(&family)));
                family
            }
        }
    }
}

/// The name a style is shown by.
pub fn name_of(instance: &Instance) -> &str {
    if instance.name.is_empty() { instance.properties.value("styleNames").unwrap_or_default() } else { &instance.name }
}

/// A place with a value on every axis.
pub fn full(font: &Font, location: &[f64]) -> Vec<f64> {
    (0..font.axes.len()).map(|i| axes::design_value(location, i)).collect()
}

/// Whether two places are one.
pub fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < APART)
}

impl Family {
    pub fn read(doc: &Doc) -> Family {
        let font = &doc.font;
        if font.axes.is_empty() {
            return Family { styles: without_axes(doc), along: None };
        }
        let along = font.axes.iter().position(|a| a.tag == "wght").unwrap_or(0);
        let map = axes::mapping(font, along);
        let row = |location: &[f64]| doc.weights.iter().position(|w| same(&w.location, location));
        let mut styles: Vec<Style> = Vec::new();
        for (i, instance) in font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).take(MAX_STYLES) {
            let location = full(font, &instance.location);
            let drawn = font.masters.iter().find(|m| same(&full(font, &m.location), &location)).map(|m| m.id.clone());
            let row = row(&location);
            let weight = Weight { name: name_of(instance).to_string(), location, drawn, along: 0.0, blend: Vec::new() };
            styles.push(Style { weight, instance: Some(i), class: axes::instance_class_value(instance, "wght"), row });
        }
        for master in font.masters.iter().take(MAX_STYLES) {
            if styles.iter().any(|s| s.weight.drawn.as_ref() == Some(&master.id)) {
                continue;
            }
            let location = full(font, &master.location);
            let class = map.to_user(axes::design_value(&location, along)).round();
            let row = row(&location);
            let name = font.master_name(master).to_string();
            let weight = Weight { name, location, drawn: Some(master.id.clone()), along: 0.0, blend: Vec::new() };
            styles.push(Style { weight, instance: None, class, row });
        }
        // Only a style beside the row needs the masters looked through for what it blends.
        let space = if styles.iter().any(|s| s.row.is_none() && s.weight.drawn.is_none()) { Designspace::new(font).ok() } else { None };
        for style in &mut styles {
            let there = style.row.and_then(|row| doc.weights.get(row));
            style.weight.blend = match (&style.weight.drawn, there, &space) {
                (Some(id), ..) => vec![(id.clone(), 1.0)],
                (None, Some(there), _) => there.blend.clone(),
                (None, None, Some(space)) => {
                    master_weights(space, &Location(style.weight.location.clone()), &InterpOptions::default()).unwrap_or_default()
                }
                (None, None, None) => Vec::new(),
            };
        }
        let mut family = Family { styles, along: Some(along) };
        // The line the font starts from comes first, the others by their places on the other axes.
        let home = axes::origin(font).or(font.masters.first()).map(|m| full(font, &m.location)).unwrap_or_default();
        let beside = |location: &[f64]| location.iter().zip(&home).enumerate().any(|(i, (a, b))| i != along && (a - b).abs() >= APART);
        family.styles.sort_by(|a, b| {
            let (a, b) = (&a.weight.location, &b.weight.location);
            let others = a.iter().zip(b).enumerate().filter(|(i, _)| *i != along).map(|(_, (a, b))| a.total_cmp(b));
            let apart = others.fold(std::cmp::Ordering::Equal, std::cmp::Ordering::then);
            beside(a).cmp(&beside(b)).then(apart).then(axes::design_value(a, along).total_cmp(&axes::design_value(b, along)))
        });
        family
    }

    /// Where a style lies on the axis its line runs along.
    pub fn value(&self, style: &Style) -> f64 {
        self.along.map_or(0.0, |i| axes::design_value(&style.weight.location, i))
    }

    /// Whether two styles differ in nothing but their weight.
    pub fn in_line(&self, a: &Style, b: &Style) -> bool {
        let pairs = a.weight.location.iter().zip(&b.weight.location).enumerate();
        pairs.filter(|(i, _)| Some(*i) != self.along).all(|(_, (a, b))| (a - b).abs() < APART)
    }

    /// Whether another style lies at `v` of the style's line.
    pub fn taken(&self, style: &Style, v: f64) -> bool {
        self.styles.iter().any(|s| s != style && self.in_line(s, style) && (self.value(s) - v).abs() < APART)
    }
}

/// The styles of a font without axes: its drawings, and the styles that have no drawing of their name.
fn without_axes(doc: &Doc) -> Vec<Style> {
    let font = &doc.font;
    let plain = || font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).take(MAX_STYLES);
    // One drawing makes every style, whatever they are called.
    let only = if doc.weights.len() == 1 { plain().next().map(|(i, _)| i) } else { None };
    let mut styles: Vec<Style> = Vec::new();
    for (row, weight) in doc.weights.iter().enumerate() {
        let instance = plain().find(|(_, i)| name_of(i) == weight.name).map(|(i, _)| i).or(only);
        let found = instance.and_then(|i| font.instances.get(i));
        let mut weight = weight.clone();
        if let Some(name) = found.map(name_of).filter(|n| !n.is_empty()) {
            weight.name = name.to_string();
        }
        let class = found.map_or_else(|| super::names::class_of(&weight.name).unwrap_or(400.0), |i| axes::instance_class_value(i, "wght"));
        styles.push(Style { weight, instance, class, row: Some(row) });
    }
    let start = doc.weights.get(doc.start);
    for (i, instance) in plain() {
        if let Some(start) = start.filter(|_| styles.iter().all(|s| s.instance != Some(i))) {
            let weight = Weight { name: name_of(instance).to_string(), ..start.clone() };
            styles.push(Style { weight, instance: Some(i), class: axes::instance_class_value(instance, "wght"), row: None });
        }
    }
    styles
}

fn instance_ref(index: usize) -> Value {
    json!([{ "index": index }])
}

/// The style one links the Bold of `instance` to: the name both have in common.
fn base(instance: &Instance) -> String {
    let linked = instance.link_style.as_deref().filter(|l| !l.is_empty() && instance.is_italic);
    linked.unwrap_or_else(|| name_of(instance)).to_string()
}

/// The style a bold one belongs to. In a designspace an empty Link Style is the family alone, so its Regular.
fn belongs(font: &Font, bold: &Instance) -> String {
    match bold.link_style.as_deref() {
        Some("") if is_ufo_family(font.source.format) => return "Regular".to_string(),
        Some(link) if !link.is_empty() => return link.to_string(),
        _ => {}
    }
    let words: Vec<&str> = name_of(bold).split_whitespace().filter(|w| !matches!(*w, "Bold" | "Italic" | "Oblique")).collect();
    if words.is_empty() { "Regular".to_string() } else { words.join(" ") }
}

/// What the Bold button gives while `index` is in use.
pub fn bold_of(font: &Font, index: usize) -> Option<usize> {
    let own = font.instances.get(index)?;
    let base = base(own);
    let is = |(i, other): &(usize, &Instance)| {
        *i != index && other.kind.is_none() && other.is_bold && other.is_italic == own.is_italic && belongs(font, other) == base
    };
    font.instances.iter().enumerate().find(is).map(|(i, _)| i)
}

/// The style that `index` is the bold of.
pub fn base_of(font: &Font, index: usize) -> Option<usize> {
    font.instances.get(index).filter(|own| own.is_bold)?;
    let mut others = font.instances.iter().enumerate().filter(|(i, other)| *i != index && other.kind.is_none() && !other.is_bold);
    others.find(|(i, _)| bold_of(font, *i) == Some(index)).map(|(i, _)| i)
}

/// The styles `index` can be the bold of: the lighter ones that differ from it in nothing else.
pub fn lighter(font: &Font, index: usize) -> Vec<usize> {
    let Some(own) = font.instances.get(index) else { return Vec::new() };
    let along = font.axes.iter().position(|a| a.tag == "wght").unwrap_or(0);
    let class = |of: &Instance| axes::instance_class_value(of, "wght");
    let in_line = |other: &Instance| {
        let (a, b) = (full(font, &own.location), full(font, &other.location));
        a.iter().zip(&b).enumerate().all(|(i, (a, b))| i == along || (a - b).abs() < APART)
    };
    let is =
        |other: &Instance| other.kind.is_none() && !other.is_bold && other.is_italic == own.is_italic && class(other) < class(own) && in_line(other);
    font.instances.iter().enumerate().filter(|(i, other)| *i != index && is(other)).map(|(i, _)| i).collect()
}

/// Has the style `index` be the bold of the style `of`, or of none. `None` when it is that already.
pub fn set_base(font: &Font, index: usize, of: Option<usize>, label: &str) -> Option<CommandRef> {
    let own = font.instances.get(index)?;
    let Some(of) = of else {
        let plain = step("font.instance.setStyleLinking", json!({ "instances": instance_ref(index), "isBold": false }));
        return own.is_bold.then(|| batch(label, vec![plain]));
    };
    if base_of(font, index) == Some(of) {
        return None;
    }
    let mut steps = Vec::new();
    if let Some(old) = bold_of(font, of).filter(|old| *old != index) {
        steps.push(step("font.instance.setStyleLinking", json!({ "instances": instance_ref(old), "isBold": false })));
    }
    let link = base(font.instances.get(of)?);
    steps.push(step("font.instance.setStyleLinking", json!({ "instances": instance_ref(index), "isBold": true, "linkStyle": link })));
    Some(batch(label, steps))
}

/// Calls the style `index` `name`; the styles linked to it follow.
pub fn rename(index: usize, name: &str, label: &str) -> CommandRef {
    batch(label, vec![step("font.instance.set", json!({ "instances": instance_ref(index), "styleName": name }))])
}

/// Most weights that are named when their drawings go.
const NAMED: usize = 3;

/// What is said of the drawings that go with `command`, or of the axes that end elsewhere without them; `None` when
/// no drawing goes and no axis changes.
pub fn goes(font: &Font, command: &CommandRef, words: &WeightsWords) -> Option<String> {
    let steps = command.params.get("steps").and_then(Value::as_array)?;
    let removes = steps.iter().filter(|s| s.get("command").and_then(Value::as_str) == Some("font.master.remove"));
    let listed = removes.filter_map(|s| s.pointer("/params/masters")?.as_array()).flatten();
    let gone: Vec<&Master> = listed.filter_map(|m| font.master(m.get("id")?.as_str()?).ok()).collect();
    let drawn = |m: &&Master| font.glyphs.iter().filter(|g| g.layer(&m.id).is_some_and(|l| !l.shapes.is_empty())).count();
    let count: usize = gone.iter().map(drawn).sum();
    let weights = if gone.len() > NAMED {
        fill(words.gone_weights.as_str(), "count", &gone.len().to_string())
    } else {
        gone.iter().map(|m| font.master_name(m)).collect::<Vec<_>>().join(", ")
    };
    if let Some(ends) = ends::after(font, command, words) {
        return Some(format!("{} {ends}", fill(words.deleted.as_str(), "weight", &weights)));
    }
    match count {
        0 => None,
        1 => Some(fill(words.gone_one.as_str(), "weight", &weights)),
        _ => Some(fill(&fill(words.gone_many.as_str(), "count", &count.to_string()), "weight", &weights)),
    }
}

/// Runs `command`, and says which drawings go with it.
pub fn edit(cx: &mut PlaceCx<'_>, command: CommandRef, words: &WeightsWords) {
    let goes = goes(&cx.view.doc.font, &command, words);
    cx.edit(command);
    if let Some(text) = goes {
        cx.say(text);
    }
}

/// Takes an axis out, with the styles and drawings that lie away from the place the font starts from.
pub fn take_axis_out(doc: &Doc, index: usize, label: &str) -> Option<CommandRef> {
    let font = &doc.font;
    let home = axes::design_value(&axes::origin(font).or(font.masters.first())?.location, index);
    let away = |location: &[f64]| (axes::design_value(location, index) - home).abs() >= APART;
    let styles: Vec<Value> =
        font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none() && away(&i.location)).map(|(i, _)| json!({ "index": i })).collect();
    let drawings: Vec<Value> = font.masters.iter().filter(|m| away(&m.location)).map(|m| json!({ "id": m.id })).collect();
    if drawings.len() >= font.masters.len() {
        return None;
    }
    let mut steps = Vec::new();
    if !styles.is_empty() {
        steps.push(step("font.instance.remove", json!({ "instances": styles })));
    }
    if !drawings.is_empty() {
        steps.push(step("font.master.remove", json!({ "masters": drawings })));
    }
    steps.push(step("font.axes.remove", json!({ "axis": index })));
    Some(batch(label, steps))
}
