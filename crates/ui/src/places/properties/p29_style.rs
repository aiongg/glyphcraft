//! A style (card P29, [`Thing::Style`](super::Thing::Style)).

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2};
use glyphcraft_model::{Font, axes};
use serde_json::json;

use super::location::{self, Placed};
use super::{Of, Thing};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Choice, Kind, List, Number, Section, Text, follow, row, switch, what};
use crate::places::shared::scripts;
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::Weight;
use crate::places::tokens::Look;
use crate::places::weights::{family, names};

craft::ui::words! {
    /// The words of the form of a style.
    pub struct StyleWords {
        style: "glyphcraftStyleForm.style" = "Instance";
        name: "glyphcraftStyleForm.name" = "Name";
        export: "glyphcraftStyleForm.export" = "Export";
        location: "glyphcraftStyleForm.location" = "Location";
        apps: "glyphcraftStyleForm.apps" = "In other apps";
        weight_class: "glyphcraftStyleForm.weightClass" = "Weight class";
        width_class: "glyphcraftStyleForm.widthClass" = "Width class";
        bold_of: "glyphcraftStyleForm.boldOf" = "Bold of";
        none: "glyphcraftStyleForm.none" = "None";
        ultra_condensed: "glyphcraftStyleForm.ultraCondensed" = "UltraCondensed";
        extra_condensed: "glyphcraftStyleForm.extraCondensed" = "ExtraCondensed";
        condensed: "glyphcraftStyleForm.condensed" = "Condensed";
        semi_condensed: "glyphcraftStyleForm.semiCondensed" = "SemiCondensed";
        normal: "glyphcraftStyleForm.normal" = "Normal";
        semi_expanded: "glyphcraftStyleForm.semiExpanded" = "SemiExpanded";
        expanded: "glyphcraftStyleForm.expanded" = "Expanded";
        extra_expanded: "glyphcraftStyleForm.extraExpanded" = "ExtraExpanded";
        ultra_expanded: "glyphcraftStyleForm.ultraExpanded" = "UltraExpanded";
        /// The undo steps.
        rename: "glyphcraftStyleForm.rename" = "Rename Instance";
        move_style: "glyphcraftStyleForm.move" = "Move Instance";
        link: "glyphcraftStyleForm.link" = "Set Bold Style";
        unlink: "glyphcraftStyleForm.unlink" = "Remove Bold Style";
    }
}

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// The size of the letter at the head.
const LETTER: f32 = 22.0;
/// Most places of other styles behind the chevron of a location.
const MAX_PLACES: usize = 24;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Thing::Style(index) = of.thing else { return };
        let index = *index;
        let doc = Rc::clone(&cx.view.doc);
        let font: &Font = &doc.font;
        let Some(style) = font.instances.get(index) else { return };
        let words = Env::of(ui).words::<StyleWords>();
        let name = family::name_of(style);
        let location = family::full(font, &style.location);

        let drawn = font.masters.iter().find(|m| !font.axes.is_empty() && family::same(&family::full(font, &m.location), &location));
        let drawn = drawn.map(|m| m.id.clone());
        let blend = if drawn.is_none() && !font.axes.is_empty() { cx.style_blend(style, &location) } else { Vec::new() };
        let weight = Weight { name: name.to_string(), location: location.clone(), drawn, along: 0.0, blend };
        // Without axes the style shows as the master in use.
        let there = cx.view.finished();
        let shown = |n: Arc<str>| if font.axes.is_empty() { (there.get(&n), None) } else { there.shown_at(&weight, &n) };
        let letter = scripts::plain_letter(&doc).map(shown);
        let (ink, em) = (cx.ink, cx.view.em() as f32);
        let paint = |ui: &Ui, rect: Rect| {
            let Some((letter, instead)) = &letter else { return };
            let look = Look::of(ui);
            let scale = LETTER / em;
            let at = pos2(rect.center().x - letter.width as f32 * scale / 2.0, rect.center().y + LETTER * 0.26);
            ink.letter(ui.painter(), letter, at, scale, if instead.is_some() { look.pale } else { look.ink });
        };
        what(ui, Kind::Paint(&paint), name, words.style.as_str(), vec![]);

        let (renamed, exports) = Section::bare(ui, "style.name", |ui| {
            let usual = names::USUAL.map(|(_, usual)| usual);
            let rect = row(ui, words.name.as_str());
            let renamed = Text::new(words.name.as_str(), Some(name)).choices(&usual).show(ui, rect);
            (renamed, switch(ui, words.export.as_str(), Some(style.exports), false))
        });
        if let Some(name) = renamed.as_deref().map(str::trim).filter(|n| !n.is_empty() && *n != name) {
            cx.edit(family::rename(index, name, StyleWords::english().rename.as_str()));
        }
        if let Some(on) = exports {
            cx.run("font.instance.setActive", json!({ "instances": [{ "index": index }], "active": on }));
        }

        if !font.axes.is_empty() {
            Section::new("style.location", words.location.as_str()).show(ui, cx, |ui, cx| place(ui, cx, font, index, &location));
        }
        Section::new("style.apps", words.apps.as_str()).show(ui, cx, |ui, cx| apps(ui, cx, font, index, &words));
    }
}

/// The place on every axis. A style lies between the masters: there it can be calculated.
fn place(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, index: usize, place: &[f64]) {
    let others = || font.instances.iter().enumerate().filter(|(i, other)| *i != index && other.kind.is_none()).map(|(_, other)| other);
    // Two styles at one place are one font twice.
    let taken = others().any(|other| family::same(&family::full(font, &other.location), place));
    location::head(ui, font);
    for (i, axis) in font.axes.iter().enumerate() {
        let now = axes::design_value(place, i);
        let drawn = font.masters.iter().map(|m| m.location.design(&font.axes, i)).filter(|v| v.is_finite());
        let (low, high) = drawn.fold((now, now), |(low, high), v| (low.min(v), high.max(v)));
        let mut common: Vec<f64> = others().map(|other| other.location.design(&font.axes, i)).chain([now, low, high]).collect();
        common.retain(|v| v.is_finite());
        common.sort_by(f64::total_cmp);
        common.dedup();
        common.truncate(MAX_PLACES);
        let placed = Placed { at: Some(now), common: &common, range: Some((low, high)), off: high - low <= 0.0, bad: taken };
        let tag = axis.tag.as_str();
        let moved = location::axis_row(ui, cx, font, (i, axis), &placed, StyleWords::english().move_style.as_str(), |v| {
            CommandRef::with_params("font.instance.set", json!({ "instances": [{ "index": index }], "axes": { tag: v } }))
        });
        // What one looks at goes along.
        if let Some(v) = moved {
            let to: Vec<f64> = place.iter().enumerate().map(|(k, own)| if k == i { v } else { *own }).collect();
            cx.move_to(Stand::new(to, None));
        }
    }
}

fn apps(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, index: usize, words: &StyleWords) {
    let Some(style) = font.instances.get(index) else { return };
    let usual = names::USUAL.map(|(class, _)| class);
    let class = axes::instance_class_value(style, "wght");
    let rect = row(ui, words.weight_class.as_str());
    if let Some(turn) = Number::new(words.weight_class.as_str(), Some(class)).common(&usual).range(1.0..=1000.0).decimals(0).show(ui, rect) {
        follow(cx, StyleWords::english().weight_class.as_str(), turn, |v| {
            CommandRef::with_params("font.instance.setWeightClass", json!({ "instances": [{ "index": index }], "weightClass": v }))
        });
    }

    let widths = [
        &words.ultra_condensed,
        &words.extra_condensed,
        &words.condensed,
        &words.semi_condensed,
        &words.normal,
        &words.semi_expanded,
        &words.expanded,
        &words.extra_expanded,
        &words.ultra_expanded,
    ];
    let widths: Vec<Choice<u8>> = (1_u8..).zip(widths).map(|(class, name)| Choice::new(class, name.as_str())).collect();
    let now = names::width_class(axes::instance_class_value(style, "wdth"));
    let rect = row(ui, words.width_class.as_str());
    if let Some(to) = List::new(words.width_class.as_str(), Some(&now), &widths).show(ui, rect).filter(|to| *to != now) {
        cx.run("font.instance.setWidthClass", json!({ "instances": [{ "index": index }], "widthClass": to }));
    }

    let of = family::base_of(font, index);
    let mut offers = family::lighter(font, index);
    offers.extend(of.filter(|of| !offers.contains(of)));
    let named = |i: usize| font.instances.get(i).map(family::name_of).unwrap_or_default();
    let mut choices = vec![Choice::new(None, words.none.as_str())];
    choices.extend(offers.iter().map(|i| Choice::new(Some(*i), named(*i))));
    let rect = row(ui, words.bold_of.as_str());
    let list = List::new(words.bold_of.as_str(), Some(&of), &choices).off(choices.len() < 2);
    if let Some(to) = list.show(ui, rect).filter(|to| *to != of) {
        let steps = StyleWords::english();
        let label = if to.is_some() { &steps.link } else { &steps.unlink };
        if let Some(command) = family::set_base(font, index, to, label.as_str()) {
            cx.edit(command);
        }
    }
}
