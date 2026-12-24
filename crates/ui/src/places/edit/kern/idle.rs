//! The pairs without use: the font keeps kerning for a letter it does not have, or for a group no letter is in. They
//! stand there by name, once for all drawings, and Delete takes them out of all.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Key, Rect, Ui, pos2, vec2};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Side as Stored, obsolete_pairs};
use serde_json::{Value, json};

use super::{Kern, KernToolWords};
use crate::places::kern::values;
use crate::places::kit::{self, press_on, say};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, Press};

/// The height of a row.
const ROW: f32 = 28.0;

/// A pair as commands spell it, the side read first first.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IdlePair {
    pub direction: Direction,
    pub left: String,
    pub right: String,
}

/// The pairs without use, and the kerning they were found in.
pub type Found = (Arc<KernIndex>, Rc<Vec<IdlePair>>);

/// Every pair without use in the drawings that keep kerning of their own.
fn find(view: &View) -> Vec<IdlePair> {
    let mut all: BTreeSet<IdlePair> = BTreeSet::new();
    for master in values::own_masters(view) {
        for direction in Direction::ALL {
            let gone = obsolete_pairs(&view.doc.font, direction, &master).into_iter();
            all.extend(gone.map(|r| IdlePair { direction, left: r.pair.first.command(), right: r.pair.second.command() }));
        }
    }
    all.into_iter().collect()
}

impl Kern {
    /// The pairs without use, found again only when kerning, groups or letters changed.
    pub(super) fn idle_pairs(&mut self, view: &View) -> Rc<Vec<IdlePair>> {
        let Some(index) = &view.doc.kerning else { return Rc::default() };
        if let Some((of, found)) = &self.list.idle_found
            && Arc::ptr_eq(of, index)
        {
            return Rc::clone(found);
        }
        let found = Rc::new(find(view));
        self.list.idle_found = Some((Arc::clone(index), Rc::clone(&found)));
        found
    }

    /// Deletes `rows` in every drawing.
    pub(super) fn delete_idle(&mut self, rows: &[IdlePair], cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let mut steps: Vec<Value> = Vec::new();
        for direction in Direction::ALL {
            // A name no command can spell stays for Clean up.
            let spelled = |r: &&IdlePair| r.direction == direction && Stored::parse(&r.left).is_ok() && Stored::parse(&r.right).is_ok();
            let pairs: Vec<Value> = rows.iter().filter(spelled).map(|r| json!({ "left": r.left, "right": r.right })).collect();
            if !pairs.is_empty() {
                steps.push(
                    json!({ "command": "kerning.deletePairs", "params": { "pairs": pairs, "direction": direction.name(), "allMasters": true } }),
                );
            }
        }
        if !steps.is_empty() {
            cx.edit(values::batch(words.delete.as_str(), steps));
        }
    }

    pub(super) fn idle_key(&mut self, press: Press, cx: &mut PlaceCx<'_>, words: &KernToolWords) -> bool {
        let list = self.idle_pairs(&cx.view);
        match press.key {
            Key::ArrowUp => drop(self.list.idle.step(&list, -1, press.mods.shift)),
            Key::ArrowDown => drop(self.list.idle.step(&list, 1, press.mods.shift)),
            Key::Delete | Key::Backspace => {
                if !press.repeat {
                    let rows = self.list.idle.rows(&list);
                    self.delete_idle(&rows, cx, words);
                }
            }
            Key::Escape => self.list.keys.leave(),
            Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => return false,
            _ => {
                self.list.keys.leave();
                return false;
            }
        }
        true
    }

    /// The rows; the one that was pressed, and whether with the second button.
    pub(super) fn idle_rows(&mut self, ui: &mut Ui, list: &[IdlePair]) -> Option<(IdlePair, bool)> {
        let look = Look::of(ui);
        let lead = self.list.idle.lead().filter(|_| self.list.idle.reveal).and_then(|lead| list.iter().position(|r| r == lead));
        self.list.idle.reveal = false;
        let mut pressed = None;
        egui::ScrollArea::vertical().id_salt("kern pairs without use").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
            let origin = ui.max_rect().min;
            let width = ui.max_rect().width();
            ui.set_height(list.len() as f32 * ROW + 2.0 * gap::S);
            if let Some(i) = lead {
                let rect = Rect::from_min_size(origin + vec2(0.0, gap::S + i as f32 * ROW), vec2(1.0, ROW));
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
            let first = ((shown.top() - gap::S) / ROW).floor().max(0.0) as usize;
            let count = (shown.height() / ROW).ceil().max(0.0) as usize + 1;
            for (i, pair) in list.iter().enumerate().skip(first).take(count) {
                let rect = Rect::from_min_size(origin + vec2(gap::XS, gap::S + i as f32 * ROW), vec2(width - 2.0 * gap::XS, ROW));
                let on = self.list.idle.has(pair);
                let name = format!("{} {}", pair.left, pair.right);
                let response = press_on(ui, rect, ui.scope_id().with(("idle", i)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                }
                let middle = rect.center().x;
                let room = (rect.width() / 2.0 - gap::M).max(0.0);
                kit::text::lay_line(ui, pos2(rect.left() + gap::S, rect.center().y), &pair.left, font(size::TEXT), look.text, room);
                kit::text::lay_line(ui, pos2(middle + gap::XS, rect.center().y), &pair.right, font(size::TEXT), look.text, room);
                if response.clicked() {
                    pressed = Some((pair.clone(), false));
                } else if response.secondary_clicked() {
                    pressed = Some((pair.clone(), true));
                }
            }
        });
        pressed
    }

    /// How many there are.
    pub(super) fn idle_count(ui: &Ui, row: Rect, count: usize) {
        let _ = say(ui, pos2(row.left() + gap::M, row.center().y), Align2::LEFT_CENTER, &count.to_string(), font(size::SMALL), Look::of(ui).quiet);
    }
}
