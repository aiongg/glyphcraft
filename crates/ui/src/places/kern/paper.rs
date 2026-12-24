//! The paper of Kern.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, CursorIcon, Layout, Rect, Response, Stroke, Ui, pos2, vec2};
use glyphcraft_model::metric as kinds;
use serde_json::json;

use super::reading::{Reading, joined, reads, to_left};
use super::values::{self, Pair};
use super::words;
use super::{Change, How, Kern, KernWords, Mode, fill, show, signed, value};
use crate::places::PlaceCx;
use crate::places::kit::{self, lay, press, press_on, say};
use crate::places::shared::line::{Line, Side, Stage};
use crate::places::shared::order::Kind;
use crate::places::shared::pan::{self, Scene, key};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};

/// How near the gap the pointer takes it, in points.
const REACH: f32 = 14.0;
/// The size of the line to read, in points per em.
const READING: f32 = 23.0;
/// Most letters drawn behind the pair on one side.
const BEHIND: usize = 14;
/// The room from the letters down to the words, and the least one for words.
const BELOW: f32 = 52.0;
const WORDS: f32 = 70.0;
/// A cell of the sheet, its letters, and the room of its title.
const CELL: egui::Vec2 = vec2(104.0, 86.0);
const CELL_LETTERS: f32 = 52.0;
const SHEET_HEAD: f32 = 50.0;

/// The letters on the paper, and which of them stands at the left of the held gap.
struct Set {
    line: Line,
    at: usize,
}

impl Kern {
    pub(super) fn paper(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernWords>();
        if self.mode == Mode::Groups {
            self.group_page(ui, cx, &words);
            return;
        }
        let Some(pair) = self.pair.clone() else {
            message(ui, words.no_pairs.as_str(), words.no_pairs_text.as_str());
            return;
        };
        if self.sheet && reads(&cx.view, &pair).is_some() && !self.clean {
            self.every(ui, cx, &pair, &words);
        } else {
            self.gap(ui, canvas, cx, &pair, &words);
        }
    }

    /// My text, or the pair between control letters: as many of them as fit beside it.
    fn set(&self, view: &View, pair: &Pair, text: Option<&Reading>, scale: f32, width: f32) -> Set {
        if let Some(text) = text
            && let Some(at) = text.gaps.get(self.at).or(text.gaps.last())
        {
            return Set { line: Line::of(view, &text.letters), at: *at };
        }
        let (before, after) = words::around(&view.doc, pair);
        let there = |n: &&Arc<str>| view.get(n).width > 0.0;
        let mut set = Set { line: Line::default(), at: 0 };
        for outer in 0..=2usize {
            let mut names: Vec<Arc<str>> = before.iter().skip(outer).flatten().filter(there).cloned().collect();
            let at = names.len();
            names.extend([Arc::clone(&pair.0), Arc::clone(&pair.1)]);
            names.extend(after.iter().skip(outer).rev().flatten().filter(there).cloned());
            set = Set { line: Line::of(view, &names), at };
            let middle = set.line.letters.get(at).map_or(0.0, |p| p.end());
            if middle.max(set.line.width - middle) as f32 * scale <= width / 2.0 - gap::S {
                break;
            }
        }
        set
    }

    fn gap(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, pair: &Pair, words: &KernWords) {
        let look = Look::of(ui);
        let paper = ui.max_rect();
        let (w, h) = (paper.width(), paper.height());
        let view = cx.view.clone();
        let em = view.em();
        let scale = self.size / em as f32;
        let text = (self.mode == Mode::Own).then(|| self.reading(&view));
        let set = self.set(&view, pair, text.as_deref(), scale, w);
        let line = &set.line;
        let (Some(a), Some(b)) = (line.letters.get(set.at), line.letters.get(set.at + 1)) else { return };
        let kern = b.kern;
        let left = to_left(&view, pair);
        let kerned = reads(&view, pair).is_some();
        // The gap stands in the middle, and the letter read first stands still; a text of one's own that fits stands
        // there as a whole.
        let start = if self.mode == Mode::Own && line.width as f32 * scale <= w - 60.0 {
            paper.left() + (w - line.width as f32 * scale) / 2.0
        } else {
            let still = if left { b.x } else { a.end() };
            paper.center().x - still as f32 * scale
        };
        let usual = Stage { origin: pos2(start, (paper.top() + h * 0.46).round()), scale };
        let master = view.weight().and_then(|w| w.nearest()).and_then(|id| view.doc.font.master(id).ok());
        let metric = |kind: &str, or: f64| master.map_or(or, |m| view.doc.font.metric_pos(m, kind, or));
        let (high, low) = (metric(kinds::ASCENDER, em * 0.74), metric(kinds::DESCENDER, em * -0.26));
        let own = self.mode == Mode::Own;
        let names: Vec<&Arc<str>> = line.letters.iter().map(|p| &p.name).collect();
        let scene = Scene {
            stage: usual,
            size: self.size,
            // My text stays as a whole; a pair does with the letter read first.
            mark: match (own, left) {
                (true, _) => 0.0,
                (false, true) => b.x,
                (false, false) => a.end(),
            },
            // How many control letters fit beside a pair hangs on the size.
            text: if own { key((own, names)) } else { key((own, pair)) },
            held: key((pair, own.then_some(set.at))),
            all: (0.0, line.width),
            letter: (a.x, b.end()),
            high,
            low,
        };
        let stage = self.pan.place(paper, &scene);
        // The words below stay at the bottom, whatever the view does above them.
        let below = usual.point(0.0, low).y + BELOW;
        let whole = ui.clip_rect();
        let words_show = self.pan.moved() && paper.bottom() - below >= WORDS;
        let area = if words_show { Rect::from_min_max(paper.min, pos2(paper.right(), below)) } else { paper };
        ui.set_clip_rect(whole.intersect(area));
        let top = stage.point(0.0, high).y.max(paper.top() + gap::S);
        let foot = stage.point(0.0, low).y.max(top);
        let (from, to) = (stage.x(a.end()), stage.x(b.x));

        if self.drag.is_some() || !self.pan.busy() {
            let room = Rect::from_x_y_ranges(from.min(to)..=from.max(to), top..=foot.min(area.bottom() - gap::S).max(top));
            self.grab(ui, canvas, cx, (&set, text.as_deref()), &stage, room);
        }
        let painter = ui.painter().clone();
        if !self.clean {
            painter.hline(paper.x_range(), stage.origin.y + 0.5, Stroke::new(1.0, look.hair));
            if self.share && kerned {
                self.behind(ui, cx, pair, (from, to), &stage);
            }
            if kern == 0.0 {
                painter.vline(from, top..=foot, Stroke::new(1.0, look.pale));
            } else {
                let band = Rect::from_x_y_ranges(from.min(to)..=from.max(to).max(from.min(to) + 1.5), top..=foot);
                painter.rect_filled(band, 0.0, if kern < 0.0 { look.side } else { look.wider });
            }
        }
        stage.draw(&painter, cx.ink, line, |_| look.ink);
        if !self.clean {
            if self.mode == Mode::Own {
                for (i, placed) in line.letters.iter().enumerate().filter(|(i, p)| p.kern != 0.0 && *i != set.at + 1) {
                    let before = i.checked_sub(1).and_then(|i| line.letters.get(i)).map_or(placed.x, |p| p.end());
                    let (x0, x1) = (stage.x(before.min(placed.x)), stage.x(before.max(placed.x)));
                    let bar = Rect::from_x_y_ranges(x0..=x1.max(x0 + 2.0), foot..=foot + 3.0);
                    painter.rect_filled(bar, 0.0, if placed.kern < 0.0 { look.side } else { look.wider });
                }
            }
            let latin = |n: &str| view.doc.order.entry(n).is_some_and(|e| e.kind.plain() != Kind::Letter);
            let near = self.near.gap(&a.letter, &b.letter, kern, em, left);
            let apart = if left { !joined(&view.doc, pair) } else { latin(&pair.0) && latin(&pair.1) };
            let touch = near.is_some_and(|g| g <= 0.0) && apart;
            self.label(ui, cx, pair, pos2((from + to) / 2.0, foot + 20.0), touch, words);
        }
        ui.set_clip_rect(whole);
        self.words_below(ui, cx, pair, below);
    }

    /// The letters that share the value, faint, each with the edge it kerns with where the pair has it.
    fn behind(&self, ui: &Ui, cx: &PlaceCx<'_>, pair: &Pair, (from, to): (f32, f32), stage: &Stage) {
        let look = Look::of(ui);
        let alone = self.alone(cx, pair);
        let order = &cx.view.doc.order;
        for side in [Side::Left, Side::Right] {
            if alone.has(side) {
                continue;
            }
            let plain = |n: &Arc<str>| order.entry(n).is_none_or(|e| e.base == e.name);
            for name in values::members(&cx.view, pair, side).iter().skip(1).filter(|n| plain(n)).take(BEHIND) {
                let letter = cx.view.get(name);
                let x = if side == Side::Left { from - letter.width as f32 * stage.scale } else { to };
                cx.ink.letter(ui.painter(), &letter, pos2(x, stage.origin.y), stage.scale, look.side_rest);
            }
        }
    }

    /// The value under the gap: a press on it lets one type.
    fn label(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, pair: &Pair, at: egui::Pos2, touch: bool, words: &KernWords) {
        let look = Look::of(ui);
        if reads(&cx.view, pair).is_none() {
            self.typing = None;
            say(ui, at, Align2::CENTER_CENTER, words.turns.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        let shown = value(&cx.view, pair);
        let text = signed(shown);
        let colour = if shown < 0.0 {
            look.hold
        } else if shown > 0.0 {
            look.warn
        } else {
            look.quiet
        };
        let galley = lay(ui.painter(), &text, bold(18.0), colour);
        let rect = Rect::from_center_size(at, vec2(galley.size().x + 14.0, 28.0));
        if let Some(fresh) = self.typing {
            let field = Rect::from_center_size(at, vec2(rect.width().max(84.0), 28.0));
            let typed = kit::typed(ui, field, cx.slot.with("kern value"), words.value.as_str(), &text, "", fresh);
            if fresh {
                self.typing = Some(!typed.has_focus);
            } else if !typed.has_focus {
                self.typing = None;
            }
            if let Some(text) = typed.entered {
                self.typing = None;
                self.enter(&text, cx, words);
            }
            return;
        }
        let name = format!("{} {text}", words.value.as_str());
        let response = press(ui, rect, cx.slot.with("kern number"), &name, true).on_hover_cursor(CursorIcon::Text);
        if response.hovered() {
            ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(true), egui::StrokeKind::Inside);
        }
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, colour);
        if touch {
            say(ui, pos2(rect.right() + gap::S, at.y), Align2::LEFT_CENTER, words.touch.as_str(), font(size::TEXT), look.bad);
        }
        if response.clicked() {
            self.finish(cx);
            self.typing = Some(true);
        }
    }

    /// The pointer on the letters: it takes the gap, holds another gap of my text, and opens Draw on two presses.
    fn grab(&mut self, ui: &Ui, canvas: &Response, cx: &mut PlaceCx<'_>, (set, text): (&Set, Option<&Reading>), stage: &Stage, room: Rect) {
        let words = Env::of(ui).words::<KernWords>();
        let held = self.pair.clone();
        let kerned = held.as_ref().is_some_and(|p| reads(&cx.view, p).is_some());
        let left = held.as_ref().is_some_and(|p| to_left(&cx.view, p));
        let (middle, half, foot) = (room.center().x, (room.width() / 2.0 + gap::S).max(REACH), room.bottom() + gap::S);
        let near = |p: egui::Pos2| kerned && p.y < foot && (p.x - middle).abs() <= half;
        let drags = matches!(&self.change, Some(Change { how: How::Drag, .. }));
        if drags || canvas.hover_pos().is_some_and(near) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if canvas.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
            && near(p)
        {
            self.finish(cx);
            // The change begins with nothing moved; the first unit makes it a step.
            self.drag = Some((p.x, stage.scale));
        }
        if let Some((x, scale)) = self.drag {
            if let Some(p) = canvas.interact_pointer_pos()
                && canvas.dragged()
            {
                // The second letter goes with the pointer.
                let right = f64::from((p.x - x) / scale).round();
                let delta = if left { -right } else { right };
                let was = self.change.as_ref().map_or(0.0, |c| c.delta);
                if delta != was {
                    self.move_by(delta, How::Drag, cx, &words);
                }
            }
            if canvas.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
                self.finish(cx);
            }
            return;
        }
        let Some((i, side)) = canvas.interact_pointer_pos().filter(|p| p.y < foot).and_then(|p| stage.hit(&set.line, p.x)) else {
            return;
        };
        if canvas.double_clicked() {
            self.finish(cx);
            if let Some(letter) = set.line.letters.get(i) {
                cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*letter.name }));
            }
        } else if canvas.clicked()
            && let Some(text) = text
        {
            self.finish(cx);
            let gap = if side == Side::Left { i.saturating_sub(1) } else { i };
            let gap = gap.min(set.line.letters.len().saturating_sub(2));
            self.at = text.gaps.iter().position(|g| *g == gap).unwrap_or(self.at);
        }
    }

    /// One word large with the pair marked, then a line to read.
    fn words_below(&mut self, ui: &Ui, cx: &PlaceCx<'_>, pair: &Pair, from: f32) {
        let look = Look::of(ui);
        let paper = ui.max_rect();
        let room = paper.bottom() - from;
        if room < WORDS {
            return;
        }
        let em = cx.view.em() as f32;
        let list = self.words.with(cx, pair);
        let mut y = from;
        let word = list.first().filter(|_| self.mode == Mode::Pairs);
        if let Some(word) = word {
            let line = Line::of(&cx.view, &word.letters);
            let big = (room * 0.46).clamp(40.0, 120.0);
            let scale = (big / em).min((paper.width() - 2.0 * gap::XL).max(40.0) / line.width.max(1.0) as f32);
            y = from + big * 0.84;
            let stage = Stage { origin: pos2(paper.center().x - line.width as f32 * scale / 2.0, y), scale };
            stage.draw(ui.painter(), cx.ink, &line, |_| look.ink);
            if !self.clean
                && let (Some(a), Some(b)) = (line.letters.get(word.at), line.letters.get(word.at + 1))
            {
                ui.painter().hline(stage.x(a.x)..=stage.x(b.end()), y + big * 0.22, Stroke::new(2.0, look.hold));
            }
        }
        if paper.bottom() - y > 54.0 && to_left(&cx.view, pair) {
            let first = list.iter().skip(usize::from(word.is_some())).filter(|w| w.letters.len() > 2).map(|w| w.letters.clone());
            let text = self.words.turned_text(cx);
            reading(ui, cx, first.chain(text), y + (paper.bottom() - y) * 0.68, true);
        } else if paper.bottom() - y > 54.0 {
            let doc = &cx.view.doc;
            let first = list.iter().skip(usize::from(word.is_some())).map(|w| w.letters.clone());
            let text = self.words.lists.text(cx);
            let rest = text.iter().map(|w| doc.letters(w));
            reading(ui, cx, first.chain(rest), y + (paper.bottom() - y) * 0.68, false);
        }
    }

    /// Every pair of both groups, the closest first.
    fn every(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, pair: &Pair, words: &KernWords) {
        let look = Look::of(ui);
        let list = self.kin(cx, pair);
        let paper = ui.max_rect();
        let head = pos2(paper.left() + gap::XL, paper.top() + SHEET_HEAD / 2.0);
        let title = fill(words.sheet_title.as_str(), "count", &list.len().to_string());
        let title = say(ui, head, Align2::LEFT_CENTER, &title, bold(size::TEXT), look.text);
        let text = pos2(title.right() + gap::M, head.y);
        kit::lay_line(ui, text, words.sheet_text.as_str(), font(size::SMALL), look.quiet, paper.right() - text.x - gap::M);
        let body = Rect::from_min_max(pos2(paper.left(), paper.top() + SHEET_HEAD), paper.max);
        let columns = (((paper.width() - 2.0 * gap::L) / CELL.x).floor() as usize).max(1);
        let side = (paper.width() - columns as f32 * CELL.x) / 2.0;
        let scale = CELL_LETTERS / cx.view.em() as f32;
        let mut picked = None;
        kit::part(ui, body, "kern sheet", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("kern sheet").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
                pan::pages(ui, cx);
                let origin = ui.max_rect().min;
                ui.set_height(list.len().div_ceil(columns) as f32 * CELL.y + gap::L);
                let first = (shown.top() / CELL.y).floor().max(0.0) as usize * columns;
                let count = ((shown.height() / CELL.y).ceil().max(0.0) as usize + 1) * columns;
                for (i, kin) in list.iter().enumerate().skip(first).take(count) {
                    let at = vec2(side + (i % columns) as f32 * CELL.x, (i / columns) as f32 * CELL.y);
                    let rect = Rect::from_min_size(origin + at, CELL).shrink2(vec2(3.0, 2.0));
                    let on = kin.pair == *pair;
                    let name = format!("{} {}", show(&cx.view, &kin.pair), signed(kin.value.round()));
                    let response = press_on(ui, rect, ui.scope_id().with(("kin", i)), &name, true, on);
                    if on || response.hovered() {
                        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                    }
                    let line = Line::of(&cx.view, &[&kin.pair.0, &kin.pair.1]);
                    let x = rect.center().x - line.width as f32 * scale / 2.0;
                    let ink = if kin.touch { look.bad } else { look.ink };
                    Stage { origin: pos2(x, rect.top() + 48.0), scale }.draw(ui.painter(), cx.ink, &line, |_| ink);
                    if kin.own {
                        let foot = pos2(rect.center().x, rect.bottom() - gap::S);
                        say(ui, foot, Align2::CENTER_CENTER, &signed(kin.value.round()), font(size::CAPTION), look.quiet);
                    }
                    if response.clicked() {
                        picked = Some(kin.pair.clone());
                    }
                }
            });
        });
        if let Some(pair) = picked {
            self.mode = Mode::Pairs;
            self.hold(pair, cx);
            self.sheet = false;
        }
    }
}

/// A line of words to read, in the middle; with `left` the first word stands at the right.
fn reading(ui: &Ui, cx: &PlaceCx<'_>, words: impl Iterator<Item = Vec<Arc<str>>>, y: f32, left: bool) {
    let look = Look::of(ui);
    let paper = ui.max_rect();
    let scale = READING / cx.view.em() as f32;
    let space = READING * 0.3;
    let (mut x, mut fit) = (0.0, Vec::new());
    for word in words {
        let line = Line::of(&cx.view, &word);
        let wide = line.width as f32 * scale;
        if x + wide > paper.width() - 80.0 {
            break;
        }
        fit.push((line, x));
        x += wide + space;
    }
    let start = paper.left() + (paper.width() - x + space) / 2.0;
    for (line, at) in &fit {
        let at = if left { x - space - at - line.width as f32 * scale } else { *at };
        Stage { origin: pos2(start + at, y), scale }.draw(ui.painter(), cx.ink, line, |_| look.ink);
    }
}

/// Two lines in the middle of the paper; returns where they end.
pub(super) fn message(ui: &Ui, title: &str, text: &str) -> egui::Pos2 {
    let look = Look::of(ui);
    let at = ui.max_rect().center() - vec2(0.0, 40.0);
    say(ui, at, Align2::CENTER_CENTER, title, bold(size::TITLE), look.text);
    let below = at + vec2(0.0, 24.0);
    say(ui, below, Align2::CENTER_CENTER, text, font(size::TEXT), look.quiet);
    below
}
