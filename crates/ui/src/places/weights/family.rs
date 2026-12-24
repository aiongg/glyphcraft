//! The styles of the font: the ones it exports and the ones that are drawn, joined by their place on the axes, and the
//! commands that name, move, link, draw and remove them.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Font, Instance, Master, axes};
use serde_json::{Value, json};

use super::axis::{self, APART};
use super::edit::{batch, step};
use super::{WeightsWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::number;
use crate::places::shared::doc::Doc;
use crate::places::shared::weights::Weight;

/// Most styles the list shows.
const MAX_STYLES: usize = 400;

/// A style.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// Its name, its place on the axes, and the master drawn there.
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

/// Why a style stays as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stays {
    /// The font starts from its drawing.
    Start,
    /// It has no drawing on either side.
    End,
    /// Another style is at the place.
    Taken,
    /// The place is not between the drawings, which end here.
    Beyond(f64, f64),
}

impl Stays {
    pub fn text(self, words: &WeightsWords) -> String {
        match self {
            Stays::Start => words.start_stays.as_str().to_string(),
            Stays::End => words.end_stays.as_str().to_string(),
            Stays::Taken => words.place_taken.as_str().to_string(),
            Stays::Beyond(low, high) => fill(&fill(words.place_beyond.as_str(), "low", &number(low)), "high", &number(high)),
        }
    }
}

/// The name a style is shown by.
pub fn name_of(instance: &Instance) -> &str {
    if instance.name.is_empty() { instance.properties.value("styleNames").unwrap_or_default() } else { &instance.name }
}

fn full(font: &Font, location: &[f64]) -> Vec<f64> {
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

    /// The outermost drawings of a style's line, itself left out.
    pub fn ends(&self, style: &Style) -> Option<(f64, f64)> {
        let others = self.styles.iter().filter(|s| s.weight.drawn.is_some() && s.weight.drawn != style.weight.drawn && self.in_line(s, style));
        others.map(|s| self.value(s)).fold(None, |ends, v| Some(ends.map_or((v, v), |(low, high): (f64, f64)| (low.min(v), high.max(v)))))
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

/// The style a bold one belongs to.
fn belongs(bold: &Instance) -> String {
    if let Some(link) = bold.link_style.as_deref().filter(|l| !l.is_empty()) {
        return link.to_string();
    }
    let words: Vec<&str> = name_of(bold).split_whitespace().filter(|w| !matches!(*w, "Bold" | "Italic" | "Oblique")).collect();
    if words.is_empty() { "Regular".to_string() } else { words.join(" ") }
}

/// What the Bold button gives while `index` is in use.
pub fn bold_of(font: &Font, index: usize) -> Option<usize> {
    let own = font.instances.get(index)?;
    let base = base(own);
    let is = |(i, other): &(usize, &Instance)| {
        *i != index && other.kind.is_none() && other.is_bold && other.is_italic == own.is_italic && belongs(other) == base
    };
    font.instances.iter().enumerate().find(is).map(|(i, _)| i)
}

/// What the Bold button of a style gives, and what it can give.
pub struct BoldButton {
    /// The style, by its place among the font's instances.
    pub index: usize,
    pub now: Option<usize>,
    /// The heavier styles of its line, with their names.
    pub offers: Vec<(usize, String)>,
}

/// `None` for a style that is a bold one itself, and for a drawing no style is made of.
pub fn bold_button(font: &Font, family: &Family, style: &Style) -> Option<BoldButton> {
    let index = style.instance.filter(|i| font.instances.get(*i).is_some_and(|own| !own.is_bold))?;
    let now = bold_of(font, index);
    let heavier = |s: &&Style| family.in_line(s, style) && s.class > style.class;
    let mut offered: Vec<usize> = family.styles.iter().filter(heavier).filter_map(|s| s.instance).collect();
    offered.extend(now.filter(|n| !offered.contains(n)));
    let offers = offered.into_iter().filter_map(|i| Some((i, name_of(font.instances.get(i)?).to_string()))).collect();
    Some(BoldButton { index, now, offers })
}

/// Has the Bold button of `index` give the style `bold`, or nothing.
pub fn set_bold(font: &Font, index: usize, bold: Option<usize>, label: &str) -> Option<CommandRef> {
    let own = font.instances.get(index)?;
    let before = bold_of(font, index);
    if before == bold {
        return None;
    }
    let mut steps = Vec::new();
    if let Some(old) = before {
        steps.push(step("font.instance.setStyleLinking", json!({ "instances": instance_ref(old), "isBold": false })));
    }
    if let Some(new) = bold {
        steps.push(step("font.instance.setStyleLinking", json!({ "instances": instance_ref(new), "isBold": true, "linkStyle": base(own) })));
    }
    Some(batch(label, steps))
}

/// Calls a style `name`, with its drawing and the styles linked to it.
pub fn rename(font: &Font, style: &Style, name: &str, label: &str) -> CommandRef {
    let old = style.weight.name.as_str();
    let mut steps = Vec::new();
    if let Some(i) = style.instance {
        steps.push(step("font.instance.set", json!({ "instances": instance_ref(i), "styleName": name })));
    }
    if let Some(master) = style.weight.drawn.as_ref().and_then(|id| font.master(id).ok())
        && (style.instance.is_none() || font.master_name(master) == old)
    {
        steps.push(step("font.master.set", json!({ "masters": [{ "id": master.id }], "name": name })));
    }
    // A second style of the old name keeps the links.
    let alone = font.instances.iter().filter(|i| name_of(i) == old).count() == 1;
    if style.instance.is_some() && alone && !old.is_empty() {
        for (i, _) in font.instances.iter().enumerate().filter(|(_, other)| other.link_style.as_deref() == Some(old)) {
            steps.push(step("font.instance.setStyleLinking", json!({ "instances": instance_ref(i), "linkStyle": name })));
        }
    }
    batch(label, steps)
}

/// Moves a style, and its drawing, to `v` on the axis `index` with the tag `tag`, unless it has to stay. A calculated
/// style lies between the drawings.
pub fn place(doc: &Doc, family: &Family, style: &Style, (index, tag): (usize, &str), v: f64, label: &str) -> Result<CommandRef, Stays> {
    let font = &doc.font;
    let to = moved(style, index, v);
    if family.styles.iter().any(|s| s != style && same(&s.weight.location, &to)) {
        return Err(Stays::Taken);
    }
    if style.weight.drawn.is_none() {
        let ends = if family.along == Some(index) { family.ends(style) } else { ends_on(font, index) };
        if let Some((low, high)) = ends.filter(|(low, high)| high - low > APART && (v < *low || v > *high)) {
            return Err(Stays::Beyond(low, high));
        }
    }
    Ok(move_to(font, family, style, (index, tag), v, label))
}

/// The place of `style` with `v` on the axis `index`.
pub fn moved(style: &Style, index: usize, v: f64) -> Vec<f64> {
    let mut to = style.weight.location.clone();
    if let Some(slot) = to.get_mut(index) {
        *slot = v;
    }
    to
}

/// The outermost drawings of the font on the axis `index`.
fn ends_on(font: &Font, index: usize) -> Option<(f64, f64)> {
    let values = font.masters.iter().map(|m| axes::design_value(&m.location, index));
    values.fold(None, |ends, v| Some(ends.map_or((v, v), |(low, high): (f64, f64)| (low.min(v), high.max(v)))))
}

/// A calculated style with a point of its own in the numbers of the axis its line runs along takes the point along, so
/// that it keeps its number.
pub fn move_to(font: &Font, family: &Family, style: &Style, (index, tag): (usize, &str), v: f64, label: &str) -> CommandRef {
    let from = family.value(style);
    let numbered = family.along == Some(index)
        && axes::mapping_parameter(font, tag).is_some_and(|points| points.iter().any(|(_, at)| (at - from).abs() < APART));
    if numbered && style.weight.drawn.is_none() && style.instance.is_some() {
        return batch(label, vec![step("font.instance.setPlaces", json!({ "axis": tag, "moves": [{ "from": from, "to": v }] }))]);
    }
    let mut steps = Vec::new();
    if let Some(i) = style.instance {
        steps.push(step("font.instance.set", json!({ "instances": instance_ref(i), "axes": { tag: v } })));
    }
    if let Some(id) = &style.weight.drawn {
        steps.push(step("font.master.set", json!({ "masters": [{ "id": id }], "axes": { tag: v } })));
    }
    batch(label, steps)
}

/// Gives a style a drawing of its own, or has it be calculated from the others, unless it has to stay.
pub fn set_drawn(doc: &Doc, family: &Family, style: &Style, drawn: bool, label: &str) -> Result<Option<CommandRef>, Stays> {
    if drawn {
        let instance = style.instance.map(|i| json!({ "instance": { "index": i } }));
        return Ok(instance.map(|params| CommandRef::with_params("font.instance.toMaster", params)));
    }
    if doc.is_origin(&style.weight) {
        return Err(Stays::Start);
    }
    let at = family.value(style);
    let inside = family.ends(style).is_some_and(|(low, high)| at > low + APART && at < high - APART);
    if inside { Ok(calculate(doc, style, label)) } else { Err(Stays::End) }
}

/// Has a drawn style be calculated from the others.
fn calculate(doc: &Doc, style: &Style, label: &str) -> Option<CommandRef> {
    let id = style.weight.drawn.as_ref()?;
    let mut steps = Vec::new();
    if style.instance.is_none() {
        let class = style.class.round().clamp(1.0, 1000.0);
        steps.push(step(
            "font.instance.add",
            json!({ "styleName": style.weight.name, "axes": axis::location(doc, &style.weight), "weightClass": class }),
        ));
    }
    steps.push(step("font.master.remove", json!({ "masters": [{ "id": id }] })));
    Some(batch(label, steps))
}

/// Whether a style is one of several made from one drawing, in a font without axes, and not the one the drawing stands for.
fn shares(family: &Family, style: &Style) -> bool {
    family.along.is_none() && style.row.is_none()
}

/// Whether a style can go: the drawing the font starts from cannot.
pub fn can_go(doc: &Doc, family: &Family, style: &Style) -> bool {
    shares(family, style) || !doc.is_origin(&style.weight)
}

/// Takes a style out of the font, with its drawing, unless it has to stay.
pub fn take_out(doc: &Doc, family: &Family, style: &Style, label: &str) -> Result<CommandRef, Stays> {
    if !can_go(doc, family, style) {
        return Err(Stays::Start);
    }
    let mut steps = Vec::new();
    if let Some(i) = style.instance {
        steps.push(step("font.instance.remove", json!({ "instances": instance_ref(i) })));
    }
    if let Some(id) = style.weight.drawn.as_ref().filter(|_| !shares(family, style)) {
        steps.push(step("font.master.remove", json!({ "masters": [{ "id": id }] })));
    }
    Ok(batch(label, steps))
}

/// Most weights that are named when their drawings go.
const NAMED: usize = 3;

/// What is said of the drawings that go with `command`; `None` when none does.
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

/// Where the drawings of axis `index` end, in the numbers a user of the font sees.
pub fn ends_of(font: &Font, index: usize) -> String {
    let map = axes::mapping(font, index);
    let values = font.masters.iter().map(|m| map.to_user(axes::design_value(&m.location, index))).filter(|v| v.is_finite());
    let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
    if low > high {
        String::new()
    } else if high - low < APART {
        number(low.round())
    } else {
        format!("{} – {}", number(low.round()), number(high.round()))
    }
}
