//! The marks themselves: each one with its forms, how many letters are built with it, and what it can be stacked with.
//!
//! A form is told by the end of its name: `.case` stands over capitals, `.narrow` over narrow letters. Two marks in one
//! drawing are named after both, joined with `_`.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Align2, Key, Rect, Stroke, Ui, pos2, vec2};
use serde_json::json;

use super::known::{Known, partner};
use super::ready::takes_general;
use super::stand::Side;
use super::{Marks, MarksWords, fill, for_marks, note};
use crate::places::kit::{self, Chip, press_on, say};
use crate::places::shared::order::Kind;
use crate::places::shared::{cell, heading};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Press, Seen, inset};

/// The height of a row and of the head, and the size of a mark in points per em.
const ROW: f32 = 64.0;
const HEAD: f32 = 40.0;
const MARK: f32 = 72.0;
/// The room of the names, and the widest column.
const NAMES: f32 = 170.0;
const COLUMN: f32 = 170.0;
/// Most drawings one cell shows, most letters listed, most marks offered to stack.
const IN_CELL: usize = 4;
const USERS: usize = 42;
const STACKS: usize = 24;
/// Capitals looked at for the places marks sit at there.
const CAPITALS: usize = 40;

/// The first accent of a font, and what the answer to adding it is called.
const ACUTE: &str = "acutecomb";
pub(super) const FIRST: &str = "first mark";

/// A form of a mark: a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Normal,
    Capitals,
    Narrow,
    Other,
    Stacked,
}

impl Form {
    const ALL: [Form; 5] = [Form::Normal, Form::Capitals, Form::Narrow, Form::Other, Form::Stacked];

    fn title(self, words: &MarksWords) -> &str {
        match self {
            Form::Normal => words.normal.as_str(),
            Form::Capitals => words.capitals.as_str(),
            Form::Narrow => words.narrow.as_str(),
            Form::Other => words.other.as_str(),
            Form::Stacked => words.stacked.as_str(),
        }
    }

    /// The end of the name a new drawing of this form gets.
    fn suffix(self) -> Option<&'static str> {
        match self {
            Form::Capitals => Some("case"),
            Form::Narrow => Some("narrow"),
            _ => None,
        }
    }
}

pub(super) struct Row {
    pub(super) mark: Arc<str>,
    title: String,
    /// The drawings of each form, in the order of [`Rows::forms`].
    cells: Vec<Vec<Arc<str>>>,
    /// It sits on capitals, so a form for them has a use.
    on_capitals: bool,
}

/// The table for one state of the font.
#[derive(Default)]
pub(super) struct Rows {
    forms: Vec<Form>,
    pub(super) rows: Vec<Row>,
}

/// What a mark is called inside a sentence: its Unicode name in small letters, without what every mark's name says, else
/// its glyph name.
pub fn spoken(known: &Known, mark: &str) -> String {
    let code = known.order.entry(mark).and_then(|e| e.code);
    let Some(name) = code.and_then(|c| known.data.unicode_name(c)) else { return mark.to_string() };
    let name = name.to_lowercase();
    name.strip_prefix("combining ").map_or_else(|| name.clone(), str::to_string)
}

/// The same with a capital, by itself; a glyph name stays as it is.
pub fn title(known: &Known, mark: &str) -> String {
    let name = spoken(known, mark);
    if name == mark {
        return name;
    }
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

impl Rows {
    pub(super) fn of(known: &Known) -> Rows {
        let entries = || known.order.entries.iter().filter(|e| e.kind == Kind::Mark);
        let marks: HashSet<&str> = entries().map(|e| &*e.name).collect();
        // The places capitals have.
        let capitals: HashSet<Arc<str>> =
            known.order.entries.iter().filter(|e| e.kind == Kind::Upper).take(CAPITALS).flat_map(|e| known.places(&e.name)).collect();
        let scripts: HashSet<String> =
            known.order.entries.iter().filter(|e| e.kind == Kind::Upper).take(CAPITALS).filter_map(|e| known.script(&e.name)).collect();
        // The mark a drawing belongs to and its form; a mark of its own is a normal one.
        let place = |name: &str| -> (String, Form) {
            let (base, suffix) = known.data.split_suffix(name);
            if let Some(suffix) = suffix.filter(|_| marks.contains(base)) {
                let form = if suffix.starts_with("case") {
                    Form::Capitals
                } else if suffix.starts_with("narrow") {
                    Form::Narrow
                } else {
                    Form::Other
                };
                return (base.to_string(), form);
            }
            match name.split_once('_') {
                Some((first, _)) if marks.contains(first) => (first.to_string(), Form::Stacked),
                _ => (name.to_string(), Form::Normal),
            }
        };
        let placed: Vec<(String, Form, Arc<str>)> = entries()
            .map(|e| {
                let (mark, form) = place(&e.name);
                (mark, form, Arc::clone(&e.name))
            })
            .collect();
        let used = |form: Form| placed.iter().any(|(_, f, _)| *f == form);
        let forms: Vec<Form> =
            Form::ALL.into_iter().filter(|f| *f == Form::Normal || used(*f) || (*f == Form::Capitals && !capitals.is_empty())).collect();
        let normal = placed.iter().filter(|(_, form, _)| *form == Form::Normal);
        let mut rows: Vec<Row> = normal
            .map(|(_, _, mark)| {
                let of = |form: &Form| placed.iter().filter(|(m, f, _)| f == form && **m == **mark).map(|(_, _, n)| Arc::clone(n)).collect();
                let own = known.places(mark);
                let on_capitals = known.bound(mark).is_none_or(|s| scripts.contains(s))
                    && own.iter().filter_map(|n| n.strip_prefix('_')).any(|n| capitals.contains(n));
                Row { mark: Arc::clone(mark), title: title(known, mark), cells: forms.iter().map(of).collect(), on_capitals }
            })
            .collect();
        // The signs of accents that stand alone, and letters like the apostrophe, come after the marks one types on a letter.
        rows.sort_by_cached_key(|r| !(known.typed_after(&r.mark) && known.combines(&r.mark)));
        Rows { forms, rows }
    }

    fn cell(&self, at: (usize, usize)) -> &[Arc<str>] {
        self.rows.get(at.0).and_then(|r| r.cells.get(at.1)).map(Vec::as_slice).unwrap_or_default()
    }

    /// The row and column a drawing stands in.
    fn place(&self, name: &str) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().find_map(|(i, r)| r.cells.iter().position(|c| c.iter().any(|n| **n == *name)).map(|j| (i, j)))
    }

    /// Whether an empty cell could have a drawing: a form for capitals of a mark that sits on them, a narrow one.
    fn wanted(&self, at: (usize, usize)) -> bool {
        let Some(row) = self.rows.get(at.0) else { return false };
        match self.forms.get(at.1) {
            Some(Form::Capitals) => row.on_capitals,
            Some(Form::Narrow) => true,
            _ => false,
        }
    }
}

/// The state of the table.
#[derive(Default)]
pub struct Table {
    kept: Option<(Rc<Known>, Rc<Rows>)>,
    /// The row and the column of the held cell, which may be empty.
    at: (usize, usize),
    /// The glyph last held here, to notice when it changes from outside.
    glyph: Option<Arc<str>>,
    reveal: bool,
}

impl Table {
    /// Goes to the held glyph in the next pass.
    pub fn follow(&mut self) {
        self.glyph = None;
        self.reveal = true;
    }

    fn rows(&mut self, known: &Rc<Known>) -> Rc<Rows> {
        if let Some((seen, rows)) = &self.kept
            && Rc::ptr_eq(seen, known)
        {
            return Rc::clone(rows);
        }
        let rows = Rc::new(Rows::of(known));
        self.kept = Some((Rc::clone(known), Rc::clone(&rows)));
        rows
    }

    /// Keeps the held cell in step with the font and the glyph the window holds. A glyph that is no mark leaves the
    /// cell where it was and is held no longer.
    fn sync(&mut self, rows: &Rows, cx: &mut PlaceCx<'_>) {
        self.at.0 = self.at.0.min(rows.rows.len().saturating_sub(1));
        self.at.1 = self.at.1.min(rows.forms.len().saturating_sub(1));
        let held = Arc::clone(&cx.focus.glyph);
        if self.glyph.as_ref() != Some(&held) {
            match rows.place(&held) {
                Some(at) => self.at = at,
                None => {
                    self.at.1 = 0;
                    if let Some(name) = rows.cell(self.at).first() {
                        cx.hold(name);
                    }
                }
            }
            self.reveal = true;
        }
        self.glyph = Some(Arc::clone(&cx.focus.glyph));
    }

    fn go(&mut self, at: (usize, usize), name: Option<&Arc<str>>, cx: &mut PlaceCx<'_>) {
        self.at = at;
        if let Some(name) = name {
            cx.hold(name);
        }
        self.glyph = Some(Arc::clone(&cx.focus.glyph));
    }
}

/// How a font without a mark that sits on a letter gets one.
enum Start {
    /// It has no marks, and letters that take accents.
    First,
    /// Its marks are not drawn yet: this one.
    Draw(Arc<str>),
    /// There are drawn marks, and none of them has a place.
    Places,
    /// It has no marks, and which one comes first is not known for its script.
    Glyphs,
}

impl Start {
    /// `None` when the font has marks that sit somewhere.
    fn of(known: &Known) -> Option<Start> {
        let drawn = |name: &str| known.font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| !l.shapes.is_empty()));
        let mut marks = known.marks.iter().filter(|m| known.stands_on(m)).peekable();
        if marks.peek().is_none() {
            let mut scripts = known.order.entries.iter().filter(|e| known.letter(e)).filter_map(|e| known.script(&e.name)).peekable();
            let accents = scripts.peek().is_none() || scripts.any(|s| takes_general(&known.data, &s));
            return Some(if accents { Start::First } else { Start::Glyphs });
        }
        if known.sits_any() {
            return None;
        }
        let first = marks.peek().map(|m| Arc::clone(m));
        if marks.any(|m| drawn(m)) { Some(Start::Places) } else { first.map(Start::Draw) }
    }
}

impl Marks {
    /// The page of a font none of whose marks sits on a letter: what an accent is, and the button for the next step.
    /// `false`, with nothing shown, when some do.
    pub(super) fn no_marks(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, words: &MarksWords) -> bool {
        let Some(start) = Start::of(known) else { return false };
        let look = Look::of(ui);
        let at = ui.max_rect().center() - vec2(0.0, 48.0);
        let (head, button) = match &start {
            Start::First => (words.no_font_marks.as_str(), words.draw_first.as_str().to_string()),
            Start::Draw(mark) => (words.no_font_marks.as_str(), fill(words.draw_one.as_str(), "mark", &title(known, mark))),
            Start::Places => (words.no_font_places.as_str(), words.usual_places.as_str().to_string()),
            Start::Glyphs => (words.no_font_marks.as_str(), words.add_letters.as_str().to_string()),
        };
        let named = say(ui, at, Align2::CENTER_CENTER, head, bold(size::TITLE), look.quiet);
        if matches!(start, Start::Places) {
            kit::tip(ui, "no anchors", named, words.anchor_tip.as_str());
        }
        say(ui, at + vec2(0.0, 26.0), Align2::CENTER_CENTER, words.what_accents_are.as_str(), font(size::TEXT), look.quiet);
        let place = Rect::from_center_size(at + vec2(0.0, 64.0), vec2(260.0, 32.0));
        let pressed = kit::part(ui, place, "no marks", egui::Layout::top_down(Align::Center), |ui| kit::button(ui, &button, true, true).clicked());
        if !pressed {
            return true;
        }
        self.finish(cx);
        match start {
            Start::First => cx.ask(FIRST, "glyph.addGlyphs", json!({ "text": ACUTE, "onExisting": "keep" })),
            Start::Draw(mark) => cx.open_in_edit(Seen::letter(&mark)),
            Start::Places => {
                let drawn = |name: &str| known.font.glyph(name).is_some_and(|g| !g.info.locked && g.layers.iter().any(|l| !l.shapes.is_empty()));
                let marks = known.marks.iter().filter(|m| known.stands_on(m));
                let letters = known.order.entries.iter().filter(|e| known.letter(e) && known.places(&e.name).is_empty()).map(|e| &e.name);
                let glyphs: Vec<&str> = marks.chain(letters).map(|n| &**n).filter(|n| drawn(n)).collect();
                cx.run("glyph.setAnchorsForAllMasters", json!({ "glyphs": glyphs }));
            }
            Start::Glyphs => cx.go(crate::places::glyphs::DEF.id, json!(null)),
        }
        true
    }

    /// Opens the first mark of a font to be drawn, once it is there.
    pub(super) fn first_added(&self, cx: &mut PlaceCx<'_>) {
        cx.open_in_edit(Seen::letter(&ACUTE.into()));
    }
}

impl Marks {
    pub(super) fn marks_table(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(known) = self.known(cx) else { return };
        let rows = self.table.rows(&known);
        let whole = ui.max_rect();
        if rows.rows.is_empty() {
            self.no_marks(ui, cx, &known, words);
            return;
        }
        self.table.sync(&rows, cx);
        let count = rows.forms.len().max(1) as f32;
        let column = ((whole.width() - NAMES - 2.0 * gap::XL) / count).clamp(60.0, COLUMN);
        let left = whole.left() + gap::XL.max((whole.width() - NAMES - column * count) / 2.0 - NAMES / 4.0) + NAMES;
        let head = whole.top() + HEAD;
        for (j, form) in rows.forms.iter().enumerate() {
            let on = j == self.table.at.1;
            let (face, colour) = if on { (bold(size::SMALL), look.hold) } else { (font(size::SMALL), look.quiet) };
            let at = pos2(left + (j as f32 + 0.5) * column, whole.top() + HEAD / 2.0 + 2.0);
            say(ui, at, Align2::CENTER_CENTER, form.title(words), face, colour);
        }
        ui.painter().hline(whole.left() + gap::XL..=left + column * count, head - 0.5, look.rule());
        let body = Rect::from_min_max(pos2(whole.left(), head), whole.max);
        let target = std::mem::take(&mut self.table.reveal).then_some(self.table.at.0);
        let mut go = None;
        kit::part(ui, body, "marks table", egui::Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("marks rows").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                let origin = ui.max_rect().top();
                ui.set_height(rows.rows.len() as f32 * ROW + gap::L);
                if let Some(i) = target {
                    let y = i as f32 * ROW;
                    if y < seen.top() || y + ROW > seen.bottom() {
                        let rect = Rect::from_min_size(pos2(left, origin + y), vec2(1.0, ROW));
                        ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                    }
                }
                let first = (seen.top() / ROW).floor().max(0.0) as usize;
                let shown = (seen.height() / ROW).ceil().max(0.0) as usize + 1;
                for (i, row) in rows.rows.iter().enumerate().skip(first).take(shown) {
                    let top = origin + i as f32 * ROW;
                    let on = i == self.table.at.0;
                    let (face, colour) = if on { (bold(size::SMALL), look.text) } else { (font(size::SMALL), look.quiet) };
                    let galley = kit::text::lay_in(ui.painter(), &row.title, face, colour, NAMES - gap::L);
                    let at = Align2::RIGHT_CENTER.anchor_size(pos2(left - gap::L, top + ROW / 2.0), galley.size()).min;
                    ui.painter().galley(at, galley, colour);
                    ui.painter().hline(whole.left() + gap::XL..=left + column * count, top + ROW - 0.5, Stroke::new(1.0, look.hair));
                    for (j, names) in row.cells.iter().enumerate() {
                        let rect = Rect::from_min_size(pos2(left + j as f32 * column, top), vec2(column, ROW)).shrink(3.0);
                        if let Some(name) = self.cell(ui, cx, &rows, (i, j), rect, names, words) {
                            go = Some(((i, j), name));
                        }
                    }
                }
            });
        });
        if let Some((at, name)) = go {
            self.finish(cx);
            self.table.go(at, name.as_ref(), cx);
        }
    }

    /// A cell with its drawings, or an empty place where one could be. Returns what was pressed: a drawing, or the
    /// empty place.
    #[allow(clippy::too_many_arguments)]
    fn cell(
        &self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        rows: &Rows,
        at: (usize, usize),
        rect: Rect,
        names: &[Arc<str>],
        words: &MarksWords,
    ) -> Option<Option<Arc<str>>> {
        let look = Look::of(ui);
        let on = at == self.table.at;
        if names.is_empty() {
            if !rows.wanted(at) {
                return None;
            }
            let form = rows.forms.get(at.1).map_or("", |f| f.title(words));
            let title = format!("{} {form}", rows.rows.get(at.0).map_or("", |r| r.title.as_str()));
            let response = press_on(ui, rect, ui.scope_id().with(("mark cell", at)), &title, true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
            }
            let empty = Rect::from_center_size(rect.center(), vec2(32.0, 28.0));
            let corners = [empty.left_top(), empty.right_top(), empty.right_bottom(), empty.left_bottom(), empty.left_top()];
            ui.painter().extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, look.pale), 4.0, 3.0));
            return response.clicked().then_some(None);
        }
        let shown = names.len().min(IN_CELL);
        let wide = rect.width() / shown as f32;
        let mut pressed = None;
        for (k, name) in names.iter().take(shown).enumerate() {
            let one = Rect::from_min_size(pos2(rect.left() + k as f32 * wide, rect.top()), vec2(wide, rect.height()));
            let held = on && *name == cx.focus.glyph;
            let response = press_on(ui, one, ui.scope_id().with(("mark", at, k)), name, true, held);
            if held || response.hovered() {
                ui.painter().rect_filled(one, look.radius, if held { look.soft } else { look.hover });
            }
            // As large as the others unless it does not fit.
            let most = MARK / cx.view.em() as f32;
            cell::fitted(ui.painter(), look, &cx.view, cx.ink, name, (one.shrink(6.0), most), look.ink);
            if response.double_clicked() {
                cx.open_in_edit(Seen::letter(name));
            }
            if response.clicked() {
                pressed = Some(Some(Arc::clone(name)));
            }
            let _ = response.on_hover_text(&**name);
        }
        pressed
    }

    pub(super) fn table_key(&mut self, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let Some(known) = self.known(cx) else { return false };
        let rows = self.table.rows(&known);
        let (i, j) = self.table.at;
        let to = match press.key {
            Key::ArrowUp => (i.saturating_sub(1), j),
            Key::ArrowDown => ((i + 1).min(rows.rows.len().saturating_sub(1)), j),
            Key::ArrowLeft => (i, j.saturating_sub(1)),
            Key::ArrowRight => (i, (j + 1).min(rows.forms.len().saturating_sub(1))),
            Key::Enter => {
                if let Some(name) = rows.cell((i, j)).iter().find(|n| **n == cx.focus.glyph).or(rows.cell((i, j)).first()) {
                    cx.open_in_edit(Seen::letter(name));
                }
                return true;
            }
            _ => return false,
        };
        self.finish(cx);
        self.table.go(to, rows.cell(to).first(), cx);
        self.table.reveal = true;
        true
    }

    pub(super) fn table_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(known) = self.known(cx) else { return };
        let rows = self.table.rows(&known);
        let at = self.table.at;
        let Some(row) = rows.rows.get(at.0) else { return };
        let form = rows.forms.get(at.1).copied().unwrap_or(Form::Normal);
        ui.add_space(gap::M + 2.0);
        if rows.cell(at).is_empty() {
            let mut start = false;
            inset(ui, gap::L, |ui| {
                let look = Look::of(ui);
                let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
                kit::lay_line(ui, rect.left_center(), &row.title, bold(size::TITLE), look.text, rect.width());
                note(ui, form.title(words));
                note(ui, words.not_drawn.as_str());
                if form.suffix().is_some() {
                    start = kit::button(ui, words.start_from.as_str(), true, true).clicked();
                }
            });
            if let Some(suffix) = form.suffix().filter(|_| start) {
                self.finish(cx);
                cx.run("glyph.duplicateGlyph", json!({ "glyphs": [&*row.mark], "suffix": suffix }));
            }
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        heading::show(ui, cx);
        let mut sits = false;
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::S);
            note(ui, &row.title);
            if kit::button(ui, words.draw.as_str(), true, true).clicked() {
                cx.open_in_edit(Seen::letter(&held));
            }
            ui.add_space(gap::S);
            if known.typed_after(&held) && kit::button(ui, words.where_sits.as_str(), true, true).clicked() {
                sits = true;
            }
        });
        if sits {
            self.on_a_letter(&known, &held, cx);
            return;
        }
        let users = known.following(&held);
        let mut picked = None;
        if !users.is_empty() {
            cx.section(ui, "marks used", words.used.as_str(), Some(users.len()), false, |ui, cx| {
                let list: Vec<Chip> = users.iter().take(USERS).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
                picked = kit::chips(ui, "marks used", &cx.view, cx.ink, &list, 32.0, |_| ());
            });
        }
        if let Some(name) = picked {
            self.finish(cx);
            cx.hold(&name);
            self.sheet.follow();
            self.turn_to_one(Some(Side::Mark), Some(held), cx);
            return;
        }
        if form == Form::Normal {
            self.stacks(ui, cx, &known, &rows, &held, words);
        }
    }

    /// Opens the mark on a letter it sits on, to move it on every letter.
    fn on_a_letter(&mut self, known: &Known, mark: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let mut own: Vec<Arc<str>> = known.places(mark).into_iter().filter(|n| n.starts_with('_') && for_marks(n)).collect();
        own.sort();
        let letter = own.iter().find_map(|n| known.carrier(mark, n.strip_prefix('_')?));
        if let Some(letter) = letter {
            self.open_these(&[letter, Arc::clone(mark)], Side::Mark, cx);
        }
    }

    /// The marks that can sit on this one, or for an accent that stands alone the accents like it: a press makes one
    /// drawing of both.
    fn stacks(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, known: &Known, rows: &Rows, held: &Arc<str>, words: &MarksWords) {
        let Some(weight) = cx.view.weight().cloned() else { return };
        let spots = known.spots(&weight, held);
        let named = |other: &str| format!("{held}_{other}");
        let alike = |m: &str| known.typed_after(m) == known.typed_after(held);
        let fits = rows.rows.iter().map(|r| &r.mark).filter(|m| *m != held && alike(m) && known.font.glyph(&named(m)).is_none());
        let on_it = fits.filter(|m| {
            let own = known.spots(&weight, m);
            spots.iter().any(|s| partner(&own, &s.name).is_some())
        });
        let list: Vec<Chip> = on_it.take(STACKS).map(|m| Chip { name: Arc::clone(m), ..Chip::default() }).collect();
        if list.is_empty() {
            return;
        }
        let mut picked = None;
        cx.section(ui, "marks stack", words.stack.as_str(), None, false, |ui, cx| {
            picked = kit::chips(ui, "marks stack", &cx.view, cx.ink, &list, 32.0, |_| ());
        });
        if let Some(other) = picked {
            let recipe = format!("{held}+{other}={}", named(&other));
            self.build(&[recipe.as_str()], cx);
        }
    }
}
