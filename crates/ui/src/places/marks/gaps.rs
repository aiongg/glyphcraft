//! What is missing: the letters without an anchor their kin have, by the anchor, and the letters with marks that the font
//! could have and that can be built.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};

use super::known::Known;
use super::ready::Unbuilt;
use super::stand::Side;
use super::{Marks, MarksWords, Mode, draw, edit, fill, for_marks, note, table};
use crate::places::kit::{self, Chip, press, say};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most anchors looked at, the ones most marks sit at first.
const MAX_ANCHORS: usize = 24;
/// Most letters shown of each.
const SHOWN: usize = 120;
/// The size of a letter, and the room of one that can be built.
const LETTER: f32 = 32.0;
const CELL: egui::Vec2 = vec2(36.0, 44.0);
/// The widest the page gets.
const PAGE: f32 = 860.0;

/// An anchor, and the letters that lack it.
struct Gap {
    spot: Arc<str>,
    /// The marks that sit there.
    marks: Vec<Arc<str>>,
    letters: Vec<Arc<str>>,
}

/// The gaps of one state of the font.
#[derive(Default)]
pub struct Gaps {
    kept: Option<(Rc<Known>, Rc<Vec<Gap>>)>,
}

impl Gaps {
    fn of(&mut self, known: &Rc<Known>) -> Rc<Vec<Gap>> {
        if let Some((seen, list)) = &self.kept
            && Rc::ptr_eq(seen, known)
        {
            return Rc::clone(list);
        }
        let list = Rc::new(gaps(known));
        self.kept = Some((Rc::clone(known), Rc::clone(&list)));
        list
    }
}

fn gaps(known: &Known) -> Vec<Gap> {
    let mut sitting: HashMap<Arc<str>, Vec<Arc<str>>> = HashMap::new();
    for mark in &known.marks {
        for place in known.places(mark) {
            if let Some(at) = place.strip_prefix('_').filter(|at| for_marks(at)) {
                sitting.entry(at.into()).or_default().push(Arc::clone(mark));
            }
        }
    }
    let mut all: Vec<(Arc<str>, Vec<Arc<str>>)> = sitting.into_iter().collect();
    all.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    all.truncate(MAX_ANCHORS);
    let gap = |(spot, marks): (Arc<str>, Vec<Arc<str>>)| {
        let letters = known.lacking(&spot, None);
        Gap { spot, marks, letters }
    };
    all.into_iter().map(gap).filter(|g| !g.letters.is_empty()).collect()
}

impl Gap {
    /// A mark to show on `letter`: one that goes on its script if there is one.
    fn mark(&self, known: &Known, letter: &str) -> Option<&Arc<str>> {
        let script = known.script(letter);
        let goes = |m: &&Arc<str>| known.bound(m).is_none_or(|s| script.as_ref() == Some(s));
        known.shown_with(self.marks.iter().filter(goes)).or_else(|| known.shown_with(self.marks.iter()))
    }
}

/// The head of a part of the page.
fn head(ui: &mut Ui, text: &str, count: usize) {
    let look = Look::of(ui);
    ui.add_space(gap::L);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    let head = say(ui, rect.left_center(), Align2::LEFT_CENTER, text, bold(size::TITLE), look.text);
    say(ui, pos2(head.right() + gap::S, rect.center().y), Align2::LEFT_CENTER, &count.to_string(), font(size::TEXT), look.quiet);
}

/// What was pressed on the page.
enum Pressed {
    Open(usize, Arc<str>),
    Give(usize),
    Build(Vec<Arc<str>>),
}

impl Marks {
    pub(super) fn gaps_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(known) = self.known(cx) else { return };
        let Some(weight) = cx.view.weight().cloned() else { return };
        if known.marks.is_empty() {
            table::no_marks(ui, cx, words);
            return;
        }
        let gaps = self.gaps.of(&known);
        let unbuilt = self.unbuilt(&known, cx);
        let whole = ui.max_rect();
        if gaps.is_empty() && unbuilt.is_empty() {
            let said = say(ui, whole.center(), Align2::CENTER_CENTER, words.nothing_missing.as_str(), font(size::TEXT), look.quiet);
            let place = Rect::from_center_size(said.left_center() - vec2(gap::M, 0.0), vec2(size::icon(), size::icon()));
            kit::icon::paint(ui.painter(), place, kit::Icon::Check, size::icon(), look.good);
            return;
        }
        let mut pressed = None;
        let side = ((whole.width() - PAGE) / 2.0).max(gap::XL);
        kit::part(ui, whole, "marks missing", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("marks missing").auto_shrink([false, false]).show(ui, |ui| {
                crate::places::shared::pan::pages(ui, cx);
                inset(ui, side, |ui| {
                    for (i, gap) in gaps.iter().enumerate() {
                        ui.push_id(("gap", i), |ui| {
                            if let Some(what) = lacking(ui, cx, i, gap, words) {
                                pressed = Some(what);
                            }
                        });
                    }
                    if let Some(names) = buildable(ui, cx, &known, &weight, &unbuilt, words) {
                        pressed = Some(Pressed::Build(names));
                    }
                    ui.add_space(gap::XL);
                });
            });
        });
        match pressed {
            Some(Pressed::Open(i, letter)) => match gaps.get(i).and_then(|g| g.mark(&known, &letter)).cloned() {
                Some(mark) => self.open_these(&[letter, mark], Side::Letter, cx),
                None => {
                    self.finish(cx);
                    cx.hold(&letter);
                    self.show(Mode::Sheet, cx);
                }
            },
            Some(Pressed::Give(i)) => {
                let Some(gap) = gaps.get(i) else { return };
                self.finish(cx);
                let label = fill(&fill(words.gave.as_str(), "place", &words.place(&gap.spot)), "count", &gap.letters.len().to_string());
                if let Some(command) = edit::give(&known, &gap.letters, &gap.spot, &label) {
                    cx.edit(command);
                }
            }
            Some(Pressed::Build(names)) => {
                let names: Vec<&str> = names.iter().map(|n| &**n).collect();
                self.build(&names, cx);
            }
            None => {}
        }
    }
}

/// The letters without an anchor, and the way to give it to all of them.
fn lacking(ui: &mut Ui, cx: &PlaceCx<'_>, index: usize, gap: &Gap, words: &MarksWords) -> Option<Pressed> {
    let count = gap.letters.len();
    head(ui, &fill(words.lack.as_str(), "place", &words.place(&gap.spot)), count);
    let list: Vec<Chip> = gap.letters.iter().take(SHOWN).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
    let picked = kit::chips(ui, "letters", &cx.view, cx.ink, &list, LETTER, |_| ());
    if count > SHOWN {
        note(ui, &fill(words.and_more.as_str(), "count", &(count - SHOWN).to_string()));
    }
    ui.add_space(gap::S);
    if kit::button(ui, &fill(words.give.as_str(), "count", &count.to_string()), false, true).clicked() {
        return Some(Pressed::Give(index));
    }
    picked.map(|letter| Pressed::Open(index, letter))
}

/// The letters with marks the font could have, in pale. Returns the names of those to build.
fn buildable(ui: &mut Ui, cx: &PlaceCx<'_>, known: &Known, weight: &Weight, all: &[Unbuilt], words: &MarksWords) -> Option<Vec<Arc<str>>> {
    if all.is_empty() {
        return None;
    }
    head(ui, words.unbuilt.as_str(), all.len());
    let mut names = None;
    let wide = ui.available_width();
    let area = Rect::from_min_max(ui.cursor().min, pos2(ui.cursor().left() + wide, f32::INFINITY));
    let layout = Layout::left_to_right(Align::Min).with_main_wrap(true);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout).id_salt("marks unbuilt"));
    child.spacing_mut().item_spacing = vec2(2.0, 2.0);
    for one in all.iter().take(SHOWN) {
        if cell(&mut child, cx, known, weight, one) {
            names = Some(vec![Arc::clone(&one.name)]);
        }
    }
    let used = child.min_rect().height();
    ui.allocate_space(vec2(wide, used + gap::S));
    if all.len() > SHOWN {
        note(ui, &fill(words.and_more.as_str(), "count", &(all.len() - SHOWN).to_string()));
    }
    if all.len() > 1 && kit::button(ui, &fill(words.build_all.as_str(), "count", &all.len().to_string()), false, true).clicked() {
        names = Some(all.iter().map(|u| Arc::clone(&u.name)).collect());
    }
    names
}

/// A letter the font could have, put together from its parts. Returns whether it was pressed.
fn cell(ui: &mut Ui, cx: &PlaceCx<'_>, known: &Known, weight: &Weight, one: &Unbuilt) -> bool {
    let look = Look::of(ui);
    let rect = ui.allocate_space(CELL).1;
    let sign = char::from_u32(one.code).map(String::from).unwrap_or_default();
    let title = format!("{sign} {}", one.name);
    let response = press(ui, rect, ui.scope_id().with(("unbuilt", one.code)), &title, true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    if let Some(puts) = known.compose(weight, &one.parts) {
        let scale = LETTER / (cx.view.em() as f32 * 1.14);
        let wide = one.parts.first().map_or(0.0, |n| cx.view.get(n).width) as f32 * scale;
        let colour = if response.hovered() { look.hold } else { look.between };
        draw(ui, cx, &puts, pos2(rect.center().x - wide / 2.0, rect.top() + CELL.y * 0.68), scale, colour);
    }
    response.on_hover_text(title).clicked()
}
