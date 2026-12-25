//! The pairs without use: the font keeps kerning for a letter it does not have, or for a group no letter is in. They
//! stand there by name, once for all drawings, and Delete takes them out of all.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use egui::{Key, Modifiers, Rect, Ui, pos2, vec2};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Side as Stored, obsolete_pairs};
use serde_json::{Value, json};

use super::values;
use super::{Kern, KernToolWords};
use crate::places::edit::frame::panels::PAIRS;
use crate::places::kit::panel::{self, MenuRow};
use crate::places::kit::{self, press_on};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, part};
use crate::places::{PlaceCx, Press};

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
    pub(super) fn delete_idle(&mut self, rows: &[IdlePair], cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let mut steps: Vec<Value> = Vec::new();
        for direction in Direction::ALL {
            // A name no command can spell stays for Clean Up Kerning.
            let spelled = |r: &&IdlePair| r.direction == direction && Stored::parse(&r.left).is_ok() && Stored::parse(&r.right).is_ok();
            let pairs: Vec<Value> = rows.iter().filter(spelled).map(|r| json!({ "left": r.left, "right": r.right })).collect();
            if !pairs.is_empty() {
                steps.push(
                    json!({ "command": "kerning.deletePairs", "params": { "pairs": pairs, "direction": direction.name(), "allMasters": true } }),
                );
            }
        }
        if !steps.is_empty() {
            cx.edit(values::batch(KernToolWords::english().delete.as_str(), steps));
        }
    }

    pub(super) fn idle_key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let list = self.idle_pairs(&cx.view);
        match press.key {
            Key::ArrowUp | Key::ArrowDown => {
                drop(self.list.idle.step(&list, if press.key == Key::ArrowUp { -1 } else { 1 }, press.mods.shift));
                cx.picks_in(ui.ctx(), PAIRS.id(), self.marked(cx));
            }
            // It comes only when the canvas was used last.
            Key::Delete | Key::Backspace => return false,
            Key::Escape => self.list.keys.leave(),
            Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => return false,
            _ => {
                self.list.keys.leave();
                return false;
            }
        }
        true
    }

    /// The rows. Gives the one that was pressed, the keys held with it, and whether its menu deletes.
    pub(super) fn idle_rows(&mut self, ui: &mut Ui, list: &[IdlePair], words: &KernToolWords) -> Option<(IdlePair, Modifiers, bool)> {
        let look = &Look::of(ui);
        let lead = self.list.idle.lead().filter(|_| self.list.idle.reveal).and_then(|lead| list.iter().position(|r| r == lead));
        self.list.idle.reveal = false;
        let mut pressed = None;
        kit::bare_scroll(ui);
        egui::ScrollArea::vertical().id_salt("kern pairs without use").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
            let (origin, width, high) = (ui.max_rect().min, ui.max_rect().width(), part::row());
            ui.set_height(list.len() as f32 * high);
            if let Some(i) = lead {
                let rect = Rect::from_min_size(origin + vec2(0.0, i as f32 * high), vec2(1.0, high));
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
            let first = (shown.top() / high).floor().max(0.0) as usize;
            let count = (shown.height() / high).ceil().max(0.0) as usize + 1;
            for (i, pair) in list.iter().enumerate().skip(first).take(count) {
                let rect = Rect::from_min_size(origin + vec2(0.0, i as f32 * high), vec2(width, high));
                let on = self.list.idle.has(pair);
                let name = format!("{} {}", pair.left, pair.right);
                let response = press_on(ui, rect, ui.scope_id().with(("idle", i)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, if on { look.soft } else { look.hover });
                }
                // The left side of the pair stands at the left in every language.
                let middle = rect.center().x;
                let room = (rect.width() / 2.0 - part::SIDE - part::XS).max(0.0);
                for (left, side) in [(rect.left() + part::SIDE, &pair.left), (middle + part::XS, &pair.right)] {
                    kit::lay_line(ui, pos2(left, rect.center().y), side, font(part::TEXT), look.text, room);
                }
                if response.clicked() {
                    pressed = Some((pair.clone(), ui.input(|i| i.modifiers), false));
                } else if response.secondary_clicked() && !on {
                    pressed = Some((pair.clone(), Modifiers::NONE, false));
                }
                let rows = [MenuRow::new("everywhere", words.delete_all.as_str()).key("Del")];
                if panel::context_menu(ui, &response, words.pairs.as_str(), &rows).is_some() {
                    pressed = Some((pair.clone(), Modifiers::NONE, true));
                }
            }
        });
        pressed
    }
}
