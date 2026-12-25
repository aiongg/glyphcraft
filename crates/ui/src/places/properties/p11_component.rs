//! A component, or several (card P11, [`Thing::Component`](super::Thing::Component)): the anchor it hangs on, automatic
//! alignment, position, scale and angle. What a smart component has too (card P12) is `pub(super)` here.
//!
//! The anchor is what a component is: with Edit All Masters it goes to every master, by the components each has in the
//! same place. Automatic alignment reaches the masters a position reaches, those built as the held drawing is: the window
//! takes the step to them and names the others ([`crate::shell::every_weight`]).

use std::collections::BTreeSet;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2};
use glyphcraft_engine::cmd::all_layers::{LayerMatch, layer_match};
use glyphcraft_engine::find_command;
use glyphcraft_model::{Alignment, Layer, LayerSide, Shape};
use serde_json::{Map, Value, json};

use super::Of;
use super::hand::{Hand, batch, step};
use super::nodes::used_drawings;
use crate::app::models::component_state::{ComponentState, component_state};
use crate::app::models::components::{ComponentBox, component_box};
use crate::app::tongue::Tongue;
use crate::places::doors::{self, Part, Rows};
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, IconButton, Kind, List, MenuRow, Number, Section, Turn, follow, one, pair, row, salted, switch_noted, what,
};
use crate::places::kit::{Icon, Way};
use crate::places::shared::axis_names;
use crate::places::tokens::{Look, part};
use crate::places::{PlaceCx, glyphs};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of a component.
    pub struct ComponentWords {
        several: count "glyphcraftComponentForm.several" = "{n} component" | "{n} components";
        using: template "glyphcraftComponentForm.using" = "Show Glyphs Using {name}";
        /// The title of those glyphs in the grid.
        users: template "glyphcraftComponentForm.users" = "Glyphs using {name}";
        edit_base: "glyphcraftComponentForm.editBase" = "Edit Base Glyph";
        decompose: "glyphcraftComponentForm.decompose" = "Decompose Component";
        flatten: "glyphcraftComponentForm.flatten" = "Flatten Component";
        lock: "glyphcraftComponentForm.lock" = "Lock Component";
        /// Only the undo step: in the menu a tick at the row above says it.
        unlock: "glyphcraftComponentForm.unlock" = "Unlock Component";
        reset: "glyphcraftComponentForm.reset" = "Reset Scale and Rotation";
        anchor: "glyphcraftComponentForm.anchor" = "Anchor";
        aligned: "glyphcraftComponentForm.aligned" = "Automatic alignment";
        /// Beside that switch: the one or two masters in which it is off.
        off_in: template "glyphcraftComponentForm.offIn" = "Off in {master}";
        off_in_masters: count "glyphcraftComponentForm.offInMasters" = "Off in {n} master" | "Off in {n} masters";
        position: "glyphcraftComponentForm.position" = "Position";
        x: "glyphcraftComponentForm.x" = "Horizontal position";
        y: "glyphcraftComponentForm.y" = "Vertical position";
        scale_x: "glyphcraftComponentForm.scaleX" = "Horizontal scale";
        scale_y: "glyphcraftComponentForm.scaleY" = "Vertical scale";
        keep: "glyphcraftComponentForm.keep" = "Keep proportions";
        rotation: "glyphcraftComponentForm.rotation" = "Rotation";
        slant: "glyphcraftComponentForm.slant" = "Slant";
        drawn_from: "glyphcraftComponentForm.drawnFrom" = "Drawn from";
        layer: "glyphcraftComponentForm.layer" = "Layer";
        same_master: "glyphcraftComponentForm.sameMaster" = "Same master";
        reset_value: "glyphcraftComponentForm.resetValue" = "Reset";
        /// The steps in the history.
        moved: "glyphcraftComponentForm.moved" = "Move Component";
        scaled: "glyphcraftComponentForm.scaled" = "Scale Component";
        rotated: "glyphcraftComponentForm.rotated" = "Rotate Component";
        slanted: "glyphcraftComponentForm.slanted" = "Slant Component";
    }
}

/// The most a scale takes, in percent, and the most degrees of a slant.
const LARGEST: f64 = 10_000.0;
const STEEPEST: f64 = 89.0;

const ENABLE: &str = "component.enableAutomaticAlignment";
const DISABLE: &str = "component.disableAutomaticAlignment";

/// The components that are selected.
pub(super) struct Parts {
    pub hand: Hand,
    pub part: ComponentBox,
    placing: Placing,
}

/// Whether they are aligned automatically, in every layer a change of that goes to.
#[derive(Clone, Copy, Default)]
struct Placing {
    /// `None` where they or the masters differ.
    on: Option<bool>,
    /// Some can be aligned.
    free: bool,
    can: bool,
}

impl Placing {
    fn of(hand: &Hand, part: &ComponentBox) -> Placing {
        let (mut all, mut none, mut some, mut free) = (false, false, false, false);
        for layer in reached(hand) {
            let state = component_state(hand.font(), hand.doc.data.as_deref(), &hand.glyph, layer, &part.components);
            free |= !state.alignable.is_empty();
            match state.aligned.len() {
                0 => none = true,
                n if n == state.count => all = true,
                _ => some = true,
            }
        }
        let on = if some || (all && none) { None } else { Some(all) };
        Placing { on, free, can: free || on == Some(true) }
    }
}

/// The drawings a change of alignment reaches: the held one, and with Edit All Masters the masters built as it is, less those
/// that are left out between the masters.
fn reached(hand: &Hand) -> Vec<&Layer> {
    let Some(held) = hand.layer() else { return Vec::new() };
    let used = used_drawings(hand);
    let takes = |layer: &Layer| used.as_ref().is_none_or(|used| used.contains(&layer.id));
    hand.drawings(|layer| takes(layer) && layer_match(layer, held, LayerSide::Foreground) == LayerMatch::Matched)
}

/// The names of the masters in which one of `list` is off, among those that have the same glyphs at these places; none
/// when it is off in every one of them.
fn off_in<'a>(hand: &'a Hand, list: &[usize]) -> Vec<&'a str> {
    let (Some(glyph), Some(held)) = (hand.glyph(), hand.layer()) else { return Vec::new() };
    if !held.is_master_layer() || hand.side != LayerSide::Foreground {
        return Vec::new();
    }
    let base = |layer: &'a Layer, i: usize| if let Some(Shape::Component(c)) = layer.shapes.get(i) { Some(c.glyph.as_str()) } else { None };
    let (mut masters, mut off) = (0, Vec::new());
    for master in hand.font().masters.iter() {
        let Some(layer) = glyph.layer(&master.id) else { continue };
        if !list.iter().all(|&i| base(layer, i) == base(held, i)) {
            continue;
        }
        masters += 1;
        let state = component_state(hand.font(), hand.doc.data.as_deref(), &hand.glyph, layer, list);
        if state.aligned.len() < state.count {
            off.push(master.name.as_str());
        }
    }
    if off.len() == masters { Vec::new() } else { off }
}

/// Whether every one of `list` is a component in `layer`.
fn are_components(layer: &Layer, list: &[usize]) -> bool {
    list.iter().all(|i| matches!(layer.shapes.get(*i), Some(Shape::Component(_))))
}

impl Parts {
    pub fn of(of: &Of<'_>, cx: &mut PlaceCx<'_>) -> Option<Parts> {
        let hand = Hand::of(of.canvas.as_deref(), cx)?;
        let part = cx.old_window().models.palette.info_box.component.clone()?;
        if part.glyph != hand.glyph || part.layer != hand.layer_id || !are_components(hand.layer()?, &part.components) {
            return None;
        }
        let placing = Placing::of(&hand, &part);
        Some(Parts { hand, part, placing })
    }

    fn set(&self, values: &[(&str, f64)]) -> CommandRef {
        let mut extra: Map<String, Value> = values.iter().map(|(key, v)| ((*key).to_string(), json!(v))).collect();
        extra.insert("components".into(), json!(self.part.components));
        CommandRef::with_params("component.setTransform", self.hand.own(&Value::Object(extra)))
    }

    /// Runs `id` in every master it goes to, on those of the components that `which` finds in the state they have there.
    fn each(&self, cx: &mut PlaceCx<'_>, label: &str, id: &str, which: impl Fn(ComponentState) -> Vec<usize>) {
        let layers = self.hand.drawings(|layer| are_components(layer, &self.part.components));
        let steps: Vec<Value> = layers
            .iter()
            .map(|layer| {
                (layer, which(component_state(self.hand.font(), self.hand.doc.data.as_deref(), &self.hand.glyph, layer, &self.part.components)))
            })
            .filter(|(_, list)| !list.is_empty())
            .map(|(layer, list)| step(id, self.hand.on(&layer.id, &json!({ "components": list }))))
            .collect();
        if !steps.is_empty() {
            cx.edit(batch(label, steps));
        }
    }

    /// Opens the base glyph the components have in common, where the first of them stands.
    fn open_base(&self, cx: &mut PlaceCx<'_>) {
        if let Some(first) = self.part.components.first() {
            cx.run(
                "component.editBaseGlyph",
                json!({ "in": self.hand.glyph, "layer": self.hand.layer_id, "side": self.hand.side.as_str(), "component": first }),
            );
        }
    }

    /// The components that are not locked.
    fn unlocked(&self) -> Vec<usize> {
        self.part.components.iter().copied().filter(|i| !self.part.state.locked.contains(i)).collect()
    }

    /// The head of the form.
    pub fn head(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords, icon: Option<Icon>) {
        let count = self.part.components.len();
        let several = words.several.text(count as u64, &cx.app.tongue.count(count));
        let base = self.part.base.as_deref();
        let name = base.unwrap_or(several.as_str());
        let using = words.using.fill(&[("name", name)]);
        let missing = base.is_none_or(|base| self.hand.font().glyph(base).is_none());
        let (view, ink) = (cx.view.clone(), cx.ink);
        let paint = |ui: &Ui, rect: Rect| {
            let Some(base) = base else { return };
            let drawn = view.get(base);
            let Some(b) = drawn.bounds else { return };
            // As large as its room takes it, and no larger than beside capitals: a dot stays a dot.
            let most = rect.height() / (view.em() * 0.5) as f32;
            let scale = most.min(rect.width() / (b.width() as f32).max(1.0)).min(rect.height() / (b.height() as f32).max(1.0));
            let middle = b.center();
            let origin = pos2(rect.center().x - middle.x as f32 * scale, rect.center().y + middle.y as f32 * scale);
            ink.letter(ui.painter(), &drawn, origin, scale, Look::of(ui).ink);
        };
        let kind = icon.map_or(Kind::Paint(&paint), Kind::Icon);
        let icons = vec![
            HeadIcon::new("using", Icon::Grid, using.as_str()).off(base.is_none()),
            HeadIcon::new("base", Icon::OpenGlyph, words.edit_base.as_str()).off(missing),
        ];
        match (what(ui, kind, name, "", icons), base) {
            (Some("using"), Some(base)) => show_users(cx, base),
            (Some("base"), Some(_)) => self.open_base(cx),
            _ => {}
        }
    }

    pub fn aligned(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords) {
        let off = off_in(&self.hand, &self.part.components);
        let note = match off.len() {
            0 => String::new(),
            1 | 2 => words.off_in.fill(&[("master", off.join(", ").as_str())]),
            n => words.off_in_masters.text(n as u64, &cx.app.tongue.count(n)),
        };
        match switch_noted(ui, words.aligned.as_str(), &note, self.placing.on, !self.placing.can) {
            // Where components or masters differ, the others are aligned too.
            Some(true) if self.placing.free => self.align(cx, ENABLE, &self.among(|_, state| state.alignable)),
            Some(_) => self.align(cx, DISABLE, &self.among(|_, state| state.aligned)),
            None => {}
        }
    }

    /// Those of the components that `which` takes on one of the drawings alignment reaches.
    fn among(&self, which: impl Fn(&Layer, ComponentState) -> Vec<usize>) -> Vec<usize> {
        let state = |layer: &Layer| component_state(self.hand.font(), self.hand.doc.data.as_deref(), &self.hand.glyph, layer, &self.part.components);
        let all: BTreeSet<usize> = reached(&self.hand).into_iter().flat_map(|layer| which(layer, state(layer))).collect();
        all.into_iter().collect()
    }

    /// Those that were switched off and can be aligned again.
    fn switched_off(&self) -> Vec<usize> {
        self.among(|layer, state| {
            let off = |i: &usize| matches!(layer.shapes.get(*i), Some(Shape::Component(c)) if c.info.alignment == Alignment::Disabled);
            state.alignable.into_iter().filter(off).collect()
        })
    }

    /// `id` on the held drawing alone: with Edit All Masters the window takes the step to the other drawings it reaches.
    fn align(&self, cx: &mut PlaceCx<'_>, id: &str, list: &[usize]) {
        if !list.is_empty() {
            let step = step(id, self.hand.own(&json!({ "components": list })));
            cx.edit(batch(find_command(id).map_or(id, |spec| spec.label), vec![step]));
        }
    }

    /// The section of the place, which `fields` fills. While some are switched off its head aligns them again.
    pub fn position(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords, fields: impl FnOnce(&mut Ui, &mut PlaceCx<'_>)) {
        let off = self.switched_off();
        let mut section = Section::new("component.position", words.position.as_str());
        if !off.is_empty() {
            section = section.icon(HeadIcon::new("reset", Icon::Reset, words.reset_value.as_str()));
        }
        if section.show(ui, cx, fields) == Some("reset") {
            self.align(cx, ENABLE, &off);
        }
    }

    /// The two fields for the place.
    pub fn place(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords) {
        let part = &self.part;
        let ([x, y], _) = pair(ui);
        for (rect, letter, name, key, now, free) in [(x, "X", &words.x, "x", part.x, part.x_free), (y, "Y", &words.y, "y", part.y, part.y_free)] {
            if let Some(turn) = Number::new(name.as_str(), now).letter(letter).off(!free).show(ui, rect) {
                follow(cx, ComponentWords::english().moved.as_str(), turn, |v| self.set(&[(key, v)]));
            }
        }
    }

    pub fn decompose(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords) {
        let list = self.unlocked();
        let room = one(ui);
        if Button::new(words.decompose.as_str()).icon(Icon::Decompose).off(list.is_empty()).show(ui, room).clicked() {
            self.take_apart(cx, &list);
        }
    }

    fn take_apart(&self, cx: &mut PlaceCx<'_>, list: &[usize]) {
        cx.run("component.decompose", self.hand.own(&json!({ "components": list })));
    }

    /// The anchor of the component before it that this one hangs on. While it stands by hand the choice counts for nothing.
    fn anchor(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords) {
        let part = &self.part;
        if part.anchors.is_empty() {
            return;
        }
        let choices: Vec<Choice<String>> = part.anchors.iter().map(|name| Choice::new(name.clone(), name.clone())).collect();
        let room = row(ui, words.anchor.as_str());
        let off = choices.len() < 2 || self.placing.on == Some(false);
        let Some(anchor) = List::new(words.anchor.as_str(), part.anchor.as_ref(), &choices).off(off).show(ui, room) else { return };
        let data = cx.old_window().session.glyph_data().ok();
        let has = |layer: &Layer| {
            are_components(layer, &part.components)
                && component_box(self.hand.font(), data.as_deref(), &self.hand.glyph, layer, &self.hand.selection)
                    .is_some_and(|b| b.anchors.contains(&anchor))
        };
        let layers = self.hand.drawings(has);
        let extra = json!({ "components": part.components, "anchor": anchor });
        cx.edit(self.hand.each(ComponentWords::english().anchor.as_str(), &layers, "component.setAnchor", &extra));
    }

    /// The layer of its base glyph the component is drawn from, or its own place on the axes; only where there is a choice.
    fn source(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ComponentWords) {
        let Some(source) = &self.part.state.source else { return };
        if source.layers.len() < 2 && source.pinned.is_empty() && source.axes.is_empty() {
            return;
        }
        let set = |cx: &mut PlaceCx<'_>, key: &str, value: Value| {
            cx.run("component.setInstanceLocation", self.hand.own(&json!({ "component": source.component, key: value })));
        };
        Section::new("component.source", words.drawn_from.as_str()).shut().show(ui, cx, |ui, cx| {
            let mut choices = vec![Choice::new(String::new(), words.same_master.as_str())];
            choices.extend(source.layers.iter().map(|l| Choice::new(l.id.clone(), l.label.clone())));
            let room = row(ui, words.layer.as_str());
            if let Some(id) = List::new(words.layer.as_str(), Some(&source.pinned), &choices).show(ui, room) {
                set(cx, "layerName", json!(id));
            }
            for (nth, axis) in source.axes.iter().enumerate() {
                let name = axis_names::called(ui, &axis.tag, &axis.name);
                let room = row(ui, &name);
                let field = Rect::from_min_max(room.min, pos2(room.right() - part::slot() - part::XS, room.bottom()));
                let slot = Rect::from_min_max(pos2(room.right() - part::slot(), room.top()), room.max);
                let (field, slot) = (Way::of(room).rect(field), Way::of(room).rect(slot));
                let others = || -> Map<String, Value> {
                    source.axes.iter().filter(|a| a.tag != axis.tag).filter_map(|a| Some((a.tag.clone(), json!(a.value?)))).collect()
                };
                salted(ui, ("axis", nth), |ui| {
                    if let Some(turn) = Number::new(&name, axis.value).show(ui, field) {
                        follow(cx, ComponentWords::english().drawn_from.as_str(), turn, |v| {
                            let mut location = others();
                            location.insert(axis.tag.clone(), json!(v));
                            let at = json!({ "component": source.component, "location": location });
                            CommandRef::with_params("component.setInstanceLocation", self.hand.own(&at))
                        });
                    }
                    if IconButton::new(Icon::Reset, words.reset_value.as_str()).off(axis.value.is_none()).show(ui, slot).clicked() {
                        set(cx, "location", Value::Object(others()));
                    }
                });
            }
        });
    }
}

/// Shows the glyphs that have `base` as a component in the grid.
fn show_users(cx: &mut PlaceCx<'_>, base: &str) {
    let listed = cx.query("glyph.listComposites", &json!({ "glyph": base })).unwrap_or_default();
    let names = listed.get("composites").cloned().unwrap_or_else(|| json!([]));
    let title = craft::i18n::fmt_plain(ComponentWords::english().users.as_str(), &[("name", base)]);
    cx.go(glyphs::DEF.id, json!({ "show": { "title": title.as_str(), "names": names } }));
}

/// What the rows behind the three dots of the panel can do to the components that are selected.
#[derive(Clone, Default)]
pub(super) struct Menu {
    /// They have one base glyph.
    base: bool,
    doors: Rows,
    unlocked: bool,
    locked: bool,
    lockable: bool,
    changed: bool,
    nested: bool,
}

impl Menu {
    pub fn of(parts: &Parts, cx: &mut PlaceCx<'_>) -> Menu {
        let hand = &parts.hand;
        let here = Part::at(hand.font(), &hand.glyph, &hand.layer_id, &parts.part.components, &[]);
        let (part, state) = (&parts.part, &parts.part.state);
        let changed = [(part.scale_x, 100.0), (part.scale_y, 100.0), (part.slant, 0.0), (part.rotation, 0.0)];
        let changed = changed.iter().any(|(now, plain)| now.is_none_or(|now| (now - plain).abs() > 1e-6));
        Menu {
            base: part.base.is_some(),
            doors: Rows::on(cx.old_window(), hand.side, doors::Kind::Component, here),
            unlocked: !parts.unlocked().is_empty(),
            locked: state.count > 0 && state.locked.len() == state.count,
            lockable: !(state.locked.is_empty() && state.lockable.is_empty()),
            changed: part.editable && changed,
            nested: !state.nested.is_empty(),
        }
    }

    pub fn rows(&self, ui: &Ui) -> Vec<MenuRow> {
        let words = Env::of(ui).words::<ComponentWords>();
        let [add, replace] = self.doors.show(&Tongue::of(ui));
        vec![
            MenuRow::new("component.base", words.edit_base.as_str()).off(!self.base),
            add,
            replace,
            MenuRow::Line,
            MenuRow::new("component.lock", words.lock.as_str()).on(self.locked).off(!self.lockable),
            MenuRow::new("component.reset", words.reset.as_str()).off(!self.changed),
            MenuRow::new("component.flatten", words.flatten.as_str()).off(!self.nested),
            MenuRow::new("component.decompose", words.decompose.as_str()).off(!self.unlocked),
        ]
    }
}

/// A row of [`Menu::rows`] was picked.
pub(super) fn picked(id: &str, of: &Of<'_>, cx: &mut PlaceCx<'_>) {
    let Some(parts) = Parts::of(of, cx) else { return };
    let words = ComponentWords::english();
    let state = &parts.part.state;
    match id {
        "component.base" => {
            if parts.part.base.is_some() {
                parts.open_base(cx);
            }
        }
        doors::ADD | doors::REPLACE => cx.run(id, parts.hand.own(&json!({ "components": parts.part.components }))),
        "component.lock" if state.lockable.is_empty() => parts.each(cx, words.unlock.as_str(), "component.unlock", |state| state.locked),
        "component.lock" => parts.each(cx, words.lock.as_str(), "component.lock", |state| state.lockable),
        "component.reset" => cx.edit(parts.set(&[("scaleX", 100.0), ("scaleY", 100.0), ("slant", 0.0), ("rotation", 0.0)])),
        "component.flatten" => parts.each(cx, words.flatten.as_str(), "component.flatten", |state| state.nested),
        "component.decompose" => parts.take_apart(cx, &parts.unlocked()),
        _ => {}
    }
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    /// Width and height are scaled apart.
    apart: bool,
    /// Both scales as they were when the change that is open began.
    before: Option<(f64, f64)>,
    pub(super) menu: Menu,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(parts) = Parts::of(of, cx) else { return };
        self.menu = Menu::of(&parts, cx);
        let words = Env::of(ui).words::<ComponentWords>();
        let words: &ComponentWords = &words;
        parts.head(ui, cx, words, None);
        Section::bare(ui, "component.kind", |ui| {
            parts.anchor(ui, cx, words);
            parts.aligned(ui, cx, words);
        });
        parts.position(ui, cx, words, |ui, cx| {
            parts.place(ui, cx, words);
            self.scale(ui, cx, &parts, words);
            let ([rotation, slant], _) = pair(ui);
            let part = &parts.part;
            let field = Number::new(words.rotation.as_str(), part.rotation).icon(Icon::Angle).unit("°").range(-360.0..=360.0);
            if let Some(turn) = field.off(!part.editable).show(ui, rotation) {
                follow(cx, ComponentWords::english().rotated.as_str(), turn, |v| parts.set(&[("rotation", v)]));
            }
            let field = Number::new(words.slant.as_str(), part.slant).icon(Icon::Slant).unit("°").range(-STEEPEST..=STEEPEST);
            if let Some(turn) = field.off(!part.editable).show(ui, slant) {
                follow(cx, ComponentWords::english().slanted.as_str(), turn, |v| parts.set(&[("slant", v)]));
            }
        });
        parts.source(ui, cx, words);
        Section::bare(ui, "component.apart", |ui| parts.decompose(ui, cx, words));
    }

    /// Both scales, of which one takes the other along while the chain is closed.
    fn scale(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, parts: &Parts, words: &ComponentWords) {
        let part = &parts.part;
        let ([w, h], slot) = pair(ui);
        let fields = [(w, "W", &words.scale_x, ("scaleX", part.scale_x), "scaleY"), (h, "H", &words.scale_y, ("scaleY", part.scale_y), "scaleX")];
        for (rect, letter, name, (key, now), other) in fields {
            let field = Number::new(name.as_str(), now).letter(letter).unit("%").range(-LARGEST..=LARGEST).off(!part.editable);
            let Some(turn) = field.show(ui, rect) else { continue };
            if matches!(turn, Turn::Begin | Turn::Put(_)) {
                self.before = part.scale_x.zip(part.scale_y);
            }
            let ratio = self.before.filter(|_| !self.apart).and_then(|(x, y)| {
                let ratio = if key == "scaleX" { y / x } else { x / y };
                ratio.is_finite().then_some(ratio)
            });
            follow(cx, ComponentWords::english().scaled.as_str(), turn, |v| match ratio {
                Some(ratio) => parts.set(&[(key, v), (other, (v * ratio).clamp(-LARGEST, LARGEST))]),
                None => parts.set(&[(key, v)]),
            });
        }
        let icon = if self.apart { Icon::Unchain } else { Icon::Chain };
        if IconButton::new(icon, words.keep.as_str()).off(!part.editable).show(ui, slot).clicked() {
            self.apart = !self.apart;
        }
    }
}
