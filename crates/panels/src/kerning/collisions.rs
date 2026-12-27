//! The pairs whose letters come closer than a distance. Measuring them takes long on a large font, so it is done when a
//! person asks, and the list says when the font has changed since.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align2, FontId, ScrollArea, Ui, vec2};
use glyphcraft_kit::controls::{button, button_if, caption, fresh, list_row, number, words, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Value, gap, json, plain, size};
use glyphcraft_widgets::fields::trimmed;

use super::line::InLine;
use super::{PICTURE, ROW, VALUE, picture};

struct Pair {
    left: String,
    right: String,
    value: f64,
    distance: f64,
}

/// What a search found, and what it was asked.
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
    chosen: Option<usize>,
    line: InLine,
}

impl Collisions {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, direction: &'static str) {
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
        if direction == "vertical" {
            ui.label(egui::RichText::new("Vertical pairs aren't measured").color(Look::of(ui).quiet));
            return;
        }
        caption(ui, "Smallest Distance");
        let mut find = false;
        ui.horizontal(|ui| {
            let width = (ui.available_width() / 2.0).max(size::CONTROL);
            if let Some(threshold) = number(ui, "Smallest Distance", Some(self.threshold), true, width)
                && threshold.is_finite()
            {
                self.threshold = threshold;
            }
            find = button(ui, "Find");
        });
        if find && fresh(ui) {
            self.chosen = None;
            let asked =
                Found { font: doc.id, revision: doc.revision, master: master.to_owned(), direction, threshold: self.threshold, pairs: Vec::new() };
            let cell = Rc::clone(&self.found);
            cx.work(move |session, _, _| search(session, &cell, asked));
        }

        let found = self.found.borrow();
        let Some(found) = found.as_ref().filter(|found| found.font == doc.id && found.master == master && found.direction == direction) else {
            ui.label(egui::RichText::new("Measures pairs of kerning groups").color(Look::of(ui).quiet));
            return;
        };
        let stale = found.revision != doc.revision;
        if stale {
            ui.label(egui::RichText::new("The font changed since the search").color(Look::of(ui).warn));
        }
        if found.pairs.is_empty() {
            ui.label(egui::RichText::new("No pair comes closer").color(Look::of(ui).quiet));
            return;
        }
        let foot = size::CONTROL + gap::S;
        let room = (ui.available_height() - foot).max(ROW);
        let mut clicked = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("collisions").auto_shrink(false).max_height(room).min_scrolled_height(ROW).show_rows(
            ui,
            ROW,
            found.pairs.len(),
            |ui, seen| {
                for at in seen {
                    let Some(pair) = found.pairs.get(at) else { continue };
                    let (rect, response) = list_row(ui, ("collision", at), self.chosen == Some(at), ROW);
                    let look = Look::of(ui);
                    let shown = rect.with_max_x(rect.left() + PICTURE);
                    let distance = rect.with_min_x(rect.right() - VALUE);
                    let names = rect.with_min_x(shown.right() + gap::S).with_max_x(distance.left() - gap::S);
                    let glyphs = [Some(pair.left.as_str()), Some(pair.right.as_str())];
                    picture(ui, cx, doc, master, shown, glyphs, pair.value, direction);
                    words(ui, names, &format!("{}  {}", pair.left, pair.right), look.text);
                    words_in(ui, distance, &trimmed(pair.distance, 1), FontId::proportional(size::WORDS), look.warn, Align2::RIGHT_CENTER);
                    if response.clicked() && fresh(ui) {
                        clicked = Some(at);
                    }
                }
            },
        );
        if let Some(at) = clicked
            && let Some(pair) = found.pairs.get(at)
        {
            self.chosen = Some(at);
            self.line.show(cx, vec![pair.left.clone(), pair.right.clone()], 1);
        }
        ui.add_space(gap::S);
        let chosen = self.chosen.and_then(|at| found.pairs.get(at));
        ui.horizontal(|ui| {
            let count = if found.pairs.len() == 1 { "1 pair".to_owned() } else { format!("{} pairs", found.pairs.len()) };
            let label = if chosen.is_some() { "Repair" } else { "Repair All" };
            let width = (ui.available_width() - 90.0).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, size::CONTROL), egui::Sense::hover());
            words(ui, rect.with_min_x(rect.left() + gap::S), &count, Look::of(ui).quiet);
            if button_if(ui, label, !stale) && fresh(ui) {
                let pairs: Vec<Value> = match chosen {
                    Some(pair) => vec![json!([pair.left, pair.right])],
                    None => found.pairs.iter().map(|pair| json!([pair.left, pair.right])).collect(),
                };
                let params =
                    json!({"pairs": pairs, "masters": [found.master], "direction": found.direction, "threshold": found.threshold, "fix": true});
                let again = Found {
                    font: found.font,
                    revision: 0,
                    master: found.master.clone(),
                    direction: found.direction,
                    threshold: found.threshold,
                    pairs: Vec::new(),
                };
                let cell = Rc::clone(&self.found);
                self.chosen = None;
                cx.work(move |session, _, _| {
                    if let Err(e) = session.execute("kerning.auditExceptions", &params) {
                        return Some(plain(&e));
                    }
                    let revision = session.active().map_or(0, |doc| doc.revision);
                    search(session, &cell, Found { revision, ..again })
                });
            }
        });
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
                distance: pair["distance"].as_f64()?,
            })
        })
        .collect();
    *found.borrow_mut() = Some(asked);
    None
}
