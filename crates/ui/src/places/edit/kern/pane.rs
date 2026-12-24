//! The options row, and the held pair in the panel Properties: both letters with the value between them, under each
//! letter how many move with it, and the letters of both groups in two columns. The letters stand as on the paper, so of
//! a pair read from right to left the first one stands at the right.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use serde_json::Value;

use super::super::Canvas;
use super::super::bar::{self, Pull};
use super::pairs::within;
use super::reach::with;
use super::reading::{Reading, reads, to_left};
use super::values::{self, Pair};
use super::{How, Kern, KernToolWords, Target, call, drawings_beside, fill, locked, show, signed, value};
use crate::places::kit::panel::{Button, IconButton, Number, Text};
use crate::places::kit::{self, Chip, Icon, press, say};
use crate::places::shared::cell;
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The widths of the fields for the pair and its value in the options bar.
const PAIR: f32 = 56.0;
const VALUE: f32 = 76.0;
/// Most letters shown of a group, how many of a larger one until it is unfolded, and their size. Folded, both groups, their
/// change and All groups stand in the panel without scrolling.
const SHOWN: usize = 80;
const FOLDED: usize = 9;
const LETTER: f32 = 26.0;
/// The letters of the pair in the panel and in the options row: the room they stand in and their size.
const LARGE: (f32, f32) = (56.0, 46.0);
/// The field of the value, and a button beside it.
const FIELD: f32 = 58.0;
const STEP: f32 = 20.0;
/// The least room of a letter beside the value; with less the value stands under both.
const LEAST: f32 = 50.0;

/// Words over as many lines as they take.
pub(super) fn wrapped(ui: &mut Ui, text: &str, face: egui::FontId, colour: egui::Color32) {
    let galley = ui.painter().layout(text.to_string(), face, colour, ui.available_width().max(40.0));
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y)).1;
    ui.painter().galley(rect.min, galley, colour);
}

/// The letter `name` in the middle of `room`, `em` points to the em or as much smaller as it takes to fit. One that draws
/// nothing stands there pale.
fn letter(ui: &Ui, ink: &Ink, view: &View, name: &str, room: Rect, em: f32) {
    let look = Look::of(ui);
    let drawn = view.get(name);
    let Some(bounds) = drawn.bounds.filter(|b| b.x0.is_finite() && b.x1.is_finite() && b.y0.is_finite() && b.y1.is_finite()) else {
        cell::pale(ui.painter(), look, view, name, room);
        return;
    };
    let (up, down) = (room.height() * 0.78, room.height() * 0.22);
    let fits = |have: f32, takes: f64| if takes > 0.0 { have / takes as f32 } else { f32::INFINITY };
    let scale = (em / view.em() as f32).min(fits(room.width(), bounds.x1 - bounds.x0)).min(fits(up, bounds.y1)).min(fits(down, -bounds.y0));
    let left = room.center().x - (bounds.x0 + bounds.x1) as f32 / 2.0 * scale;
    ink.letter(ui.painter(), &drawn, pos2(left, room.top() + up), scale, look.ink);
}

/// Whether `word` stands in feature code as a word of its own.
fn has(code: &str, word: &str) -> bool {
    code.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))).any(|w| w == word)
}

/// The entry of the font's feature code that most likely moves the pair: written by hand, with a rule that moves letters,
/// and before others one that names a letter of the pair.
fn moving_entry(view: &View, pair: &Pair) -> Option<EntryKey> {
    let entries = || {
        let all = view.doc.font.features.features.iter().enumerate();
        all.filter(|(_, e)| !e.automatic && !e.disabled && (has(&e.code, "pos") || has(&e.code, "position")))
    };
    let named = entries().find(|(_, e)| has(&e.code, &pair.0) || has(&e.code, &pair.1));
    let (index, entry) = named.or_else(|| entries().next())?;
    Some(EntryKey { kind: EntryKind::Feature, name: entry.name.clone(), index })
}

/// What stands beside the value of the pair.
enum Aside {
    /// The text has its kerning off.
    Off,
    /// Feature code moves the gap too, by so many units.
    Code(f64),
}

impl Kern {
    /// The options bar: the pair and its value, going to the next one, and kerning by itself.
    pub(super) fn row(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        for (sign, name, key, by) in
            [(Icon::ChevronUp, words.previous.as_str(), "\u{2191}", -1), (Icon::Down, words.following.as_str(), "\u{2193}", 1)]
        {
            if bar::icon(ui, IconButton::new(sign, name).key(key)) {
                self.next(by, canvas, cx);
            }
        }
        let target = self.target(canvas);
        let now = target.as_ref().map(|t| show(&t.view, &t.pair)).unwrap_or_default();
        let rect = bar::room(ui, PAIR);
        if let Some(text) = Text::new(words.pair.as_str(), Some(&now)).show(ui, rect) {
            match within(&Reading::of(&cx.view, text.trim())).first() {
                Some(pair) => self.go_to(pair, canvas, cx),
                None => cx.say(words.no_such_pair.as_str()),
            }
        }
        let fixed = target.as_ref().is_none_or(|t| reads(&t.view, &t.pair).is_none() || locked(&t.view).is_some());
        let value = target.as_ref().map(|t| value(&t.view, &t.pair));
        let turn = bar::number(ui, Number::new(words.kerning.as_str(), value).off(fixed), VALUE);
        if let Some(pull) = turn.and_then(|turn| bar::pull(ui, cx.slot.with("kern bar"), value.unwrap_or(0.0), turn)) {
            match pull {
                Pull::By(by) => self.move_by(by, How::Drag, canvas, cx, &words),
                Pull::End(by) => {
                    self.move_by(by, How::Drag, canvas, cx, &words);
                    self.finish(cx);
                }
                Pull::To(to) => self.enter(&to.to_string(), canvas, cx, &words),
                Pull::Back => self.cancel(cx),
            }
        }
        bar::line(ui);
        if bar::icon(ui, IconButton::new(Icon::KernGroup, words.behind.as_str()).on(self.behind)) {
            self.behind = !self.behind;
        }
        // The canvas writes the value at the held pair alone.
        let _ = bar::icon(ui, IconButton::new(Icon::Numbers, words.numbers.as_str()).on(false).off(true));
        bar::line(ui);
        if bar::button(ui, Button::new(words.kern_all.as_str())) {
            cx.fire(CommandRef::new("dialog.autoKern"));
        }
        // The words a pair is offered in come from this list.
        if self.words.lists.picker(ui, cx)
            && let Some(pair) = self.asked.as_ref().filter(|asked| canvas.strip_id() == Some(asked.text)).map(|asked| asked.pair.clone())
        {
            // The pair in the strip stands in a word of that list at once.
            self.offer_pair(&pair, canvas, cx);
        }
    }

    /// What the sign under a letter says: whether the letter is on its own, and the number. `None` for a letter that has
    /// nothing to follow.
    fn sign_of(&mut self, t: &Target, side: Side) -> Option<(bool, String)> {
        reads(&t.view, &t.pair)?;
        let reach = self.reach(t);
        let members = reach.at(side);
        let own = values::alone(&t.view, &t.pair).has(side);
        (own || members.shared()).then(|| (own, if own { "1".to_string() } else { members.linked.to_string() }))
    }

    /// The sign under a letter; a press takes the letter out of the group's value or gives it back.
    #[allow(clippy::too_many_arguments)]
    fn badge(
        &mut self,
        ui: &mut Ui,
        centre: Pos2,
        canvas: &Canvas,
        cx: &mut PlaceCx<'_>,
        t: &Target,
        side: Side,
        at: &'static str,
        words: &KernToolWords,
    ) {
        let Some((own, text)) = self.sign_of(t, side) else { return };
        let name = fill(if own { words.back.as_str() } else { words.only.as_str() }, "letter", &call(&t.view, values::letter(&t.pair, side)));
        let id = cx.slot.with(("kern sign", at, side == Side::Left));
        let key = if side == Side::Left { "Q" } else { "E" };
        if kit::badge(ui, centre, id, own, &text, &name, key, locked(&t.view).is_none()).clicked() {
            self.toggle_only(side, canvas, cx, words);
        }
    }

    /// The value in `rect` between its two steps, which go the way the second letter does. Where it cannot be changed it is
    /// a number with the reason.
    #[allow(clippy::too_many_arguments)]
    fn value_in(&mut self, ui: &mut Ui, rect: Rect, canvas: &Canvas, cx: &mut PlaceCx<'_>, t: &Target, at: &'static str, words: &KernToolWords) {
        let look = Look::of(ui);
        let fixed = |ui: &mut Ui, icon: Option<Icon>, text: &str, name: &str| {
            let response = ui.interact(rect, cx.slot.with(("kern fixed", at)), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name}: {text}")));
            match icon {
                Some(icon) => {
                    let wide = kit::mark_width(ui, text);
                    kit::mark(ui, pos2(rect.center().x - wide / 2.0, rect.center().y), icon, text, look.quiet);
                }
                None => {
                    say(ui, rect.center(), Align2::CENTER_CENTER, text, font(size::TEXT), look.quiet);
                }
            }
            response.on_hover_text(name);
        };
        if reads(&t.view, &t.pair).is_none() {
            fixed(ui, None, "–", words.turns.as_str());
            return;
        }
        let text = signed(value(&t.view, &t.pair));
        if let Some(from) = locked(&t.view) {
            fixed(ui, Some(Icon::Lock), &text, &fill(words.locked.as_str(), "weight", &from));
            return;
        }
        let field = Rect::from_center_size(rect.center(), vec2(rect.width() - 2.0 * STEP, size::control()));
        let id = cx.slot.with(("kern value", at, &t.pair));
        let typed = kit::typed_number(ui, field, id, words.value.as_str(), &text, "", false);
        self.typed_value(&typed, canvas, cx, words);
        let step = super::STEPS.first().copied().unwrap_or(5.0);
        let (closer, wider) = ((words.closer.as_str(), -step), (words.wider.as_str(), step));
        let (left, right) = if to_left(&t.view, &t.pair) { (wider, closer) } else { (closer, wider) };
        for (sign, x, (name, by)) in [("‹", field.left() - STEP / 2.0, left), ("›", field.right() + STEP / 2.0, right)] {
            let area = Rect::from_center_size(pos2(x, field.center().y), vec2(STEP, field.height()));
            let response = press(ui, area, cx.slot.with(("kern step", at, sign)), name, true);
            if response.hovered() {
                ui.painter().rect_filled(area, look.radius_chip, look.hover);
            }
            kit::controls::focus_ring(ui, &response, area, look);
            say(ui, area.center(), Align2::CENTER_CENTER, sign, font(20.0), look.icon);
            if response.on_hover_text(name).clicked() {
                self.nudge(by, canvas, cx, words);
            }
        }
    }

    fn aside(t: &Target, canvas: &Canvas) -> Option<Aside> {
        let line = canvas.laid.lines.get(t.line)?;
        if canvas.unkerned(line) {
            return Some(Aside::Off);
        }
        canvas.by_code(line, line.gaps.get(t.gap)?).map(Aside::Code)
    }

    fn says(aside: &Aside, words: &KernToolWords) -> String {
        match aside {
            Aside::Off => words.off.as_str().to_string(),
            Aside::Code(units) => format!("{{ }} {}", signed(*units)),
        }
    }

    /// Says beside the value that kerning is off, or what feature code adds; a press on that opens the rule in Features.
    fn aside_in(ui: &mut Ui, rect: Rect, aside: &Aside, t: &Target, cx: &mut PlaceCx<'_>, at: &'static str, words: &KernToolWords) {
        let look = Look::of(ui);
        let text = Self::says(aside, words);
        let galley = kit::text::lay_in(ui.painter(), &text, font(size::SMALL), look.warn, rect.width());
        let area = Rect::from_center_size(rect.center(), galley.size() + vec2(gap::S, gap::XS));
        let from = area.center() - galley.size() / 2.0;
        if matches!(aside, Aside::Off) {
            let response = ui.interact(area, cx.slot.with(("kern off", at)), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
            ui.painter().galley(from, galley, look.warn);
            return;
        }
        let name = words.open_rule.as_str();
        let response = press(ui, area, cx.slot.with(("kern code", at)), &format!("{name}, {text}"), true);
        if response.hovered() {
            ui.painter().rect_filled(area, look.radius_chip, look.hover);
        }
        kit::controls::focus_ring(ui, &response, area, look);
        ui.painter().galley(from, galley, look.warn);
        if response.on_hover_text(name).clicked() {
            if let Some(entry) = moving_entry(&t.view, &t.pair) {
                cx.edit(select_entries(&[entry]));
            }
            cx.go(crate::places::features::DEF.id, Value::Null);
        }
    }

    /// The pair as it stands on the paper, with its value and its signs.
    fn head(&mut self, ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>, t: &Target, words: &KernToolWords) {
        let room = ui.available_width();
        let middle = FIELD + 2.0 * STEP;
        let narrow = (room - middle) / 2.0 < LEAST;
        let wide = if narrow { room / 2.0 } else { (room - middle) / 2.0 };
        let aside = Self::aside(t, canvas);
        let signs = [Side::Left, Side::Right].into_iter().any(|side| self.sign_of(t, side).is_some());
        let foot = gap::XS + size::control();
        let mut high = LARGE.0;
        if signs || (aside.is_some() && !narrow) {
            high += foot;
        }
        let under = high;
        if narrow {
            high += foot + if aside.is_some() { foot } else { 0.0 };
        }
        let all = ui.allocate_space(vec2(room, high)).1;
        for side in [Side::Left, Side::Right] {
            let left = if side == Side::Left { all.left() } else { all.right() - wide };
            let stands = Rect::from_min_size(pos2(left, all.top()), vec2(wide, LARGE.0));
            letter(ui, cx.ink, &t.view, values::letter(&t.pair, side), stands.shrink2(vec2(gap::XS, 0.0)), LARGE.1);
            self.badge(ui, pos2(stands.center().x, stands.bottom() + foot / 2.0), canvas, cx, t, side, "pane", words);
        }
        let line = |top: f32, high: f32| Rect::from_min_size(pos2(all.center().x - middle.min(room) / 2.0, top), vec2(middle.min(room), high));
        let value = if narrow { line(all.top() + under, foot) } else { line(all.top(), LARGE.0) };
        self.value_in(ui, value, canvas, cx, t, "pane", words);
        if let Some(aside) = aside {
            Self::aside_in(ui, line(value.bottom(), foot), &aside, t, cx, "pane", words);
        }
    }

    pub(super) fn pane(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let look = Look::of(ui);
        let mut other: Option<Pair> = None;
        inset(ui, gap::M, |ui| {
            ui.add_space(gap::M);
            if let Some(t) = self.target(canvas) {
                self.head(ui, canvas, cx, &t, &words);
                if let Some((text, name)) = drawings_beside(&t.view, &words).filter(|_| locked(&t.view).is_none()) {
                    kit::sign(ui, Icon::Bolder, &text, &name, look.quiet);
                }
                if reads(&t.view, &t.pair).is_some() {
                    ui.add_space(gap::S);
                    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), look.rule());
                    ui.add_space(gap::S);
                    other = self.columns(ui, cx, &t, &words);
                }
                ui.add_space(gap::L);
            }
            if kit::button(ui, words.all_groups.as_str(), true, true).clicked() {
                self.finish(cx);
                self.page.open = true;
            }
            ui.add_space(gap::M);
        });
        if let Some(pair) = other {
            self.go_to(&pair, canvas, cx);
        }
    }

    /// The letters of both groups, each group under its letter; while one is changed, over them what goes in and out, and
    /// under them the letters without a group. Returns the pair with a letter that was pressed.
    fn columns(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, t: &Target, words: &KernToolWords) -> Option<Pair> {
        let changed = self.editing.as_ref().map(|e| e.side);
        if let Some(side) = changed {
            self.change_group(ui, cx, t, side, words);
            ui.add_space(gap::S);
        }
        let (top, across) = (ui.cursor().top(), ui.max_rect().x_range());
        let half = (across.span() / 2.0 - gap::S).max(1.0);
        let mut foot = top;
        let mut picked = None;
        for side in [Side::Left, Side::Right] {
            let left = if side == Side::Left { across.min } else { across.max - half };
            let area = Rect::from_min_max(pos2(left, top), pos2(left + half, f32::INFINITY));
            let mut column =
                ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)).id_salt(("kern group", side == Side::Left)));
            match self.group(&mut column, cx, t, side, words) {
                Some((name, true)) => self.take_out(side, name, cx),
                Some((name, false)) => picked = Some((side, name)),
                None => {}
            }
            foot = foot.max(column.min_rect().bottom());
        }
        ui.allocate_space(vec2(ui.available_width(), foot - top));
        if let Some(side) = changed {
            // A letter of the group that is pressed goes out; pressed again it stays.
            if let Some((_, name)) = picked.filter(|(at, _)| *at == side) {
                self.leaves(t, side, name);
                ui.ctx().request_repaint();
            }
            self.loose(ui, cx, t, side, words);
            return None;
        }
        let (side, name) = picked?;
        (name != *values::letter(&t.pair, side)).then(|| with(&t.pair, side, &name))
    }

    /// The letters of one group, those with a value of their own marked, and the button that changes the group. Returns the
    /// letter that was pressed, and whether it is to go out of the group.
    fn group(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, t: &Target, side: Side, words: &KernToolWords) -> Option<(std::sync::Arc<str>, bool)> {
        let look = Look::of(ui);
        let own = values::letter(&t.pair, side);
        let reach = self.reach(t);
        let all = &reach.at(side).all;
        let editing = self.editing.as_ref().filter(|e| e.side == side);
        // One letter more takes no more room than the sign for it.
        let folds = editing.is_none() && all.len() > FOLDED + 1;
        let most = if folds && !self.unfolded { FOLDED } else { SHOWN };
        // Of a group with more letters than show, those with a value of their own come before the others.
        let first = |on: bool| all.iter().skip(1).filter(move |(_, broken)| *broken == on);
        let ordered: Vec<_> =
            if all.len() > most { all.iter().take(1).chain(first(true)).chain(first(false)).take(most).collect() } else { all.iter().collect() };
        let alone = values::alone(&t.view, &t.pair).has(side);
        let chips: Vec<Chip> = ordered
            .into_iter()
            .map(|(name, broken)| {
                let broken = if name == own { alone } else { *broken };
                let shown = call(&t.view, name);
                let gone = editing.is_some_and(|e| e.leaves(name));
                let tip = match editing {
                    Some(_) if gone => fill(words.keep.as_str(), "letters", &shown),
                    Some(_) if all.len() > 1 => fill(words.take_out.as_str(), "letters", &shown),
                    _ if broken => format!("{shown} {}", signed(value(&t.view, &with(&t.pair, side, name)))),
                    _ => name.to_string(),
                };
                // While the group is changed a press alone does it.
                let out = if editing.is_none() && all.len() > 1 { fill(words.take_out.as_str(), "letters", &shown) } else { String::new() };
                Chip { name: std::sync::Arc::clone(name), held: name == own, broken, gone, tip, out, ..Chip::default() }
            })
            .collect();
        let (more, open) = (all.len().saturating_sub(chips.len()), editing.is_some());
        let (mut change, mut fold) = (false, false);
        let unfolded = self.unfolded;
        let picked = kit::chips_out(ui, "letters", &t.view, cx.ink, &chips, LETTER, |ui| {
            if folds || more > 0 {
                let text = if more > 0 { format!("… {more}") } else { "‹".to_string() };
                let wide = kit::lay(ui.painter(), &text, font(size::CAPTION), look.quiet).size().x + gap::S;
                let rect = ui.allocate_space(vec2(wide, LETTER + 2.0)).1;
                if folds {
                    let count = all.len().to_string();
                    let name = if unfolded { words.fewer.as_str().to_string() } else { fill(words.all_letters.as_str(), "count", &count) };
                    let response = press(ui, rect, ui.scope_id().with("kern unfold"), &name, true);
                    if response.hovered() {
                        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
                    }
                    kit::controls::focus_ring(ui, &response, rect, look);
                    fold = response.on_hover_text(name).clicked();
                }
                say(ui, rect.center(), Align2::CENTER_CENTER, &text, font(size::CAPTION), look.quiet);
            }
            let name = fill(words.change_group.as_str(), "letter", &call(&t.view, own));
            change = kit::icon_button(ui, Icon::Plus, &name, "", open.then_some(true), true).clicked();
        });
        if fold {
            self.unfolded = !unfolded;
        }
        if change {
            self.finish(cx);
            self.editing = if open { None } else { Some(super::members::Editing::new(side)) };
        }
        picked
    }
}
