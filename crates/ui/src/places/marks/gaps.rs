//! What is missing: the letters without an anchor their kin have, by the anchor, and the letters with marks that the font
//! could have and that can be built.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::text_preview_lines::LineText;

use super::badge::{self, SIGN};
use super::grid::{Joint, Sign, text};
use super::known::{Known, partner_named};
use super::ready::{Unbuilt, old_form};
use super::shaped::{Shape, Shapes, State};
use super::stand::Side;
use super::{Marks, MarksWords, Mode, draw, edit, fill, for_marks};
use crate::places::kit::{self, Chip, press, say};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most anchors looked at, the ones most marks sit at first.
const MAX_ANCHORS: usize = 24;
/// Most letters shown of each until one asks for the others.
const SHOWN: usize = 120;
/// Most letters set with a mark in one pass.
const AT_ONCE: usize = 1_000;
/// The size of a letter, and the room of one that can be built.
const LETTER: f32 = 32.0;
const CELL: egui::Vec2 = vec2(36.0, 44.0);
/// The widest the page gets.
const PAGE: f32 = 860.0;
/// What the letters that can be built are called among the opened lists; no anchor has this name.
const UNBUILT: &str = "";

/// A letter without the anchor, and a mark that needs it there; `None` when the font has only accents that stand alone.
#[derive(Clone)]
struct Lack {
    letter: Arc<str>,
    mark: Option<Arc<str>>,
}

/// An anchor, and the letters that lack it.
struct Gap {
    spot: Arc<str>,
    letters: Vec<Lack>,
}

impl Gap {
    fn names(&self) -> Vec<Arc<str>> {
        self.letters.iter().map(|l| Arc::clone(&l.letter)).collect()
    }
}

/// The gaps of one state of the font.
#[derive(Default)]
pub struct Gaps {
    kept: Option<(u64, Rc<Known>, Rc<Vec<Gap>>)>,
    work: Option<Work>,
    /// The anchors whose letters all show.
    open: HashSet<Arc<str>>,
}

impl Gaps {
    /// A font is being built for them; the next pass comes by itself.
    fn waits(&self) -> bool {
        self.work.as_ref().is_some_and(|w| !w.shapes.waiting().is_empty())
    }

    /// The gaps, and whether they are those of the font as it is. While they are looked for the last ones stay.
    fn of(&mut self, known: &Rc<Known>, cx: &mut PlaceCx<'_>) -> (Rc<Vec<Gap>>, bool) {
        let doc = cx.view.doc.id;
        if let Some((_, seen, list)) = &self.kept
            && Rc::ptr_eq(seen, known)
        {
            return (Rc::clone(list), true);
        }
        let mut work = self.work.take().filter(|w| Rc::ptr_eq(&w.known, known)).unwrap_or_else(|| Work::new(known));
        if work.go(cx) {
            let list = Rc::new(work.done());
            self.kept = Some((doc, Rc::clone(known), Rc::clone(&list)));
            return (list, true);
        }
        self.work = Some(work);
        let last = self.kept.as_ref().filter(|(of, _, _)| *of == doc).map(|(_, _, list)| Rc::clone(list));
        (last.unwrap_or_default(), false)
    }
}

/// Looks for the gaps. The names of the anchors say which letters may lack one; whether a mark finds no place there is
/// asked of the font, as the sheet does: it may take a letter apart, or show another form of it.
struct Work {
    known: Rc<Known>,
    /// By the names.
    gaps: Vec<Gap>,
    /// As the font shows them, for each of `gaps`.
    found: Vec<Vec<Lack>>,
    /// The next letter to look at.
    at: (usize, usize),
    /// The glyphs that joined letters show as; `None` until they are shaped.
    joined: Option<HashSet<Arc<str>>>,
    shapes: Shapes,
}

impl Work {
    fn new(known: &Rc<Known>) -> Work {
        let gaps = by_names(known);
        let found = gaps.iter().map(|_| Vec::new()).collect();
        Work { known: Rc::clone(known), gaps, found, at: (0, 0), joined: None, shapes: Shapes::default() }
    }

    /// Goes on for one pass. `true` when all letters were looked at.
    fn go(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let known = Rc::clone(&self.known);
        if self.joined.is_none() {
            let lines = joined(&known);
            self.shapes.ask(lines.iter().cloned(), &known, cx);
            if !self.shapes.waiting().is_empty() {
                return false;
            }
            let shapes: Vec<Rc<Shape>> = lines.iter().filter_map(|l| self.shapes.get(l)).collect();
            self.joined = Some(shapes.iter().flat_map(|s| s.names()).cloned().collect());
        }
        let code = |name: &str| known.order.entry(name).and_then(|e| e.code);
        let sign = |name: &Arc<str>| Sign { code: code(name), glyph: Some(Arc::clone(name)) };
        let mut at = self.at;
        let mut some: Vec<(usize, Lack, Option<LineText>)> = Vec::new();
        while some.len() < AT_ONCE {
            let Some(gap) = self.gaps.get(at.0) else { break };
            let Some(one) = gap.letters.get(at.1) else {
                at = (at.0 + 1, 0);
                continue;
            };
            at.1 += 1;
            // A form under the code of an old encoding counts where the font sets it; nobody types it.
            if code(&one.letter).is_some_and(old_form) && !self.joined.as_ref().is_some_and(|j| j.contains(&one.letter)) {
                continue;
            }
            let line = one.mark.as_ref().map(|mark| text(&[sign(&one.letter), sign(mark)], Joint::Alone));
            some.push((at.0, one.clone(), line));
        }
        self.shapes.ask(some.iter().filter_map(|(_, _, line)| line.clone()), &known, cx);
        if !self.shapes.waiting().is_empty() {
            return false;
        }
        let done = some.len() < AT_ONCE;
        for (gap, one, line) in some {
            let shape = line.and_then(|line| self.shapes.get(&line));
            let letter = match (&shape, &one.mark) {
                (Some(shape), Some(mark)) => lacking_in(&known, shape, &one.letter, mark),
                _ => Some(Arc::clone(&one.letter)),
            };
            if let (Some(letter), Some(found)) = (letter, self.found.get_mut(gap)) {
                found.push(Lack { letter, mark: one.mark });
            }
        }
        self.at = at;
        done
    }

    fn done(self) -> Vec<Gap> {
        let place = |l: &Lack| self.known.order.at.get(&l.letter).copied();
        let mut out = Vec::new();
        for (gap, mut letters) in self.gaps.into_iter().zip(self.found) {
            // Several letters may show as one glyph.
            let mut seen: HashSet<Arc<str>> = HashSet::new();
            letters.retain(|l| seen.insert(Arc::clone(&l.letter)));
            letters.sort_by_key(place);
            if !letters.is_empty() {
                out.push(Gap { spot: gap.spot, letters });
            }
        }
        out
    }
}

/// The glyph that lacks a place for `mark` where `letter` is set with it as `shape`; `None` when the mark has one.
fn lacking_in(known: &Known, shape: &Shape, letter: &Arc<str>, mark: &Arc<str>) -> Option<Arc<str>> {
    if shape.state == State::Unwritten {
        return None;
    }
    match shape.wearer(known, mark) {
        // Worn by the letter itself: another of its drawings lacks the place. Else the font shows the letter as
        // something that has it.
        Some(Some(wearer)) => (wearer == letter).then(|| Arc::clone(letter)),
        // A form of the mark sits there: the font lacks a rule, not a place.
        Some(None) if known.form_for(letter, mark).is_some() => None,
        // The place goes to the glyph that shows, which may be the letter without its dots.
        Some(None) => shape.letter(known).filter(|shown| *shown == letter || known.lack(shown, mark).is_some()).cloned(),
        // Letter and mark are one drawing, which says nothing of the other marks.
        None => Some(Arc::clone(letter)),
    }
}

/// The letters of the scripts whose forms have codes of their own, set as they stand in words; nothing for a font without
/// such codes.
fn joined(known: &Known) -> Vec<LineText> {
    let entries = &known.order.entries;
    if !entries.iter().any(|e| e.code.is_some_and(old_form)) {
        return Vec::new();
    }
    let sign =
        |code: u32| known.order.entries.iter().find(|e| e.code == Some(code)).map(|e| Sign { code: Some(code), glyph: Some(Arc::clone(&e.name)) });
    let letters = entries.iter().filter(|e| e.code.is_some_and(|c| matches!(c, 0x600..=0x8FF)) && known.letter(e));
    let mut signs: Vec<Vec<Sign>> = letters.map(|e| vec![Sign { code: e.code, glyph: Some(Arc::clone(&e.name)) }]).collect();
    // Lam with each alef is a ligature that every font has.
    if let Some(lam) = sign(0x644) {
        signs.extend([0x627, 0x622, 0x623, 0x625, 0x671].into_iter().filter_map(sign).map(|alef| vec![lam.clone(), alef]));
    }
    let joints = [Joint::Alone, Joint::Start, Joint::Middle, Joint::End];
    signs.iter().flat_map(|s| joints.iter().map(move |joint| text(s, *joint))).collect()
}

/// The letters that may lack an anchor, by the names of the anchors alone, each with the first mark that has no other
/// place on it.
fn by_names(known: &Known) -> Vec<Gap> {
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
        let ranked: Vec<(&Arc<str>, HashSet<Arc<str>>)> = known.ranked(&marks).into_iter().map(|m| (m, known.places(m))).collect();
        let lack = |letter: Arc<str>| {
            if ranked.is_empty() {
                return Some(Lack { letter, mark: None });
            }
            let (script, has) = (known.script(&letter), known.places(&letter));
            let mut goes = ranked.iter().filter(|(m, _)| known.bound(m).is_none_or(|s| script.as_ref() == Some(s)));
            // Some of its drawings have the anchor: any mark tells.
            let part = has.contains(&spot);
            let (mark, _) = goes.find(|(_, own)| part || !has.iter().any(|at| partner_named(own, at)))?;
            Some(Lack { letter, mark: Some((*mark).clone()) })
        };
        let letters = known.lacking(&spot, None).into_iter().filter_map(lack).collect();
        Gap { spot, letters }
    };
    all.into_iter().map(gap).filter(|g| !g.letters.is_empty()).collect()
}

/// The head of a part of the page, with a mark beside a name that says nothing.
/// A title of the page with its count and, for an anchor, a mark that sits there. Returns where the words stand.
fn head(ui: &mut Ui, cx: &PlaceCx<'_>, text: &str, mark: Option<&Arc<str>>, count: usize) -> Rect {
    let look = Look::of(ui);
    ui.add_space(gap::L);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    let head = say(ui, rect.left_center(), Align2::LEFT_CENTER, text, bold(size::TITLE), look.text);
    let mut right = head.right();
    if let Some(mark) = mark {
        badge::sign(ui, cx, Rect::from_min_size(pos2(right + gap::XS, rect.top()), vec2(SIGN, rect.height())), mark);
        right += gap::XS + SIGN;
    }
    say(ui, pos2(right + gap::S, rect.center().y), Align2::LEFT_CENTER, &count.to_string(), font(size::TEXT), look.quiet);
    head
}

/// What was pressed on the page.
enum Pressed {
    Open(usize, Arc<str>),
    Give(usize),
    Build(Vec<Arc<str>>),
    /// All letters of the list show.
    All(Arc<str>),
}

/// The letters there is no room for: a press shows them.
fn others(ui: &mut Ui, count: usize, words: &MarksWords) -> bool {
    ui.add_space(gap::S);
    kit::button(ui, &fill(words.and_more.as_str(), "count", &count.to_string()), false, true).clicked()
}

impl Marks {
    pub(super) fn gaps_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(known) = self.known(cx) else { return };
        let Some(weight) = cx.view.weight().cloned() else { return };
        if known.marks.is_empty() {
            self.no_marks(ui, cx, &known, words);
            return;
        }
        let (gaps, whole_list) = self.gaps.of(&known, cx);
        if !whole_list && !self.gaps.waits() {
            ui.ctx().request_repaint();
        }
        let unbuilt = self.unbuilt(&known, cx);
        let whole = ui.max_rect();
        if gaps.is_empty() && unbuilt.is_empty() && whole_list {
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
                            if let Some(what) = lacking(ui, cx, &known, i, gap, self.gaps.open.contains(&gap.spot), words) {
                                pressed = Some(what);
                            }
                        });
                    }
                    if let Some(what) = buildable(ui, cx, &known, &weight, &unbuilt, self.gaps.open.contains(UNBUILT), words) {
                        pressed = Some(what);
                    }
                    ui.add_space(gap::XL);
                });
            });
        });
        match pressed {
            Some(Pressed::Open(i, letter)) => match gaps.get(i).and_then(|g| g.letters.iter().find(|l| l.letter == letter)?.mark.clone()) {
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
                let label = match gap.letters.len() {
                    1 => fill(words.gave_one.as_str(), "place", &words.place(&gap.spot)),
                    n => fill(&fill(words.gave.as_str(), "place", &words.place(&gap.spot)), "count", &n.to_string()),
                };
                if let Some(command) = edit::give(&known, &gap.names(), &gap.spot, &label) {
                    cx.edit(command);
                }
            }
            Some(Pressed::Build(names)) => {
                let names: Vec<&str> = names.iter().map(|n| &**n).collect();
                self.build(&names, cx);
            }
            Some(Pressed::All(of)) => {
                self.gaps.open.insert(of);
            }
            None => {}
        }
    }
}

/// The letters without an anchor, and the way to give it to all of them.
fn lacking(ui: &mut Ui, cx: &PlaceCx<'_>, known: &Known, index: usize, gap: &Gap, open: bool, words: &MarksWords) -> Option<Pressed> {
    let count = gap.letters.len();
    let shown = if open { count } else { count.min(SHOWN) };
    let named = head(ui, cx, &fill(words.lack.as_str(), "place", &words.place(&gap.spot)), words.sign(known, &gap.spot), count);
    kit::tip(ui, &*gap.spot, named, words.anchor_tip.as_str());
    let list: Vec<Chip> = gap.letters.iter().take(shown).map(|l| Chip { name: Arc::clone(&l.letter), ..Chip::default() }).collect();
    let picked = kit::chips(ui, "letters", &cx.view, cx.ink, &list, LETTER, |_| ());
    if count > shown && others(ui, count - shown, words) {
        return Some(Pressed::All(Arc::clone(&gap.spot)));
    }
    ui.add_space(gap::S);
    if kit::button(ui, &fill(words.give.as_str(), "count", &count.to_string()), false, true).clicked() {
        return Some(Pressed::Give(index));
    }
    picked.map(|letter| Pressed::Open(index, letter))
}

/// The letters with marks the font could have, in pale.
fn buildable(ui: &mut Ui, cx: &PlaceCx<'_>, known: &Known, weight: &Weight, all: &[Unbuilt], open: bool, words: &MarksWords) -> Option<Pressed> {
    if all.is_empty() {
        return None;
    }
    head(ui, cx, words.unbuilt.as_str(), None, all.len());
    let mut names = None;
    let wide = ui.available_width();
    let area = Rect::from_min_max(ui.cursor().min, pos2(ui.cursor().left() + wide, f32::INFINITY));
    let layout = Layout::left_to_right(Align::Min).with_main_wrap(true);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout).id_salt("marks unbuilt"));
    child.spacing_mut().item_spacing = vec2(2.0, 2.0);
    let shown = if open { all.len() } else { all.len().min(SHOWN) };
    for one in all.iter().take(shown) {
        if cell(&mut child, cx, known, weight, one) {
            names = Some(vec![Arc::clone(&one.name)]);
        }
    }
    let used = child.min_rect().height();
    ui.allocate_space(vec2(wide, used + gap::S));
    if all.len() > shown && ui.push_id("unbuilt", |ui| others(ui, all.len() - shown, words)).inner {
        return Some(Pressed::All(UNBUILT.into()));
    }
    if all.len() > 1 && kit::button(ui, &fill(words.build_all.as_str(), "count", &all.len().to_string()), false, true).clicked() {
        names = Some(all.iter().map(|u| Arc::clone(&u.name)).collect());
    }
    names.map(Pressed::Build)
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
    if let Some(puts) = known.assemble(weight, &one.parts) {
        let scale = LETTER / (cx.view.em() as f32 * 1.14);
        let wide = one.parts.first().map_or(0.0, |n| cx.view.get(n).width) as f32 * scale;
        let colour = if response.hovered() { look.hold } else { look.between };
        draw(ui, cx, &puts, pos2(rect.center().x - wide / 2.0, rect.top() + CELL.y * 0.68), scale, colour);
    }
    response.on_hover_text(title).clicked()
}
