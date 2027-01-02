//! Letters of the font in columns, each with the edge that meets the neighbor, and a word under it where one is given. A
//! click takes one, and one can be dragged. With the keys: the arrows go through them, Space takes or leaves one.

use std::collections::{BTreeSet, HashMap};

use egui::{Align2, FontId, Key, Rangef, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::tongue::own;
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Look, gap, size};

use super::letter_overlay::{Edge, kept, letter_with_edge};
use super::{Drawn, Paper};

const COLUMNS: usize = 6;
/// The least width of a column, the height of a cell, and the em of its letter.
const LEAST: f32 = 36.0;
const CELL: f32 = 54.0;
const EM: f32 = 33.0;

#[derive(Debug)]
pub enum GridSaid {
    Clicked(String),
    Menued(String),
    Dragged(String),
    /// Space: taken or left.
    Turned(String),
}

pub struct LetterGrid<'a> {
    pub names: &'a [String],
    /// The word under a letter: a name, such as that of its group.
    pub tags: &'a HashMap<String, String>,
    pub picked: &'a BTreeSet<String>,
    /// Whether `picked` means these letters.
    pub here: bool,
    /// The edge of the letters that meets the neighbor.
    pub edge: Edge,
}

impl LetterGrid<'_> {
    pub fn show(self, ui: &mut Ui, rect: Rect, drawn: Option<Drawn<'_>>, mut menu: impl FnMut(&mut Ui)) -> Vec<GridSaid> {
        let look = Look::of(ui);
        let mut said = Vec::new();
        ui.painter().rect_filled(rect, 0.0, look.paper);
        let count = self.names.len();
        let columns = (((rect.width() - 2.0 * gap::s()) / LEAST) as usize).clamp(1, COLUMNS);
        let rows = count.div_ceil(columns);
        let total = rows as f32 * CELL + 2.0 * gap::s();

        let shapes = kept(ui);
        let Ok(mut shapes) = shapes.0.lock() else { return said };
        if let Some(drawn) = drawn {
            shapes.fit(drawn, ui.ctx().pixels_per_point());
        }
        let upm = drawn.map_or(1000.0, |drawn| f32::from(drawn.doc.font.units_per_em.max(1)));
        let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("letter grid"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut paper = Paper { name: "letter grid", height: rect.height(), total, bare: true, ..Paper::default() };
        let id = paper.stop(&inner);
        let has = inner.memory(|memory| memory.has_focus(id));
        let hand_id = id.with("in hand");
        let mut hand = inner.data(|data| data.get_temp::<usize>(hand_id)).unwrap_or(0).min(count.saturating_sub(1));
        if has && fresh(&inner) && count > 0 {
            let before = hand;
            let (next, last) = (way::key(Key::ArrowRight), way::key(Key::ArrowLeft));
            let space = inner.input(|input| {
                hand = hand.saturating_add(input.num_presses(next) + columns * input.num_presses(Key::ArrowDown));
                hand = hand.saturating_sub(input.num_presses(last) + columns * input.num_presses(Key::ArrowUp)).min(count - 1);
                input.key_pressed(Key::Space)
            });
            if space && let Some(name) = self.names.get(hand) {
                said.push(GridSaid::Turned(name.clone()));
            }
            if hand != before {
                let top = (hand / columns) as f32 * CELL;
                paper.reveal = Some(Rangef::new(top, top + CELL + 2.0 * gap::s()));
            }
        }
        let mut took = false;
        let keys = paper.show(&mut inner, |ui, all, seen| {
            let ring = has && ui.data(|data| data.get_temp::<bool>(id.with("ring"))) == Some(true);
            let wide = (all.width() - 2.0 * gap::s()) / columns as f32;
            let first = ((seen.min - gap::s()) / CELL).floor().max(0.0) as usize;
            let last = (((seen.max - gap::s()) / CELL).ceil().max(0.0) as usize).min(rows);
            for at in first.saturating_mul(columns)..last.saturating_mul(columns).min(count) {
                let Some(name) = self.names.get(at) else { break };
                let origin = pos2(all.left() + gap::s() + (at % columns) as f32 * wide, all.top() + gap::s() + (at / columns) as f32 * CELL);
                let cell = Way::of(all).rect(Rect::from_min_size(origin, vec2(wide, CELL)));
                let response = ui.interact(cell, id.with(name), Sense::click_and_drag());
                let picked = self.here && self.picked.contains(name);
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, picked, name.as_str()));
                if picked {
                    ui.painter().rect_filled(cell.shrink(1.0), size::RADIUS, look.soft);
                } else if response.hovered() {
                    ui.painter().rect_filled(cell.shrink(1.0), size::RADIUS, look.hover);
                }
                if ring && at == hand {
                    ui.painter().rect_stroke(cell.shrink(1.0), size::RADIUS, Stroke::new(2.0, look.hold), StrokeKind::Inside);
                }
                let tag = self.tags.get(name);
                let high = if tag.is_some() { CELL - 14.0 } else { CELL };
                let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                let drew = drawn.is_some_and(|drawn| {
                    let ink = shapes.ink(drawn, name);
                    // All stand on one line, but one that would leave its cell is moved into it.
                    let (top, bottom) = ink.map_or((0.0, 0.0), |ink| (ink.y1 as f32 * EM / upm, ink.y0 as f32 * EM / upm));
                    let foot = (high * 0.7).min(high - 2.0 + bottom).max(2.0 + top);
                    letter_with_edge(&painter, &mut shapes, drawn, name, self.edge, EM, cell.center().x, cell.top() + foot, look.ink, look.hand)
                });
                if !drew {
                    words_in(
                        ui,
                        cell.with_max_y(cell.top() + high).shrink2(vec2(2.0, 0.0)),
                        own(name),
                        FontId::proportional(size::SMALL),
                        look.quiet,
                        Align2::CENTER_CENTER,
                    );
                }
                if let Some(tag) = tag {
                    let under = cell.with_min_y(cell.bottom() - 15.0).shrink2(vec2(2.0, 0.0));
                    words_in(ui, under, own(tag), FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);
                }
                if response.clicked() {
                    said.push(GridSaid::Clicked(name.clone()));
                    (hand, took) = (at, true);
                }
                if response.secondary_clicked() {
                    said.push(GridSaid::Menued(name.clone()));
                }
                if response.drag_started_by(egui::PointerButton::Primary) {
                    said.push(GridSaid::Dragged(name.clone()));
                }
                context_menu(ui, &response, "Glyph in Kerning Groups", &mut menu);
                response.on_hover_text(name.as_str());
            }
        });
        if took && !has {
            keys.take(&inner, false);
        }
        if fresh(&inner) {
            inner.data_mut(|data| data.insert_temp::<usize>(hand_id, hand));
        }
        if !said.is_empty() {
            inner.ctx().request_repaint();
        }
        said
    }
}
