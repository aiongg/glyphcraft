//! A list to pick from: a search, tabs, rows with a box to tick and how much of each there is, and a place beside it for what
//! the row in hand holds. Only the search field, the tabs and the list are stops for Tab; ↑ and ↓ go through the rows, Space
//! ticks, and Return and Esc stay with the dialog.

use std::collections::BTreeSet;

use egui::{Align2, Color32, FontId, Key, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, fresh, words, words_as_in, words_in};
use glyphcraft_kit::engine::language_list::folded;
use glyphcraft_kit::tongue::{self, Label, ours, own, t, told, told_as};
use glyphcraft_kit::{Look, Way, gap, icons, size};

use super::{Stop, Tabs, edge, grouped, shows, stop};
use crate::fields::{self, Cursor};
use crate::form::room_for;

/// The side of a box to tick, and of the ✓ in it.
pub(super) const BOX: f32 = 14.0;
const TICK: f32 = 12.0;
/// How many rows Page Up and Page Down go.
const PAGE: usize = 12;

/// What stands at the end of a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Count {
    #[default]
    None,
    /// How many there are of how many: `71/77`, or ✓ for all.
    Of(u64, u64),
    Number(u64),
    /// A text of the app in English; with [`PickList::plain_end`] a name out of a font.
    Words(String),
}

impl Count {
    pub fn words(&self) -> Label<'static> {
        match self {
            Count::None => own(""),
            Count::Of(has, of) => own(format!("{}/{}", grouped(*has), grouped(*of))),
            Count::Number(number) => own(grouped(*number)),
            Count::Words(words) => told_as(words),
        }
    }

    pub(super) fn is_complete(&self) -> bool {
        matches!(self, Count::Of(has, of) if has >= of && *of > 0)
    }
}

/// One row.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub id: String,
    /// A name out of a font, a time; or a text of the app in English, in a list that is [`PickList::named_by_app`].
    pub name: String,
    /// What stands after the name, in gray: of the same kind.
    pub note: String,
    /// What the search looks through, as `folded` gives it; the name when it is empty.
    pub find: String,
    /// The place of its tab.
    pub tab: usize,
    /// The heading it stands under while nothing is searched for: a text of the app in English.
    pub group: String,
    pub count: Count,
    /// It is there already: ticked in gray, for good.
    pub fixed: bool,
    /// Why it can't be ticked, in English: it is gray, and this stands under the pointer. Empty when it can.
    pub lacks: String,
}

impl Entry {
    /// Whether a person ticks it.
    fn free(&self) -> bool {
        !self.fixed && self.lacks.is_empty()
    }

    /// Its name as a text of the app, for a list that is [`PickList::named_by_app`]. `Serbian (Latin)` is made of two.
    pub fn app_name(&self) -> Label<'_> {
        let whole = ours(&self.name);
        let parts = self.name.strip_suffix(')').and_then(|name| name.split_once(" (")).filter(|_| whole.shown() == whole.english());
        parts.map_or(whole, |(name, more)| own(format!("{} ({})", ours(name), ours(more))))
    }

    /// Its note as a text of the app: one text, or several names such as `Dutch, French`.
    fn app_note(&self) -> Label<'_> {
        let whole = told_as(&self.note);
        if whole.shown() != whole.english() || !self.note.contains(", ") {
            return whole;
        }
        own(self.note.split(", ").map(told).collect::<Vec<_>>().join(", "))
    }

    /// What stands at its end, where `plain` says that words there are its name.
    fn end(&self, plain: bool) -> Label<'_> {
        match &self.count {
            Count::Words(name) if plain => own(name),
            count => count.words(),
        }
    }
}

/// How high the rows are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rows {
    #[default]
    Plain,
    /// For a word of a font in the place of the name.
    Tall,
    /// For a large word of a font.
    Sample,
}

/// The places a dialog fills.
#[derive(Default)]
pub struct Fill<'f> {
    beside: Option<&'f mut dyn FnMut(&mut Ui, &Entry)>,
    picture: Option<&'f mut dyn FnMut(&mut Ui, &Entry)>,
}

impl<'f> Fill<'f> {
    /// What stands beside the list, about the row in hand.
    pub fn beside(self, show: &'f mut dyn FnMut(&mut Ui, &Entry)) -> Fill<'f> {
        Fill { beside: Some(show), ..self }
    }

    /// What stands in a row in the place of its name and note, such as a sample.
    pub fn picture(self, show: &'f mut dyn FnMut(&mut Ui, &Entry)) -> Fill<'f> {
        Fill { picture: Some(show), ..self }
    }
}

/// The list, with what is typed, ticked and in hand.
pub struct PickList {
    entries: Vec<Entry>,
    /// Their names as the search compares them.
    names: Vec<String>,
    tabs: &'static [&'static str],
    searched: bool,
    ticks: bool,
    most: usize,
    rows: Rows,
    narrow: bool,
    row_ticks: bool,
    by_keys: bool,
    plain_end: bool,
    app_names: bool,
    /// Only as high as its rows, with this much left under it.
    leaving: Option<f32>,
    tab: usize,
    find: String,
    cursor: Cursor,
    ticked: BTreeSet<String>,
    /// The place of the row in hand.
    now: Option<usize>,
    /// The row in hand is still to be brought into view.
    reveal: bool,
    /// How far the rows are scrolled, and how much of them is seen.
    seen: (f32, f32),
    /// The keys are still to be taken, by a list that comes after its dialog has opened.
    takes: bool,
}

impl Default for PickList {
    fn default() -> PickList {
        PickList::new(Vec::new())
    }
}

enum Line<'a> {
    Heading(&'a str),
    Row(usize),
}

impl PickList {
    pub fn new(entries: Vec<Entry>) -> PickList {
        PickList {
            names: entries.iter().map(|entry| folded(&entry.name)).collect(),
            entries,
            tabs: &[],
            searched: false,
            ticks: true,
            most: usize::MAX,
            rows: Rows::Plain,
            narrow: false,
            row_ticks: false,
            by_keys: false,
            plain_end: false,
            app_names: false,
            leaving: None,
            tab: 0,
            find: String::new(),
            cursor: Cursor::default(),
            ticked: BTreeSet::new(),
            now: None,
            reveal: false,
            seen: (0.0, 0.0),
            takes: false,
        }
    }

    /// A search above the list, through the entries of all tabs. The cursor is in it at first.
    pub fn searched(self) -> PickList {
        PickList { searched: true, ..self }
    }

    /// Tabs above the list, one for each kind of entry.
    pub fn tabs(self, tabs: &'static [&'static str]) -> PickList {
        PickList { tabs, ..self }
    }

    pub fn rows(self, rows: Rows) -> PickList {
        PickList { rows, ..self }
    }

    /// A click anywhere in a row ticks it.
    pub fn row_ticks(self) -> PickList {
        PickList { row_ticks: true, ..self }
    }

    /// The row in hand is marked only while the keys go through the list.
    pub fn marked_by_keys(self) -> PickList {
        PickList { by_keys: true, ..self }
    }

    /// What stands at the end of a row is its name, in the words of the window.
    pub fn plain_end(self) -> PickList {
        PickList { plain_end: true, ..self }
    }

    /// The names and notes are texts of the app, kept in English, such as the names of languages.
    pub fn named_by_app(self) -> PickList {
        PickList { app_names: true, ..self }
    }

    /// Takes the keys when it is first shown: for a list that comes after its dialog has opened.
    pub fn taking_keys(self) -> PickList {
        PickList { takes: true, ..self }
    }

    /// A narrow list of short names, with much beside it.
    pub fn narrow(self) -> PickList {
        PickList { narrow: true, ..self }
    }

    /// As high as its rows, with `foot` left under it for what follows.
    pub fn leaving(self, foot: f32) -> PickList {
        PickList { leaving: Some(foot), ..self }
    }

    /// Changes what stands at the end of the row `id`.
    pub fn set_count(&mut self, id: &str, count: Count) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.count = count;
        }
    }

    /// Makes the row `id` gray and unticked, because of `why`.
    pub fn set_lacking(&mut self, id: &str, why: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.lacks = why.to_owned();
            entry.count = Count::None;
            self.ticked.remove(id);
        }
    }

    /// Without boxes: one row is taken by being in hand.
    pub fn one(self) -> PickList {
        PickList { ticks: false, ..self }
    }

    /// No more than `most` can be ticked.
    pub fn most(self, most: usize) -> PickList {
        PickList { most, ..self }
    }

    /// Goes on from `before`, which was shown while the entries were fetched: what was typed stays, and so does the cursor.
    pub fn after(mut self, before: PickList) -> PickList {
        if !before.find.is_empty() {
            self.now = None;
        }
        PickList { find: before.find, cursor: before.cursor, ..self }
    }

    /// Ticks these; ids no entry has are left out. The first of them is in hand, so that one sees that something is ticked.
    pub fn ticking(mut self, ids: impl IntoIterator<Item = String>) -> PickList {
        let asked: BTreeSet<String> = ids.into_iter().collect();
        self.ticked =
            self.entries.iter().filter(|entry| entry.free() && asked.contains(&entry.id)).map(|entry| entry.id.clone()).take(self.most).collect();
        self.now = self.entries.iter().position(|entry| self.ticked.contains(&entry.id));
        if let Some(tab) = self.now().map(|entry| entry.tab) {
            self.tab = tab;
            self.reveal = true;
        }
        self
    }

    /// The ids of what is ticked. What was there already is not among them.
    pub fn ticked(&self) -> &BTreeSet<String> {
        &self.ticked
    }

    /// The row in hand.
    pub fn now(&self) -> Option<&Entry> {
        self.entries.get(self.now?)
    }

    /// Empties the search; `false` when it was empty. For Esc.
    pub fn clear_search(&mut self) -> bool {
        let typed = !self.find.is_empty();
        self.find.clear();
        self.reveal |= typed;
        typed
    }

    fn name_of<'e>(&self, entry: &'e Entry) -> Label<'e> {
        if self.app_names { entry.app_name() } else { own(&entry.name) }
    }

    fn lines(&self) -> Vec<Line<'_>> {
        let find = folded(self.find.trim());
        let mut lines = Vec::new();
        let mut heading = "";
        if find.is_empty() {
            for (at, entry) in self.entries.iter().enumerate().filter(|(_, entry)| self.tabs.is_empty() || entry.tab == self.tab) {
                if entry.group != heading {
                    heading = &entry.group;
                    lines.push(Line::Heading(heading));
                }
                lines.push(Line::Row(at));
            }
            return lines;
        }
        // In each tab the exact name comes first, then those that begin with it. A name is found as it shows too.
        let translated = self.app_names && !tongue::with(|tongue| tongue.is_english());
        let mut found: Vec<(usize, u8, usize)> = Vec::new();
        for (at, (entry, name)) in self.entries.iter().zip(&self.names).enumerate() {
            let shown = translated.then(|| folded(&entry.app_name())).filter(|shown| shown.contains(&find));
            if shown.is_some() || name.contains(&find) || entry.find.contains(&find) {
                let close = |name: &str| glyphcraft_glyphquery::closeness(name, &find);
                found.push((entry.tab, shown.map_or(close(name), |shown| close(&shown).min(close(name))), at));
            }
        }
        found.sort_unstable();
        let mut tab = None;
        for (own, _, at) in found {
            if tab != Some(own) {
                tab = Some(own);
                lines.extend(self.tabs.get(own).map(|name| Line::Heading(name)));
            }
            lines.push(Line::Row(at));
        }
        lines
    }

    fn turn(&mut self, at: usize) {
        let Some(entry) = self.entries.get(at).filter(|entry| self.ticks && entry.free()) else { return };
        if !self.ticked.remove(&entry.id) && self.ticked.len() < self.most {
            self.ticked.insert(entry.id.clone());
        }
    }

    /// Shows it in all the room there is. With something beside it, the list keeps its height whatever it holds; alone, it is as
    /// high as its rows.
    pub fn show(&mut self, ui: &mut Ui, fill: Fill<'_>) {
        let before = self.find.clone();
        if self.searched {
            fields::searching(ui, "Search", &mut self.find, "Search", &self.cursor, ui.available_width());
        }
        if !self.tabs.is_empty() {
            // The search looks through all of them, so none is in hand then.
            let now = self.find.trim().is_empty().then_some(self.tab);
            if let Some(tab) = Tabs::new("Show", self.tabs, now).show(ui) {
                self.tab = tab;
                self.find.clear();
                self.now = None;
            }
        }
        let rows: Vec<Option<usize>> = self.lines().iter().map(|line| if let Line::Row(at) = line { Some(*at) } else { None }).collect();
        if self.now.is_none() || (self.find != before && !rows.contains(&self.now)) {
            self.now = rows.iter().find_map(|row| *row);
        }
        self.reveal |= self.find != before;
        let row = match self.rows {
            Rows::Plain => size::control(),
            Rows::Tall => size::tall(),
            Rows::Sample => size::sample(),
        };
        let all = rows.len().max(1) as f32 * row + 2.0 * gap::xs();
        let height = match self.leaving {
            Some(foot) => all.min((room_for(ui, all + foot) - foot).max(row)),
            None => room_for(ui, if fill.beside.is_some() { size::LISTED } else { all }),
        };
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let look = Look::of(ui);
        ui.painter().rect_filled(whole, size::RADIUS, look.paper);
        let keys = stop(ui, ui.scope_id().with("rows to pick"), whole);
        if self.takes && fresh(ui) {
            self.takes = false;
            keys.take(ui, false);
        }
        self.keys(ui, &keys, &rows, row);

        let Fill { beside, picture } = fill;
        let share = size::PICKED / (size::PICKED + size::BESIDE);
        let way = Way::of(whole);
        let split = match beside {
            Some(_) if self.narrow => whole.left() + size::DATES,
            Some(_) => whole.left() + (whole.width() * share).round(),
            None => whole.right(),
        };
        let place = way.rect(Rect::from_min_max(whole.min, pos2(split, whole.bottom())).shrink(gap::xs()));
        let mut list = ui.new_child(UiBuilder::new().max_rect(place).id_salt("rows"));
        self.list(&mut list, &keys, row, picture);
        if let Some(beside) = beside {
            ui.painter().vline(way.x(split), whole.y_range(), look.rule());
            let place = way.rect(Rect::from_min_max(pos2(split, whole.top()), whole.max).shrink2(vec2(gap::l(), gap::m())));
            let mut inner = ui.new_child(UiBuilder::new().max_rect(place).id_salt("beside"));
            inner.set_clip_rect(place.expand2(vec2(gap::m(), 0.0)).intersect(ui.clip_rect()));
            if let Some(entry) = self.now() {
                inner.push_id(&entry.id, |ui| beside(ui, entry));
            }
        }
        edge(ui, whole, keys.ring);
    }

    /// ↓ in the search goes on into the list.
    fn keys(&mut self, ui: &Ui, keys: &Stop, rows: &[Option<usize>], row: f32) {
        if !fresh(ui) {
            return;
        }
        if !keys.has {
            if self.searched && ui.ctx().text_edit_focused() && ui.input(|input| input.key_pressed(Key::ArrowDown)) {
                keys.take(ui, true);
                self.reveal = true;
            }
            return;
        }
        let spoken = self.now().map(|entry| format!("{} {}", self.name_of(entry), entry.end(self.plain_end)));
        ui.interact(Rect::NOTHING, keys.id.with("spoken"), Sense::HOVER)
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken.clone().unwrap_or_default()));
        let places: Vec<usize> = rows.iter().filter_map(|row| *row).collect();
        let last = places.len().saturating_sub(1);
        let at = self.now.and_then(|now| places.iter().position(|place| *place == now));
        let mut to = at;
        ui.input(|input| {
            for (key, step) in [(Key::ArrowDown, 1), (Key::PageDown, PAGE)] {
                to = (0..input.num_presses(key)).fold(to, |to, _| Some(to.map_or(0, |to| to.saturating_add(step).min(last))));
            }
            for (key, step) in [(Key::ArrowUp, 1), (Key::PageUp, PAGE)] {
                to = (0..input.num_presses(key)).fold(to, |to, _| Some(to.map_or(0, |to| to.saturating_sub(step))));
            }
            if input.key_pressed(Key::Home) {
                to = Some(0);
            }
            if input.key_pressed(Key::End) {
                to = Some(last);
            }
        });
        if to != at {
            keys.take(ui, true);
            self.now = to.and_then(|to| places.get(to)).copied();
            self.reveal = true;
        }
        if ui.input(|input| input.key_pressed(Key::Space))
            && let Some(now) = self.now
        {
            self.turn(now);
        }
        if self.reveal && self.seen.1 < row {
            ui.ctx().request_repaint();
        }
    }

    fn list(&mut self, ui: &mut Ui, keys: &Stop, high: f32, mut picture: Option<&mut dyn FnMut(&mut Ui, &Entry)>) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let look = Look::of(ui);
        let mut taken = None;
        let mut ticked = None;
        let lines = self.lines();
        let mut area = ScrollArea::vertical().id_salt((self.tab, &self.find)).auto_shrink(false);
        let (offset, room) = self.seen;
        // A pass that only measures has a scroll area of its own.
        let real = fresh(ui);
        if real
            && self.reveal
            && room >= high
            && let Some(at) = lines.iter().position(|line| matches!(line, Line::Row(at) if Some(*at) == self.now))
        {
            // The heading over the first row comes with it.
            let first = at.checked_sub(1).filter(|before| matches!(lines.get(*before), Some(Line::Heading(_)))).unwrap_or(at);
            let (top, bottom) = (first as f32 * high, (at as f32 + 1.0) * high);
            if top < offset {
                area = area.vertical_scroll_offset(top);
            } else if bottom > offset + room {
                area = area.vertical_scroll_offset(bottom - room);
            }
        }
        if lines.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
            if !self.entries.is_empty() {
                words(ui, rect.shrink2(vec2(gap::s(), 0.0)), "Nothing found", look.quiet);
            }
            return;
        }
        let out = area.show_rows(ui, high, lines.len(), |ui, seen| {
            for line in lines.get(seen).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
                let inner = rect.shrink2(vec2(gap::s(), 0.0));
                let way = Way::of(rect);
                let at = match line {
                    Line::Heading(name) => {
                        let low = inner.with_min_y(inner.top() + gap::xs());
                        words_as_in(ui, low, told_as(name), Face::Bold, size::SMALL, look.quiet, Align2::LEFT_CENTER);
                        continue;
                    }
                    Line::Row(at) => *at,
                };
                let Some(entry) = self.entries.get(at) else { continue };
                let (named, end) = (self.name_of(entry), entry.end(self.plain_end));
                let on = entry.fixed || self.ticked.contains(&entry.id);
                let response = ui.interact(rect, keys.id.with(at), Sense::CLICK);
                response.widget_info(|| {
                    let role = if self.ticks { Role::CheckBox } else { Role::ListItem };
                    let said = if entry.count.is_complete() { t("complete") } else { end.shown() };
                    WidgetInfo::selected(role, entry.free(), on, format!("{named} {said}"))
                });
                if self.now == Some(at) && (keys.ring || !self.by_keys) {
                    ui.painter().rect_filled(rect, size::RADIUS, look.chosen);
                } else if response.hovered() && entry.lacks.is_empty() {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                let mut left = inner.left();
                if self.ticks {
                    tick(ui, Rect::from_center_size(way.pos(pos2(left + BOX / 2.0, rect.center().y)), vec2(BOX, BOX)), on, !entry.free());
                    left += BOX + gap::s();
                    if response.clicked() && (self.row_ticks || response.interact_pointer_pos().is_some_and(|pointer| way.x(pointer.x) < left)) {
                        ticked = Some(at);
                    }
                }
                if response.clicked() {
                    taken = Some(at);
                }
                let right = at_end(ui, inner, entry, &end, self.plain_end);
                let place = way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2((right - gap::s()).max(left), rect.bottom())));
                match &mut picture {
                    Some(picture) => {
                        let mut own = ui.new_child(UiBuilder::new().max_rect(place).id_salt(("picture", at)));
                        own.set_clip_rect(place.intersect(ui.clip_rect()));
                        picture(&mut own, entry);
                    }
                    None => {
                        let note = if self.app_names { entry.app_note() } else { own(&entry.note) };
                        let cut = name(ui, place, &named, &note, if entry.lacks.is_empty() { look.text } else { look.pale });
                        if !entry.lacks.is_empty() {
                            response.on_hover_text(told(&entry.lacks));
                        } else if cut {
                            response.on_hover_text(if note.is_empty() { named.shown().to_owned() } else { format!("{named}\n{note}") });
                        }
                    }
                }
            }
        });
        let seen = (out.state.clamped_offset().y, out.inner_rect.height());
        drop(lines);
        if real {
            self.reveal &= room < high;
            self.seen = seen;
        }
        if let Some(at) = taken {
            self.now = Some(at);
            keys.take(ui, false);
        }
        if let Some(at) = ticked {
            self.turn(at);
        }
    }
}

/// The name, in `ink`, and the note of a row; `true` when they had to be cut. A note in a script the app has no letters for is left
/// out.
fn name(ui: &Ui, place: Rect, name: &Label<'_>, note: &Label<'_>, ink: Color32) -> bool {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let wide = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), look.text).size().x;
    let long = wide(name);
    words(ui, place, name, ink);
    let rest = Way::of(place).rect(place.with_min_x((place.left() + long + gap::s()).min(place.right())));
    if note.is_empty() || !shows(ui, rest, note) {
        return long > place.width();
    }
    if rest.width() > gap::l() {
        words(ui, rest, note, look.quiet);
    }
    long + gap::s() + wide(note) > place.width()
}

/// What stands at the end of a row; gives where it begins, counted from the left.
fn at_end(ui: &Ui, inner: Rect, entry: &Entry, words: &Label<'_>, plain: bool) -> f32 {
    let look = Look::of(ui);
    let way = Way::of(inner);
    if entry.count.is_complete() {
        let sign = Rect::from_min_max(pos2(inner.right() - size::ICON, inner.top()), inner.max);
        icons::paint(ui.painter(), way.pos(sign.center()), "check", size::ICON, look.quiet);
        return sign.left();
    }
    if words.is_empty() {
        return inner.right();
    }
    let (font, ink) = if plain { (FontId::proportional(size::WORDS), look.text) } else { (FontId::proportional(size::SMALL), look.quiet) };
    let wide = ui.painter().layout_no_wrap(words.shown().to_owned(), font.clone(), ink).size().x.ceil().min(inner.width() * 0.5);
    let place = inner.with_min_x(inner.right() - wide);
    words_in(ui, way.rect(place), words, font, ink, Align2::RIGHT_CENTER);
    place.left()
}

/// The box to tick; gray when it is `fixed`.
pub(super) fn tick(ui: &Ui, place: Rect, on: bool, fixed: bool) {
    let look = Look::of(ui);
    if !on {
        let edge = if fixed { look.pale } else { look.quiet };
        ui.painter().rect_stroke(place, gap::xs(), Stroke::new(1.0, edge), StrokeKind::Inside);
        return;
    }
    let ground = if fixed { look.pale } else { look.fill };
    ui.painter().rect_filled(place, gap::xs(), ground);
    icons::paint(ui.painter(), place.center(), "check", TICK, look.on_hold);
}

/// The head of what stands beside a list: a name, and a line about it.
pub fn head<'l, 'm>(ui: &mut Ui, name: impl Into<Label<'l>>, note: impl Into<Label<'m>>) {
    let name = name.into();
    ui.spacing_mut().item_spacing.y = 0.0;
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    words_as_in(ui, rect, &name, Face::Bold, size::TITLE, look.text, Align2::LEFT_CENTER);
    response.on_hover_text(name.shown());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::ICON), Sense::hover());
    words(ui, rect, note, look.quiet);
    ui.add_space(gap::m());
}
