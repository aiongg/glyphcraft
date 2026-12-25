//! The glyphs of the line over one glyph alone: a row at the top of the paper in which one sees what stands beside it, and goes
//! there with a click or with the arrow at either end.

use std::rc::Rc;

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, Vec2, pos2, vec2};

use super::texts::Spot;
use super::{Edit, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::panel::IconButton;
use crate::places::kit::{Icon, press_on, way};
use crate::places::shared::cell::{self, Cell};
use crate::places::tokens::{Look, gap, part};

/// The row, the widest strip of glyphs in it, and the least room beside its arrows.
const HIGH: f32 = 42.0;
const WIDEST: f32 = 640.0;
const BESIDE: f32 = 60.0;
/// A glyph: the size of its em, its cell, the least width of that, and the room at both sides in it.
const EM: f32 = 22.0;
const CELL: f32 = 34.0;
const LEAST: f32 = 22.0;
const INSET: f32 = 5.0;
/// Where the baseline stands in a cell.
const BASE: f32 = 24.5;
/// The room of a space, which has no cell.
const SPACE: f32 = 12.0;
const ROUND: f32 = 5.0;

impl Edit {
    /// Shows the row, and goes where it was pressed. Not while the panels are hidden: then nothing stands on the paper. While a part
    /// is open in the glyph, its bar has this place.
    pub(super) fn glyphs_in_line(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.canvas.labelled.clear();
        self.canvas.heads.clear();
        self.canvas.on_ink = None;
        if cx.old_window().view.lent.bare || self.canvas.has_part() || self.canvas.bar_place().is_some() {
            return;
        }
        let laid = Rc::clone(&self.canvas.laid);
        let Some((l, held)) = self.canvas.held_spot().and_then(|spot| laid.find(spot)) else { return };
        let Some(line) = laid.lines.get(l) else { return };
        let desk = self.canvas.desk();
        let side = part::slot();
        let most = (desk.width() - 2.0 * (BESIDE + side + gap::XS)).min(WIDEST);
        if most < LEAST {
            return;
        }
        let per_unit = EM / line.view.em().max(1.0) as f32;
        // Where each cell begins and how wide it is; a letter without a cell is a space between them.
        let shown: Vec<usize> = super::alone::glyphs(line).collect();
        let mut cells = Vec::with_capacity(shown.len());
        let (mut x, mut next) = (0.0_f32, 0);
        for &at in &shown {
            x += SPACE * at.saturating_sub(next) as f32;
            next = at + 1;
            let wide = line.letters.get(at).map_or(0.0, |letter| letter.drawn.width as f32 * per_unit + 2.0 * INSET);
            let wide = if wide.is_finite() { wide.clamp(LEAST, WIDEST) } else { LEAST };
            cells.push((at, x, wide));
            x += wide;
        }
        let strip = x.min(most);
        let middle = cells.iter().find(|(at, ..)| *at == held).map_or(x / 2.0, |(_, from, wide)| from + wide / 2.0);
        let scrolled = (middle - strip / 2.0).clamp(0.0, (x - strip).max(0.0));
        let row =
            Rect::from_center_size(pos2(desk.center().x.round(), desk.top() + HIGH / 2.0), vec2((strip + 2.0 * (side + gap::XS)).round(), CELL));
        let look = Look::of(ui);
        ui.painter().rect_filled(row.expand(2.0), ROUND, look.paper);
        self.canvas.labelled.push(row.expand(2.0));

        let words = Env::of(ui).words::<EditWords>();
        let mut go: Option<Spot> = None;
        for right in [false, true] {
            let name = if right != line.to_left { &words.next_in_line } else { &words.previous_in_line };
            let x = if right { row.right() - side } else { row.left() };
            let at = Rect::from_min_size(pos2(x, row.center().y - side / 2.0), Vec2::splat(side));
            let there = self.canvas.beside_held(right);
            let button = IconButton::new(Icon::Fold, name.as_str()).key(if right { "Alt →" } else { "Alt ←" }).off(there.is_none());
            let mut show = || button.show(ui, at).clicked();
            let pressed = if right { show() } else { way::the_other_way(show) };
            if pressed {
                go = there;
            }
        }

        let strip = Rect::from_min_max(pos2(row.left() + side + gap::XS, row.top()), pos2(row.right() - side - gap::XS, row.bottom()));
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(strip));
        for (at, from, wide) in cells {
            let rect = Rect::from_min_size(pos2(strip.left() + from - scrolled, strip.top()), vec2(wide, CELL));
            if !rect.intersects(strip) {
                continue;
            }
            let Some((letter, spot)) = line.letters.get(at).zip(line.spot(at)) else { continue };
            let on = at == held;
            let id = cx.slot.with(("glyph in line", at));
            let response = press_on(ui, rect, id, &cx.view.doc.show(&letter.name), true, on);
            let color = if on {
                ui.painter().rect_filled(rect, ROUND, look.soft);
                look.hold
            } else if response.hovered() {
                ui.painter().rect_filled(rect, ROUND, look.hover);
                look.text
            } else {
                look.quiet
            };
            let cell = Cell { room: rect.shrink2(vec2(INSET / 2.0, 0.0)), base: rect.top() + BASE, scale: per_unit };
            cell::letter(ui.painter(), look, &line.view, cx.ink, &letter.name, cell, color);
            if response.clicked() && !on {
                go = Some(spot);
            }
        }
        ui.set_clip_rect(clip);
        if let Some(spot) = go {
            self.canvas.hold(spot, cx);
            ui.ctx().request_repaint();
        }
    }
}
