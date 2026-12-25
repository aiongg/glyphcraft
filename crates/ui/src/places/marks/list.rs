//! The left pane of Marks (card N1): the marks by their anchor, or the base glyphs; and what one does with the font's
//! marks as a whole.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::{Align2, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::cells::{self, By, Head};
use super::known::Known;
use super::ready::{self, missing_marks};
use super::{Adding, Marks, MarksWords};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::dialogs::form;
use crate::places::follow::Then;
use crate::places::kit::panel::{self, Button, HeadIcon, MenuRow, Row, RowTurn, Section, Segment};
use crate::places::kit::{self, Icon, Way, say};
use crate::places::shared::cell;
use crate::places::shared::store::WeightKey;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, gap, part, size};
use crate::places::used::{self, Thing};
use crate::places::{PlaceCx, Seen};

/// How many base glyphs stand beside each other, and how high their row is.
const ACROSS: usize = 5;
const HIGH: f32 = 42.0;
/// The room of the picture of a mark.
const PICTURE: f32 = 26.0;

fn marks_command(command: &str, glyphs: &[Arc<str>]) -> CommandRef {
    let names: Vec<&str> = glyphs.iter().map(|g| &**g).collect();
    CommandRef::with_params(form::OPEN, json!({ "command": command, "params": { "glyphs": names } }))
}

impl Marks {
    /// Whether the search finds `name`: by a part of its name, or by its sign.
    fn found(&self, known: &Known, name: &str) -> bool {
        let sought = self.query.trim();
        if sought.is_empty() {
            return true;
        }
        let mut signs = sought.chars();
        let sign = match (signs.next(), signs.next()) {
            (Some(c), None) => known.order.entry(name).is_some_and(|e| e.has(u32::from(c))),
            _ => false,
        };
        sign || name.to_lowercase().contains(&sought.to_lowercase())
    }

    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(known) = self.known(cx) else { return };
        let unbuilt = self.unbuilt(&known, cx);
        let dots = self.dots(&known, cx);
        let rows = [
            MenuRow::new("anchors", words.set_anchors.as_str()).key("Ctrl U"),
            MenuRow::new("missing", words.add_missing.as_str()),
            MenuRow::Line,
            MenuRow::new("build", words.build.as_str()).off(unbuilt.is_empty()),
            MenuRow::new("dots", words.take_dots.as_str()).off(!dots),
        ];
        let tabs = cx.slot.with("marks.tabs");
        let (_, picked) = panel::tabs(ui, tabs, &[words.title.as_str()], 0, (words.menu.as_str(), &rows));
        match picked {
            Some("anchors") => self.set_anchors(&known, cx),
            Some("missing") => self.adding = Some(Adding::of(missing_marks(&known, &cx.view.doc))),
            Some("build") => {
                let names: Vec<&str> = unbuilt.iter().map(|u| &*u.name).collect();
                cx.ask("built", "glyph.addGlyphs", json!({ "text": names.join(" "), "onExisting": "keep" }));
            }
            Some("dots") => cx.run("font.features.takeDotsOff", Value::Object(Default::default())),
            _ => {}
        }
        if self.adding.is_some() {
            self.add_page(ui, cx, words);
            return;
        }
        Section::bare(ui, "marks.by", |ui| {
            let choices = [Segment::words(By::Mark, words.title.as_str()), Segment::words(By::Base, words.bases.as_str())];
            let rect = panel::one(ui);
            if let Some(by) = panel::segments(ui, rect, Some(self.by), &choices) {
                self.turn(by, cx);
            }
            let rect = panel::one(ui);
            let name = if self.by == By::Mark { words.find_mark.as_str() } else { words.find_glyph.as_str() };
            kit::find(ui, rect, cx.slot.with("marks.find"), name, &mut self.query, false);
        });
        let chosen = self.chosen(&known, cx);
        let off = self.by != By::Mark || !known.marks.contains(&chosen);
        let left = vec![
            HeadIcon::new("add", Icon::Plus, words.add_mark.as_str()),
            HeadIcon::new("anchors", Icon::Anchor, words.set_anchors.as_str()).key("Ctrl U"),
        ];
        let right = vec![HeadIcon::new("delete", Icon::Trash, words.delete_mark.as_str()).key("Del").off(off).deletes(Thing::of(&chosen))];
        let by = self.by;
        let (_, pressed) = panel::body_and_foot(
            ui,
            "marks.list",
            |ui| match by {
                By::Mark => self.mark_rows(ui, cx, words, &known, &chosen),
                By::Base => self.base_rows(ui, cx, words, &known, &chosen),
            },
            |ui| panel::foot(ui, left, right),
        );
        match pressed {
            Some("add") => {
                let how = json!({ "command": "glyph.addGlyphs", "params": { "onExisting": "keep" } });
                cx.run_then("", CommandRef::with_params(form::OPEN, how), Then::Mark);
            }
            Some("anchors") => self.set_anchors(&known, cx),
            Some("delete") => cx.fire(marks_command("glyph.removeGlyph", std::slice::from_ref(&chosen))),
            _ => {}
        }
    }

    pub(super) fn set_anchors(&mut self, known: &Known, cx: &mut PlaceCx<'_>) {
        let glyphs: Vec<&str> =
            known.order.entries.iter().filter(|e| cells::is_base(known, &e.name) || known.is_mark(&e.name)).map(|e| &*e.name).collect();
        if !glyphs.is_empty() {
            cx.run("glyph.setAnchorsForAllMasters", json!({ "glyphs": glyphs }));
        }
    }

    fn mark_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords, known: &Known, chosen: &Arc<str>) {
        let marks: Vec<(Option<Arc<str>>, Arc<str>)> =
            cells::listed(known).into_iter().filter(|m| self.found(known, m)).map(|m| (cells::sits_at(known, &m).into_iter().next(), m)).collect();
        if marks.is_empty() {
            panel::empty(ui, words.no_font_marks.as_str());
            return;
        }
        let mut anchors: Vec<Option<Arc<str>>> = marks.iter().map(|(at, _)| at.clone()).collect();
        anchors.sort_by_key(|at| (at.is_none(), at.as_deref().map(cells::rank), at.clone()));
        anchors.dedup();
        let Some(weight) = cx.view.weight().cloned() else { return };
        let reveal = std::mem::take(&mut self.reveal_row);
        Section::bare(ui, "marks.rows", |ui| {
            for at in anchors {
                let head = at.as_deref().unwrap_or(words.no_anchor.as_str());
                anchor_head(ui, head);
                panel::list(ui, |ui| {
                    for (_, mark) in marks.iter().filter(|(a, _)| *a == at) {
                        let on = mark == chosen;
                        let row = self.mark_row(ui, cx, words, known, &weight, mark, on);
                        if on && reveal {
                            ui.scroll_to_rect_animation(row, None, egui::style::ScrollAnimation::none());
                        }
                    }
                });
            }
        });
    }

    /// One mark: its picture, its name, and how many base glyphs lack its anchor. Pressed twice it opens in Edit. Gives where
    /// it stands.
    #[allow(clippy::too_many_arguments)]
    fn mark_row(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords, known: &Known, weight: &Weight, mark: &Arc<str>, on: bool) -> Rect {
        let lack = self.lack(known, weight, mark);
        let count = Tongue::of(ui).count(lack);
        let wide = if lack > 0 { kit::mark_width(ui, &count) } else { 0.0 };
        let (view, ink) = (&cx.view, cx.ink);
        let paint = |ui: &Ui, room: Rect| {
            let look = Look::of(ui);
            cell::fitted(ui.painter(), look, view, ink, mark, (room, room.height() / view.em() as f32), look.ink);
        };
        let sign = |ui: &Ui, room: Rect| {
            kit::mark(ui, room.left_center(), Icon::Warning, &count, Look::of(ui).warn);
            kit::controls::tip(ui, ("marks.lack", mark), room, words.missing_anchors.as_str());
        };
        let mut row = Row::new(("marks.mark", mark), mark).paint(PICTURE, &paint).on(on);
        if lack > 0 {
            row = row.end(wide, &sign);
        }
        let (response, turn) = row.show(ui);
        if turn.is_some() {
            self.choose(mark, cx);
            used::picks(ui.ctx(), Thing::of(mark));
        }
        if turn == Some(RowTurn::Open) {
            cx.open_in_edit(Seen::letter(mark));
        }
        let case = format!("{mark}.case");
        let has = mark.ends_with(".case") || cx.view.doc.font.glyph(&case).is_some();
        let rows = [MenuRow::new("case", words.add_case.as_str()).off(has)];
        if panel::context_menu(ui, &response, mark, &rows) == Some("case") {
            let command = CommandRef::with_params("glyph.addFormForCapitals", json!({ "glyphs": [&**mark] }));
            cx.run_then("", command, Then::Glyph);
        }
        response.rect
    }

    /// Chooses the first mark of `names` that the list has, and shows its row.
    pub(super) fn choose_first(&mut self, names: &[Arc<str>], cx: &mut PlaceCx<'_>) {
        let Some(known) = self.known(cx) else { return };
        let listed: HashSet<Arc<str>> = cells::listed(&known).into_iter().collect();
        let of = |name: &Arc<str>| listed.get(name).or_else(|| listed.get(name.strip_suffix(".case")?)).cloned();
        let Some(mark) = names.iter().find_map(of) else { return };
        self.turn(By::Mark, cx);
        if !self.found(&known, &mark) {
            self.query.clear();
        }
        self.choose(&mark, cx);
        // A mark without a cell on the selected glyph stands by itself.
        if self.selected_cell(&known, cx).is_none() {
            self.selected = None;
        }
        self.reveal_row = true;
    }

    fn base_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords, known: &Known, chosen: &Arc<str>) {
        let bases = self.bases(known);
        let look = Look::of(ui);
        for (head, all) in bases.iter() {
            let names: Vec<&Arc<str>> = all.iter().filter(|n| self.found(known, n)).collect();
            if names.is_empty() {
                continue;
            }
            let title = match head {
                Head::Uppercase => words.uppercase.as_str(),
                Head::Lowercase => words.lowercase.as_str(),
                _ => words.letters.as_str(),
            };
            let at = ui.allocate_space(vec2(ui.available_width(), HIGH / 2.0)).1;
            let way = Way::of(at);
            let start = way.pos(pos2(at.left() + gap::L, at.center().y));
            say(ui, start, way.anchor(Align2::LEFT_CENTER), title, bold(size::SMALL), look.quiet);
            for row in names.chunks(ACROSS) {
                let line = ui.allocate_space(vec2(ui.available_width(), HIGH)).1.shrink2(vec2(gap::M, 0.0));
                if !ui.is_rect_visible(line) {
                    continue;
                }
                let wide = line.width() / ACROSS as f32;
                for (nth, name) in row.iter().enumerate() {
                    let room = Way::of(line).rect(Rect::from_min_size(pos2(line.left() + nth as f32 * wide, line.top()), vec2(wide, HIGH)));
                    let response = kit::press(ui, room, cx.slot.with(("marks.base", name)), name, true).on_hover_text(name.to_string());
                    if *name == chosen {
                        ui.painter().rect_filled(room, look.radius_chip, look.soft);
                    } else if response.hovered() {
                        ui.painter().rect_filled(room, look.radius_chip, look.hover);
                    }
                    let scale = HIGH * 0.6 / cx.view.em() as f32;
                    let stands = cell::Cell { room, base: room.bottom() - HIGH * 0.28, scale };
                    cell::letter(ui.painter(), look, &cx.view, cx.ink, name, stands, look.ink);
                    if response.clicked() {
                        self.choose(name, cx);
                    }
                }
            }
        }
    }

    /// The marks the font lacks and its letters are written with, to take some of them.
    fn add_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(adding) = &mut self.adding else { return };
        let look = Look::of(ui);
        let count = adding.rows.iter().filter(|r| r.on).count();
        let label = counted(&Tongue::of(ui), &words.add_count, count);
        let (_, pressed) = panel::body_and_foot(
            ui,
            "marks.add",
            |ui| {
                if adding.rows.is_empty() {
                    panel::empty(ui, words.nothing_missing.as_str());
                }
                panel::list(ui, |ui| {
                    for row in &mut adding.rows {
                        if let (_, Some(_)) = Row::new(("marks.add", row.code), &row.name).check(Some(row.on)).show(ui) {
                            row.on = !row.on;
                        }
                    }
                });
            },
            |ui| {
                let room = panel::one(ui).shrink2(vec2(gap::M, 0.0));
                let add = Button::new(&label).main().off(count == 0);
                let wide = add.width(ui).min(room.width());
                let at = Rect::from_min_max(pos2(room.right() - wide, room.top()), room.max);
                let cancel = Button::new(words.cancel.as_str());
                let cancel_wide = cancel.width(ui);
                let left = Rect::from_min_size(room.min, vec2(cancel_wide, room.height()));
                ui.painter().hline(room.x_range(), room.top() - gap::XS, look.rule());
                let way = Way::of(room);
                if cancel.show(ui, way.rect(left)).clicked() {
                    return Some(false);
                }
                add.show(ui, way.rect(at)).clicked().then_some(true)
            },
        );
        match pressed {
            Some(true) => {
                let names: Vec<String> = adding.rows.iter().filter(|r| r.on).map(|r| format!("uni{:04X}", r.code)).collect();
                let how = json!({ "text": names.join(" "), "onExisting": "keep" });
                cx.run_then("", CommandRef::with_params("glyph.addGlyphs", how), Then::Mark);
                self.adding = None;
            }
            Some(false) => self.adding = None,
            None => {}
        }
    }

    /// The letters with marks the font could have, at the weight it starts from where the row stands; worked out once per change of
    /// the font and of that weight.
    fn unbuilt(&mut self, known: &std::rc::Rc<Known>, cx: &PlaceCx<'_>) -> std::rc::Rc<Vec<ready::Unbuilt>> {
        let doc = &cx.view.doc;
        let start = cx.view.at(doc.start).key();
        if let Some((seen, at, list)) = &self.unbuilt
            && std::rc::Rc::ptr_eq(seen, known)
            && *at == start
        {
            return std::rc::Rc::clone(list);
        }
        let list = std::rc::Rc::new(doc.weights.get(doc.start).map(|w| ready::unbuilt(known, doc, w)).unwrap_or_default());
        self.unbuilt = Some((std::rc::Rc::clone(known), start, std::rc::Rc::clone(&list)));
        list
    }

    /// Whether the generated feature would take dots off; asked once per change of the font.
    fn dots(&mut self, known: &std::rc::Rc<Known>, cx: &mut PlaceCx<'_>) -> bool {
        if let Some((seen, repair)) = &self.dots
            && std::rc::Rc::ptr_eq(seen, known)
        {
            return *repair;
        }
        let said = cx.query("font.features.softDotted", &json!({})).unwrap_or_default();
        let repair = said.get("repair").and_then(Value::as_bool) == Some(true);
        self.dots = Some((std::rc::Rc::clone(known), repair));
        repair
    }

    /// How many cells of `mark` lack the anchor at this weight.
    fn lack(&mut self, known: &Known, weight: &Weight, mark: &Arc<str>) -> usize {
        let key = WeightKey::of(weight);
        if let Some((at, counts)) = &self.counts
            && *at == key
            && let Some(count) = counts.get(mark)
        {
            return *count;
        }
        let count = cells::missing(known, weight, &mut self.lacking, mark);
        let counts = self.counts.take().filter(|(at, _)| *at == key);
        let (at, mut counts) = counts.unwrap_or_else(|| (key, Default::default()));
        counts.insert(Arc::clone(mark), count);
        self.counts = Some((at, counts));
        count
    }
}

/// The words over the marks of one anchor, behind the sign of an anchor.
fn anchor_head(ui: &mut Ui, name: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::over_list())).1;
    let drawn = Rect::from_min_size(rect.min, vec2(kit::mark_width(ui, name), rect.height()));
    kit::mark(ui, pos2(Way::of(rect).rect(drawn).left(), rect.center().y), Icon::Anchor, name, look.quiet);
}
