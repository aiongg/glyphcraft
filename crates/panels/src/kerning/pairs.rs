//! The stored pairs of the master in hand. Only the rows in view are drawn, and the list is made anew only when the
//! engine gave another answer.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, DragAndDrop, Event, FontId, Id, Key, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::clip::{Awaited, await_paste, take_awaited};
use glyphcraft_kit::controls::no_cut;
use glyphcraft_kit::controls::{ask_paste, fresh, icon_button, list_row, rename_field, words, words_in};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::menu::{context_menu, menu_button_on, menu_check, menu_line, menu_row};
use glyphcraft_kit::state::{Front, KernPairs, Tab};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Cx, Direction as Reads, Look, Value, count, fill, gap, icons, json, own, plain, size, t};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, facing};
use glyphcraft_textlayout::Item;
use glyphcraft_textlayout::bidi;
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::grouped;
use glyphcraft_widgets::fields::trimmed;
use glyphcraft_widgets::kern_pairs;

use super::line;
use super::spread::{Covered, Row, Said, Spread};
use super::{Columns, Dragged, Letters, OWN_KEYS, PICTURE, ROW, Shown, VALUE, number, picture, take_keys};

/// The height of the headings of the columns.
const HEAD: f32 = 20.0;
const SHOWN: [&str; 4] = ["All Pairs", "Groups Only", "Letters Only", "Selected Glyphs"];
const MATCHES: [(&str, &str); 4] = [("contains", "Contains"), ("is", "Exactly"), ("beginsWith", "Begins With"), ("endsWith", "Ends With")];
const DIRECTIONS: [(&str, &str); 3] = [("ltr", "Left to Right"), ("rtl", "Right to Left"), ("vertical", "Vertical")];
/// The headings of vertical kerning.
const UPRIGHT: [&str; 3] = ["Top", "Bottom", "Value"];
/// The room of the arrow that says which column is sorted by.
const ARROW: f32 = 10.0;
/// The room of the sign beside a heading.
const MARK: f32 = 18.0;
/// The places of right to left and of vertical in [`DIRECTIONS`].
const RIGHT_TO_LEFT: usize = 1;
const VERTICAL: usize = 2;
/// The headings and the engine's words for sorting by them.
const HEADS: [(&str, &str); 3] = [("Left", "left"), ("Right", "right"), ("Value", "value")];

/// One stored pair, its sides as the commands spell them: a glyph's name or `@group`.
struct Pair {
    left: String,
    right: String,
    value: f64,
    /// The letters the sides are shown as; `None` for a group without a glyph.
    glyphs: [Option<String>; 2],
}

type Sides = (String, String);

impl Pair {
    fn sides(&self) -> Sides {
        (self.left.clone(), self.right.clone())
    }
}

/// How many columns of pairs fit `width`: each with its picture, its number, and two names as long as those listed, a long
/// one cut.
fn across(width: f32, needs: [f32; 3]) -> usize {
    let [left, right, value] = needs;
    let side = |need: f32| need.clamp(44.0, 90.0);
    let column = PICTURE + side(left) + side(right) + value.max(VALUE) + 3.0 * gap::xs() + 4.0 * gap::s();
    ((width / column).floor() as usize).max(1)
}

/// What is being typed into a row.
struct Editing {
    row: Sides,
    /// 0 the left group's name, 1 the right one's, 2 the value.
    column: usize,
    text: String,
}

/// What a person did to a row.
enum Act {
    Click(usize),
    Edit(usize, usize),
    /// Right click: the row is chosen, where it wasn't.
    Point(usize),
    Copy,
    Paste,
    Delete,
    /// The command that opens a tab with every pair of the row.
    AllInALine(usize),
}

#[derive(Default)]
pub struct Pairs {
    /// The row whose pairs are all open under it.
    open: Option<Sides>,
    spread: Spread,
    /// The kerning of the font, prepared for one revision of it.
    index: Option<(u64, u64, Rc<KernIndex>)>,
    /// A pair just added, whose value is to be typed once the list has it.
    wanted: Option<Sides>,
    shown: usize,
    matching: usize,
    direction: usize,
    /// The column sorted by, and whether from the largest; `None` for the order of the font.
    sort: Option<(usize, bool)>,
    list: Asked,
    from: Option<Rc<Value>>,
    rows: Vec<Pair>,
    /// The longest name of each side in the list and the longest number, and the room they need, measured in each frame.
    longest: [String; 3],
    needs: [f32; 3],
    /// How many columns of pairs stand side by side: as many as fit the width.
    across: usize,
    /// All pairs of the master, also those the search leaves out.
    total: usize,
    /// The name of the master whose kerning this one follows.
    follows: Option<String>,
    chosen: HashSet<Sides>,
    /// Where a range starts, and the row the arrow keys go from.
    anchor: usize,
    current: usize,
    /// A row to bring into view.
    reveal: Option<usize>,
    editing: Option<Editing>,
    /// The list gets the keys back.
    refocus: bool,
    /// The direction of the tab in front when last looked, as a place of [`DIRECTIONS`].
    way: Option<usize>,
}

impl Pairs {
    /// The pairs listed are those of the direction the tab in front is read in, until another one is chosen.
    pub fn follow(&mut self, cx: &Cx<'_>) {
        let Some(now) = cx.tab().zip(cx.font()).map(|(tab, font)| way(tab, font)) else { return };
        if self.way.replace(now) != Some(now) && self.direction != now {
            self.direction = now;
            self.chosen.clear();
        }
    }

    /// The writing direction whose pairs are listed: the one chosen, where the font has pairs in it.
    pub fn direction(&self, cx: &Cx<'_>) -> &'static str {
        let there = directions(cx);
        let at = if there.contains(&self.direction) { self.direction } else { there.first().copied().unwrap_or(0) };
        DIRECTIONS.get(at).map_or("ltr", |direction| direction.0)
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, typed: &str) {
        self.read(ui, cx, typed);
        if let Some(master) = &self.follows {
            ui.label(egui::RichText::new(fill!("Kerning follows {master}", master).shown()).size(size::SMALL).color(Look::of(ui).quiet));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let upright = self.direction(cx) == "vertical";
        for (at, ((name, head), need)) in self.longest.iter().zip(HEADS).zip(&mut self.needs).enumerate() {
            // A column is as wide as its heading at least.
            // The number's column has the arrow of the sorting beside its heading, not over it.
            let arrow = if head.1 == "value" { ARROW + if upright { MARK } else { 0.0 } } else { 0.0 };
            let word = if upright { UPRIGHT.get(at).copied().unwrap_or(head.0) } else { head.0 };
            *need = wide(ui, name, size::WORDS).max(wide(ui, t(word), size::SMALL) + arrow) + 2.0;
        }
        self.across = across(ui.available_width(), self.needs).min(self.rows.len().max(1));
        self.headings(ui, upright);

        let keys = ui.scope_id().with("pair keys");
        let mut acts = Vec::new();
        let foot = size::control() + gap::s();
        let room = (ui.available_height() - foot).max(size::row(ROW));
        if self.rows.is_empty() {
            let text = if self.total == 0 { t("No kerning pairs") } else { t("No pair found") };
            ui.add_space(gap::s());
            ui.label(egui::RichText::new(text).color(Look::of(ui).quiet));
        }
        let out_rect = self.list(ui, cx, room, &mut acts);
        // A place that can hold the keys: the arrows then go through the list, and not through the letter.
        ui.interact(out_rect, keys, Sense::focusable_noninteractive());
        for act in acts {
            self.carry_out(ui, cx, keys, act);
        }
        if std::mem::take(&mut self.refocus) {
            take_keys(ui, keys);
        }
        self.keys(ui, cx, keys);
        self.tell(ui, cx);
        let line = ui.cursor().top() + gap::xs();
        ui.painter().hline(ui.max_rect().x_range(), line, Stroke::new(1.0, Look::of(ui).line));
        ui.add_space(gap::s());
        self.foot(ui, cx);
    }

    /// The button with the menu of what is listed, how the search matches, and the writing direction.
    pub fn filter(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let there = directions(cx);
        let now = self.direction(cx);
        let narrowed = self.shown != 0 || self.matching != 0;
        menu_button_on(ui, "filter", "Filter", narrowed, |ui| {
            for (at, name) in SHOWN.iter().enumerate() {
                if menu_check(ui, *name, Some(self.shown == at)) {
                    self.shown = at;
                }
            }
            menu_line(ui);
            for (at, (_, name)) in MATCHES.iter().enumerate() {
                if menu_check(ui, *name, Some(self.matching == at)) {
                    self.matching = at;
                }
            }
            if there.len() > 1 {
                menu_line(ui);
                for at in &there {
                    let Some((word, name)) = DIRECTIONS.get(*at) else { continue };
                    if menu_check(ui, *name, Some(*word == now)) && self.direction != *at {
                        self.direction = *at;
                        self.chosen.clear();
                    }
                }
            }
        });
    }

    /// The rows in view, and under the open one all its pairs. Gives the room the list takes.
    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, room: f32, acts: &mut Vec<Act>) -> Rect {
        let direction = Direction::from_name(self.direction(cx)).unwrap_or(Direction::Ltr);
        let open = self.open.as_ref().and_then(|open| self.rows.iter().position(|pair| pair.left == open.0 && pair.right == open.1));
        if open.is_none() {
            self.open = None;
            self.spread.forget();
        }
        let index = open.and_then(|_| self.index(ui, cx));
        let sides = self.open.clone();
        let covered = match (&index, &sides) {
            (Some(index), Some((left, right))) => Some(Covered::of(index, direction, (left, right))),
            _ => None,
        };
        let open = open.filter(|_| covered.is_some());
        let block = covered.as_ref().map_or(0.0, |covered| self.spread.height(covered, ui.available_width()));
        let across = self.across.max(1);
        let count = self.rows.len();
        // Lines of `across` pairs; the open block lies under the line of its pair.
        let lines = count.div_ceil(across);
        let open_line = open.map(|open| open / across);
        let total = lines as f32 * size::row(ROW) + block;
        let top = |line: usize| line as f32 * size::row(ROW) + if open_line.is_some_and(|open| open < line) { block } else { 0.0 };
        let reveal = self.reveal.take();
        let scroll = ScrollArea::vertical().id_salt("pairs").auto_shrink(false).max_height(room).min_scrolled_height(size::row(ROW));
        let out = scroll.show_viewport(ui, |ui, view| {
            // The line at a height: those under the block start later.
            let line_at = |y: f32| {
                let under = open_line.map_or(f32::MAX, |open| (open + 1) as f32 * size::row(ROW));
                let y = if y < under { y } else { (y - block).max(under - size::row(ROW)) };
                (y.max(0.0) / size::row(ROW)) as usize
            };
            let first = line_at(view.min.y).min(lines);
            let last = line_at(view.max.y).saturating_add(1).min(lines);
            // The row may lie outside those drawn, so its place is counted from the top of the list.
            if let Some(row) = reveal {
                let at = ui.cursor().top() + top(row / across);
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), at..=at + size::row(ROW)), None);
            }
            ui.add_space(top(first));
            for line in first..last {
                let from = line.saturating_mul(across);
                let to = from.saturating_add(across).min(count);
                if across == 1 {
                    self.row(ui, cx, from, acts);
                } else {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::hover());
                    let (wide, way) = (rect.width() / across as f32, Way::of(rect));
                    for at in from..to {
                        let place = Rect::from_min_size(pos2(rect.left() + (at - from) as f32 * wide, rect.top()), vec2(wide, rect.height()));
                        let mut cell = ui.new_child(egui::UiBuilder::new().max_rect(way.rect(place)).id_salt(("pair cell", at)));
                        self.row(&mut cell, cx, at, acts);
                    }
                }
                if let Some(at) = open.filter(|at| (from..to).contains(at))
                    && let (Some(index), Some(covered), Some((left, right)), Some(master)) = (&index, &covered, &sides, cx.master())
                {
                    let row = Row { sides: (left, right), master, direction, follows: self.follows.is_some() };
                    if let Some(Said::AllInALine) = self.spread.show(ui, cx, index, covered, &row) {
                        acts.push(Act::AllInALine(at));
                    }
                }
            }
            ui.add_space((total - top(last)).max(0.0));
        });
        out.inner_rect
    }

    /// The kerning prepared for looking pairs up, made anew when the font changed.
    fn index(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<Rc<KernIndex>> {
        let doc = cx.doc()?;
        let held = ui.input(|input| input.pointer.any_down());
        match &self.index {
            Some((font, revision, index)) if *font == doc.id && (*revision == doc.revision || held) => Some(Rc::clone(index)),
            _ => {
                let index = Rc::new(KernIndex::new(cx.font()?));
                self.index = Some((doc.id, doc.revision, Rc::clone(&index)));
                Some(index)
            }
        }
    }

    /// The dialogs about kerning act on the chosen pairs.
    fn tell(&self, ui: &Ui, cx: &Cx<'_>) {
        kern_pairs::mark_seen(ui.ctx());
        let Some(doc) = cx.doc() else { return };
        let sides =
            if self.chosen.is_empty() { Vec::new() } else { self.rows.iter().map(Pair::sides).filter(|sides| self.chosen.contains(sides)).collect() };
        let now = KernPairs { font: doc.id, direction: self.direction(cx), sides };
        if cx.stand.pairs != now {
            cx.desk(move |_, stand| stand.pairs = now);
        }
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, typed: &str) {
        // A drag changes the font in each step, and the list would be made anew each time.
        if self.from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let Some(master) = cx.master() else { return };
        let direction = self.direction(cx);
        let matching = MATCHES.get(self.matching).map_or("contains", |entry| entry.0);
        let mut question = json!({"master": master, "direction": direction, "term": typed.trim(), "match": matching});
        if let Some(question) = question.as_object_mut() {
            match self.shown {
                1 => _ = question.insert("kind".to_owned(), json!("group")),
                2 => _ = question.insert("kind".to_owned(), json!("notGroup")),
                3 => _ = question.insert("glyphs".to_owned(), json!(selected(cx))),
                _ => {}
            }
            if let Some((column, descending)) = self.sort
                && let Some((_, word)) = HEADS.get(column)
            {
                question.insert("sort".to_owned(), json!(word));
                question.insert("descending".to_owned(), json!(descending));
            }
        }
        let Some(answer) = self.list.get(ui, cx, "kerning.listPairs", &question) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let Some(font) = cx.font() else { return };
        let direction = answer["direction"].as_str().unwrap_or("ltr");
        let shown = Shown::of(font, direction);
        let listed = answer["pairs"].as_array().into_iter().flatten();
        self.rows = listed
            .filter_map(|row| {
                let (left, right) = (row["left"].as_str()?, row["right"].as_str()?);
                let glyphs = [shown.letter(font, left, 0), shown.letter(font, right, 1)];
                Some(Pair { left: left.to_owned(), right: right.to_owned(), value: row["value"].as_f64()?, glyphs })
            })
            .collect();
        for (column, longest) in self.longest.iter_mut().take(2).enumerate() {
            let sides = self.rows.iter().map(|pair| if column == 0 { &pair.left } else { &pair.right });
            *longest = sides.max_by_key(|side| side.chars().count()).cloned().unwrap_or_default();
        }
        if let Some(longest) = self.longest.get_mut(2) {
            *longest = self.rows.iter().map(|pair| number(pair.value)).max_by_key(|value| value.chars().count()).unwrap_or_default();
        }
        self.total = answer["total"].as_u64().and_then(|total| usize::try_from(total).ok()).unwrap_or(0);
        let source = answer["source"].as_str().filter(|source| Some(*source) != answer["master"].as_str());
        self.follows = source.and_then(|source| font.master(source).ok()).map(|master| master.name.clone());
        self.from = Some(answer.value);
        if let Some(wanted) = &self.wanted
            && let Some(at) = self.rows.iter().position(|pair| pair.left == wanted.0 && pair.right == wanted.1)
        {
            self.editing = Some(Editing { row: wanted.clone(), column: 2, text: trimmed(self.rows.get(at).map_or(0.0, |pair| pair.value), 1) });
            self.chosen = HashSet::from([wanted.clone()]);
            (self.anchor, self.current, self.reveal) = (at, at, Some(at));
            self.wanted = None;
        }
    }

    fn headings(&mut self, ui: &mut Ui, upright: bool) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(HEAD)), Sense::hover());
        let look = Look::of(ui);
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, look.line));
        let across = self.across.max(1);
        let (wide, way) = (rect.width() / across as f32, Way::of(rect));
        for nth in 0..across {
            let own = Rect::from_min_size(pos2(rect.left() + nth as f32 * wide, rect.top()), vec2(wide, rect.height()));
            // The sides of a row stand in from its ground.
            let own = if across == 1 { own } else { own.shrink2(vec2(gap::s(), 0.0)) };
            self.headings_over(ui, way.rect(own), nth, upright);
        }
    }

    /// The headings over the column `nth` of pairs.
    fn headings_over(&mut self, ui: &mut Ui, rect: Rect, nth: usize, upright: bool) {
        let columns = Columns::of(rect).fit(self.needs).turned(rect);
        let look = Look::of(ui);
        for (at, cell) in [columns.left, columns.right, columns.value].into_iter().enumerate() {
            let Some(name) = HEADS.get(at).map(|head| if upright { UPRIGHT.get(at).unwrap_or(&head.0) } else { &head.0 }) else { continue };
            let (name, way) = (t(*name), Way::of(cell));
            let response = ui.interact(cell, ui.scope_id().with(("head", nth, at)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let sorted = self.sort.filter(|sort| sort.0 == at).map(|sort| sort.1);
            let colour = if sorted.is_some() || response.hovered() { look.text } else { look.quiet };
            let font = FontId::proportional(size::SMALL);
            let align = if at == 2 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            // The arrow stands beside the word, on the side that has room.
            let arrow = ARROW;
            let room = match sorted {
                Some(_) if at == 2 => cell.with_max_x(cell.right() - arrow),
                _ => cell,
            };
            words_in(ui, way.rect(room), name, font.clone(), colour, align);
            // The sign of vertical kerning, before the heading of its numbers.
            if upright && at == 2 {
                let word = ui.painter().layout_no_wrap(name.to_owned(), font.clone(), colour).size().x;
                let sign = way.pos(pos2(room.right() - word - MARK / 2.0, room.center().y));
                icons::paint(ui.painter(), sign, "kerning-vertical", MARK - 2.0, colour);
            }
            if let Some(descending) = sorted {
                let wide = ui.painter().layout_no_wrap(name.to_owned(), font, colour).size().x;
                let x = if at == 2 { cell.right() - arrow / 2.0 } else { (cell.left() + wide + arrow).min(cell.right()) };
                let icon = if descending { "chevron-down" } else { "chevron-up" };
                icons::paint(ui.painter(), way.pos(pos2(x, cell.center().y)), icon, arrow, colour);
            }
            if response.clicked() && fresh(ui) {
                // From the smallest, from the largest, in the order of the font.
                self.sort = match sorted {
                    None => Some((at, false)),
                    Some(false) => Some((at, true)),
                    Some(true) => None,
                };
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: usize, acts: &mut Vec<Act>) {
        let Some(pair) = self.rows.get(at) else { return };
        let sides = pair.sides();
        let chosen = self.chosen.contains(&sides);
        let (rect, response) = list_row(ui, ("pair", at), chosen, size::row(ROW));
        let look = Look::of(ui);
        let columns = Columns::of(rect).fit(self.needs).turned(rect);
        let direction = self.direction(cx);
        if let Some((doc, master)) = cx.doc().zip(cx.master()) {
            let glyphs = [pair.glyphs[0].as_deref(), pair.glyphs[1].as_deref()];
            let letters = Letters { glyphs, value: pair.value, direction, ink: look.ink, middle: false };
            picture(ui, cx, doc, master, columns.picture, 22.0, &letters);
        }
        let editing = self.editing.as_mut().filter(|editing| editing.row == sides);
        let edited = editing.as_ref().map(|editing| editing.column);
        for (column, (side, cell)) in [(&pair.left, columns.left), (&pair.right, columns.right)].into_iter().enumerate() {
            if edited != Some(column) {
                kern_pairs::side(ui, cell, side);
                // A name cut short is said in full under the pointer.
                if ui.rect_contains_pointer(cell) && wide(ui, side, size::WORDS) > cell.width() {
                    let _ = response.clone().on_hover_text(side);
                }
            }
        }
        if edited != Some(2) {
            let value = number(pair.value);
            words_in(ui, columns.value, own(value), FontId::proportional(size::WORDS), look.text, Align2::RIGHT_CENTER);
        }
        let mut done = None;
        if let Some(editing) = editing {
            let cell = match editing.column {
                0 => columns.left,
                1 => columns.right,
                // Wider than the column, so that a sum fits.
                _ => Way::of(columns.value).rect(columns.value.with_min_x(columns.value.right() - 62.0)),
            };
            // A name can be typed also where the column is narrow.
            let cell = if editing.column < 2 { Way::of(cell).rect(cell.with_max_x(cell.left() + cell.width().max(80.0))) } else { cell };
            done = rename_field(ui, cell.shrink2(vec2(0.0, 4.0)), &mut editing.text);
        }
        let on = response.interact_pointer_pos();
        let named = [(columns.left, &pair.left), (columns.right, &pair.right)]
            .into_iter()
            .position(|(cell, side)| side.starts_with('@') && on.is_some_and(|on| cell.contains(on)));
        if response.clicked() && fresh(ui) {
            let plain = ui.input(|input| !input.modifiers.command && !input.modifiers.shift);
            let value = plain && on.is_some_and(|on| columns.value.contains(on));
            acts.push(if value { Act::Edit(at, 2) } else { Act::Click(at) });
        }
        // On a group's name the name is changed.
        if response.double_clicked()
            && let Some(column) = named
        {
            acts.push(Act::Edit(at, column));
        }
        if response.secondary_clicked() {
            acts.push(Act::Point(at));
        }
        let editable = self.follows.is_none();
        let sides = [&pair.left, &pair.right];
        let font = cx.font();
        let group = sides.iter().any(|side| side.starts_with('@'));
        // Glyphs let go over the name of a group join it.
        let dropped = [columns.left, columns.right].into_iter().enumerate().find_map(|(column, cell)| {
            let side = sides.get(column)?.strip_prefix('@')?;
            let over = DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) && ui.rect_contains_pointer(cell);
            if over {
                ui.painter().rect_stroke(cell, size::RADIUS, Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
            }
            (over && ui.input(|input| input.pointer.any_released())).then(|| (column, side.to_owned()))
        });
        if let Some((column, group)) = dropped
            && editable
            && fresh(ui)
            && let Some(dragged) = DragAndDrop::take_payload::<Dragged>(ui.ctx())
            && let Some(way) = Direction::from_name(direction)
        {
            let position = if column == 0 { Position::First } else { Position::Second };
            let command = match facing(way, position).name() {
                "left" => "kerning.setLeftGroup",
                "right" => "kerning.setRightGroup",
                "top" => "kerning.setTopGroup",
                _ => "kerning.setBottomGroup",
            };
            cx.run(command, json!({"glyphs": dragged.0, "group": group}));
        }
        context_menu(ui, &response, "Row in Kerning", |ui| {
            if menu_row(ui, "Copy", true) {
                acts.push(Act::Copy);
            }
            if menu_row(ui, "Paste", editable) {
                acts.push(Act::Paste);
            }
            if menu_row(ui, "Delete", editable) {
                acts.push(Act::Delete);
            }
            if !group {
                return;
            }
            menu_line(ui);
            for (column, side) in sides.iter().enumerate() {
                if side.starts_with('@') && menu_row(ui, fill!("Rename {side}", side), editable) {
                    acts.push(Act::Edit(at, column));
                }
            }
            menu_line(ui);
            let count = font.map_or(0, |font| covered_count(font, direction, sides));
            let many = usize::try_from(count).unwrap_or(usize::MAX);
            if menu_row(ui, count!(many, "Show {n} Pair in a Line", "Show All {n} Pairs in a Line", n = grouped(count)), count > 0) {
                acts.push(Act::AllInALine(at));
            }
        });
        if let Some(keep) = done {
            // Return and Esc leave the keys with the list; a click elsewhere takes them along.
            self.refocus = ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Escape));
            self.done(cx, keep);
        }
    }

    fn carry_out(&mut self, ui: &Ui, cx: &Cx<'_>, keys: Id, act: Act) {
        match act {
            Act::Click(at) => {
                let Some(sides) = self.rows.get(at).map(Pair::sides) else { return };
                let (more, range) = ui.input(|input| (input.modifiers.command, input.modifiers.shift));
                if more {
                    if !self.chosen.remove(&sides) {
                        self.chosen.insert(sides);
                    }
                    self.anchor = at;
                } else if range {
                    let (from, to) = (self.anchor.min(at), self.anchor.max(at));
                    self.chosen = self.rows.iter().skip(from).take(to - from + 1).map(Pair::sides).collect();
                } else if self.chosen.len() == 1 && self.chosen.contains(&sides) {
                    // The second click on the chosen row.
                    let group = sides.0.starts_with('@') || sides.1.starts_with('@');
                    self.open = if self.open.as_ref() == Some(&sides) { None } else { group.then(|| sides.clone()) };
                    self.spread.forget();
                } else {
                    self.choose(cx, at);
                }
                self.current = at;
                if self.editing.is_none() {
                    take_keys(ui, keys);
                }
            }
            Act::Point(at) => {
                let Some(sides) = self.rows.get(at).map(Pair::sides) else { return };
                if !self.chosen.contains(&sides) {
                    self.chosen = HashSet::from([sides]);
                    (self.anchor, self.current) = (at, at);
                }
                take_keys(ui, keys);
            }
            Act::Edit(at, column) => {
                let Some(pair) = self.rows.get(at) else { return };
                if self.follows.is_some() {
                    return;
                }
                let sides = pair.sides();
                if column == 2 && !self.chosen.contains(&sides) {
                    self.choose(cx, at);
                } else if column != 2 {
                    self.open = None;
                }
                let Some(pair) = self.rows.get(at) else { return };
                let text = match column {
                    0 => pair.left.trim_start_matches('@').to_owned(),
                    1 => pair.right.trim_start_matches('@').to_owned(),
                    _ => trimmed(pair.value, 1),
                };
                self.editing = Some(Editing { row: pair.sides(), column, text });
            }
            Act::Copy => self.copy(ui, cx),
            Act::Paste => {
                take_keys(ui, keys);
                ask_paste(ui.ctx());
            }
            // With ⌥ in every master, as the key and the button.
            Act::Delete => self.delete(cx, ui.input(|input| input.modifiers.alt)),
            Act::AllInALine(at) => {
                if let Some(pair) = self.rows.get(at) {
                    all_glyphs(cx, pair, self.direction(cx));
                }
            }
        }
    }

    /// Chooses one row and shows its pair in the line.
    fn choose(&mut self, cx: &Cx<'_>, at: usize) {
        let Some(pair) = self.rows.get(at) else { return };
        if self.open.as_ref().is_some_and(|open| *open != pair.sides()) {
            self.open = None;
            self.spread.forget();
        }
        self.chosen = HashSet::from([pair.sides()]);
        (self.anchor, self.current) = (at, at);
        if let [Some(left), Some(right)] = &pair.glyphs {
            if self.direction(cx) == "vertical" {
                cx.change_tab(|tab| tab.direction = Reads::TopToBottom);
            }
            line::show(cx, vec![left.clone(), right.clone()], 1);
        }
    }

    /// The chosen pairs in the order of the list, as the commands name them.
    fn targets(&self) -> Vec<Value> {
        let chosen = self.rows.iter().filter(|pair| self.chosen.contains(&pair.sides()));
        chosen.map(|pair| json!({"left": pair.left, "right": pair.right})).collect()
    }

    /// What was typed into a row is wanted, or given up.
    fn done(&mut self, cx: &Cx<'_>, keep: bool) {
        let Some(editing) = self.editing.take() else { return };
        let text = editing.text.trim().replace('−', "-");
        if !keep || text.is_empty() {
            return;
        }
        let Some(master) = cx.master() else { return };
        let direction = self.direction(cx);
        let (left, right) = &editing.row;
        if editing.column == 2 {
            let several = self.chosen.contains(&editing.row) && self.chosen.len() > 1;
            let targets = if several { self.targets() } else { vec![json!({"left": left, "right": right})] };
            if !several && self.rows.iter().any(|pair| pair.sides() == editing.row && trimmed(pair.value, 1) == text) {
                return;
            }
            let mut params = json!({"pairs": targets, "master": master, "direction": direction});
            // For one pair a number is its new value, also below zero; `+10` adds. For several the engine reads the text.
            let number = text.parse::<f64>().ok().filter(|number| number.is_finite() && !several && !text.starts_with('+'));
            if let Some(params) = params.as_object_mut() {
                match number {
                    Some(number) => params.insert("value".to_owned(), json!(number)),
                    None => params.insert("text".to_owned(), json!(text)),
                };
            }
            cx.run("kerning.setPairs", params);
        } else {
            let side = if editing.column == 0 { left } else { right };
            let (from, to) = (side.trim_start_matches('@'), text.trim_start_matches('@'));
            if from == to || to.is_empty() {
                return;
            }
            kern_pairs::rename_group(cx, direction, editing.column == 0, from, to);
            self.chosen.clear();
        }
    }

    fn delete(&mut self, cx: &Cx<'_>, everywhere: bool) {
        let (targets, Some(master)) = (self.targets(), cx.master()) else { return };
        if targets.is_empty() || self.follows.is_some() {
            return;
        }
        let direction = self.direction(cx);
        cx.run("kerning.deletePairs", json!({"pairs": targets, "master": master, "direction": direction, "allMasters": everywhere}));
        self.chosen.clear();
    }

    fn copy(&self, ui: &Ui, cx: &Cx<'_>) {
        let (targets, Some(master)) = (self.targets(), cx.master()) else { return };
        if targets.is_empty() {
            return;
        }
        let params = json!({"pairs": targets, "master": master, "direction": self.direction(cx)});
        let ctx = ui.ctx().clone();
        cx.look(move |session, _, _| match session.query("kerning.copyPairs", &params) {
            Ok(answer) => {
                let text = answer["text"].as_str()?;
                ctx.copy_text(text.to_owned());
                let count = answer["count"].as_u64().unwrap_or(0);
                let said = if count == 1 { "Copied 1 pair".to_owned() } else { format!("Copied {count} pairs") };
                Some(said)
            }
            Err(e) => Some(plain(&e)),
        });
    }

    /// While the list holds the keys: the arrows go through it, ⌫ deletes, and the clipboard is for pairs.
    fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, keys: Id) {
        // Pasted pairs have one place they fit, so the list takes them also when it was only just opened.
        if fresh(ui) && ui.is_enabled() {
            await_paste(ui, Awaited::KerningPairs);
            if let Some(text) = take_awaited(ui, Awaited::KerningPairs)
                && let Some(master) = cx.master()
            {
                kern_pairs::paste(cx, master, text);
            }
        }
        if !ui.memory(|memory| memory.has_focus(keys)) {
            return;
        }
        let away = ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !ui.max_rect().contains(at)));
        if away {
            ui.memory_mut(|memory| memory.surrender_focus(keys));
            return;
        }
        no_cut(ui);
        ui.memory_mut(|memory| memory.set_focus_lock_filter(keys, OWN_KEYS));
        if !fresh(ui) {
            return;
        }
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                Event::Key { key: key @ (Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight), pressed: true, .. } => {
                    let last = self.rows.len().saturating_sub(1);
                    let across = self.across.max(1);
                    let to = match way::key(key) {
                        Key::ArrowUp => self.current.checked_sub(across).unwrap_or(self.current),
                        Key::ArrowDown => self.current.saturating_add(across).min(last),
                        Key::ArrowLeft if across > 1 => self.current.saturating_sub(1),
                        Key::ArrowRight if across > 1 => self.current.saturating_add(1).min(last),
                        _ => continue,
                    };
                    self.choose(cx, to);
                    self.reveal = Some(to);
                }
                Event::Key { key: Key::Backspace | Key::Delete, pressed: true, modifiers, .. } => self.delete(cx, modifiers.alt),
                Event::Copy => self.copy(ui, cx),
                Event::Key { key: Key::Escape, pressed: true, .. } => {
                    self.open = None;
                    self.spread.forget();
                }
                Event::Paste(text) => {
                    if let Some(master) = cx.master() {
                        kern_pairs::paste(cx, master, text);
                    }
                }
                _ => {}
            }
        }
    }

    /// The count and the buttons under the list.
    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        ui.horizontal(|ui| {
            let room = (ui.available_width() - 2.0 * (size::control() + gap::xs())).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(room, size::control()), Sense::hover());
            let count = if self.chosen.len() > 1 {
                count!(self.chosen.len(), "{n} selected", "{n} selected", n = grouped(self.chosen.len() as u64))
            } else if self.rows.len() == self.total {
                own(grouped(self.total as u64))
            } else {
                fill!("{found} of {all}", found = grouped(self.rows.len() as u64), all = grouped(self.total as u64))
            };
            words(ui, Way::of(rect).rect(rect.with_min_x(rect.left() + gap::s())), count, Look::of(ui).quiet);
            let editable = self.follows.is_none();
            let pair = self.at_cursor(cx);
            if icon_button(ui, "plus", "Add the Pair at the Cursor", editable && pair.is_some())
                && fresh(ui)
                && let Some(pair) = pair
            {
                self.add(cx, pair);
            }
            if icon_button(ui, "minus", "Delete", editable && !self.chosen.is_empty()) && fresh(ui) {
                self.delete(cx, ui.input(|input| input.modifiers.alt));
            }
        });
    }

    /// The pair of the two letters at the cursor, each as its group where it has one.
    fn at_cursor(&self, cx: &Cx<'_>) -> Option<Sides> {
        let (tab, font) = (cx.tab()?, cx.font()?);
        let caret = tab.caret();
        let letters = &tab.lines().get(caret.line)?.letters;
        let direction = self.direction(cx);
        let side = |at: usize, first: bool| {
            let glyph = font.glyph(letters.get(at)?)?;
            Some(super::facing(glyph, direction, first).map_or_else(|| glyph.name.to_string(), |group| format!("@{group}")))
        };
        // With the cursor at an end of the line, the pair of its first or last two letters.
        let second = caret.at.min(letters.len().checked_sub(1)?).max(1);
        Some((side(second - 1, true)?, side(second, false)?))
    }

    /// Adds a pair with the value 0, or goes to the one there is, and opens its value.
    fn add(&mut self, cx: &Cx<'_>, pair: Sides) {
        let Some(master) = cx.master() else { return };
        let there = self.rows.iter().any(|row| row.left == pair.0 && row.right == pair.1);
        if !there {
            let direction = self.direction(cx);
            cx.run("kerning.setPairs", json!({"pairs": [{"left": pair.0, "right": pair.1}], "value": 0, "master": master, "direction": direction}));
        }
        // Found in the list once the engine has answered anew.
        self.from = None;
        self.wanted = Some(pair);
    }
}

/// How wide `words` are at `size`.
fn wide(ui: &Ui, words: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size), ui.visuals().text_color()).size().x
}

/// How many pairs of glyphs a row stands for.
fn covered_count(font: &Font, direction: &str, sides: [&String; 2]) -> u64 {
    let members = |side: &str, first: bool| match side.strip_prefix('@') {
        Some(group) => font.glyphs.iter().filter(|glyph| super::facing(glyph, direction, first) == Some(group)).count() as u64,
        None => 1,
    };
    members(sides[0], true).saturating_mul(members(sides[1], false))
}

/// Opens a tab with every pair of glyphs the row stands for.
fn all_glyphs(cx: &Cx<'_>, pair: &Pair, direction: &str) {
    let params = json!({"left": pair.left, "right": pair.right, "direction": direction});
    let master = cx.master().map(str::to_owned);
    cx.look(move |session, desk, stand| {
        let answer = match session.query("kerning.expandPair", &params) {
            Ok(answer) => answer,
            Err(e) => return Some(plain(&e)),
        };
        let lines = answer["lines"].as_array().into_iter().flatten();
        let mut lines =
            lines.map(|line| -> Vec<String> { line.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect() });
        let id = desk.add(lines.next()?)?;
        let tab = desk.tab_mut(id)?;
        for line in lines {
            let last = tab.lines().len().saturating_sub(1);
            tab.set_caret(glyphcraft_kit::Caret { line: last, at: usize::MAX });
            tab.new_line();
            tab.insert(line);
        }
        for at in 0..tab.lines().len() {
            if let Some(line) = tab.line_mut(at) {
                line.master.clone_from(&master);
            }
        }
        stand.front = Front::Tab(id);
        None
    });
}

/// The direction a tab is read in, as a place of [`DIRECTIONS`]: as it says, else by the first letter with a direction in the line
/// with the cursor.
fn way(tab: &Tab, font: &Font) -> usize {
    match tab.direction {
        Reads::LeftToRight => 0,
        Reads::RightToLeft => RIGHT_TO_LEFT,
        Reads::TopToBottom => VERTICAL,
        Reads::Automatic => {
            let line = tab.lines().get(tab.caret().line).or_else(|| tab.lines().first());
            let letters = line.into_iter().flat_map(|line| &line.letters);
            let mut signs = letters.map(|name| bidi::char_of(font, &Item::Glyph { name: Arc::from(name.as_str()), typed: None }, None));
            if signs.find(|sign| sign.is_alphabetic()).is_some_and(bidi::is_strong_rtl) { RIGHT_TO_LEFT } else { 0 }
        }
    }
}

/// The directions the font has pairs in, as places of [`DIRECTIONS`]; the first of them for a font without any.
fn directions(cx: &Cx<'_>) -> Vec<usize> {
    let Some(font) = cx.font() else { return vec![0] };
    let kerning = &font.kerning;
    let columns = cx.tab().is_some_and(|tab| tab.direction == Reads::TopToBottom);
    let has = [!kerning.ltr.is_empty(), !kerning.rtl.is_empty(), !kerning.vertical.is_empty() || columns];
    let there: Vec<usize> = has.into_iter().enumerate().filter_map(|(at, has)| has.then_some(at)).collect();
    if there.is_empty() { vec![0] } else { there }
}

/// The glyphs *Selected Glyphs* means: the open letter, or those selected in the Glyphs view.
fn selected(cx: &Cx<'_>) -> Vec<String> {
    match cx.tab() {
        Some(tab) => tab.open_letter().map(str::to_owned).into_iter().collect(),
        None => cx.stand.picked.iter().cloned().collect(),
    }
}
