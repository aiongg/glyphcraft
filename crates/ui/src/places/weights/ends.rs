//! The ends of the axes and the masters (`glyphcraft_engine::interp::reach`): what the window says when an axis ends
//! elsewhere, the rows of the panel Compatibility for an axis or a style that goes past the last master, and the offer to
//! export the styles again that a new master reaches.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::Ui;
use glyphcraft_engine::interp::designspace::{AxisFaultKind, axis_faults};
use glyphcraft_engine::interp::instance::instances_beyond_masters;
use glyphcraft_engine::interp::reach::{self, Reach};
use glyphcraft_model::{Font, axes};
use serde_json::{Value, json};

use super::compat::CompatWords;
use super::family::name_of;
use super::pane::Telling;
use super::{WeightsWords, fill};
use crate::app::plain_text;
use crate::places::PlaceCx;
use crate::places::kit::panel::{HeadIcon, Row, RowTurn};
use crate::places::kit::{Icon, number};
use crate::places::tokens::Look;

/// Most rows, and most styles that a sentence names.
const ROWS: usize = 40;
const NAMED: usize = 8;
/// Numbers of an axis closer than this are one.
const APART: f64 = 0.001;

/// Something that goes past the last master.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Past {
    /// An axis; `end` is the end that puts it right, and whether that is its minimum.
    Axis { axis: usize, why: String, turns: bool, end: Option<(bool, f64)> },
    /// An exported style.
    Style(usize),
}

/// What was done with a row.
pub(super) enum Did {
    /// It is shown where one changes it.
    Show(Past),
    Run(CommandRef),
}

/// What goes past the masters of the font, and the font the last pass had.
#[derive(Default)]
pub(super) struct Ends {
    found: Option<(Arc<Font>, Rc<Vec<Past>>)>,
    last: Option<(u64, Arc<Font>)>,
}

/// `names` in one line; the rest of a long list as a number.
fn joined(names: &[&str]) -> String {
    let mut text = names.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if names.len() > NAMED {
        text.push_str(&format!(" +{}", names.len() - NAMED));
    }
    text
}

fn styles(font: &Font, of: &[usize]) -> String {
    joined(&of.iter().filter_map(|i| font.instances.get(*i)).map(name_of).collect::<Vec<_>>())
}

/// What an edit that made `font` did to its axes and styles; empty when it did nothing to them.
pub fn sentence(font: &Font, reach: &Reach, words: &WeightsWords) -> String {
    let name = |i: usize| font.axes.get(i).map_or("", |a| a.name.as_str());
    let at = |text: &str, i: usize, v: f64| fill(&fill(text, "value", &number(v)), "axis", name(i));
    let mut out: Vec<String> = Vec::new();
    for end in &reach.ends {
        out.push(at(if end.low { words.begins_at.as_str() } else { words.ends_at.as_str() }, end.axis, end.user));
    }
    out.extend(reach.single.iter().map(|(axis, user)| at(words.one_place.as_str(), *axis, *user)));
    if let Some(start) = reach.start.as_ref().and_then(|id| font.masters.iter().find(|m| m.id == *id)) {
        out.push(fill(words.starts_from.as_str(), "name", font.master_name(start)));
    }
    if !reach.off.is_empty() {
        out.push(fill(words.off_for_export.as_str(), "styles", &styles(font, &reach.off)));
    }
    out.join(" ")
}

/// What the steps of `command` that delete masters do to the axes that stay, in words; `None` when that is nothing.
pub fn after(font: &Font, command: &CommandRef, words: &WeightsWords) -> Option<String> {
    let steps = command.params.get("steps").and_then(Value::as_array)?;
    let listed = |step: &Value, key: &str| step.pointer(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut next = font.clone();
    let mut done = Reach::default();
    for step in steps {
        match step.get("command").and_then(Value::as_str) {
            Some("font.instance.remove") => {
                let gone: Vec<u64> = listed(step, "/params/instances").iter().filter_map(|i| i.get("index")?.as_u64()).collect();
                let mut nth = 0;
                Arc::make_mut(&mut next.instances).retain(|_| {
                    nth += 1;
                    !gone.contains(&(nth - 1))
                });
            }
            Some("font.master.remove") => {
                let gone: Vec<Value> = listed(step, "/params/masters").iter().filter_map(|m| m.get("id").cloned()).collect();
                let before = next.clone();
                Arc::make_mut(&mut next.masters).retain(|m| !gone.iter().any(|id| id.as_str() == Some(m.id.as_str())));
                if next.masters.is_empty() {
                    return None;
                }
                done = reach::end_at_masters(&mut next, &before);
            }
            // Of an axis that goes too there is nothing to say.
            Some("font.axes.remove") => {
                let gone = step.pointer("/params/axis").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
                done.ends.retain(|end| Some(end.axis) != gone);
                done.single.retain(|(axis, _)| Some(*axis) != gone);
            }
            _ => {}
        }
    }
    Some(sentence(&next, &done, words)).filter(|text| !text.is_empty())
}

/// What goes past the masters of `font`: the axes first, then the exported styles, in the order of the font.
fn past(font: &Font) -> Vec<Past> {
    let faults = axis_faults(font).into_iter().map(|fault| {
        let range = axes::range(font, fault.axis);
        let low = fault.to < fault.from;
        // The end may be that of a variable font setting with a map of its own, which the range of the axis is not.
        let end = if low { range.minimum } else { range.maximum };
        let own = (end - fault.to).abs() <= APART;
        let turns = fault.kind == AxisFaultKind::Mapping;
        Past::Axis { axis: fault.axis, why: fault.message, turns, end: (own && !turns).then_some((low, fault.from)) }
    });
    let exported: Vec<usize> = font.instances.iter().enumerate().filter(|(_, s)| s.exports && s.kind.is_none()).map(|(i, _)| i).collect();
    let beyond = instances_beyond_masters(font, &exported);
    let beyond = exported.iter().zip(beyond).filter(|(_, axes)| !axes.is_empty()).map(|(i, _)| Past::Style(*i));
    faults.chain(beyond).take(ROWS).collect()
}

fn set_active(styles: &[usize], active: bool) -> CommandRef {
    let styles: Vec<Value> = styles.iter().map(|i| json!({ "index": i })).collect();
    CommandRef::with_params("font.instance.setActive", json!({ "instances": styles, "active": active }))
}

impl Ends {
    /// What goes past the masters. A drag changes the font at every step; it is looked at when it ends.
    pub fn past(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Past>> {
        let font = &cx.view.doc.font;
        match &self.found {
            Some((seen, found)) if Arc::ptr_eq(seen, font) || cx.changing() => Rc::clone(found),
            _ => {
                let found = Rc::new(past(font));
                self.found = Some((Arc::clone(font), Rc::clone(&found)));
                found
            }
        }
    }

    /// Offers to export the styles that were beyond the masters and are not any more, once a new master stands.
    pub fn offer(&mut self, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        if cx.changing() {
            return;
        }
        let (id, font) = (cx.view.doc.id, Arc::clone(&cx.view.doc.font));
        let before = self.last.replace((id, Arc::clone(&font)));
        let Some((_, before)) = before.filter(|(of, before)| *of == id && !Arc::ptr_eq(before, &font)) else { return };
        let again = reach::reached_again(&font, &before);
        if !again.is_empty() {
            let text = fill(words.reached_again.as_str(), "styles", &styles(&font, &again));
            cx.say_do(text, words.export_again.as_str(), set_active(&again, true));
        }
    }
}

/// The row of `one`, and what was done with it.
pub(super) fn row(ui: &mut Ui, cx: &PlaceCx<'_>, one: &Past, telling: &Telling, compat: &CompatWords) -> Option<Did> {
    let font = &cx.view.doc.font;
    let (name, quiet, icons, why, command) = match one {
        Past::Axis { axis, why, turns, end } => {
            let name = font.axes.get(*axis).map(|a| a.name.clone()).unwrap_or_default();
            let quiet = if *turns { compat.map_turns.as_str() } else { compat.goes_past.as_str() };
            let command = end.map(|(low, at)| {
                let key = if low { "minimum" } else { "maximum" };
                CommandRef::with_params("font.axes.setEnds", json!({ "axis": axis, key: at }))
            });
            let icons: Vec<HeadIcon<'_>> = command.iter().map(|_| HeadIcon::new("past", Icon::Fix, compat.end_at_last.as_str())).collect();
            (name, quiet, icons, plain_text::refusal(&telling.t, why, None), command)
        }
        Past::Style(i) => {
            let name = font.instances.get(*i).map(|style| name_of(style).to_string()).unwrap_or_default();
            let icons = vec![HeadIcon::new("past", Icon::ExportOff, telling.own.dont_export.as_str())];
            (name, compat.beyond.as_str(), icons, compat.extrapolated.as_str().to_string(), Some(set_active(&[*i], false)))
        }
    };
    let id = match one {
        Past::Axis { axis, .. } => ("past", 0, *axis),
        Past::Style(i) => ("past", 1, *i),
    };
    let row = Row::new(id, &name).quiet(quiet).icons(icons).sign(Icon::Warning, Look::of(ui).warn, quiet);
    let (response, did) = row.show(ui);
    response.on_hover_text(compat.told.fill(&[("glyph", &name), ("problem", &why)]));
    match did? {
        RowTurn::Icon(_) => command.map(Did::Run),
        RowTurn::Press(_) | RowTurn::Open => Some(Did::Show(one.clone())),
        RowTurn::Check(_) => None,
    }
}
