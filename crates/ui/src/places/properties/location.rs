//! The place of a master or a style on one axis, in the section Location (cards P1 and P29). On an axis with a map it has
//! two numbers: the value, which is what every other place of the window and other apps show, and the source value, the
//! coordinate of the drawings. On an axis without a map they are one number, and there is one column.
//!
//! A number stays as it is typed. Where the axis has a map of its own a new value moves the thing along the map. Where the
//! map follows from the styles or the masters it gives the place another value, and the drawings stay where they are.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, vec2};
use glyphcraft_model::axes::{self, Mapping};
use glyphcraft_model::{Axis, Font};

use super::p30_axis::{points, stands_for};
use crate::places::PlaceCx;
use crate::places::kit::panel::{Number, Turn, follow, row, salted};
use crate::places::kit::{Way, lay_line};
use crate::places::shared::axis_names;
use crate::places::tokens::{Look, font as face, part};

craft::ui::words! {
    /// The words of a place on an axis with a map.
    pub struct LocationWords {
        value: "glyphcraftLocation.value" = "Value";
        source: "glyphcraftLocation.source" = "Source";
        /// The name of the field for the source value.
        source_of: template "glyphcraftLocation.sourceOf" = "{axis}: source";
        /// The undo step of another value where the map follows from the styles or masters.
        change_value: "glyphcraftLocation.changeValue" = "Change Axis Value";
    }
}

/// Two fields in the room of one, in the order one reads.
fn halves(room: Rect) -> [Rect; 2] {
    let wide = ((room.width() - part::M) / 2.0).max(0.0);
    let first = Rect::from_min_size(room.min, vec2(wide, room.height()));
    let way = Way::of(room);
    [first, first.translate(vec2(wide + part::M, 0.0))].map(|field| way.rect(field))
}

/// Whether the values of axis `i` differ from the coordinates of the drawings.
fn has_map(font: &Font, i: usize) -> bool {
    !axes::mapping(font, i).is_identity()
}

/// The heads of the two columns, over the rows; nothing for a font without a map.
pub fn head(ui: &mut Ui, font: &Font) {
    if !(0..font.axes.len()).any(|i| has_map(font, i)) {
        return;
    }
    let words = Env::of(ui).words::<LocationWords>();
    for (room, name) in halves(row(ui, "")).into_iter().zip([&words.value, &words.source]) {
        lay_line(ui, room.left_center(), name.as_str(), face(part::OVER_LIST), Look::of(ui).quiet, room.width());
    }
}

/// What a row knows of the thing it is about.
pub struct Placed<'a> {
    /// The coordinate; `None` where nothing is held.
    pub at: Option<f64>,
    /// The coordinates others have, for the list behind the chevron.
    pub common: &'a [f64],
    /// The coordinates it may have.
    pub range: Option<(f64, f64)>,
    pub off: bool,
    pub bad: bool,
}

fn field<'a>(name: &'a str, now: Option<f64>, common: &'a [f64], range: Option<(f64, f64)>, placed: &Placed<'_>) -> Number<'a> {
    let field = Number::new(name, now).common(common).off(placed.off).bad(placed.bad);
    match range {
        Some((low, high)) => field.range(low..=high),
        None => field,
    }
}

/// `v` as a field shows it: a value that comes back through the map is the one that was typed.
fn shown(map: &Mapping, v: f64) -> f64 {
    (map.to_user(v) * 1000.0).round() / 1000.0
}

/// The row of axis `i`. `label` calls the undo step of a move, in English, and `to` gives the command that moves the thing to a
/// coordinate. Gives the coordinate it was moved to, once that is done.
pub fn axis_row(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    font: &Font,
    (i, axis): (usize, &Axis),
    placed: &Placed<'_>,
    label: &str,
    to: impl Fn(f64) -> CommandRef,
) -> Option<f64> {
    let name = axis_names::called(ui, &axis.tag, &axis.name);
    let room = row(ui, &name);
    let done = |turn: Turn<f64>| if let Turn::Put(v) | Turn::Done(v) = turn { Some(v) } else { None };
    if !has_map(font, i) {
        let turn = salted(ui, ("location", i), |ui| field(&name, placed.at, placed.common, placed.range, placed).show(ui, room))?;
        follow(cx, label, turn, to);
        return done(turn);
    }

    let words = Env::of(ui).words::<LocationWords>();
    let map = axes::mapping(font, i);
    let [first, second] = halves(room);
    let mut common: Vec<f64> = placed.common.iter().map(|v| shown(&map, *v)).collect();
    common.sort_by(f64::total_cmp);
    common.dedup();
    let own = axes::mapping_parameter(font, &axis.tag).is_some_and(|own| !own.is_empty());
    // Only a value along a map of its own has to lie where the thing may stand.
    let range = placed.range.filter(|_| own).map(|(low, high)| (shown(&map, low), shown(&map, high))).map(|(a, b)| (a.min(b), a.max(b)));
    let value = placed.at.map(|v| shown(&map, v));
    let value = salted(ui, ("location", i), |ui| field(&name, value, &common, range, placed).show(ui, first));
    let source_name = words.source_of.fill(&[("axis", name.as_str())]);
    let source = salted(ui, ("source", i), |ui| field(&source_name, placed.at, placed.common, placed.range, placed).show(ui, second));
    if let Some(turn) = source {
        follow(cx, label, turn, to);
        return done(turn);
    }
    let turn = value?;
    if own {
        follow(cx, label, turn, |v| to(map.to_design(v)));
        return done(turn).map(|v| map.to_design(v));
    }
    let at = placed.at?;
    let all = points(font, i, &axis.tag);
    follow(cx, LocationWords::english().change_value.as_str(), turn, |v| stands_for(&all, &axis.tag, at, v));
    None
}
