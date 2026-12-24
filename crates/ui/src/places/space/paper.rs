//! The paper of Space.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Rect, Response, Stroke, Ui, pos2, vec2};
use glyphcraft_model::metric as kinds;
use serde_json::json;

use super::{How, Space, SpaceWords, Text, Typing, side_of};
use crate::places::PlaceCx;
use crate::places::kit::{self, lay, number, press, say};
use crate::places::shared::line::{Line, Side, Stage};
use crate::places::shared::pan::{Scene, key};
use crate::places::shared::scripts::beside;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, size};

/// How near a side the pointer takes it, in points.
const REACH: f32 = 12.0;
/// The size of the line to read, in points per em.
const READING: f32 = 23.0;
/// Letters narrower than this on the paper have no numbers under them.
const NUMBERS_FROM: f32 = 62.0;
/// The room under the letters where a press is still theirs, the one down to the words, and the least one for words.
const UNDER: f32 = 34.0;
const BELOW: f32 = 70.0;
const WORDS: f32 = 70.0;

/// The letters on the paper: the names, and which of them are the held one.
struct Set {
    names: Vec<Arc<str>>,
    own: Vec<usize>,
}

/// The letters to judge `held` by: a straight and a round one of its script.
fn control(view: &View, held: &Arc<str>) -> Vec<Arc<str>> {
    let mut list: Vec<Arc<str>> = beside(&view.doc, held).into_iter().flatten().filter(|n| view.get(n).width > 0.0).collect();
    list.dedup();
    if list.is_empty() { vec![Arc::clone(held)] } else { list }
}

impl Space {
    fn set(&mut self, cx: &PlaceCx<'_>) -> Set {
        let held = Arc::clone(&cx.focus.glyph);
        if self.text == Text::Own {
            let own = self.my_text(&cx.view.doc.font);
            let mut names = cx.view.doc.letters(&own);
            if names.is_empty() {
                names.push(Arc::clone(&held));
            }
            self.at = self.at.min(names.len() - 1);
            // The held letter is the one of the text; another one chosen in the list takes its place.
            if names.get(self.at) != Some(&held) {
                match names.iter().position(|n| *n == held) {
                    Some(at) => self.at = at,
                    None => {
                        if let Some(slot) = names.get_mut(self.at) {
                            *slot = held;
                        }
                    }
                }
            }
            return Set { names, own: vec![self.at] };
        }
        let around = control(&cx.view, &held);
        let mut names = Vec::new();
        let mut own = Vec::new();
        for a in &around {
            own.push(names.len() + 1);
            names.extend([Arc::clone(a), Arc::clone(&held), Arc::clone(a)]);
        }
        Set { names, own }
    }

    pub(super) fn paper(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        if self.text == Text::Margin {
            self.at_margin(ui, canvas, cx);
        } else {
            self.line(ui, canvas, cx);
        }
    }

    fn line(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let paper = ui.max_rect();
        let (w, h) = (paper.width(), paper.height());
        let set = self.set(cx);
        let view = cx.view.clone();
        let em = view.em() as f32;
        let line = Line::of(&view, &set.names);
        let fits = (w - 60.0).max(40.0) / line.width.max(1.0) as f32;
        let scale = if self.text == Text::Control && !self.pan.moved() { (self.size / em).min(fits) } else { self.size / em };
        let own_at = set.own.first().and_then(|i| line.letters.get(*i));
        let start = if self.text == Text::Control {
            paper.left() + (w - line.width as f32 * scale) / 2.0
        } else {
            // My text stands where the held letter is in the middle, unless all of it fits.
            let middle = own_at.map_or(0.0, |p| p.x + p.letter.width / 2.0) as f32;
            if line.width as f32 * scale <= w - 60.0 {
                paper.left() + (w - line.width as f32 * scale) / 2.0
            } else {
                paper.center().x - middle * scale
            }
        };
        let usual = Stage { origin: pos2(start, (paper.top() + h * 0.43).round()), scale };
        let master = view.weight().and_then(|w| w.blend.iter().max_by(|a, b| a.1.total_cmp(&b.1))).and_then(|(id, _)| view.doc.font.master(id).ok());
        let metric = |kind: &str, or: f64| master.map_or(or, |m| view.doc.font.metric_pos(m, kind, or));
        let high = metric(kinds::ASCENDER, view.em() * 0.74);
        let low = metric(kinds::DESCENDER, view.em() * -0.26);
        let x_height = metric(kinds::X_HEIGHT, view.em() * 0.5);
        let held = own_at.map_or((0.0, line.width), |p| (p.x, p.end()));
        let scene = Scene {
            stage: usual,
            size: scale * em,
            // My text stays as a whole; between control letters the held one does.
            mark: if self.text == Text::Control { held.0 } else { 0.0 },
            text: key((self.text == Text::Control, &set.names)),
            held: key((&cx.focus.glyph, &set.own)),
            all: (0.0, line.width),
            letter: held,
            high,
            low,
        };
        let stage = self.pan.place(paper, &scene);
        let foot = stage.origin.y - low as f32 * scale;
        let top = stage.origin.y - high as f32 * scale;
        // The words below stay at the bottom, whatever the view does above them.
        let below = usual.origin.y - low as f32 * scale + BELOW;
        let whole = ui.clip_rect();
        let words = self.pan.moved() && paper.bottom() - below >= WORDS;
        let room = if words { Rect::from_min_max(paper.min, pos2(paper.right(), below)) } else { paper };
        ui.set_clip_rect(whole.intersect(room));

        if self.drag.is_some() || !self.pan.busy() {
            self.grab(ui, canvas, cx, &line, &stage, &set, foot.min(room.bottom() - UNDER));
        }
        let painter = ui.painter().clone();
        if !self.clean {
            for y in [0.0, x_height] {
                painter.hline(paper.x_range(), (stage.point(0.0, y).y).round() + 0.5, Stroke::new(1.0, look.hair));
            }
            for i in &set.own {
                let Some(placed) = line.letters.get(*i) else { continue };
                for side in [Side::Left, Side::Right] {
                    let on = self.side == side;
                    let edge = stage.x(if side == Side::Left { placed.x } else { placed.end() });
                    let room = side_of(&placed.letter, side) as f32 * scale;
                    let to = if side == Side::Left { edge + room } else { edge - room };
                    let bar = Rect::from_x_y_ranges(edge.min(to)..=edge.max(to).max(edge.min(to) + 1.5), top..=foot);
                    painter.rect_filled(bar, 0.0, if on { look.side } else { look.side_rest });
                    let stroke = if on { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.pale) };
                    painter.vline(edge, top..=foot + 6.0, stroke);
                }
            }
        }
        stage.draw(&painter, cx.ink, &line, |_| look.ink);
        if !self.clean {
            for (i, placed) in line.letters.iter().enumerate() {
                if set.own.contains(&i) || placed.letter.width as f32 * scale < NUMBERS_FROM {
                    continue;
                }
                let y = foot + 20.0;
                say(ui, pos2(stage.x(placed.x) + 6.0, y), Align2::LEFT_CENTER, &number(placed.letter.left()), font(size::TEXT), look.quiet);
                say(ui, pos2(stage.x(placed.end()) - 6.0, y), Align2::RIGHT_CENTER, &number(placed.letter.right()), font(size::TEXT), look.quiet);
            }
            if let Some(placed) = own_at {
                self.numbers(ui, cx, placed.letter.width, (stage.x(placed.x), stage.x(placed.end())), foot);
            }
        }
        ui.set_clip_rect(whole);
        self.words_below(ui, cx, below);
    }

    /// The numbers of the held letter under its sides, each one a field once it is pressed.
    fn numbers(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, width: f64, (left, right): (f32, f32), foot: f32) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<SpaceWords>();
        let links = self.links(cx);
        let held = Arc::clone(&cx.focus.glyph);
        let y = foot + 20.0;
        let middle = (left + right) / 2.0;
        // Narrow letters have no room for both numbers inside.
        let (at_left, at_right) = if right - left > 90.0 { (left, right) } else { (middle - 45.0, middle + 45.0) };
        let w_word = lay(ui.painter(), words.width.as_str(), font(size::SMALL), look.quiet).size().x;
        for what in [Typing::Side(Side::Left), Typing::Side(Side::Right), Typing::Width] {
            let (text, name) = match what {
                Typing::Side(side) => {
                    (Self::reads(cx, &links, &held, side), if side == Side::Left { words.left.as_str() } else { words.right.as_str() })
                }
                Typing::Width => (number(width), words.width.as_str()),
            };
            let on = what == Typing::Side(self.side);
            let face = if on { bold(size::ON_PAPER) } else { font(size::ON_PAPER) };
            let galley = lay(ui.painter(), &text, face, if on { look.on_hold } else { look.ink });
            let box_wide = galley.size().x + 14.0;
            let rect = match what {
                Typing::Side(Side::Left) => Rect::from_min_size(pos2(at_left, y - 12.0), vec2(box_wide, 25.0)),
                Typing::Side(Side::Right) => Rect::from_min_size(pos2(at_right - box_wide + 3.0, y - 12.0), vec2(box_wide, 25.0)),
                Typing::Width => {
                    let x = middle - (box_wide + w_word + 5.0) / 2.0;
                    Rect::from_min_size(pos2(x + w_word + 5.0, y + 14.0), vec2(box_wide, 25.0))
                }
            };
            if what == Typing::Width {
                say(ui, pos2(rect.left() - 5.0, rect.center().y), Align2::RIGHT_CENTER, words.width.as_str(), font(size::SMALL), look.quiet);
            }
            if let Some((typing, fresh)) = self.typing
                && typing == what
            {
                let field = Rect::from_min_size(rect.min, vec2(rect.width().max(84.0), 26.0));
                let typed = kit::typed(ui, field, cx.slot.with("typing"), name, &text, "", fresh);
                if fresh {
                    self.typing = Some((what, !typed.has_focus));
                } else if !typed.has_focus {
                    self.typing = None;
                }
                if let Some(text) = typed.entered {
                    self.typing = None;
                    match what {
                        Typing::Side(side) => self.enter(side, &text, cx, &words),
                        Typing::Width => self.enter_width(&text, width, cx, &words),
                    }
                }
                continue;
            }
            let response = press(ui, rect, cx.slot.with(("number", name)), &format!("{name} {text}"), true).on_hover_cursor(CursorIcon::Text);
            if on {
                ui.painter().rect_filled(rect, look.radius_chip, look.hold);
            } else if response.hovered() {
                ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(true), egui::StrokeKind::Inside);
            }
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.ink);
            if response.clicked() {
                self.finish(cx);
                if let Typing::Side(side) = what {
                    self.side = side;
                }
                self.typing = Some((what, true));
            }
        }
    }

    /// A width is given by the room on the right.
    fn enter_width(&mut self, text: &str, width: f64, cx: &mut PlaceCx<'_>, words: &SpaceWords) {
        let Some(super::Entered::Value(value)) = super::links::read(text, Side::Right, |_| None) else {
            cx.say(words.unknown.as_str());
            return;
        };
        let right = cx.view.get(&cx.focus.glyph).right();
        let held = self.side;
        self.enter(Side::Right, &format!("{}", right + value - width), cx, words);
        self.side = held;
    }

    /// The pointer on the letters: it takes a side near it, holds the letter under it, and opens Draw on two presses.
    fn grab(&mut self, ui: &Ui, canvas: &Response, cx: &mut PlaceCx<'_>, line: &Line, stage: &Stage, set: &Set, foot: f32) {
        let words = Env::of(ui).words::<SpaceWords>();
        let near = |p: egui::Pos2| (p.y < foot + UNDER).then(|| stage.edge(line, p.x, REACH, |i| set.own.contains(&i))).flatten();
        if let Some(p) = canvas.hover_pos()
            && (near(p).is_some() || self.change.as_ref().is_some_and(|c| matches!(c.how, How::Drag)))
        {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let origin = ui.input(|i| i.pointer.press_origin());
        if canvas.drag_started()
            && let Some(p) = origin
            && let Some((_, side)) = near(p)
        {
            self.finish(cx);
            self.side = side;
            // The change begins with nothing moved; the first unit makes it a step.
            self.drag = Some((p.x, stage.scale));
        }
        if let Some((x, scale)) = self.drag {
            if let Some(p) = canvas.interact_pointer_pos()
                && canvas.dragged()
            {
                let sign = if self.side == Side::Left { -1.0 } else { 1.0 };
                let delta = (f64::from((p.x - x) / scale) * sign).round();
                let was = self.change.as_ref().map_or(0.0, |c| c.delta);
                if delta != was {
                    self.move_side(delta, How::Drag, cx, &words);
                }
            }
            if canvas.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
                self.finish(cx);
            }
            return;
        }
        if canvas.double_clicked() {
            self.finish(cx);
            let name = Arc::clone(&cx.focus.glyph);
            cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*name }));
        } else if canvas.clicked()
            && let Some(p) = canvas.interact_pointer_pos()
            && p.y < foot + UNDER
        {
            self.finish(cx);
            if let Some((_, side)) = near(p) {
                self.side = side;
            } else if let Some((i, side)) = stage.hit(line, p.x) {
                if set.own.contains(&i) {
                    self.side = side;
                } else if let Some(placed) = line.letters.get(i) {
                    self.at = i;
                    let name = Arc::clone(&placed.name);
                    cx.hold(&name);
                    self.side = side;
                }
            }
        }
    }

    /// Two or three words large, then a line to read.
    fn words_below(&mut self, ui: &Ui, cx: &PlaceCx<'_>, from: f32) {
        let look = Look::of(ui);
        let paper = ui.max_rect();
        let from = from - paper.top();
        let (w, h) = (paper.width(), paper.height());
        if h - from < WORDS {
            return;
        }
        let view = &cx.view;
        let entry = view.doc.order.entry(&cx.focus.glyph);
        // An accented letter is looked at in the words of its base.
        let own = entry.and_then(|e| e.code).and_then(char::from_u32);
        let base = entry.and_then(|e| view.doc.order.entry(&e.base)).and_then(|e| e.code).and_then(char::from_u32);
        let Some(held) = own.or(base) else { return };
        let list = self.words.holding(cx, held.encode_utf8(&mut [0; 4]));
        let big = ((h - from) * 0.42).clamp(40.0, 110.0);
        let scale = big / view.em() as f32;
        let (gap, mut x) = (big * 0.3, 0.0);
        let mut large = Vec::new();
        for word in list.iter() {
            let line = Line::of(view, &view.doc.letters(word));
            let wide = line.width as f32 * scale;
            if x + wide > w - 48.0 {
                break;
            }
            large.push((line, x));
            x += wide + gap;
        }
        let start = paper.left() + (w - x + gap) / 2.0;
        let y = paper.top() + from + big * 0.85;
        for (line, at) in &large {
            Stage { origin: pos2(start + at, y), scale }.draw(ui.painter(), cx.ink, line, |_| look.ink);
        }
        let rest = list.iter().skip(large.len()).map(String::as_str);
        let text = self.words.text(cx);
        let words: Vec<&str> = rest.chain(text.iter().map(String::as_str)).collect();
        reading(ui, cx, &words, y + (paper.bottom() - y) * 0.62);
    }

    /// The held letter at every second beginning or end of a line, in a justified text.
    fn at_margin(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let paper = ui.max_rect();
        let view = cx.view.clone();
        let (w, h) = (paper.width(), paper.height());
        let size = (self.size / 300.0 * 40.0).clamp(22.0, 110.0);
        let scale = size / view.em() as f32;
        let wide = (w - 180.0).min((size * 13.0).max(520.0)).max(120.0);
        let (x0, x1) = (paper.center().x - wide / 2.0, paper.center().x + wide / 2.0);
        let step = size * 1.36;
        let rows = (((h - 90.0) / step).floor() as usize).clamp(1, 30);
        let top = paper.top() + (h - (rows - 1) as f32 * step) / 2.0 + size * 0.2;
        let left = self.side == Side::Left;
        // The text moves as a whole.
        let units = |points: f32| f64::from(points / scale);
        let scene = Scene {
            stage: Stage { origin: pos2(x0, top), scale },
            size: self.size,
            mark: 0.0,
            text: key("margin"),
            held: key("margin"),
            all: (0.0, units(wide)),
            letter: (0.0, units(wide)),
            high: units(size),
            low: -units((rows - 1) as f32 * step + size * 0.4),
        };
        let moved = self.pan.place(paper, &scene).origin - scene.stage.origin;
        let (x0, x1, top) = (x0 + moved.x, x1 + moved.x, top + moved.y);
        if !self.clean {
            for (x, on) in [(x0, left), (x1, !left)] {
                let stroke = if on { Stroke::new(1.5, look.hold) } else { Stroke::new(1.0, look.pale) };
                ui.painter().vline(x, top - size..=top + (rows - 1) as f32 * step + size * 0.4, stroke);
            }
        }
        let vocabulary = self.words.text(cx);
        if vocabulary.is_empty() {
            return;
        }
        let own = vec![Arc::clone(&cx.focus.glyph)];
        let space = view.em() as f32 * 0.25 * scale;
        let mut next = 0usize;
        for row in 0..rows {
            let held = row % 2 == 0;
            let mut parts: Vec<(Line, f32)> = Vec::new();
            let mut used = 0.0;
            let put = |names: &[Arc<str>], at_start: bool, parts: &mut Vec<(Line, f32)>, used: &mut f32, room: f32| {
                let line = Line::of(&view, names);
                let wide = line.width as f32 * scale;
                if *used + wide > room {
                    return false;
                }
                *used += wide + space;
                if at_start {
                    parts.insert(0, (line, wide))
                } else {
                    parts.push((line, wide))
                }
                true
            };
            // The word at the edge begins or ends with the held letter.
            let mut edge = own.clone();
            if held {
                let word = vocabulary.get((row * 7) % vocabulary.len()).map(String::as_str).unwrap_or_default();
                let word = view.doc.letters(word);
                if left {
                    edge.extend(word.into_iter().skip(1));
                } else {
                    let keep = word.len().saturating_sub(1);
                    edge = word.into_iter().take(keep).chain(own.iter().cloned()).collect();
                }
            }
            let edge_wide = if held { Line::of(&view, &edge).width as f32 * scale + space } else { 0.0 };
            for _ in 0..80 {
                let word = vocabulary.get(next % vocabulary.len()).map(String::as_str).unwrap_or_default();
                if !put(&view.doc.letters(word), false, &mut parts, &mut used, wide - edge_wide) {
                    break;
                }
                next += 1;
            }
            if held {
                put(&edge, left, &mut parts, &mut used, f32::INFINITY);
            }
            let words_wide: f32 = parts.iter().map(|(_, w)| w).sum();
            let gap = if parts.len() > 1 { (wide - words_wide) / (parts.len() - 1) as f32 } else { 0.0 };
            let mut x = x0;
            for (line, wide) in &parts {
                Stage { origin: pos2(x, top + row as f32 * step), scale }.draw(ui.painter(), cx.ink, line, |_| look.ink);
                x += wide + gap;
            }
        }
        if canvas.clicked()
            && !self.pan.busy()
            && let Some(p) = canvas.interact_pointer_pos()
        {
            self.finish(cx);
            self.side = if p.x < (x0 + x1) / 2.0 { Side::Left } else { Side::Right };
        }
    }
}

/// A line of words to read, in the middle.
fn reading(ui: &Ui, cx: &PlaceCx<'_>, words: &[&str], y: f32) {
    let look = Look::of(ui);
    let paper = ui.max_rect();
    let scale = READING / cx.view.em() as f32;
    let gap = READING * 0.3;
    let (mut x, mut fit) = (0.0, Vec::new());
    for word in words {
        let line = Line::of(&cx.view, &cx.view.doc.letters(word));
        let wide = line.width as f32 * scale;
        if x + wide > paper.width() - 100.0 {
            break;
        }
        fit.push((line, x));
        x += wide + gap;
    }
    let start = paper.left() + (paper.width() - x + gap) / 2.0;
    for (line, at) in &fit {
        Stage { origin: pos2(start + at, y), scale }.draw(ui.painter(), cx.ink, line, |_| look.ink);
    }
}
