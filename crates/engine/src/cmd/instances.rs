//! Export entry commands: the `font.instance.*` commands of the Exports tab, addressed through
//! `glyphcraft_fontinfo::target`, classes within `glyphcraft_fontinfo::WEIGHT_CLASS_RANGE` and
//! `WIDTH_CLASS_RANGE`.
//!
//! Rows: `font.instance.list`, `get`, `set`, `add`, `duplicate`, `remove`, `reorder`, `setActive`,
//! `setStyleLinking`, `setWeightClass`, `setWidthClass`; `fontInfo.exports.orderIsCosmetic`,
//! `fontInfo.styleName.limits`, `fontInfo.weightClass.range`, `fontInfo.styleLinking.sameFamily`,
//! `instances.weightWidthClassIndependent`.
//!
//! Every edit validates all its parameters before it changes anything, and several targets get the
//! same change in one undo step. Warnings come from `glyphcraft_fontinfo::warnings`: the edits
//! return those of the fields they set, and the queries give every entry's, by field. The links of
//! other styles follow a renamed one and go with a removed one (`style_links`). The weight
//! and width classes are stored apart from the axis coordinates: no command here derives one from
//! the other.

use std::collections::{HashMap, HashSet};

use glyphcraft_fontinfo::made_names::{FontNames, follow_style_names};
use glyphcraft_fontinfo::{MAX_FIELD_BYTES, MAX_INSTANCES, WEIGHT_CLASS_RANGE, WIDTH_CLASS_RANGE, target, value, warnings as warn};
use glyphcraft_model::axes::{design_value, mapping};
use glyphcraft_model::{Axes, Font, Instance, PerAxis, PropertyValue, StyleClass};
use serde_json::{Map, json};

use super::masters::moved_order;
use super::style_links::{StyleLinks, own_families, unlink_copy};
use super::*;
use crate::params::{Params, kind};

/// The weight and width class an instance has when its source states none.
const DEFAULT_WEIGHT_CLASS: f64 = 400.0;
const DEFAULT_WIDTH_CLASS: f64 = 5.0;
/// The style name of a new instance.
const DEFAULT_STYLE_NAME: &str = "Regular";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.instance.list",
            "List Instances",
            [],
            None,
            "{type?: \"static\"|\"variable\", activeOnly?: bool} the instances and variable font settings in list order → {instances: [{index, id, type, name, active, weightClass, widthClass, axes: {tag: number}, isBold, isItalic, linkStyle, warnings: [{field: 'styleName'|'styleLinking'|'weightClass', message}]}]}; weightClass and widthClass are 400 and 5 when the source states none; warnings are the cautions the edits give (an unsafe or long style name, a link to another family, a weight class between the standard steps)",
            has_doc,
            list
        ),
        cmd!(
            query "font.instance.get",
            "Get Instance",
            [],
            None,
            "{instance: id|name|index} one instance or variable font setting: the fields of font.instance.list plus visible, properties ({key: text, or {language: text} when localized}) and customParameters ([{name, value, enabled}]) → {instance: {…}}",
            has_doc,
            get
        ),
        cmd!(
            "font.instance.set",
            "Edit Instance",
            [],
            None,
            "{instances: [id|name|index], active?: bool, styleName?: string, weightClass?: 1–1000, widthClass?: 1–9, axes?: {tag: number}, isBold?: bool, isItalic?: bool, linkStyle?: string (empty: no link)} write the given properties of every named entry as one undo step; axes sets the stored coordinates of the named axes only and leaves the classes alone; the instances that share a style-linked family stay in one: those linked to a renamed instance take its new name, unless another instance keeps the old one, and a renamed bold or italic is linked to the instance it had by its name (through styleMapFamilyNames where Link Style cannot say it), unless isBold, isItalic or linkStyle say otherwise; a stated name an export would build itself (full, PostScript, name table entries…) becomes the one it builds with the new style name; warnings cover the properties given (style name, the stated names it leaves as they are, style linking, weight class) → {changed: [keys], instances: [index], warnings: [string]}",
            has_doc,
            set
        ),
        cmd!(
            "font.instance.add",
            "Add Instance",
            [],
            None,
            "{styleName?: string, axes?: {tag: number}, weightClass?: 1–1000, widthClass?: 1–9} add an active static instance to the list, behind the last one that differs from it in weight alone and is not heavier, else at the end, named Regular unless a name is given, at the first master's coordinates unless axes are given; the classes are 400 and 5 unless given; warns about an unsafe or long style name and a weight class outside the standard steps → {index, name, warnings: [string]}",
            has_doc,
            add
        ),
        cmd!(
            "font.instance.duplicate",
            "Duplicate Instance",
            [],
            None,
            "{instances: [id|name|index], to?: integer} copy the named instances or variable font settings as one undo step: each copy goes right after its original, or, with to, the copies go together at position to (from 0) of the list as it was. A copy keeps its original's settings, has no id of its own and is named after it with ` copy` (then ` copy 2`…); an instance with a Link Style or a stated style-linked family gives a copy without them, linked to no other; a stated name that an export would build itself (full name, PostScript name, style-linked family) becomes the one it builds for the copy; another full name, PostScript name, unique identifier or file name gets the ending of the copy's name (`Chosen-Bold`, `Chosen-Boldcopy`); family and style names stay and are listed in the warnings, which also say when the copy shares a PostScript name or file name with its original, as one with text tokens can → {instances: [index of each copy], names: [string], warnings: [string]}",
            has_doc,
            duplicate
        ),
        cmd!(
            "font.instance.remove",
            "Delete Instance",
            [],
            None,
            "{instances: [id|name|index]} delete the named instances or variable font settings as one undo step. An instance linked to one of them, and to no other that stays, loses its link; it keeps the Bold checkbox only where its own name says Bold → {removed: count, unlinked: [style names]}",
            has_doc,
            remove
        ),
        cmd!(
            "font.instance.reorder",
            "Reorder Instances",
            [],
            None,
            "{instances: [id|name|index] or instance: id|name|index, toIndex: integer} move instances and variable font settings to another place in the list as one undo step; they end up next to each other in list order, the first of them at position toIndex, counted among the entries that stay; the order does not change any exported file → {index, indices}",
            has_doc,
            reorder
        ),
        cmd!(
            "font.instance.setActive",
            "Set Instance Active",
            [],
            None,
            "{instances: [id|name|index], active: bool} turn the Active flag on or off; File › Export skips inactive entries → {instances: [index]}",
            has_doc,
            set_active
        ),
        cmd!(
            "font.instance.setStyleLinking",
            "Set Style Linking",
            [],
            None,
            "{instances: [id|name|index], isBold?: bool, isItalic?: bool, linkStyle?: string (empty: no link)} set the Bold and Italic checkboxes and the base style name of style linking; warns when the base instance of this font has another family name, since links work only within one family → {changed: [keys], instances: [index], warnings: [string]}",
            has_doc,
            set_style_linking
        ),
        cmd!(
            "font.instance.setWeightClass",
            "Set Weight Class",
            [],
            None,
            "{instances: [id|name|index], weightClass: 1–1000} set the Weight Class (100 to 900 are the standard steps); the axis coordinates do not change; warns about a value between or beyond the standard steps, which some applications refuse → {instances: [index], warnings: [string]}",
            has_doc,
            set_weight_class
        ),
        cmd!(
            "font.instance.setWidthClass",
            "Set Width Class",
            [],
            None,
            "{instances: [id|name|index], widthClass: 1–9} set the Width Class; the axis coordinates do not change → {instances: [index]}",
            has_doc,
            set_width_class
        ),
    ]
}

// ---------- reading ----------

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.list", v)?;
    let only_type = p.opt_str("type")?;
    if let Some(t) = only_type
        && t != "static"
        && t != "variable"
    {
        return Err(p.bad(format!("`type` must be \"static\" or \"variable\", got `{t}`")));
    }
    let active_only = p.bool_or("activeOnly", false)?;
    let font = s.font()?;
    let items: Vec<Value> = font
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| only_type.is_none_or(|t| type_of(inst) == t))
        .filter(|(_, inst)| !active_only || inst.exports)
        .map(|(i, inst)| summary(font, i, inst))
        .collect();
    Ok(json!({ "instances": items }))
}

fn get(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.get", v)?;
    let font = s.font()?;
    let i = one_target(&p, font, "instance")?;
    let inst = font.instances.get(i).ok_or_else(|| p.bad(format!("there is no instance #{i}")))?;
    let mut out = summary(font, i, inst);
    if let Value::Object(map) = &mut out {
        map.insert("visible".into(), json!(inst.visible));
        map.insert("properties".into(), properties_json(inst));
        map.insert("customParameters".into(), params_json(inst));
    }
    Ok(json!({ "instance": out }))
}

/// The fields `font.instance.list` gives for one entry.
fn summary(font: &Font, index: usize, inst: &Instance) -> Value {
    json!({
        "index": index,
        "id": inst.id,
        "type": type_of(inst),
        "name": inst.name,
        "active": inst.exports,
        "weightClass": class_json(inst.weight_class.as_ref(), DEFAULT_WEIGHT_CLASS),
        "widthClass": class_json(inst.width_class.as_ref(), DEFAULT_WIDTH_CLASS),
        "axes": axes_json(font, &inst.location.in_order(&font.axes)),
        "isBold": inst.is_bold,
        "isItalic": inst.is_italic,
        "linkStyle": inst.link_style,
        "warnings": super::font::warnings_json(warn::instance(font, inst)),
    })
}

/// `static` for a static instance, else the kind the source names (`variable`).
fn type_of(inst: &Instance) -> &str {
    inst.kind.as_deref().unwrap_or("static")
}

/// A class as stored: a number, or the name an older source writes (`Bold`).
fn class_json(class: Option<&StyleClass>, default: f64) -> Value {
    match class {
        None => number_json(default),
        Some(StyleClass::Number(n)) => number_json(*n),
        Some(StyleClass::Name(name)) => json!(name),
    }
}

/// Whole numbers as JSON integers, so `400` reads back as `400`, not `400.0`.
fn number_json(n: f64) -> Value {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if n.is_finite() && n.fract() == 0.0 && n.abs() < EXACT { json!(n as i64) } else { json!(n) }
}

fn axes_json(font: &Font, location: &[f64]) -> Value {
    let mut map = Map::new();
    for (i, axis) in font.axes.iter().enumerate() {
        map.entry(axis.tag.clone()).or_insert_with(|| number_json(design_value(location, i)));
    }
    Value::Object(map)
}

fn properties_json(inst: &Instance) -> Value {
    let mut map = Map::new();
    for prop in &inst.properties.0 {
        let value = match &prop.value {
            PropertyValue::Single(text) => json!(text),
            PropertyValue::Localized(list) => Value::Object(list.iter().map(|l| (l.language.clone(), json!(l.value))).collect()),
        };
        map.entry(prop.key.clone()).or_insert(value);
    }
    Value::Object(map)
}

fn params_json(inst: &Instance) -> Value {
    Value::Array(
        inst.params.0.iter().map(|param| json!({"name": param.name, "value": value::to_json(&param.value), "enabled": !param.disabled})).collect(),
    )
}

// ---------- targets and values ----------

/// The instances a `key` parameter names, each once; at least one.
fn many_targets(p: &Params, font: &Font, key: &str) -> Result<Vec<usize>> {
    let raw = p.get(key).ok_or_else(|| p.bad(format!("`{key}` is required")))?;
    let refs = target::parse_list(raw).map_err(|e| p.bad(e.to_string()))?;
    if refs.is_empty() {
        return Err(p.bad(format!("`{key}` names no instance")));
    }
    target::instances(font, &refs).map_err(|e| p.bad(e.to_string()))
}

/// The one instance a `key` parameter names.
fn one_target(p: &Params, font: &Font, key: &str) -> Result<usize> {
    let raw = p.get(key).ok_or_else(|| p.bad(format!("`{key}` is required")))?;
    let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
    target::instance(font, &r).map_err(|e| p.bad(e.to_string()))
}

fn opt_bool(p: &Params, key: &str) -> Result<Option<bool>> {
    match p.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(p.bad(format!("`{key}` must be true or false, got {}", kind(other)))),
    }
}

fn opt_weight_class(p: &Params) -> Result<Option<u16>> {
    class_param(p, "weightClass", &WEIGHT_CLASS_RANGE)
}

fn opt_width_class(p: &Params) -> Result<Option<u16>> {
    class_param(p, "widthClass", &WIDTH_CLASS_RANGE)
}

fn class_param(p: &Params, key: &str, range: &std::ops::RangeInclusive<u16>) -> Result<Option<u16>> {
    let Some(n) = p.opt_int(key, i64::from(*range.start()), i64::from(*range.end()))? else { return Ok(None) };
    u16::try_from(n).map(Some).map_err(|_| p.bad(format!("`{key}` is out of range")))
}

/// A style name: not empty, within the field limit.
fn opt_style_name(p: &Params) -> Result<Option<String>> {
    let Some(name) = p.opt_str("styleName")? else { return Ok(None) };
    if name.trim().is_empty() {
        return Err(p.bad("`styleName` cannot be empty"));
    }
    if name.len() > MAX_FIELD_BYTES {
        return Err(p.bad(format!("`styleName` is longer than {MAX_FIELD_BYTES} bytes")));
    }
    Ok(Some(name.to_string()))
}

/// The base style of style linking: `Some(None)` clears the link (an empty string).
fn opt_link_style(p: &Params) -> Result<Option<Option<String>>> {
    let Some(name) = p.opt_str("linkStyle")? else { return Ok(None) };
    if name.len() > MAX_FIELD_BYTES {
        return Err(p.bad(format!("`linkStyle` is longer than {MAX_FIELD_BYTES} bytes")));
    }
    let name = name.trim();
    Ok(Some((!name.is_empty()).then(|| name.to_string())))
}

/// `axes: {tag: number}` as (axis index, coordinate) pairs; every tag must be one of the font's
/// axes and every coordinate finite.
fn opt_axes(p: &Params, font: &Font) -> Result<Vec<(usize, f64)>> {
    let Some(map) = p.opt_object("axes")? else { return Ok(Vec::new()) };
    let mut out = Vec::with_capacity(map.len().min(font.axes.len()));
    for (tag, v) in map {
        let i = font.axes.iter().position(|a| &a.tag == tag).ok_or_else(|| p.bad(format!("the font has no axis `{tag}`")))?;
        let n = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("`axes.{tag}` must be a finite number, got {}", kind(v))))?;
        out.push((i, n));
    }
    Ok(out)
}

/// Writes `axes` into `location`, filling the axes it leaves out with their current (or default)
/// coordinates so the location stays parallel to the font's axes.
fn place(location: &mut PerAxis<f64>, all: &Axes, axes: &[(usize, f64)]) {
    if axes.is_empty() {
        return;
    }
    let mut next = all.at((0..all.len()).map(|i| location.design(all, i)));
    for (i, n) in axes {
        if let Some(axis) = all.get(*i) {
            next.set(axis.id, *n);
        }
    }
    *location = next;
}

// ---------- editing ----------

/// The built-in properties `font.instance.set` and the narrower commands write.
#[derive(Default)]
struct Changes {
    active: Option<bool>,
    style_name: Option<String>,
    weight_class: Option<u16>,
    width_class: Option<u16>,
    axes: Vec<(usize, f64)>,
    is_bold: Option<bool>,
    is_italic: Option<bool>,
    link_style: Option<Option<String>>,
}

impl Changes {
    fn keys(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut note = |on: bool, key| {
            if on {
                out.push(key);
            }
        };
        note(self.active.is_some(), "active");
        note(self.style_name.is_some(), "styleName");
        note(self.weight_class.is_some(), "weightClass");
        note(self.width_class.is_some(), "widthClass");
        note(!self.axes.is_empty(), "axes");
        note(self.is_bold.is_some(), "isBold");
        note(self.is_italic.is_some(), "isItalic");
        note(self.link_style.is_some(), "linkStyle");
        out
    }

    fn apply(&self, inst: &mut Instance, all: &Axes) {
        if let Some(a) = self.active {
            inst.exports = a;
        }
        if let Some(name) = &self.style_name {
            inst.name.clone_from(name);
        }
        if let Some(w) = self.weight_class {
            inst.weight_class = Some(StyleClass::Number(f64::from(w)));
        }
        if let Some(w) = self.width_class {
            inst.width_class = Some(StyleClass::Number(f64::from(w)));
        }
        place(&mut inst.location, all, &self.axes);
        if let Some(b) = self.is_bold {
            inst.is_bold = b;
        }
        if let Some(i) = self.is_italic {
            inst.is_italic = i;
        }
        if let Some(link) = &self.link_style {
            inst.link_style.clone_from(link);
        }
    }
}

/// What an edit of several instances did.
struct Edited {
    changed: Vec<&'static str>,
    instances: Vec<usize>,
    warnings: Vec<String>,
}

impl Edited {
    fn full(self) -> Value {
        json!({ "changed": self.changed, "instances": self.instances, "warnings": self.warnings })
    }

    fn targets_only(self) -> Value {
        json!({ "instances": self.instances })
    }

    fn with_warnings(self) -> Value {
        json!({ "instances": self.instances, "warnings": self.warnings })
    }
}

/// Applies `changes` to the instances `key` names as one undo step, with the warnings of the
/// edited entries.
fn edit_instances(s: &mut Session, p: &Params, key: &str, label: &str, changes: &Changes) -> Result<Edited> {
    let keys = changes.keys();
    if keys.is_empty() {
        return Err(p.bad("nothing to change: give at least one property"));
    }
    let targets = many_targets(p, s.font()?, key)?;
    let warnings = s.edit(label, |font| {
        let links = (changes.style_name.is_some() || changes.link_style.is_some()).then(|| StyleLinks::of(font));
        let instances = std::sync::Arc::make_mut(&mut font.instances);
        for &i in &targets {
            let inst = instances.get_mut(i).ok_or_else(|| p.bad(format!("there is no instance #{i}")))?;
            changes.apply(inst, &font.axes);
            if let Some(links) = &links {
                links.relinked(inst, i);
            }
        }
        let mut warnings = Vec::new();
        if let Some(links) = links.filter(|_| changes.style_name.is_some()) {
            warnings.extend(links.follow(font, if changes.link_style.is_some() { &targets } else { &[] }));
        }
        let font: &Font = font;
        for &i in &targets {
            let Some(inst) = font.instances.get(i) else { continue };
            if changes.style_name.is_some() {
                warnings.extend(warn::style_name(font, inst));
            }
            if changes.is_bold.is_some() || changes.is_italic.is_some() || changes.link_style.is_some() {
                warnings.extend(warn::style_link(font, inst));
            }
            if changes.weight_class.is_some() {
                warnings.extend(warn::instance_weight_class(inst));
            }
        }
        // The class warning names no instance, so several targets would repeat it.
        warnings.dedup();
        Ok(warnings)
    })?;
    Ok(Edited { changed: keys, instances: targets, warnings })
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.set", v)?;
    let changes = Changes {
        active: opt_bool(&p, "active")?,
        style_name: opt_style_name(&p)?,
        weight_class: opt_weight_class(&p)?,
        width_class: opt_width_class(&p)?,
        axes: opt_axes(&p, s.font()?)?,
        is_bold: opt_bool(&p, "isBold")?,
        is_italic: opt_bool(&p, "isItalic")?,
        link_style: opt_link_style(&p)?,
    };
    edit_instances(s, &p, "instances", "Edit Instance", &changes).map(Edited::full)
}

fn set_active(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.setActive", v)?;
    let active = opt_bool(&p, "active")?.ok_or_else(|| p.bad("`active` is required"))?;
    let label = if active { "Include Instance in Export" } else { "Leave Instance Out of Export" };
    edit_instances(s, &p, "instances", label, &Changes { active: Some(active), ..Changes::default() }).map(Edited::targets_only)
}

fn set_style_linking(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.setStyleLinking", v)?;
    let changes =
        Changes { is_bold: opt_bool(&p, "isBold")?, is_italic: opt_bool(&p, "isItalic")?, link_style: opt_link_style(&p)?, ..Changes::default() };
    edit_instances(s, &p, "instances", "Set Style Linking", &changes).map(Edited::full)
}

fn set_weight_class(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.setWeightClass", v)?;
    let class = opt_weight_class(&p)?.ok_or_else(|| p.bad("`weightClass` is required"))?;
    edit_instances(s, &p, "instances", "Set Weight Class", &Changes { weight_class: Some(class), ..Changes::default() }).map(Edited::with_warnings)
}

fn set_width_class(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.setWidthClass", v)?;
    let class = opt_width_class(&p)?.ok_or_else(|| p.bad("`widthClass` is required"))?;
    edit_instances(s, &p, "instances", "Set Width Class", &Changes { width_class: Some(class), ..Changes::default() }).map(Edited::targets_only)
}

/// Two coordinates closer than this, in design units, are the same place on an axis.
const SAME_PLACE: f64 = 1e-5;

/// Whether an export entry is one static font, and no setting for a variable one.
pub(super) fn is_static(inst: &Instance) -> bool {
    inst.kind.as_deref() != Some("variable")
}

/// The order static instances stand in: those that differ in weight alone rise in weight, since some applications show a
/// family in stored order (`check.variations.instancesInOrder`). A new instance and Clean Up Instances both go by it.
pub(super) struct WeightOrder {
    /// The weight axis, by its place among `axes`.
    weight: usize,
    axes: Axes,
    /// The design values of the axis fall while the weights rise.
    falls: bool,
}

impl WeightOrder {
    /// The order in `font`, `None` without a weight axis. An axis without a map of its own takes its map from the
    /// instances, so all of them have to be in the font.
    pub(super) fn of(font: &Font) -> Option<Self> {
        let weight = font.axes.iter().position(|a| a.tag == "wght")?;
        let map = mapping(font, weight);
        let falls = map.pairs().first().zip(map.pairs().last()).is_some_and(|(light, heavy)| heavy.1 < light.1);
        Some(Self { weight, axes: font.axes.clone(), falls })
    }

    /// A number that rises with the weight of `inst`.
    fn weight_of(&self, inst: &Instance) -> f64 {
        let at = inst.location.design(&self.axes, self.weight);
        if self.falls { -at } else { at }
    }

    fn differ_in_weight_alone(&self, a: &Instance, b: &Instance) -> bool {
        let apart = |i: usize| (a.location.design(&self.axes, i) - b.location.design(&self.axes, i)).abs();
        (0..self.axes.len()).all(|i| i == self.weight || apart(i) < SAME_PLACE)
    }

    /// The index `new` goes to in `list`: behind the last of its line that is not heavier, else before the first of the
    /// line, and to the end when nothing differs from it in weight alone.
    fn place(&self, list: &[Instance], new: &Instance) -> usize {
        let beside = list.iter().enumerate().filter(|(_, i)| is_static(i) && self.differ_in_weight_alone(i, new));
        let line: Vec<(usize, f64)> = beside.map(|(n, i)| (n, self.weight_of(i))).collect();
        let own = self.weight_of(new);
        let behind = line.iter().rfind(|(_, weight)| *weight <= own).map(|(n, _)| n.saturating_add(1));
        behind.or_else(|| line.first().map(|(n, _)| *n)).unwrap_or(list.len())
    }

    /// The static instances `list` in order: the ones that differ in weight alone share out the places they have by
    /// weight, and those of one weight keep their order.
    pub(super) fn sorted(&self, list: &[Instance]) -> Vec<Instance> {
        let mut out = list.to_vec();
        let mut left: Vec<(usize, &Instance)> = list.iter().enumerate().collect();
        while let Some((_, first)) = left.first().copied() {
            let (line, others): (Vec<_>, Vec<_>) = left.into_iter().partition(|(_, i)| self.differ_in_weight_alone(first, i));
            left = others;
            let mut by_weight: Vec<&Instance> = line.iter().map(|(_, i)| *i).collect();
            by_weight.sort_by(|a, b| self.weight_of(a).total_cmp(&self.weight_of(b)));
            for ((n, _), inst) in line.iter().zip(by_weight) {
                if let Some(slot) = out.get_mut(*n) {
                    *slot = inst.clone();
                }
            }
        }
        out
    }
}

/// Adds a static instance to the export entries of `font` at its place by weight, and gives its index.
pub(super) fn insert_in_order(font: &mut Font, inst: Instance) -> usize {
    let end = font.instances.len();
    std::sync::Arc::make_mut(&mut font.instances).push(inst);
    let at = WeightOrder::of(font).zip(font.instances.split_last()).map_or(end, |(order, (new, others))| order.place(others, new));
    if let Some(tail) = std::sync::Arc::make_mut(&mut font.instances).get_mut(at..) {
        tail.rotate_right(1);
    }
    at
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.add", v)?;
    let name = opt_style_name(&p)?.unwrap_or_else(|| DEFAULT_STYLE_NAME.to_string());
    let weight_class = opt_weight_class(&p)?;
    let width_class = opt_width_class(&p)?;
    let axes = opt_axes(&p, s.font()?)?;
    s.edit("Add Instance", |font| {
        if font.instances.len() >= MAX_INSTANCES {
            return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} instances and variable font settings")));
        }
        let none = PerAxis::default();
        let start = font.masters.first().map_or(&none, |m| &m.location);
        let mut location = font.axes.at((0..font.axes.len()).map(|i| start.design(&font.axes, i)));
        place(&mut location, &font.axes, &axes);
        let inst = Instance {
            name,
            location,
            weight_class: weight_class.map(|w| StyleClass::Number(f64::from(w))),
            width_class: width_class.map(|w| StyleClass::Number(f64::from(w))),
            ..Instance::default()
        };
        let mut warnings = warn::style_name(font, &inst);
        warnings.extend(warn::instance_weight_class(&inst));
        let name = inst.name.clone();
        let index = insert_in_order(font, inst);
        Ok(json!({ "index": index, "name": name, "warnings": warnings }))
    })
}

fn duplicate(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.duplicate", v)?;
    let font = s.font()?;
    let mut originals = many_targets(&p, font, "instances")?;
    originals.sort_unstable();
    let count = i64::try_from(font.instances.len()).unwrap_or(i64::MAX);
    let to = p.opt_int("to", 0, count)?.and_then(|n| usize::try_from(n).ok());
    s.edit("Duplicate Instance", |font| {
        if font.instances.len().saturating_add(originals.len()) > MAX_INSTANCES {
            return Err(p.bad(format!("a font holds at most {MAX_INSTANCES} instances and variable font settings")));
        }
        let mut taken: HashSet<String> = font.instances.iter().map(|i| target::instance_name(i).to_string()).collect();
        let mut numbers: HashMap<String, usize> = HashMap::new();
        let mut copies = Vec::with_capacity(originals.len());
        let mut warnings = Vec::new();
        for &k in &originals {
            let mut copy = font.instances.get(k).cloned().ok_or_else(|| p.bad(format!("there is no instance #{k}")))?;
            // An id names one entry.
            copy.id = None;
            let name = copy_name(target::instance_name(&copy), &mut taken, &mut numbers);
            set_copy_name(&mut copy, name);
            unlink_copy(&mut copy);
            warnings.extend(warn::style_name(font, &copy));
            copies.push((k, copy));
        }
        let names: Vec<String> = copies.iter().map(|(_, c)| target::instance_name(c).to_string()).collect();
        let mut list = Vec::with_capacity(font.instances.len().saturating_add(copies.len()));
        let mut indexes = Vec::with_capacity(copies.len());
        match to {
            Some(to) => {
                list.extend(font.instances.iter().cloned());
                let at = to.min(list.len());
                indexes.extend(at..at.saturating_add(copies.len()));
                list.splice(at..at, copies.into_iter().map(|(_, c)| c));
            }
            None => {
                let mut copies = copies.into_iter().peekable();
                for (k, inst) in font.instances.iter().enumerate() {
                    list.push(inst.clone());
                    if let Some((_, copy)) = copies.next_if(|(original, _)| *original == k) {
                        indexes.push(list.len());
                        list.push(copy);
                    }
                }
            }
        }
        // The copies as their originals are, so that the names made from the style name go with the new one.
        let mut before = Font { instances: std::sync::Arc::new(list.clone()), ..font.clone() };
        for (&i, &k) in indexes.iter().zip(&originals) {
            if let (Some(place), Some(original)) = (std::sync::Arc::make_mut(&mut before.instances).get_mut(i), font.instances.get(k)) {
                *place = Instance { id: None, ..original.clone() };
            }
        }
        font.instances = std::sync::Arc::new(list);
        let follow = |font: &mut Font| {
            follow_style_names(&before, font);
            own_families(&before, font, &indexes);
            super::made_names::follow(&before, font)
        };
        let mut followed = font.clone();
        let mut stay = follow(&mut followed);
        let mut names_in_use = FontNames::of(&followed);
        let mut parted = false;
        for &i in &indexes {
            let (Some(original), Some(read)) = (before.instances.get(i), followed.instances.get(i)) else { continue };
            if let Some(copy) = std::sync::Arc::make_mut(&mut font.instances).get_mut(i) {
                parted |= names_in_use.part(original, read, copy);
            }
        }
        if parted {
            // Read again: a name that is new now is not one that stayed.
            stay = follow(font);
        } else {
            *font = followed;
        }
        let shared = indexes.iter().zip(&names).filter_map(|(&i, name)| {
            let (original, copy) = before.instances.get(i).zip(font.instances.get(i))?;
            let of = target::instance_name(original);
            shares_file(original, copy)
                .then(|| format!("`{name}` and `{of}` have the same PostScript name or file name. Change one of them before you export both."))
        });
        let warnings: Vec<String> = shared.chain(warnings).chain(stay).collect();
        Ok(json!({ "instances": indexes, "names": names, "warnings": warnings }))
    })
}

/// Whether `copy` states the PostScript name or the file name that `original` states.
fn shares_file(original: &Instance, copy: &Instance) -> bool {
    let param = |inst: &Instance, name: &str| inst.params.get(name).and_then(|v| v.as_str()).map(str::to_string);
    let postscript = |inst: &Instance| param(inst, "postscriptFontName").or_else(|| inst.properties.value("postscriptFontName").map(str::to_string));
    let same = |a: Option<String>, b: Option<String>| a.is_some() && a == b;
    same(postscript(original), postscript(copy)) || same(param(original, "fileName"), param(copy, "fileName"))
}

/// The first of `name copy`, `name copy 2`… that no entry has; `numbers` holds where to go on for
/// a name already copied.
fn copy_name(name: &str, taken: &mut HashSet<String>, numbers: &mut HashMap<String, usize>) -> String {
    let name = if name.is_empty() { DEFAULT_STYLE_NAME } else { name };
    // Room for the suffix within the field limit.
    let mut end = name.len().min(MAX_FIELD_BYTES.saturating_sub(32));
    while !name.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let base = name.get(..end).unwrap_or(name);
    let number = numbers.entry(base.to_string()).or_insert(1);
    loop {
        let candidate = if *number == 1 { format!("{base} copy") } else { format!("{base} copy {number}") };
        *number = number.saturating_add(1);
        if taken.insert(candidate.clone()) {
            return candidate;
        }
    }
}

/// Names a copy where its original's name is read from: the `styleNames` property when it has
/// one (its default language), and the name field when that is in use.
fn set_copy_name(inst: &mut Instance, name: String) {
    let listed = inst.properties.get("styleNames").is_some();
    if listed {
        inst.properties.set("styleNames", &name, true);
    }
    if !listed || !inst.name.is_empty() {
        inst.name = name;
    }
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.remove", v)?;
    let mut targets = many_targets(&p, s.font()?, "instances")?;
    targets.sort_unstable();
    let count = targets.len();
    let unlinked = s.edit("Delete Instance", |font| {
        let unlinked = StyleLinks::of(font).release(font, &targets);
        let instances = std::sync::Arc::make_mut(&mut font.instances);
        for &i in targets.iter().rev() {
            if i >= instances.len() {
                return Err(p.bad(format!("there is no instance #{i}")));
            }
            instances.remove(i);
        }
        Ok(unlinked)
    })?;
    Ok(json!({ "removed": count, "unlinked": unlinked }))
}

fn reorder(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.reorder", v)?;
    let font = s.font()?;
    let moved = match (p.get("instance"), p.get("instances")) {
        (Some(_), Some(_)) => return Err(p.bad("give `instance` or `instances`, not both")),
        (Some(_), None) => vec![one_target(&p, font, "instance")?],
        (None, _) => many_targets(&p, font, "instances")?,
    };
    let order = moved_order(&p, font.instances.len(), moved)?;
    if order.changes() {
        s.edit("Reorder Instances", |font| {
            font.instances = std::sync::Arc::new(order.order.iter().filter_map(|i| font.instances.get(*i).cloned()).collect());
            Ok(())
        })?;
    }
    Ok(json!({ "index": order.to, "indices": order.indices() }))
}
