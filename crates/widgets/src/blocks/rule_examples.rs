//! What rules of substitution do, as cards side by side: letters, an arrow, what they become. The letters beside a rule are
//! pale. One line is seen; **+N** opens the rest. A card with a mistake is red.

use std::sync::Arc;

use egui::{Align2, FontId, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::{Look, Way, fill, gap, icons, size};

const HIGH: f32 = 50.0;
/// The em of the letters, in points.
const EM: f32 = 26.0;
const ARROW: f32 = 15.0;
const SIDE: f32 = 10.0;
/// Between two letters that a rule takes, as a part of the em.
const APART: f32 = 0.1;
/// The card of **+N**.
const MORE: f32 = 44.0;
/// The most rows of cards seen at once when the rest is open.
const ROWS: f32 = 3.0;

/// One letter of a card. Without an outline a question mark stands for it.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub path: Option<Arc<BezPath>>,
    /// In font units.
    pub advance: f64,
    pub pale: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Example {
    pub from: Vec<Piece>,
    pub to: Vec<Piece>,
    pub bad: bool,
    /// The names, for the pointer and for those who can't see the letters.
    pub told: String,
}

pub struct RuleExamples<'a> {
    pub examples: &'a [Example],
    /// Units of the em of the font.
    pub em: f64,
    /// All are shown.
    pub open: bool,
}

/// What a person did.
#[derive(Default)]
pub struct Looked {
    pub chosen: Option<usize>,
    /// **+N** or its counterpart was pressed.
    pub turned: bool,
}

impl RuleExamples<'_> {
    /// The height of one line of cards.
    pub const HIGH: f32 = HIGH;

    fn scale(&self) -> f32 {
        if self.em > 0.0 { (f64::from(EM) / self.em) as f32 } else { 0.0 }
    }

    fn piece(&self, piece: &Piece) -> f32 {
        let wide = piece.path.as_ref().map_or(0.0, |_| (piece.advance as f32 * self.scale()).max(0.3 * EM));
        if piece.path.is_some() && wide.is_finite() { wide.min(4.0 * EM) } else { 0.5 * EM }
    }

    fn side(&self, pieces: &[Piece], apart: f32) -> f32 {
        pieces.iter().map(|piece| self.piece(piece)).sum::<f32>() + apart * pieces.len().saturating_sub(1) as f32
    }

    fn width(&self, example: &Example) -> f32 {
        2.0 * SIDE + self.side(&example.from, APART * EM) + ARROW + 2.0 * gap::s() + self.side(&example.to, 0.0)
    }

    pub fn show(&self, ui: &mut Ui) -> Looked {
        let mut out = Looked::default();
        if self.examples.is_empty() {
            return out;
        }
        let room = ui.available_width();
        let widths: Vec<f32> = self.examples.iter().map(|example| self.width(example)).collect();
        let all: f32 = widths.iter().sum::<f32>() + gap::s() * widths.len().saturating_sub(1) as f32;
        let fitting = |order: &[usize]| {
            if all <= room {
                return order.len();
            }
            let mut used = MORE;
            let inside = order.iter().take_while(|at| {
                used += widths.get(**at).copied().unwrap_or_default() + gap::s();
                used <= room
            });
            inside.count()
        };
        let mut order: Vec<usize> = (0..self.examples.len()).collect();
        let mut fits = fitting(&order);
        // A mistake is never out of sight: then those with one come first.
        let bad = |at: &usize| self.examples.get(*at).is_some_and(|example| example.bad);
        if !self.open && order.iter().skip(fits).any(bad) {
            order.sort_by_key(|at| !bad(at));
            fits = fitting(&order);
        }
        let more = self.examples.len().saturating_sub(fits);
        if !self.open || more == 0 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap::s();
                for &at in order.iter().take(fits) {
                    if let Some((example, wide)) = self.examples.get(at).zip(widths.get(at))
                        && self.card(ui, at, example, *wide)
                    {
                        out.chosen = Some(at);
                    }
                }
                if more > 0 {
                    out.turned = turn(ui, Some(more));
                }
            });
            return out;
        }
        ScrollArea::vertical().id_salt("examples").max_height(ROWS * (HIGH + gap::s())).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::s(), gap::s());
                for (at, (example, wide)) in self.examples.iter().zip(&widths).enumerate() {
                    if self.card(ui, at, example, *wide) {
                        out.chosen = Some(at);
                    }
                }
                out.turned = turn(ui, None);
            });
        });
        out
    }

    /// The letters before and those after change sides with the window; within a side they stand as the font sets them.
    fn card(&self, ui: &mut Ui, at: usize, example: &Example, wide: f32) -> bool {
        let (rect, _) = ui.allocate_exact_size(vec2(wide, HIGH), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let response = ui.interact(rect, ui.scope_id().with(("example", at)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &example.told));
        let look = Look::of(ui);
        let (ground, line) = match () {
            () if example.bad => (look.bad.gamma_multiply(0.08), look.bad),
            () if response.hovered() => (look.hover, look.edge),
            () => (look.paper, look.edge),
        };
        ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, line), StrokeKind::Inside);
        let foot = rect.center().y + 0.27 * EM;
        let way = Way::of(rect);
        let before = Rect::from_min_size(pos2(rect.left() + SIDE, foot), vec2(self.side(&example.from, APART * EM), 0.0));
        self.letters(ui, &example.from, APART * EM, way.rect(before).min);
        let arrow = Rect::from_center_size(pos2(before.right() + gap::s() + ARROW / 2.0, rect.center().y + 3.0), vec2(ARROW, ARROW));
        icons::paint(ui.painter(), way.pos(arrow.center()), "becomes", ARROW, look.quiet);
        let after = Rect::from_min_size(pos2(arrow.right() + gap::s(), foot), vec2(self.side(&example.to, 0.0), 0.0));
        self.letters(ui, &example.to, 0.0, way.rect(after).min);
        response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&example.told).clicked()
    }

    /// Paints them from `at` on the baseline.
    fn letters(&self, ui: &Ui, pieces: &[Piece], apart: f32, at: egui::Pos2) {
        let look = Look::of(ui);
        let mut x = at.x;
        for (place, piece) in pieces.iter().enumerate() {
            if place > 0 {
                x += apart;
            }
            let wide = self.piece(piece);
            let ink = if piece.pale { look.pale } else { look.text };
            match &piece.path {
                Some(path) => fill(ui.painter(), path, pos2(x, at.y), self.scale(), ink),
                None => {
                    let room = Rect::from_min_max(pos2(x, at.y - EM), pos2(x + wide, at.y + 0.2 * EM));
                    words_in(ui, room, "?", FontId::proportional(0.8 * EM), look.bad, Align2::CENTER_CENTER);
                }
            }
            x += wide;
        }
    }
}

/// The card that opens the `more` cards that don't fit, or with `None` the one that closes them again.
fn turn(ui: &mut Ui, more: Option<usize>) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(MORE, HIGH), Sense::click());
    let look = Look::of(ui);
    if response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let told: Label<'_> = more.map_or_else(|| "Show one line".into(), |more| fill!("{more} more", more));
    match more {
        Some(more) => words_in(ui, rect, own(format!("+{more}")), FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER),
        None => icons::paint(ui.painter(), rect.center(), "chevron-up", size::ICON, look.quiet),
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, told.shown()));
    response.on_hover_text(told.shown()).clicked()
}
