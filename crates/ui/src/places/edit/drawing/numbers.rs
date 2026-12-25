//! Numbers at the letter: its sides and its width under it, each one a field once it is pressed.

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Point;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Color32, Pos2, Rect, StrokeKind, Ui, pos2, vec2};
use serde_json::Value;

use super::stems::{self, Cut};
use super::{Draw, DrawWords};
use crate::app::GlyphCraftApp;
use crate::canvas::camera::Camera;
use crate::places::PlaceCx;
use crate::places::edit::space::links::{self, Links};
use crate::places::edit::space::sides::{self, Base, Taken};
use crate::places::kit::{self, number, press};
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, bold, font, size};

/// How far under the descender the numbers stand, and the least room they keep to the edge of the paper.
const UNDER: f32 = 20.0;
const EDGE: f32 = 16.0;
/// A letter this wide, in points, has its numbers between its sides; a narrower one has them outside; one narrower than
/// the second has none.
const INSIDE: f32 = 150.0;
const LEAST: f32 = 24.0;
/// The least width of a field on the paper.
const FIELD: f32 = 72.0;

/// A number on the paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Typing {
    Side(bool),
    Width,
    Stem(usize),
    /// The words that bring a stem in line.
    Make(usize),
}

/// Words on the paper that one can press.
pub struct Label<'a> {
    pub what: Typing,
    pub at: Pos2,
    pub anchor: Align2,
    pub text: String,
    pub name: &'a str,
    pub colour: Color32,
    pub strong: bool,
}

/// What the numbers say of the letter as the canvas shows it, also while it is dragged.
pub struct Edited {
    /// The layer the canvas edits.
    pub layer: String,
    /// It is not the drawing of the held weight.
    pub beside: bool,
    pub width: f64,
    pub left: f64,
    pub right: f64,
    pub ascender: f64,
    pub descender: f64,
    pub cut: Cut,
}

impl Edited {
    pub fn of(app: &GlyphCraftApp, em: f64) -> Option<Edited> {
        let glyph = app.models.canvas.glyph.as_ref()?;
        let font = app.session.font().ok()?;
        // As the letter shows them elsewhere, and as the commands measure them.
        let sides = glyphcraft_spacing::outline_sidebearings(font, font.glyph(&glyph.name)?, &glyph.layer, &glyph.outline).ok().flatten();
        let (left, right) = sides.unwrap_or((0.0, glyph.width));
        Some(Edited {
            layer: glyph.layer.id.clone(),
            beside: glyph.layer.id != glyph.master,
            width: glyph.width,
            left,
            right,
            ascender: glyph.ascender,
            descender: glyph.descender,
            cut: stems::cut(&glyph.outline, em),
        })
    }
}

impl Draw {
    /// Words on the paper with their ground, and where they stand.
    fn write(ui: &Ui, label: &Label<'_>) -> (Rect, Arc<egui::Galley>) {
        let face = if label.strong { bold(size::ON_PAPER) } else { font(size::ON_PAPER) };
        let galley = kit::lay(ui.painter(), &label.text, face, label.colour);
        (label.anchor.anchor_size(label.at, galley.size() + vec2(10.0, 6.0)), galley)
    }

    /// Words on the paper that do something. Returns whether they were pressed.
    pub(super) fn press_paper(&mut self, ui: &Ui, cx: &PlaceCx<'_>, label: &Label<'_>) -> bool {
        let look = Look::of(ui);
        let (rect, galley) = Self::write(ui, label);
        let response = press(ui, rect, cx.slot.with(("paper", label.what)), &format!("{} {}", label.name, label.text), true);
        self.over |= response.hovered();
        kit::text::take_room(ui.ctx(), cx.slot, rect);
        ui.painter().rect_filled(rect, size::RADIUS_CHIP, look.paper.gamma_multiply(0.86));
        if response.hovered() {
            ui.painter().rect_stroke(rect, size::RADIUS_CHIP, look.control_edge(true), StrokeKind::Inside);
        }
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, label.colour);
        response.clicked()
    }

    /// A number on the paper; pressing it opens a field, unless it is not `free`. Returns what was entered.
    pub(super) fn on_paper(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, label: &Label<'_>, free: bool) -> Option<String> {
        if !free {
            let (rect, galley) = Self::write(ui, label);
            kit::text::take_room(ui.ctx(), cx.slot, rect);
            ui.painter().rect_filled(rect, size::RADIUS_CHIP, Look::of(ui).paper.gamma_multiply(0.86));
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, label.colour);
            return None;
        }
        if let Some((what, fresh)) = self.entry
            && what == label.what
        {
            let (rect, _) = Self::write(ui, label);
            let field = label.anchor.anchor_size(label.at, vec2(rect.width().max(FIELD), size::control()));
            self.over |= ui.rect_contains_pointer(field);
            kit::text::take_room(ui.ctx(), cx.slot, field);
            let typed = kit::typed_number(ui, field, cx.slot.with(("typing", what)), label.name, &label.text, "", fresh);
            if fresh {
                self.entry = Some((what, !typed.has_focus));
            } else if !typed.has_focus {
                self.entry = None;
            }
            if typed.entered.is_some() && !typed.stepped {
                self.entry = None;
            }
            self.tabbed = typed.left_by_tab.map(|forward| (what, forward));
            return typed.entered;
        }
        if self.press_paper(ui, cx, label) {
            self.entry = Some((label.what, true));
        }
        None
    }

    /// Goes on typing at the next number of `row`, or the one before, when Tab ended the typing in one of them.
    pub(super) fn after_tab(&mut self, ui: &Ui, row: &[Typing]) {
        let Some((from, forward)) = self.tabbed else { return };
        let Some(next) = kit::after_tab(row, from, forward) else { return };
        self.tabbed = None;
        self.entry = Some((next, true));
        ui.ctx().request_repaint();
    }

    /// The sides and the width under the letter.
    pub(super) fn numbers(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>, edited: &Edited, camera: &Camera, free: bool) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<DrawWords>();
        let from = camera.to_screen(Point::new(0.0, edited.descender));
        let to = camera.to_screen(Point::new(edited.width, edited.descender));
        let wide = to.x - from.x;
        if !(from.is_finite() && to.is_finite()) || wide < LEAST {
            return;
        }
        // They stay at the lower edge while the letter reaches below it, and go with a letter that is out of sight.
        let top = camera.to_screen(Point::new(0.0, edited.ascender)).y;
        if !Rect::from_min_max(pos2(from.x, top), pos2(to.x, from.y + UNDER)).intersects(room) {
            return;
        }
        let y = (from.y + UNDER).min(room.bottom() - self.covered - EDGE);
        let (left, right) = if wide > INSIDE {
            ((from.x + 3.0, Align2::LEFT_CENTER), (to.x - 3.0, Align2::RIGHT_CENTER))
        } else {
            ((from.x - 3.0, Align2::RIGHT_CENTER), (to.x + 3.0, Align2::LEFT_CENTER))
        };
        let label = |what, (x, anchor): (f32, Align2), value: f64, name| Label {
            what,
            at: pos2(x, y),
            anchor,
            text: number(value),
            name,
            colour: look.ink,
            strong: false,
        };
        let one = label(Typing::Side(true), left, edited.left, words.left.as_str());
        if let Some(text) = self.on_paper(ui, cx, &one, free) {
            enter(Some(Side::Left), &text, edited.left, cx, &words);
        }
        let one = label(Typing::Width, ((from.x + to.x) / 2.0, Align2::CENTER_CENTER), edited.width, words.width.as_str());
        if let Some(text) = self.on_paper(ui, cx, &one, free) {
            enter(None, &text, edited.width, cx, &words);
        }
        let one = label(Typing::Side(false), right, edited.right, words.right.as_str());
        if let Some(text) = self.on_paper(ui, cx, &one, free) {
            enter(Some(Side::Right), &text, edited.right, cx, &words);
        }
        self.after_tab(ui, &[Typing::Side(true), Typing::Width, Typing::Side(false)]);
    }
}

/// What was typed for a side, or for the width with none, which has `now`: a number moves it, `= n` lets it follow a
/// letter.
fn enter(side: Option<Side>, text: &str, now: f64, cx: &mut PlaceCx<'_>, words: &DrawWords) {
    let doc = Rc::clone(&cx.view.doc);
    let Some(weight) = cx.view.weight().cloned() else { return };
    let held = Arc::clone(&cx.glyph);
    let letter = |n: &str| {
        let one = n.chars().next().filter(|_| n.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
        one.or_else(|| doc.font.glyph(n).map(|g| g.name.as_str().into()))
    };
    let base = Base {
        font: Arc::clone(&doc.font),
        data: doc.data.clone(),
        links: Rc::new(Links::read_at(&doc.font, doc.data.as_deref(), weight.nearest())),
    };
    let parts: Vec<String> = match side {
        Some(side) => links::base(&doc.font, doc.data.as_deref(), &weight, &held, side).into_iter().collect(),
        None => {
            let mut both = links::bases(&doc.font, doc.data.as_deref(), &weight, &held).map_or_else(Vec::new, Vec::from);
            both.dedup();
            both
        }
    };
    let label = craft::i18n::fmt_plain(DrawWords::english().space_of.as_str(), &[("letter", doc.show(&held).as_str())]);
    let (to, kept) = match sides::take(&base, &weight, &held, side, text, parts.is_empty(), letter) {
        Taken::Number { value, named } => (value, named.then_some(value)),
        Taken::More(more) => {
            let beyond = side.and_then(|side| links::offset(&doc.font, &base.links, &weight, &held, side));
            (beyond.map_or(more, |beyond| now + more - beyond), None)
        }
        Taken::Link(key) => {
            cx.edit(match side {
                Some(side) => links::hold(&doc.font, &base.links, &weight, &[(held, side)], &key, &label),
                None => links::hold_width(&doc.font, &base.links, &weight, &[held], &key, &label),
            });
            return;
        }
        Taken::Loops => return cx.say(words.loops.as_str()),
        Taken::Cannot => {
            let shown: Vec<String> = parts.iter().map(|part| doc.show(part)).collect();
            return cx.say(words.aligned.fill(&[("base", shown.join(", ").as_str())]));
        }
        Taken::Unknown => return cx.say(words.no_number.as_str()),
    };
    if side.is_none() && to < 0.0 {
        return cx.say(words.no_number.as_str());
    }
    if side.is_none() && base.links.width(&held).is_some() {
        cx.edit(links::set_width(&doc.font, &base.links, &weight, &held, to - now, &label));
    } else {
        // A width is given by the room on the right.
        move_side(side.unwrap_or(Side::Right), to - now, cx);
    }
    if let Some(value) = kept {
        cx.say(words.kept.fill(&[("value", number(value).as_str())]));
    }
}

/// Moves a side of the held letter by `delta` units, with the sides that follow it. A side that followed another one
/// stands on its own from then on. A letter made of parts keeps the difference to the room of its parts.
fn move_side(side: Side, delta: f64, cx: &mut PlaceCx<'_>) {
    let Some(weight) = cx.view.weight().cloned() else { return };
    let doc = Rc::clone(&cx.view.doc);
    let held = Arc::clone(&cx.glyph);
    let links = Links::read_at(&doc.font, doc.data.as_deref(), weight.nearest());
    // The number a side has already ends its link all the same.
    if delta.abs() < 1e-6 && links.of(&held, side).is_none() {
        return;
    }
    let label = craft::i18n::fmt_plain(DrawWords::english().space_of.as_str(), &[("letter", doc.show(&held).as_str())]);
    if let Some(command) = links::shift_parts(&doc.font, &links, &weight, &held, side, delta, &label) {
        cx.edit(command);
        return;
    }
    if links.of(&held, side).is_none() {
        cx.edit(links::shift(&doc.font, &links, &weight, &held, side, delta, &label));
        return;
    }
    let now = |name: &str, master: &str, side: Side| {
        let glyph = doc.font.glyph(name)?;
        glyphcraft_spacing::glyph_metric(&doc.font, glyph, links::layer(glyph, master)?, links::field(side)).ok().flatten()
    };
    let mut all = links::release(&doc.font, &links, &weight, &[(Arc::clone(&held), side)], now, &label);
    let moved = links::shift(&doc.font, &links.without(&held, side), &weight, &held, side, delta, &label);
    if let (Some(Value::Array(steps)), Some(Value::Array(more))) = (all.params.get_mut("steps"), moved.params.get("steps")) {
        steps.extend(more.iter().cloned());
    }
    cx.edit(all);
}
