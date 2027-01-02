//! The page Sample Texts of 22.2.2 Settings: the lists of ready texts and, below them, the words of each language; at the
//! right one text per row, set in the letters of the font and edited in place.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use egui::{Align, Align2, FontId, Key, Modifiers, Rect, Response, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_engine_core::sample_strings::{as_text, default_groups};
use glyphcraft_kit::controls::{Typed, field_in_place, fresh, icon_button, words, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::preview_shapers::{PreviewPlace, text_shaper};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::state::Features;
use glyphcraft_kit::{Cx, Label, Look, Value, Way, gap, json, ours, own, plain, size, t, told_as, way};
use glyphcraft_textlayout::layout::{Options, layout};
use glyphcraft_textlayout::preview::base_is_rtl;
use glyphcraft_textlayout::{Charmap, Direction, LENGTH_RANGE, MAX_ITEMS, PreviewShaper, Shaping, Text, parse_with, tag};
use glyphcraft_widgets::side_list::order;
use glyphcraft_widgets::{Asked, Beside, asked};

/// The column of the lists, one of its rows, and the foot with + and −.
const LISTS: f32 = 188.0;
const NARROW_LISTS: f32 = 150.0;
const LIST_ROW: f32 = 28.0;
const FOOT: f32 = 40.0;
/// A row of the texts, and how large its letters are.
const ROW: f32 = 41.0;
const LETTERS: f32 = 26.0;
/// The most letters of a row that are drawn: more are not seen.
const DRAWN: usize = 120;
/// The words of a language that have to be in the font's letters for its list to be offered.
const PROBED: usize = 60;
/// The most rows that are kept as they were set.
const KEPT: usize = 400;

/// Which list is shown.
#[derive(Clone, Default, PartialEq)]
enum Of {
    /// A list of ready texts, by its place.
    #[default]
    First,
    Group(usize),
    /// The words of a language, or a list of words of one's own, by its id.
    Words(String),
}

/// A row in the letters of the font, in font units.
struct Letters {
    em: u16,
    length: f64,
    /// Whether the text itself reads from the right.
    rtl: bool,
    /// Each outline with its place.
    drawn: Vec<(Arc<BezPath>, [f64; 2])>,
}

/// The rows that were set, and the font, its revision and the master they were set in.
#[derive(Default)]
struct Rows {
    of: Option<(u64, u64, String, bool)>,
    rows: HashMap<String, Option<Rc<Letters>>>,
}

#[derive(Default)]
struct Told {
    /// Kept in English.
    words: String,
    /// The list to show after a list was added or removed.
    show: Option<usize>,
    /// The changes of the lists since the window opened, for Undo, and those taken back, for Redo.
    back: Vec<Step>,
    forth: Vec<Step>,
}

/// The two settings of the lists, the ready texts and the words, as they are stored.
type Stored = [Value; 2];

/// The lists before a change and after it.
type Step = (Stored, Stored);

/// The most changes that can be taken back.
const STEPS: usize = 100;

fn stored(session: &mut Session) -> Stored {
    ["sampleStrings.groups", "words.lists"].map(|id| {
        let mut reply = session.execute("settings.get", &json!({ "id": id })).unwrap_or_default();
        reply.get_mut("value").map(Value::take).unwrap_or_default()
    })
}

/// The names of the lists of ready texts, in their order.
fn list_names(session: &mut Session) -> Vec<String> {
    let listed = session.execute("settings.listSampleStrings", &json!({})).unwrap_or_default();
    let groups = listed.get("groups").and_then(Value::as_array).into_iter().flatten();
    groups.map(|group| group.get("name").and_then(Value::as_str).unwrap_or_default().to_owned()).collect()
}

/// What is known of the font in front: its letters by character, and the word lists it can show.
struct Known {
    font: u64,
    revision: u64,
    map: Charmap,
    /// The lists answer the ids were read from, and the ids of the lists the font has letters for.
    of: Option<Rc<Value>>,
    covered: Vec<String>,
}

#[derive(Default)]
pub struct SampleTexts {
    lists: Asked,
    words: Asked,
    chosen: Of,
    /// The row that is typed in, and its text.
    typing: Option<(usize, String)>,
    /// The list whose name is typed, and the name.
    naming: Option<(usize, String)>,
    known: Option<Known>,
    /// What the rows are shaped with; `None` for a font whose features can't be compiled.
    shaper: Beside<Option<Arc<PreviewShaper>>>,
    rows: Rows,
    told: Rc<RefCell<Told>>,
    /// The row that is dragged to another place, and the list it is in.
    moving: Option<(Of, usize)>,
}

/// How near the edge of the rows a held row scrolls them, and by how much in a frame.
const EDGE: f32 = 24.0;
const STEP_AT_EDGE: f32 = 6.0;

/// A list of the left column.
struct Entry {
    of: Of,
    name: String,
    /// It came with the app, not from the person.
    ready: bool,
}

impl Entry {
    fn label(&self) -> Label<'_> {
        if self.ready { ours(&self.name) } else { own(&self.name) }
    }
}

/// Whether the app gave a list of ready texts that name.
fn is_ready_name(name: &str) -> bool {
    static READY: OnceLock<Vec<String>> = OnceLock::new();
    READY.get_or_init(|| default_groups().into_iter().map(|group| group.name).collect()).iter().any(|ready| ready == name)
}

impl SampleTexts {
    /// Another page is shown.
    pub fn leave(&mut self) {
        (self.typing, self.naming) = (None, None);
        self.moving = None;
        self.told.borrow_mut().words.clear();
    }

    /// The window went: what was done in it stays.
    pub fn closed(&mut self) {
        self.leave();
        let mut told = self.told.borrow_mut();
        told.back.clear();
        told.forth.clear();
    }

    pub fn has_step(&self, back: bool) -> bool {
        let told = self.told.borrow();
        !if back { &told.back } else { &told.forth }.is_empty()
    }

    /// Takes the last change of the lists back, or makes it again.
    pub fn step(&mut self, back: bool, cx: &Cx<'_>) {
        (self.typing, self.naming) = (None, None);
        let told = Rc::clone(&self.told);
        let chosen = match self.chosen {
            Of::Group(at) => Some(at),
            _ => None,
        };
        cx.work(move |session, _, _| {
            let mut told = told.borrow_mut();
            let (before, after) = if back { told.back.pop() } else { told.forth.pop() }?;
            let (from, to) = if back { (&after, &before) } else { (&before, &after) };
            // Changed from elsewhere since: that change is not ours to overwrite.
            if stored(session) != *from {
                told.back.clear();
                told.forth.clear();
                told.words = "The lists were changed elsewhere. There is nothing to take back.".to_owned();
                return None;
            }
            let [groups, words] = to;
            // The list that is shown stays shown where the step brings it to another place.
            let name = chosen.and_then(|at| list_names(session).into_iter().nth(at));
            match session.execute("settings.restoreTextLists", &json!({ "sampleStrings": groups, "wordLists": words })) {
                Ok(_) => {
                    told.words.clear();
                    let now = name.and_then(|name| list_names(session).iter().position(|other| *other == name));
                    told.show = now.filter(|now| Some(*now) != chosen);
                    if back { &mut told.forth } else { &mut told.back }.push((before, after));
                }
                Err(e) => told.words = plain(&e),
            }
            asked::settings_changed();
            None
        });
    }

    /// Esc: `true` when a field took it.
    pub fn escape(&mut self) -> bool {
        let typed = self.typing.take().is_some();
        self.naming.take().is_some() || typed
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let groups = self.lists.get_of_app(ui, cx, "settings.listSampleStrings", &json!({}));
        let words = self.words.get_of_app(ui, cx, "settings.listWordLists", &json!({}));
        // A list that was added is shown once the answer has it: an answer can be one frame older than the command.
        let count = groups.as_ref().and_then(|groups| groups.get("groups")?.as_array()).map_or(0, Vec::len);
        let added = self.told.borrow().show.filter(|at| *at < count);
        if let Some(at) = added {
            self.told.borrow_mut().show = None;
            self.chosen = Of::Group(at);
            self.typing = None;
        }
        let (Some(groups), Some(words)) = (groups, words) else { return };
        let ready_changed = groups.get("resettable").and_then(Value::as_bool) == Some(true);
        self.learn(cx, &words.value);
        let strings = |list: &Value, key: &str| -> Vec<String> {
            list.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
        };
        let name = |list: &Value| list.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let groups: Vec<&Value> = groups.get("groups").and_then(Value::as_array).into_iter().flatten().collect();
        let ready = groups.iter().enumerate().map(|(at, group)| {
            let name = name(group);
            Entry { of: Of::Group(at), ready: is_ready_name(&name), name }
        });
        let ready: Vec<Entry> = ready.collect();
        let all_words: Vec<&Value> = words.get("lists").and_then(Value::as_array).into_iter().flatten().collect();
        let flag = |list: &Value, key: &str| list.get(key).and_then(Value::as_bool) == Some(true);
        let offered = |list: &&&Value| {
            let id = list.get("id").and_then(Value::as_str).unwrap_or_default();
            let covered = self.known.as_ref().is_none_or(|known| known.covered.iter().any(|one| one == id));
            !flag(list, "removed") && (covered || !flag(list, "builtIn") || flag(list, "changed"))
        };
        let languages: Vec<Entry> = all_words
            .iter()
            .filter(offered)
            .map(|list| {
                let id = list.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
                Entry { of: Of::Words(id), name: name(list), ready: flag(list, "builtIn") }
            })
            .collect();
        // What is chosen is there, else the first list.
        if !ready.iter().chain(&languages).any(|entry| entry.of == self.chosen) {
            self.chosen = ready.first().or_else(|| languages.first()).map_or(Of::First, |entry| entry.of.clone());
        }
        let texts = match &self.chosen {
            Of::Group(at) => groups.get(*at).map(|group| strings(group, "strings")),
            Of::Words(id) => all_words.iter().find(|list| list.get("id").and_then(Value::as_str) == Some(id)).map(|list| strings(list, "words")),
            Of::First => None,
        };
        let changed = ready_changed || all_words.iter().any(|list| flag(list, "removed") || flag(list, "changed"));

        let all = ui.max_rect();
        let wide = if all.width() < 560.0 { NARROW_LISTS } else { LISTS };
        let way = Way::of(all);
        let left = Rect::from_min_size(all.min, vec2(wide, all.height()));
        let right = Rect::from_min_max(pos2(left.right(), all.top()), all.max);
        // The texts first: a field there gives its text back before a click in the lists shows other ones.
        if let Some(texts) = texts {
            self.texts(ui, cx, way.rect(right).shrink2(vec2(20.0, 14.0)), &texts);
        }
        self.column(ui, cx, way.rect(left), (&ready, &languages), changed);
    }

    /// Reads the letters of the font, and which word lists it can show, when the font or the lists changed.
    fn learn(&mut self, cx: &Cx<'_>, lists: &Rc<Value>) {
        let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else {
            self.known = None;
            return;
        };
        if self.known.as_ref().is_none_or(|known| (known.font, known.revision) != (doc.id, doc.revision)) {
            self.known = Some(Known { font: doc.id, revision: doc.revision, map: Charmap::new(font), of: None, covered: Vec::new() });
        }
        let Some(known) = &mut self.known else { return };
        if known.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, lists)) {
            return;
        }
        let letters: HashMap<char, ()> =
            font.glyphs.iter().flat_map(|glyph| glyph.unicodes.iter()).filter_map(|code| char::from_u32(*code)).map(|c| (c, ())).collect();
        let covered = |list: &&Value| {
            let words = list.get("words").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            words.take(PROBED).flat_map(str::chars).all(|c| letters.contains_key(&c))
        };
        let all = lists.get("lists").and_then(Value::as_array).into_iter().flatten();
        known.covered = all.filter(covered).filter_map(|list| list.get("id")?.as_str().map(str::to_owned)).collect();
        known.of = Some(Rc::clone(lists));
    }

    /// The lists, a line, the languages, and + and − at the foot.
    fn column(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, (ready, languages): (&[Entry], &[Entry]), changed: bool) {
        let look = Look::of(ui);
        ui.painter().vline(Way::of(rect).x(rect.right() - 0.5), rect.y_range(), look.rule());
        let above = Rect::from_min_max(rect.min + vec2(gap::s(), gap::m()), pos2(rect.right() - gap::s(), rect.bottom() - size::row(FOOT)));
        let mut scrolled = ui.new_child(UiBuilder::new().max_rect(above).id_salt("sample lists"));
        ScrollArea::vertical().id_salt("sample lists").auto_shrink(false).show(&mut scrolled, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut held = Sorted::default();
            for entry in ready {
                self.entry(ui, cx, entry, &mut held);
            }
            if let Some((from, to)) = held.end(ui) {
                self.order_ready(cx, ready.len(), from, to);
            }
            if !languages.is_empty() {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
                ui.painter().hline(line.x_range(), line.center().y, look.rule());
            }
            let mut held = Sorted::default();
            for entry in languages {
                self.entry(ui, cx, entry, &mut held);
            }
            if let Some((from, to)) = held.end(ui)
                && let Some(Of::Words(moved)) = languages.get(from).map(|entry| &entry.of)
            {
                // Before the list at that place, or after the last one shown.
                let id = |at: usize| match languages.get(at).map(|entry| &entry.of) {
                    Some(Of::Words(id)) => Some(id.clone()),
                    _ => None,
                };
                self.order_words(cx, moved.clone(), id(to), id(languages.len().saturating_sub(1)));
            }
        });
        let foot = Rect::from_min_max(pos2(above.left(), above.bottom()), pos2(above.right(), rect.bottom()));
        let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("sample foot").layout(way::from_start(Align::Center)));
        if icon_button(&mut foot, "plus", "Add a list", true) {
            self.typing = None;
            self.run(cx, "settings.addSampleStringGroup", json!({}), true);
        }
        let takes = self.chosen != Of::First;
        if icon_button(&mut foot, "minus", "Remove the list", takes) {
            self.typing = None;
            match &self.chosen {
                Of::Group(at) => self.run(cx, "settings.removeSampleStringGroup", json!({ "group": at }), true),
                Of::Words(id) => self.run(cx, "settings.removeWordList", json!({ "list": id }), false),
                Of::First => {}
            }
        }
        if changed && icon_button(&mut foot, "reset", "Reset Lists", true) {
            self.typing = None;
            self.change(cx, vec![("settings.resetSampleStrings", json!({})), ("settings.resetWordLists", json!({}))], false);
        }
    }

    fn entry(&mut self, ui: &mut Ui, cx: &Cx<'_>, entry: &Entry, held: &mut Sorted) {
        let look = Look::of(ui);
        let on = entry.of == self.chosen;
        let label = entry.label();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(LIST_ROW)), Sense::click_and_drag());
        held.row(rect, &response);
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label.shown()));
        if on {
            ui.painter().rect_filled(rect, size::RADIUS, look.chosen);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        let room = rect.shrink2(vec2(gap::s(), 0.0));
        if let Of::Group(at) = entry.of
            && let Some((named, name)) = &mut self.naming
            && *named == at
        {
            let ended = field_in_place(ui, room, "List name", name);
            match ended {
                Some(Typed::Left) => self.naming = None,
                Some(_) => {
                    let name = name.clone();
                    self.naming = None;
                    if !name.trim().is_empty() && name != label.shown() {
                        self.run(cx, "settings.renameSampleStringGroup", json!({ "group": at, "name": name }), false);
                    }
                }
                None => {}
            }
            return;
        }
        words(ui, room, &label, look.text);
        if response.clicked() && !on {
            self.chosen = entry.of.clone();
            self.typing = None;
            self.told.borrow_mut().words.clear();
        }
        if let Of::Group(at) = entry.of {
            if response.double_clicked() {
                self.naming = Some((at, label.shown().to_owned()));
            }
            context_menu(ui, &response, "List", |ui| {
                if menu_row(ui, "Rename", true) {
                    self.naming = Some((at, label.shown().to_owned()));
                }
            });
        }
    }

    /// One text per row; the row after the last one adds a text.
    fn texts(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, texts: &[String]) {
        let look = Look::of(ui);
        let mut top = rect.top();
        let told = told_as(&self.told.borrow().words);
        if !told.is_empty() {
            let line = Rect::from_min_size(rect.min, vec2(rect.width(), size::control()));
            words(ui, line, &told, look.warn);
            top = line.bottom();
        }
        let mut inside = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(rect.left(), top), rect.max)).id_salt("sample texts"));
        inside.spacing_mut().item_spacing.y = 0.0;
        let salt = match &self.chosen {
            Of::Group(at) => at.to_string(),
            Of::Words(id) => id.clone(),
            Of::First => String::new(),
        };
        let count = texts.len().saturating_add(1);
        let mut entered = None;
        let mut stepped = None;
        let mut sorted = None;
        // The row that was typed in already: a click in this frame shows its field only in the next.
        let typed_before = self.typing.as_ref().map(|(at, _)| *at);
        let mut seen_typed = false;
        // Where the first row stands, on the screen.
        let mut first = None;
        let mut grabbed = None;
        ScrollArea::vertical().id_salt(("sample texts", salt)).auto_shrink(false).show_rows(&mut inside, size::row(ROW), count, |ui, seen| {
            for at in seen {
                let written = texts.get(at).map_or("", String::as_str);
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::click_and_drag());
                first.get_or_insert(row.top() - at as f32 * size::row(ROW));
                if response.drag_started() && at < texts.len() {
                    grabbed = Some(at);
                }
                ui.painter().hline(row.x_range(), row.bottom() - 0.5, look.rule());
                let said = if at < texts.len() { written } else { t("New text") };
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, said));
                if let Some((typed, words_)) = &mut self.typing
                    && *typed == at
                {
                    seen_typed = true;
                    // With nothing typed in the field, Undo and Redo are the page's.
                    if words_.as_str() == written {
                        let redo = Modifiers::COMMAND.plus(Modifiers::SHIFT);
                        if ui.input_mut(|input| input.consume_key(redo, Key::Z)) {
                            stepped = Some(false);
                        } else if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Z)) {
                            stepped = Some(true);
                        }
                    }
                    let field = Rect::from_center_size(row.center(), vec2(row.width(), size::control() + 4.0));
                    if let Some(ended) = field_in_place(ui, field, "Text", words_) {
                        entered = Some((ended, at, words_.clone()));
                    }
                    continue;
                }
                if at < texts.len() {
                    self.letters(ui, cx, row, written);
                } else if response.hovered() {
                    words_in(ui, row, "New text", FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
                }
                if response.clicked() {
                    self.typing = Some((at, written.to_owned()));
                }
            }
            if let Some((of, from)) = &self.moving
                && *of == self.chosen
                && let Some(top) = first
            {
                let from = *from;
                sorted = self.move_text(ui, from, texts.len(), top);
            }
        });
        if let Some(at) = grabbed.filter(|_| fresh(ui)) {
            self.moving = Some((self.chosen.clone(), at));
        }
        if let Some((from, to)) = sorted
            && entered.is_none()
        {
            let all: Vec<String> = order(texts.len(), from, to).iter().filter_map(|at| texts.get(*at).cloned()).collect();
            self.typing = None;
            self.set_texts(cx, all);
            return;
        }
        if let Some(back) = stepped.filter(|back| self.has_step(*back)) {
            self.step(back, cx);
            return;
        }
        // A row that was scrolled away is entered as well.
        if entered.is_none()
            && !seen_typed
            && let Some((at, words_)) = &self.typing
            && typed_before == Some(*at)
        {
            entered = Some((Typed::Away, *at, words_.clone()));
        }
        let Some((ended, at, typed)) = entered else { return };
        // A click on another row has made that one the typed one already.
        if self.typing.as_ref().is_some_and(|(now, _)| *now == at) {
            self.typing = None;
        }
        if ended == Typed::Left {
            return;
        }
        let mut all = texts.to_vec();
        match all.get_mut(at) {
            Some(text) => *text = typed,
            None => all.push(typed),
        }
        all.retain(|text| !text.trim().is_empty());
        let next = match ended {
            Typed::Next | Typed::Entered => Some(at.saturating_add(1)),
            Typed::Previous => at.checked_sub(1),
            _ => None,
        };
        if let Some(next) = next.filter(|next| *next < all.len() || (*next == all.len() && all.len() > texts.len())) {
            self.typing = Some((next, all.get(next).cloned().unwrap_or_default()));
        }
        if all != texts {
            self.set_texts(cx, all);
        }
    }

    /// Gives the list that is shown these texts.
    fn set_texts(&self, cx: &Cx<'_>, all: Vec<String>) {
        match &self.chosen {
            Of::Group(group) => self.run(cx, "settings.setSampleStrings", json!({ "group": group, "strings": all }), false),
            Of::Words(id) => self.run(cx, "settings.setWordList", json!({ "list": id, "words": all }), false),
            Of::First => {}
        }
    }

    /// Goes on with the drag of the row `from` of `count`, the first of which stands at `top`; gives where it was dropped.
    fn move_text(&mut self, ui: &Ui, from: usize, count: usize, top: f32) -> Option<(usize, usize)> {
        let (pointer, down) = ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
        let Some(pointer) = pointer.filter(|_| !row_drag_given_up(ui)) else {
            self.moving = None;
            return None;
        };
        let to = ((0..count).filter(|at| top + (*at as f32 + 0.5) * size::row(ROW) < pointer.y)).count();
        let moved = (to != from && to != from.saturating_add(1)).then_some((from, to));
        if !down {
            self.moving = None;
            return moved;
        }
        scroll_at_edge(ui, pointer.y);
        if moved.is_some() {
            drop_line(ui, ui.max_rect().x_range(), top + to as f32 * size::row(ROW));
        }
        None
    }

    /// The list of ready texts at `from` goes to stand before the one at `to`, of `count` lists.
    fn order_ready(&mut self, cx: &Cx<'_>, count: usize, from: usize, to: usize) {
        let places = order(count, from, to);
        if let Of::Group(chosen) = self.chosen
            && let Some(now) = places.iter().position(|old| *old == chosen)
        {
            self.chosen = Of::Group(now);
        }
        (self.typing, self.naming) = (None, None);
        let told = Rc::clone(&self.told);
        cx.work(move |session, _, _| {
            let listed = session.execute("settings.listSampleStrings", &json!({})).ok()?;
            let groups = listed.get("groups")?.as_array()?;
            let all: Vec<Value> = places.iter().filter_map(|at| groups.get(*at).cloned()).collect();
            // Changed from elsewhere meanwhile: none may get lost.
            if all.len() == groups.len() {
                change_now(session, &told, &[("settings.restoreTextLists", json!({ "sampleStrings": all }))], false);
            }
            None
        });
    }

    /// The word list `moved` goes to stand before `before`, or without it after `last`, the last one shown. The order is that
    /// of every list, also of those this font has no letters for.
    fn order_words(&mut self, cx: &Cx<'_>, moved: String, before: Option<String>, last: Option<String>) {
        let told = Rc::clone(&self.told);
        cx.work(move |session, _, _| {
            let listed = session.execute("settings.listWordLists", &json!({})).ok()?;
            let mut ids: Vec<String> =
                listed.get("lists")?.as_array()?.iter().filter_map(|list| list.get("id")?.as_str().map(str::to_owned)).collect();
            ids.retain(|id| *id != moved);
            let place = match (&before, &last) {
                (Some(before), _) => ids.iter().position(|id| id == before),
                (None, Some(last)) => ids.iter().position(|id| id == last).map(|at| at.saturating_add(1)),
                (None, None) => None,
            };
            ids.insert(place.unwrap_or(ids.len()).min(ids.len()), moved);
            let [_, mut words] = stored(session);
            if !words.is_object() {
                words = json!({});
            }
            words.as_object_mut()?.insert("order".to_owned(), json!(ids));
            change_now(session, &told, &[("settings.restoreTextLists", json!({ "wordLists": words }))], false);
            None
        });
    }

    /// The text in the letters of the font; where the font lacks one of them, in the app's own.
    fn letters(&mut self, ui: &Ui, cx: &Cx<'_>, row: Rect, written: &str) {
        let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
        let (ink, way) = (Look::of(ui).text, Way::of(row));
        if let Some(set) = self.kept(ui, cx, written) {
            let scale = LETTERS / f32::from(set.em.max(1));
            // In a window read from the right, a text that is longer than the row still shows its beginning.
            let wide = set.length as f32 * scale;
            let wide = if set.rtl { wide } else { wide.min(row.width()) };
            let left = way.rect(row.with_max_x(row.left() + wide)).left();
            for (path, [x, y]) in &set.drawn {
                fill(&painter, path, pos2(left + *x as f32 * scale, row.top() + size::row(ROW) * 0.72 - *y as f32 * scale), scale, ink);
            }
            return;
        }
        let shown = as_text(written).replace('\n', " ");
        painter.text(way.pos(row.left_center()), way.anchor(Align2::LEFT_CENTER), shown, FontId::proportional(20.0), ink);
    }

    /// The row as it was set, or set now.
    fn kept(&mut self, ui: &Ui, cx: &Cx<'_>, written: &str) -> Option<Rc<Letters>> {
        let (doc, master) = (cx.doc()?, cx.master()?.to_owned());
        let place = PreviewPlace::Master(master.clone());
        let shaper = self
            .shaper
            .get(ui, cx, &master, move |session| text_shaper(session, &place).map(|made| made.ok().map(|made| made.shaper)).map_err(|e| plain(&e)));
        let shaper = shaper.as_deref().and_then(|shaper| shaper.as_ref().ok()).and_then(Option::as_ref);
        let of = (doc.id, doc.revision, master, shaper.is_some());
        if self.rows.of.as_ref() != Some(&of) || self.rows.rows.len() >= KEPT {
            self.rows = Rows { of: Some(of), rows: HashMap::new() };
        }
        if let Some(row) = self.rows.rows.get(written) {
            return row.clone();
        }
        let row = self.set(cx, written, shaper.map(Arc::as_ref)).map(Rc::new);
        self.rows.rows.insert(written.to_owned(), row.clone());
        row
    }

    /// The outlines of a text in the master in view and where each stands, as a new tab shows it.
    fn set(&self, cx: &Cx<'_>, written: &str, shaper: Option<&PreviewShaper>) -> Option<Letters> {
        let (doc, font, master, known) = (cx.doc()?, cx.font()?, cx.master()?, self.known.as_ref()?);
        let mut items = parse_with(&known.map, &as_text(written), MAX_ITEMS).ok()?;
        items.truncate(DRAWN);
        let lacks = |item: &glyphcraft_textlayout::Item| matches!(item, glyphcraft_textlayout::Item::Missing(c) if !c.is_whitespace());
        if items.iter().any(lacks) {
            return None;
        }
        let mut text = Text::new();
        text.insert(0, items).ok()?;
        let active: Vec<_> = Features::default().on.iter().filter_map(|on| tag(on)).collect();
        let rtl = base_is_rtl(written, None);
        let options = Options {
            direction: if rtl { Direction::Rtl } else { Direction::Ltr },
            bidi: true,
            cursive: true,
            shaping: shaper.map(|shaper| Shaping { shaper, active: &active, localized: None }),
            single_line: true,
            line_width: *LENGTH_RANGE.end(),
            ..Options::default()
        };
        let laid = layout(font, master, &text, &options).ok()?;
        let length = laid.lines.first().map_or(0.0, |line| line.length);
        // A line from right to left ends at 0.
        let start = if rtl { length } else { 0.0 };
        let glyphs = laid.placed.iter().flat_map(|placed| {
            let more = placed.extra.iter().map(|(glyph, x, y)| (glyph, *x, *y));
            placed.glyph.iter().map(|glyph| (glyph, placed.x, placed.y)).chain(more)
        });
        let drawn: Vec<_> = glyphs.filter_map(|(glyph, x, y)| Some((cx.letters.outline(doc, glyph, master)?, [x + start, y]))).collect();
        drawn.iter().any(|(path, _)| !path.elements().is_empty()).then_some(Letters { em: font.units_per_em, length, rtl, drawn })
    }

    /// Runs a command on the lists; `shows` when the reply names the list to show.
    fn run(&self, cx: &Cx<'_>, command: &'static str, params: Value, shows: bool) {
        self.change(cx, vec![(command, params)], shows);
    }

    /// Runs commands on the lists as one step of Undo.
    fn change(&self, cx: &Cx<'_>, commands: Vec<(&'static str, Value)>, shows: bool) {
        let told = Rc::clone(&self.told);
        cx.work(move |session, _, _| {
            change_now(session, &told, &commands, shows);
            None
        });
    }
}

fn change_now(session: &mut Session, told: &RefCell<Told>, commands: &[(&'static str, Value)], shows: bool) {
    let mut told = told.borrow_mut();
    let before = stored(session);
    for (command, params) in commands {
        match session.execute(command, params) {
            Ok(reply) => {
                told.words.clear();
                if shows {
                    told.show = reply.get("group").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
                }
            }
            Err(e) => {
                told.words = plain(&e);
                break;
            }
        }
    }
    let after = stored(session);
    if after != before {
        if told.back.len() >= STEPS {
            told.back.remove(0);
        }
        told.back.push((before, after));
        told.forth.clear();
    }
    asked::settings_changed();
}

/// The rows of one list of the left column while one of them is dragged.
#[derive(Default)]
struct Sorted {
    rows: Vec<Rect>,
    from: Option<usize>,
    dropped: bool,
}

impl Sorted {
    fn row(&mut self, rect: Rect, response: &Response) {
        if response.dragged() || response.drag_stopped() {
            self.from = Some(self.rows.len());
            self.dropped = response.drag_stopped();
        }
        self.rows.push(rect);
    }

    /// The row that was dropped, and the one it goes to stand before.
    fn end(self, ui: &Ui) -> Option<(usize, usize)> {
        let from = self.from?;
        if row_drag_given_up(ui) {
            return None;
        }
        let pointer = ui.input(|input| input.pointer.latest_pos())?;
        if !self.dropped {
            scroll_at_edge(ui, pointer.y);
        }
        let to = self.rows.iter().filter(|row| row.center().y < pointer.y).count();
        if to == from || to == from.saturating_add(1) {
            return None;
        }
        if self.dropped {
            return fresh(ui).then_some((from, to));
        }
        let y = self.rows.get(to).map_or_else(|| self.rows.last().map_or(0.0, |row| row.bottom()), |row| row.top());
        drop_line(ui, self.rows.first()?.x_range(), y);
        None
    }
}

/// The line that shows where a dragged row goes, as in Layers.
fn drop_line(ui: &Ui, across: egui::Rangef, y: f32) {
    ui.painter().hline(across, y, egui::Stroke::new(2.0, Look::of(ui).hold));
}

/// Rows out of sight come in while a row is held at the top or the bottom of them.
fn scroll_at_edge(ui: &Ui, pointer: f32) {
    let seen = ui.clip_rect();
    let step = if pointer < seen.top() + EDGE {
        STEP_AT_EDGE
    } else if pointer > seen.bottom() - EDGE {
        -STEP_AT_EDGE
    } else {
        return;
    };
    ui.scroll_with_delta(vec2(0.0, step));
    ui.ctx().request_repaint();
}
