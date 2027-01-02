//! The pairs whose letters come closer than a distance, each with the spot where they overlap in red and the value that
//! repairs it. They are measured when the list is opened and when the distance changes; after other changes of the font,
//! which may take long on a large one, a button measures again.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align2, Color32, FontId, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{button_if, fresh, icon_button, list_row, longer, number as field, words, words_in};
use glyphcraft_kit::engine::{DocState, Session};
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::{Cx, Look, Value, Way, gap, icons, json, own, plain, size, t, way};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::kerning::pairs::PairTerm;
use glyphcraft_widgets::blocks::grouped;
use kurbo::Affine;

use super::line;
use super::number;

/// The height of a row, the room of its picture and the letters' size in it.
const HIGH: f32 = 48.0;
const SHOWN: f32 = 92.0;
const EM: f32 = 34.0;

#[derive(Clone)]
struct Pair {
    left: String,
    right: String,
    value: f64,
    /// The value that repairs it, where one can.
    fix: Option<f64>,
}

/// What a search found, and what it was asked.
#[derive(Clone)]
struct Found {
    font: u64,
    revision: u64,
    master: String,
    direction: &'static str,
    threshold: f64,
    pairs: Vec<Pair>,
}

#[derive(Default)]
pub struct Collisions {
    threshold: f64,
    found: Rc<RefCell<Option<Found>>>,
    /// What was last searched for, so that a search that failed isn't made again in every frame.
    asked: Option<(u64, String, &'static str, u64)>,
    chosen: Option<(String, String)>,
}

impl Collisions {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, direction: &'static str, typed: &str) {
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
        if direction == "vertical" {
            ui.label(egui::RichText::new(t("Vertical pairs aren't measured")).color(Look::of(ui).quiet));
            return;
        }
        let stale =
            self.found.borrow().as_ref().is_some_and(|found| found.font == doc.id && found.master == master && found.revision != doc.revision);
        let mut again = false;
        ui.horizontal(|ui| {
            let (rect, mark) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::hover());
            icons::paint(ui.painter(), rect.center(), "distribute-h", size::ICON, Look::of(ui).icon);
            mark.on_hover_text(t("Smallest Distance"));
            if let Some(threshold) = field(ui, "Smallest Distance", Some(self.threshold), true, 64.0)
                && threshold.is_finite()
            {
                self.threshold = threshold;
            }
            if stale {
                again = icon_button(ui, "refresh", "Measure Again", true) && fresh(ui);
            }
        });
        let asked = (doc.id, master.to_owned(), direction, self.threshold.to_bits());
        if again || self.asked.as_ref() != Some(&asked) {
            self.asked = Some(asked);
            self.chosen = None;
            let wanted =
                Found { font: doc.id, revision: doc.revision, master: master.to_owned(), direction, threshold: self.threshold, pairs: Vec::new() };
            let cell = Rc::clone(&self.found);
            cx.look(move |session, _, _| search(session, &cell, wanted));
        }

        let found = self.found.borrow();
        let Some(found) = found.as_ref().filter(|found| found.font == doc.id && found.master == master && found.direction == direction) else {
            return;
        };
        let term = typed.trim().to_lowercase();
        let both = cx.font().and_then(|font| PairTerm::read(font, typed.trim()));
        let is = |pair: &Pair| {
            both.as_ref().is_some_and(|both| both.is(Direction::from_name(direction).unwrap_or(Direction::Ltr), &pair.left, &pair.right))
        };
        let has = |pair: &&Pair| term.is_empty() || is(pair) || pair.left.to_lowercase().contains(&term) || pair.right.to_lowercase().contains(&term);
        let mut seen: Vec<&Pair> = found.pairs.iter().filter(has).collect();
        seen.sort_by_key(|pair| !is(pair));
        if seen.is_empty() {
            let text = if found.pairs.is_empty() { t("No pair comes closer") } else { t("No pair found") };
            ui.label(egui::RichText::new(text).color(Look::of(ui).quiet));
        }
        let editable = !stale;
        let room = (ui.available_height() - size::control() - gap::m()).max(size::row(HIGH));
        let mut clicked = None;
        let mut repair = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("collisions").auto_shrink(false).max_height(room).min_scrolled_height(size::row(HIGH)).show_rows(
            ui,
            size::row(HIGH),
            seen.len(),
            |ui, drawn| {
                for at in drawn {
                    let Some(pair) = seen.get(at) else { continue };
                    let chosen = self.chosen.as_ref().is_some_and(|chosen| chosen.0 == pair.left && chosen.1 == pair.right);
                    let (rect, response) = list_row(ui, ("collision", at), chosen, size::row(HIGH));
                    let look = Look::of(ui);
                    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, look.line));
                    let (inner, way) = (rect.shrink2(vec2(gap::s(), 0.0)), Way::of(rect));
                    let shown = inner.with_max_x(inner.left() + SHOWN.min(inner.width() * 0.4));
                    touch(ui, cx, doc, master, way.rect(shown), pair, direction);
                    let wrench =
                        Rect::from_center_size(pos2(inner.right() - size::control() / 2.0, inner.center().y), vec2(size::control(), size::control()));
                    let fix =
                        Rect::from_min_max(pos2(wrench.left() - gap::xs() - 40.0, inner.top()), pos2(wrench.left() - gap::xs(), inner.bottom()));
                    let arrow = pos2(fix.left() - 9.0, inner.center().y);
                    let value = Rect::from_min_max(pos2(shown.right(), inner.top()), pos2(arrow.x - 9.0, inner.bottom()));
                    let font = FontId::proportional(size::WORDS);
                    words_in(ui, way.rect(value), own(number(pair.value)), font.clone(), look.quiet, Align2::RIGHT_CENTER);
                    icons::paint(ui.painter(), way.pos(arrow), "becomes", 14.0, look.quiet);
                    let to = pair.fix.map_or_else(|| "—".to_owned(), number);
                    words_in(ui, way.rect(fix), own(to), font, look.text, Align2::RIGHT_CENTER);
                    ui.scope_builder(UiBuilder::new().id_salt(("repair", at)).max_rect(way.rect(wrench)), |ui| {
                        if icon_button(ui, "fix", "Repair", editable && pair.fix.is_some()) && fresh(ui) {
                            repair = Some(vec![json!([pair.left, pair.right])]);
                        }
                    });
                    if response.clicked() && fresh(ui) {
                        clicked = Some((pair.left.clone(), pair.right.clone()));
                    }
                }
            },
        );
        if let Some(pair) = clicked {
            line::show(cx, vec![pair.0.clone(), pair.1.clone()], 1);
            self.chosen = Some(pair);
        }
        let line = ui.cursor().top() + gap::xs();
        ui.painter().hline(ui.max_rect().x_range(), line, Stroke::new(1.0, Look::of(ui).line));
        ui.add_space(gap::m());
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 90.0 - longer(ui, &["Repair All".into()])).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
            let count = Way::of(rect).rect(rect.with_min_x(rect.left() + gap::s()));
            words(ui, count, own(grouped(found.pairs.len() as u64)), Look::of(ui).quiet);
            if button_if(ui, "Repair All", editable && !found.pairs.is_empty()) && fresh(ui) {
                repair = Some(found.pairs.iter().map(|pair| json!([pair.left, pair.right])).collect());
            }
        });
        if let Some(pairs) = repair {
            let params = json!({"pairs": pairs, "masters": [found.master], "direction": found.direction, "threshold": found.threshold, "fix": true});
            let next = Found {
                font: found.font,
                revision: 0,
                master: found.master.clone(),
                direction: found.direction,
                threshold: found.threshold,
                pairs: Vec::new(),
            };
            let cell = Rc::clone(&self.found);
            cx.work(move |session, _, _| {
                if let Err(e) = session.execute("kerning.auditExceptions", &params) {
                    return Some(plain(&e));
                }
                let revision = session.active().map_or(0, |doc| doc.revision);
                search(session, &cell, Found { revision, ..next })
            });
        }
    }
}

/// The two letters as the pair sets them, with what they cover of each other in red.
fn touch(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, room: Rect, pair: &Pair, direction: &str) {
    if !ui.is_rect_visible(room) {
        return;
    }
    let (first, second) = if direction == "rtl" { (&pair.right, &pair.left) } else { (&pair.left, &pair.right) };
    let width = |name: &str| {
        let glyph = doc.font.glyph(name);
        glyph.and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == master)).map_or(0.0, |layer| layer.width)
    };
    let step = width(first) + pair.value;
    let total = step + width(second);
    let units = f64::from(doc.font.units_per_em.max(1));
    let scale = (f64::from(EM) / units).min(f64::from(room.width()) / total.max(1.0)) as f32;
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let look = Look::of(ui);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    let baseline = room.center().y + EM * 0.32;
    let start = if way::from_right() { room.right() - total as f32 * scale } else { room.left() };
    let at = [pos2(start, baseline), pos2(start + step as f32 * scale, baseline)];
    let mut shapes = Vec::new();
    for (name, at) in [first, second].into_iter().zip(at) {
        cx.letters.paint(&painter, doc, name, master, at, scale, look.quiet);
        let Some(outline) = cx.letters.outline(doc, name, master) else { return };
        let place = Affine::translate((f64::from(at.x), f64::from(at.y))) * Affine::scale_non_uniform(f64::from(scale), f64::from(-scale));
        shapes.push(flatten(&outline, place));
    }
    if let [first, second] = shapes.as_slice() {
        overlap(&painter, room, first, second, look.bad);
    }
}

/// The stretches of a line at the height `y` that lie inside the contours, by the nonzero winding rule.
fn inside(contours: &[Vec<Pos2>], y: f32) -> Vec<(f32, f32)> {
    let mut crossings = Vec::new();
    for contour in contours {
        for (at, from) in contour.iter().enumerate() {
            let Some(to) = contour.get((at + 1) % contour.len()) else { continue };
            if (from.y <= y) != (to.y <= y) {
                let x = from.x + (y - from.y) / (to.y - from.y) * (to.x - from.x);
                crossings.push((x, if to.y > from.y { 1 } else { -1 }));
            }
        }
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut stretches = Vec::new();
    let (mut winding, mut start) = (0_i32, 0.0);
    for (x, turn) in crossings {
        let before = winding;
        winding = winding.saturating_add(turn);
        if before == 0 {
            start = x;
        } else if winding == 0 {
            stretches.push((start, x));
        }
    }
    stretches
}

/// Fills where both shapes are, a little wider than they cover, so that a thin spot is seen.
fn overlap(painter: &egui::Painter, room: Rect, first: &[Vec<Pos2>], second: &[Vec<Pos2>], colour: Color32) {
    const STEP: f32 = 0.5;
    let lines = (room.height() / STEP).ceil().clamp(0.0, 400.0) as usize;
    for line in 0..lines {
        let y = room.top() + (line as f32 + 0.5) * STEP;
        let (a, b) = (inside(first, y), inside(second, y));
        for (from, to) in &a {
            for (low, high) in &b {
                let (left, right) = (from.max(*low), to.min(*high));
                if right > left {
                    painter.rect_filled(Rect::from_min_max(pos2(left - 1.0, y - 1.0), pos2(right + 1.0, y + 1.0)), 0.0, colour);
                }
            }
        }
    }
}

/// Measures what `asked` says and keeps what comes too close.
fn search(session: &mut Session, found: &Rc<RefCell<Option<Found>>>, mut asked: Found) -> Option<String> {
    let params = json!({"masters": [asked.master], "direction": asked.direction, "threshold": asked.threshold});
    let answer = match session.execute("kerning.auditExceptions", &params) {
        Ok(answer) => answer,
        Err(e) => return Some(plain(&e)),
    };
    let listed = answer["pairs"].as_array().into_iter().flatten();
    asked.pairs = listed
        .filter_map(|pair| {
            Some(Pair {
                left: pair["left"].as_str()?.to_owned(),
                right: pair["right"].as_str()?.to_owned(),
                value: pair["value"].as_f64()?,
                fix: pair.get("fix").and_then(Value::as_f64),
            })
        })
        .collect();
    *found.borrow_mut() = Some(asked);
    None
}
