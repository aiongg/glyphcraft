//! A mark on a glyph (card P27, [`Thing::Mark`](super::Thing::Mark)): the anchor of the base glyph, which is the held one,
//! and the anchor of the mark.

use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Color32, Painter, Rect, Ui, pos2};

use super::{Of, Thing};
use crate::places::kit::Icon;
use crate::places::kit::panel::{self, Button, HeadIcon, Kind, Number, Section, Strip, StripPick, Turn};
use crate::places::marks::cells;
use crate::places::marks::edit::{self, Grab};
use crate::places::marks::known::{Keeper, Known, compose_by, live};
use crate::places::marks::ready::whole;
use crate::places::marks::{MarksWords, every_master};
use crate::places::shared::cell;
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Stage;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::places::tokens::Look;
use crate::places::{PlaceCx, Seen};

pub const READY: bool = true;

/// The undo step of an anchor that moves.
const MOVE: &str = "Move Anchor";

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    keeper: Keeper,
    /// The anchor as it was when a number of it was taken.
    grab: Option<Grab>,
    /// A mark of "Marks on" that was pressed, in the form that goes on the glyph.
    pub picked: Option<Arc<str>>,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Thing::Mark(mark) = of.thing else { return };
        let words = Env::of(ui).words::<MarksWords>();
        let base = Arc::clone(&cx.focus.glyph);
        let Some(known) = self.keeper.get(cx, cx.app.session.interaction().is_some()) else { return };
        let Some(weight) = cx.view.weight().cloned() else { return };
        let on = known.compose(&weight, &[Arc::clone(&base), Arc::clone(mark)]).and_then(|puts| puts.into_iter().nth(1)).and_then(|put| put.on);
        // Without the anchor on the base glyph: the one it is listed as lacking.
        let (at, by) = match on {
            Some(on) => (on.at, on.by),
            None => {
                let script = known.bound(mark).cloned();
                let sits = cells::sits_at(&known, mark);
                let lacks = sits.iter().find(|at| known.lacking(at, script.as_ref()).contains(&base));
                let Some(at) = lacks.or_else(|| sits.first()).cloned() else { return };
                let by: Arc<str> = format!("_{at}").into();
                (at, by)
            }
        };
        let shown = composed(&known, cx, &base, mark).unwrap_or_else(|| Arc::clone(&base));
        let (view, ink) = (&cx.view, cx.ink);
        let paint = |ui: &Ui, room: Rect| {
            let scale = room.height() * 0.75 / view.em() as f32;
            let stands = cell::Cell { room, base: room.bottom() - room.height() * 0.2, scale };
            put_together(ui.painter(), view, ink, &known, &weight, (&base, mark), stands, Look::of(ui).ink);
        };
        panel::what(ui, Kind::Paint(&paint), &shown, &at, Vec::new());

        self.anchor(ui, cx, &words, &known, &weight, "p27.base", &base, &at);
        self.anchor(ui, cx, &words, &known, &weight, "p27.mark", mark, &by);

        // Every mark that sits on the glyph, put together at the anchors and called by the glyph the two make, where the font
        // has it.
        let (names, marks): (Vec<Arc<str>>, Vec<Arc<str>>) = cells::listed(&known)
            .iter()
            .map(|m| cells::form(&known, m, &base))
            .filter(|m| known.compose(&weight, &[Arc::clone(&base), Arc::clone(m)]).is_some())
            .map(|m| (composed(&known, cx, &base, &m).unwrap_or_else(|| Arc::clone(&m)), m))
            .unzip();
        if !names.is_empty() {
            let title = craft::i18n::fmt(words.marks_section.as_str(), &[("glyph", &base)]);
            let picked = &mut self.picked;
            let on = composed(&known, cx, &base, mark).unwrap_or_else(|| Arc::clone(mark));
            Section::new("p27.marks", &title).show(ui, cx, |ui, cx| {
                let (view, ink) = (&cx.view, cx.ink);
                let colour = Look::of(ui).ink;
                let paint = |painter: &Painter, nth: usize, stands: cell::Cell| {
                    if let Some(mark) = marks.get(nth) {
                        put_together(painter, view, ink, &known, &weight, (&base, mark), stands, colour);
                    }
                };
                if let Some(StripPick::Glyph(name)) = Strip::new("p27.strip", &names).on(Some(&on)).drawn(&base, &paint).wrap().show(ui, view, ink) {
                    *picked = names.iter().position(|n| *n == name).and_then(|i| marks.get(i)).cloned();
                }
            });
        }
        let label = craft::i18n::fmt(words.edit_glyph.as_str(), &[("glyph", &base)]);
        Section::bare(ui, "p27.edit", |ui| {
            let room = panel::one(ui);
            if Button::new(&label).key("Enter").show(ui, room).clicked() {
                cx.open_in_edit(Seen::letter(&base));
            }
        });
    }

    /// The mark by itself, while no cell is selected: its picture, its name and its anchors.
    pub fn alone(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, mark: &Arc<str>) {
        let words = Env::of(ui).words::<MarksWords>();
        let Some(known) = self.keeper.get(cx, cx.app.session.interaction().is_some()) else { return };
        let Some(weight) = cx.view.weight().cloned() else { return };
        let (view, ink) = (&cx.view, cx.ink);
        let paint = |ui: &Ui, room: Rect| {
            let look = Look::of(ui);
            cell::fitted(ui.painter(), look, view, ink, mark, (room, room.height() / view.em() as f32), look.ink);
        };
        panel::what(ui, Kind::Paint(&paint), mark, "", Vec::new());
        for at in cells::sits_at(&known, mark) {
            let by: Arc<str> = format!("_{at}").into();
            ui.push_id(&by, |ui| self.anchor(ui, cx, &words, &known, &weight, "p27.mark", mark, &by));
        }
    }

    /// The section of the anchor `spot` of `glyph`: its place, or a plus while the glyph has none.
    #[allow(clippy::too_many_arguments)]
    fn anchor(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        words: &MarksWords,
        known: &Known,
        weight: &Weight,
        id: &'static str,
        glyph: &Arc<str>,
        spot: &Arc<str>,
    ) {
        let here = live(&cx.view.doc.font, &known.data, weight, glyph).into_iter().find(|s| s.name == *spot);
        let title = craft::i18n::fmt(words.anchor_section.as_str(), &[("glyph", glyph)]);
        let mut section = Section::new(id, &title).empty(here.is_none());
        if here.is_none() {
            section = section.icon(HeadIcon::new("add", Icon::Plus, words.give_one.as_str()));
        }
        let grab = &mut self.grab;
        let pressed = section.show(ui, cx, |ui, cx| {
            let Some(here) = &here else { return };
            let ([x, y], _) = panel::pair(ui);
            let turns = [
                (Number::new(words.horizontal.as_str(), Some(here.x.round())).letter("X").show(ui, x), here.x, true),
                (Number::new(words.vertical.as_str(), Some(here.y.round())).letter("Y").show(ui, y), here.y, false),
            ];
            for (turn, was, across) in turns {
                let Some(turn) = turn else { continue };
                if matches!(turn, Turn::Begin | Turn::Put(_)) {
                    let every = every_master(cx);
                    *grab = Grab::of(known, &cx.view.doc.font, weight, glyph, spot, every);
                }
                let Some(held) = grab.as_ref() else { continue };
                let from = if across { held.x } else { held.y };
                // A field that was not changed says what it showed.
                if matches!(turn, Turn::Put(to) if to == was.round()) {
                    continue;
                }
                panel::follow(cx, MOVE, turn, |to| {
                    let by = to - from;
                    if across { held.moved(by, 0.0, MOVE) } else { held.moved(0.0, by, MOVE) }
                });
            }
        });
        if pressed == Some("add")
            && let Some(command) = edit::give(known, std::slice::from_ref(glyph), spot, MarksWords::english().give_one.as_str())
        {
            cx.edit(command);
        }
    }
}

/// `base` with `mark` where their anchors put it, as the grid of Marks draws the two, in the middle of the room.
#[allow(clippy::too_many_arguments)]
fn put_together(
    painter: &Painter,
    view: &View,
    ink: &Ink,
    known: &Known,
    weight: &Weight,
    (base, mark): (&Arc<str>, &Arc<str>),
    at: cell::Cell,
    colour: Color32,
) {
    let letter = view.get(base);
    let stage = Stage { origin: pos2(at.room.center().x - letter.width as f32 * at.scale / 2.0, at.base), scale: at.scale };
    ink.letter(painter, &letter, stage.origin, at.scale, colour);
    let spots = |glyph: &str| live(&view.doc.font, &known.data, weight, glyph);
    let names = [Arc::clone(base), Arc::clone(mark)];
    if let Some(put) = compose_by(&names, &spots).and_then(|puts| puts.into_iter().nth(1)) {
        ink.letter(painter, &view.get(&put.name), stage.point(put.dx, put.dy), at.scale, colour);
    }
}

/// The glyph of the font that is `base` with `mark`, where Unicode has one character for both.
fn composed_of(known: &Known, cx: &PlaceCx<'_>, base: &str, mark: &str) -> Option<Arc<str>> {
    let code = |name: &str| known.order.entry(name).and_then(|e| e.code);
    let c = whole(&known.data, &[code(base)?, code(mark)?])?;
    cx.view.doc.letter(c).cloned()
}

/// [`composed_of`], also for the form of a mark for capitals, which has no character of its own.
fn composed(known: &Known, cx: &PlaceCx<'_>, base: &str, mark: &str) -> Option<Arc<str>> {
    composed_of(known, cx, base, mark).or_else(|| composed_of(known, cx, base, mark.strip_suffix(".case")?))
}
