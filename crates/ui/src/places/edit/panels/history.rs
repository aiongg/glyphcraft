//! The panel History (card H1): the steps of the font, the newest first, over the font as it was opened. A press on one goes
//! back to it, or forward to one that was undone.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align, Id, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::changes::{self, Changes};
use glyphcraft_engine::{DocState, HistoryEntry};
use glyphcraft_model::{Font, KernFirst, Kerning, Shape, side_group};
use glyphcraft_spacing::kerning::{GroupSide, KernIndex};
use serde_json::{Value, json};

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::names;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Button, DialogPress, HeadIcon, Row, RowTurn, Section, body_and_foot, dialog, dialog_foot, foot, list};
use crate::places::kit::{Icon, way};
use crate::places::shared::cell::{self, Cell};
use crate::places::tokens::{Look, part};

pub const DEF: PanelDef = PanelDef::new("edit.history", |w| &w.edit_history, |w| &w.edit_history_for, "panel-history", Stands::Dock, Body::Own(show));

craft::ui::words! {
    /// The words of the panel History.
    pub struct HistoryWords {
        /// The font as it was opened, under the oldest step.
        open: "glyphcraftHistory.open" = "Open";
        undo: "glyphcraftHistory.undo" = "Undo";
        redo: "glyphcraftHistory.redo" = "Redo";
        /// Keeps the drawings of the glyph as they are.
        new_version: "glyphcraftHistory.newVersion" = "New Version";
        clear: "glyphcraftHistory.clear" = "Clear History";
        /// How many steps clearing takes away.
        steps: count "glyphcraftHistory.steps" = "{n} step" | "{n} steps";
        cancel: "glyphcraftHistory.cancel" = "Cancel";
        confirm: "glyphcraftHistory.confirm" = "Clear";
    }
}

/// Most steps in each direction: as many as one call of the engine takes.
const MOST: usize = 1_000;
/// The widest a glyph stands at the end of a row.
const WIDEST: f32 = 64.0;

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    /// What each step did, by the revisions of the font before and after it.
    steps: HashMap<(u64, u64), Step>,
    /// The dialog that asks before the steps go is open.
    clearing: bool,
}

impl State {
    /// Another font is in front: the question was about the steps of the one before.
    pub fn another_font(&mut self) {
        self.clearing = false;
    }
}

/// What a row shows of a step beside its name.
#[derive(Debug, PartialEq)]
struct Step {
    icon: Icon,
    /// The glyph it changed, or the two of a pair.
    names: Vec<Arc<str>>,
    /// How many glyphs, when it changed several.
    count: String,
}

/// Where a press goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Go {
    Back(usize),
    Forward(usize),
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<HistoryWords>();
    let app = cx.old_window();
    let (back, ahead) = app.session.active().map_or((0, 0), |doc| (doc.history.undo.len(), doc.history.redo.len()));
    let kept = cx.view.doc.font.glyph(&cx.glyph).is_some() && !cx.is_as_opened();
    let state = &mut edit.panels.history;
    let (mut go, pressed) = body_and_foot(
        ui,
        "history",
        |ui| Section::bare(ui, "history.steps", |ui| list(ui, |ui| rows(state, ui, cx, &words, (back, ahead)))),
        |ui| {
            let left = vec![
                HeadIcon::new("undo", Icon::Undo, words.undo.as_str()).key("Ctrl Z").off(back == 0),
                HeadIcon::new("redo", Icon::Redo, words.redo.as_str()).key("Ctrl Shift Z").off(ahead == 0),
            ];
            let right = vec![
                HeadIcon::new("version", Icon::VersionAdd, words.new_version.as_str()).off(!kept),
                HeadIcon::new("clear", Icon::Trash, words.clear.as_str()).off(back + ahead == 0),
            ];
            foot(ui, left, right)
        },
    );
    match pressed {
        Some("undo") => go = Some(Go::Back(1)),
        Some("redo") => go = Some(Go::Forward(1)),
        Some("version") => new_version(cx),
        Some("clear") => state.clearing = true,
        _ => {}
    }
    ask(state, ui, cx, &words, back + ahead);
    let (command, steps) = match go {
        Some(Go::Back(steps)) => ("edit.undo", steps),
        Some(Go::Forward(steps)) => ("edit.redo", steps),
        None => return,
    };
    // The canvas brings what the step changes into view.
    edit.canvas.undoing(cx);
    cx.run(command, json!({ "steps": steps }));
}

/// Asks before the steps go: nothing brings them back.
fn ask(state: &mut State, ui: &Ui, cx: &mut PlaceCx<'_>, words: &HistoryWords, count: usize) {
    if !state.clearing {
        return;
    }
    let mut pressed = None;
    let shown = egui::Modal::new(Id::unique("places.history.clear")).show(ui.ctx(), |ui| {
        ui.set_width(part::LEAST);
        dialog(ui, "history.clear", |ui| {
            ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
                ui.label(egui::RichText::new(words.clear.as_str()).strong());
                ui.label(words.steps.text(count as u64, &Tongue::of(ui).count(count)));
            });
        });
        pressed = dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(words.confirm.as_str()));
    });
    if pressed == Some(DialogPress::Main) {
        cx.run("edit.clearHistory", json!({}));
    }
    if pressed.is_some() || shown.should_close() {
        state.clearing = false;
    }
}

/// The rows: the steps that were undone, the one the font stands at, those before it, and the font as it was opened.
fn rows(state: &mut State, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &HistoryWords, (back, ahead): (usize, usize)) -> Option<Go> {
    // Under the oldest step stands the font as it was opened, unless older steps are left out.
    let opened = back <= MOST;
    let (back, ahead) = (back.min(MOST), ahead.min(MOST));
    let count = ahead + back + usize::from(opened);
    if state.steps.len() > 4 * MOST {
        state.steps.clear();
    }
    // Only the rows one sees are drawn, and only their steps are looked at.
    let (high, top, clip) = (part::row(), ui.cursor().top(), ui.clip_rect());
    let first = (((clip.top() - top) / high).floor().max(0.0) as usize).min(count);
    let last = (((clip.bottom() - top) / high).ceil().max(0.0) as usize).clamp(first, count);
    ui.allocate_space(vec2(ui.available_width(), high * first as f32));
    let mut go = None;
    for nth in first..last {
        // Counted from below, a step keeps its place while others come above it.
        let id = count - nth;
        let turn = if nth < ahead {
            ui.push_id(("history.undone", id), |ui| {
                ui.multiply_opacity(part::HIDDEN);
                row(state, ui, cx, words, (nth, ahead, id))
            })
            .inner
        } else {
            row(state, ui, cx, words, (nth, ahead, id))
        };
        if turn && nth != ahead {
            go = Some(if nth < ahead { Go::Forward(ahead - nth) } else { Go::Back(nth - ahead) });
        }
    }
    ui.allocate_space(vec2(ui.available_width(), high * (count - last) as f32));
    go
}

/// The row `nth` of the list, whose first `ahead` rows are undone. Whether it was pressed.
fn row(state: &mut State, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &HistoryWords, (nth, ahead, id): (usize, usize, usize)) -> bool {
    let session = &cx.old_window().session;
    let running = session.interaction().is_some();
    let Some((label, [older, newer])) = session.active().and_then(|doc| listed(doc, ahead, nth)) else {
        let (_, turn) = Row::new(("history", id), words.open.as_str()).icon(Icon::Folder).on(nth == ahead).show(ui);
        return turn.is_some();
    };
    let key = (older.0, newer.0);
    let step = state.steps.entry(key).or_insert_with(|| Step::of(&label, (&older.1, &newer.1), cx.view.doc.kerning.as_deref()));
    let (view, ink, look) = (&cx.view, cx.ink, Look::of(ui));
    let scale = part::STRIP_GLYPH / view.em() as f32;
    let there = |name: &&Arc<str>| view.doc.font.glyph(name).is_some();
    let glyphs: Vec<(&Arc<str>, f32)> = step
        .names
        .iter()
        .filter(there)
        .map(|name| (name, cell::width(ui.painter(), look, view, name, part::STRIP_GLYPH, scale).clamp(0.0, WIDEST)))
        .collect();
    let paint = |ui: &Ui, rect: Rect| {
        let mut x = rect.left();
        for (name, wide) in &glyphs {
            let room = Rect::from_min_size(pos2(x, rect.top()), vec2(*wide, rect.height()));
            let base = rect.center().y + part::STRIP_GLYPH * 0.35;
            cell::letter(ui.painter(), look, view, ink, name, Cell { room, base, scale }, look.ink);
            x += wide;
        }
    };
    let tongue = Tongue::of(ui);
    let shown = plain_text::step_name(&tongue, &label, names::step);
    let mut row = Row::new(("history", id), &shown).icon(step.icon).quiet(&step.count).on(nth == ahead);
    if !glyphs.is_empty() {
        row = row.end(glyphs.iter().map(|(_, wide)| wide).sum(), &paint);
    }
    let (_, turn) = row.show(ui);
    if running {
        // The font changes while something is dragged and keeps its revision.
        state.steps.remove(&key);
    }
    matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open))
}

/// A font with its revision.
type At = (u64, Arc<Font>);

/// The step in the row `nth` under `ahead` undone ones: its label, and the font before and after it. `None` for the last
/// row, which is no step.
fn listed(doc: &DocState, ahead: usize, nth: usize) -> Option<(Arc<str>, [At; 2])> {
    let now = || (doc.revision, Arc::clone(&doc.font));
    let at = |entry: &HistoryEntry| (entry.revision, Arc::clone(&entry.font));
    let (undo, redo) = (&doc.history.undo, &doc.history.redo);
    if nth < ahead {
        // The next one to redo is the last of its list, and has the font after the step.
        let place = redo.len().checked_sub(ahead - nth)?;
        let step = redo.get(place)?;
        return Some((Arc::clone(&step.label), [redo.get(place + 1).map_or_else(now, at), at(step)]));
    }
    let place = undo.len().checked_sub(nth - ahead + 1)?;
    let step = undo.get(place)?;
    Some((Arc::clone(&step.label), [at(step), undo.get(place + 1).map_or_else(now, at)]))
}

impl Step {
    /// What the step called `label` did between two fonts. `groups` are those of the font as it is now.
    fn of(label: &str, (older, newer): (&Font, &Font), groups: Option<&KernIndex>) -> Step {
        let changes = changes::between(older, newer);
        let icon = icon(label, &changes);
        let pair = changes.areas.contains(&"kerning").then(|| kerned(&older.kerning, &newer.kerning)).flatten();
        let pair = pair.and_then(|[first, second]| {
            let glyph = |name: &str, sides: [GroupSide; 2]| glyph_of(newer, groups, name, sides);
            Some(vec![glyph(first, [GroupSide::Right, GroupSide::Left])?, glyph(second, [GroupSide::Left, GroupSide::Right])?])
        });
        if let Some(names) = pair {
            return Step { icon, names, count: String::new() };
        }
        // What is built of a glyph changes with it.
        let all: HashSet<&str> = changes.glyphs.iter().map(String::as_str).collect();
        let follows = |name: &str| {
            let mut shapes = newer.glyph(name).into_iter().flat_map(|glyph| glyph.layers.iter().flat_map(|layer| &layer.shapes));
            shapes.any(|shape| matches!(shape, Shape::Component(part) if part.glyph != name && all.contains(part.glyph.as_str())))
        };
        let own: Vec<&str> = changes.glyphs.iter().map(String::as_str).filter(|name| !follows(name)).collect();
        match own.as_slice() {
            [] => Step { icon, names: Vec::new(), count: String::new() },
            [one] => Step { icon, names: vec![Arc::from(*one)], count: String::new() },
            several => {
                let more = if changes.glyphs_truncated { "+" } else { "" };
                Step { icon, names: Vec::new(), count: format!("{}{more}", several.len()) }
            }
        }
    }
}

/// The glyph `name` of a pair, or one of the group it names, which stands on one of `sides`.
fn glyph_of(font: &Font, groups: Option<&KernIndex>, name: &str, sides: [GroupSide; 2]) -> Option<Arc<str>> {
    if font.glyph(name).is_some() {
        return Some(Arc::from(name));
    }
    let (groups, group) = (groups?, side_group(name)?);
    sides.into_iter().find_map(|side| groups.members(side, group).next().map(Arc::from))
}

/// The first pair with another value, in the spelling of the font.
fn kerned<'k>(old: &'k Kerning, new: &'k Kerning) -> Option<[&'k str; 2]> {
    [(&old.ltr, &new.ltr), (&old.rtl, &new.rtl), (&old.vertical, &new.vertical)].into_iter().find_map(|(old, new)| {
        new.0.iter().find_map(|now| {
            let before = old.0.iter().find(|before| before.master == now.master);
            other_pair(before.map(|before| before.firsts.as_slice()).unwrap_or_default(), &now.firsts)
        })
    })
}

/// The first pair in which two lists in the same order differ: one with another value, one that came or one that went.
fn other_pair<'k>(old: &'k [KernFirst], new: &'k [KernFirst]) -> Option<[&'k str; 2]> {
    fn place<T: PartialEq>(old: &[T], new: &[T]) -> usize {
        old.iter().zip(new).position(|(old, new)| old != new).unwrap_or(old.len().min(new.len()))
    }
    let at = place(old, new);
    let (before, now) = (old.get(at), new.get(at));
    if let (Some(before), Some(now)) = (before, now)
        && before.first == now.first
    {
        let at = place(&before.seconds, &now.seconds);
        let longer = if now.seconds.len() < before.seconds.len() { before } else { now };
        return longer.seconds.get(at).map(|(second, _)| [now.first.as_str(), second.as_str()]);
    }
    let first = if new.len() < old.len() { before } else { now }?;
    first.seconds.first().map(|(second, _)| [first.first.as_str(), second.as_str()])
}

/// The icons of the commands, by how their ids begin. The first that fits counts.
const BY_COMMAND: &[(&str, Icon)] = &[
    ("path.toggleNodeType", Icon::NodeSmooth),
    ("path.convertNodes", Icon::NodeSmooth),
    ("path.toggleSuperSmooth", Icon::NodeStar),
    ("path.insertNode", Icon::NodeAdd),
    ("path.removeOverlap", Icon::Unite),
    ("path.addRectangle", Icon::Rectangle),
    ("path.addEllipse", Icon::Oval),
    ("path.cutWithLine", Icon::Knife),
    ("path.erase", Icon::Eraser),
    ("path.", Icon::Path),
    ("spacing.", Icon::SideLeft),
    ("kerning.", Icon::Kerning),
    ("anchor.", Icon::Anchor),
    ("component.", Icon::Part),
    ("guide.", Icon::Guide),
    ("hint", Icon::Hint),
    ("autohint.", Icon::Hint),
    ("layer", Icon::LayerAdd),
    ("transform.", Icon::Transform),
    ("image.", Icon::Picture),
    ("annotation.", Icon::Note),
    ("color", Icon::Swatches),
    ("bitmap.", Icon::Pixels),
    ("font.features.", Icon::Joined),
];

/// The icons of what a step changed, by the areas the engine names, for one whose label is no command's.
const BY_AREA: &[(&str, Icon)] = &[
    ("glyphs", Icon::Select),
    ("kerning", Icon::Kerning),
    ("groups", Icon::KernGroup),
    ("features", Icon::Joined),
    ("axes", Icon::Axis),
    ("masters", Icon::Bolder),
    ("instances", Icon::Bolder),
    ("metrics", Icon::Heights),
    ("stems", Icon::Stems),
];

fn icon(label: &str, changes: &Changes) -> Icon {
    static IDS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
        let mut ids = HashMap::new();
        for spec in glyphcraft_engine::command_specs().iter().filter(|spec| spec.journal) {
            ids.entry(spec.label.trim_end_matches('…')).or_insert(spec.id);
        }
        ids
    });
    let id = IDS.get(label.trim_end_matches('…'));
    let by_command = id.and_then(|id| BY_COMMAND.iter().find(|(begins, _)| id.starts_with(begins)));
    let by_area = || BY_AREA.iter().find(|(area, _)| changes.areas.contains(area));
    by_command.or_else(by_area).map_or(Icon::Info, |(_, icon)| *icon)
}

/// Keeps the held glyph as it is drawn in every master, as one step.
fn new_version(cx: &mut PlaceCx<'_>) {
    let name = Arc::clone(&cx.glyph);
    let font = &cx.view.doc.font;
    let Some(glyph) = font.glyph(&name) else { return };
    let drawn = font.masters.iter().filter(|master| glyph.layer(&master.id).is_some());
    let steps: Vec<Value> =
        drawn.map(|master| json!({ "command": "layers.addBackupLayer", "params": { "glyphs": [&*name], "master": master.id } })).collect();
    if !steps.is_empty() {
        cx.run("command.batch", json!({ "label": HistoryWords::english().new_version.as_str(), "steps": steps }));
    }
}

#[cfg(test)]
mod tests;
