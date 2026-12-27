//! 23.3.1 Sample Text: the lists of ready texts beside the line. The line with the cursor shows the text that is chosen, and
//! Cancel gives back what stood there.

use std::cell::RefCell;
use std::rc::Rc;

use craft::ui::runtime::measure;
use egui::{Align, EventFilter, Key, Layout, Rect, ScrollArea, Sense, vec2};
use glyphcraft_engine_core::sample_strings::as_text;
use glyphcraft_kit::controls::{button, field_escape, fresh, list_row, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::state::{Line, Tab};
use glyphcraft_kit::{Caret, Cx, Desk, Front, Look, Part, Place, Room, RowDef, RowState, TabId, Tool, Ui, Value, View, gap, json, plain, size};
use glyphcraft_textlayout::{Item, MAX_ITEMS, parse};
use glyphcraft_widgets::{Asked, form};

const ID: &str = "23.3.1";
const SETTINGS: &str = "22.2.2";
/// The room of the lists, and the least height of both columns.
const LISTS: f32 = 150.0;
const LEAST: f32 = 280.0;

pub const ROWS: [RowDef; 1] = [RowDef::new("edit.sample-text", |cx| cx.open(ID))
    .when(|cx| if cx.tab().is_some() { RowState::ON } else { RowState::OFF })
    .needs("Open a tab first")];

type Rows = Vec<Vec<String>>;

fn rows(tab: &Tab) -> Rows {
    tab.lines().iter().map(|line| line.letters.clone()).collect()
}

/// What stands in the tab for as long as the dialog is open.
struct Held {
    tab: TabId,
    before: Tab,
    /// The lines the text takes.
    first: usize,
    count: usize,
    /// The letters of the tab with the text in it. Where they are others, someone has gone on typing.
    after: Rows,
}

/// Puts back what stood in the tab, unless someone has gone on typing in it.
fn take_back(desk: &mut Desk, held: Held) {
    if let Some(tab) = desk.tab_mut(held.tab).filter(|tab| rows(tab) == held.after) {
        let (direction, mode, features) = (tab.direction, tab.mode, tab.features.clone());
        *tab = held.before;
        (tab.direction, tab.mode, tab.features) = (direction, mode, features);
    }
}

/// The text that was used last: who opens the dialog again goes on from there.
struct Last {
    font: u64,
    tab: TabId,
    first: usize,
    letters: Rows,
    text: String,
}

thread_local! {
    static LAST: RefCell<Option<Last>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub struct SampleText {
    asked: Asked,
    /// The answer the lists were made of.
    of: Option<Rc<Value>>,
    lists: Vec<(String, Vec<String>)>,
    list: usize,
    text: usize,
    /// The lines of the tab that hold the text used last.
    start: Option<(usize, usize)>,
    /// The tab and the text it was last given.
    given: Option<(TabId, String)>,
    held: Rc<RefCell<Option<Held>>>,
    /// The chosen text is to be scrolled to.
    reveal: bool,
    /// The list has had the keys.
    keyed: bool,
    used: bool,
}

/// The lines of a sample text. `now` stands for the placeholders; a letter the font lacks stays in the line by its name.
fn lines_of(session: &Session, text: &str, now: &str) -> Result<Vec<Line>, String> {
    let (font, data) = (session.font().map_err(|e| plain(&e))?, session.glyph_data().map_err(|e| plain(&e))?);
    let mut lines = vec![Line::new(Vec::new())];
    for item in parse(font, &as_text(text), MAX_ITEMS).map_err(|e| e.to_string())? {
        if item == Item::LineBreak {
            lines.push(Line::new(Vec::new()));
            continue;
        }
        let Some(line) = lines.last_mut() else { break };
        line.letters.push(match item {
            Item::Glyph { name, .. } => name.to_string(),
            Item::Missing(character) => data.nice_name(u32::from(character)),
            _ => {
                line.placeholders.insert(line.letters.len());
                now.to_owned()
            }
        });
    }
    Ok(lines)
}

/// The first place of the text that shows the letter one edits: a placeholder, else that letter itself.
fn place_of(lines: &[Line], first: usize, now: Option<&str>) -> (Option<Place>, bool) {
    let place = |(at, letter): (usize, usize)| Place { line: first.saturating_add(at), letter };
    let held = lines.iter().enumerate().find_map(|(at, line)| Some((at, *line.placeholders.first()?)));
    if let Some(held) = held {
        return (Some(place(held)), true);
    }
    let same = now.and_then(|now| lines.iter().enumerate().find_map(|(at, line)| Some((at, line.letters.iter().position(|letter| letter == now)?))));
    (same.map(place), false)
}

impl SampleText {
    fn chosen(&self) -> Option<&String> {
        self.lists.get(self.list)?.1.get(self.text)
    }

    /// Where a text stands in the lists.
    fn find(&self, text: &str) -> Option<(usize, usize)> {
        self.lists.iter().enumerate().find_map(|(list, (_, texts))| Some((list, texts.iter().position(|own| own == text)?)))
    }

    /// Reads the lists. The chosen text stays chosen while it is there.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(answer) = self.asked.get(ui, cx, "settings.listSampleStrings", &json!({})) else { return };
        if self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, &answer.value)) {
            return;
        }
        let before = self.chosen().cloned();
        let list = |list: &Value| {
            let texts = list["strings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
            Some((list["name"].as_str()?.to_owned(), texts.collect()))
        };
        self.lists = answer["groups"].as_array().into_iter().flatten().filter_map(list).collect();
        let last = || {
            let (doc, tab) = cx.doc().zip(cx.tab())?;
            LAST.with_borrow(|last| {
                let last = last.as_ref().filter(|last| (last.font, last.tab) == (doc.id, tab.id))?;
                let there = last
                    .letters
                    .iter()
                    .enumerate()
                    .all(|(at, letters)| tab.lines().get(last.first.saturating_add(at)).is_some_and(|line| line.letters == *letters));
                there.then(|| ((last.first, last.letters.len()), last.text.clone()))
            })
        };
        let (mut start, mut text) = (None, before);
        if self.of.is_none()
            && let Some((lines, used)) = last()
        {
            (start, text) = (Some(lines), Some(used));
        }
        let first = || self.lists.iter().position(|(_, texts)| !texts.is_empty()).map(|list| (list, 0));
        self.start = start;
        (self.list, self.text) = text.and_then(|text| self.find(&text)).or_else(first).unwrap_or_default();
        self.of = Some(answer.value);
        self.reveal = true;
    }

    /// Shows the chosen text in the line with the cursor.
    fn give(&mut self, cx: &Cx<'_>) {
        let (Front::Tab(id), Some(text)) = (cx.stand.front, self.chosen().cloned()) else { return };
        if self.given.as_ref().is_some_and(|(tab, given)| *tab == id && *given == text) {
            return;
        }
        self.given = Some((id, text.clone()));
        let (held, start) = (Rc::clone(&self.held), self.start.take());
        cx.work(move |session, desk, stand| {
            let mut held = held.borrow_mut();
            if held.as_ref().is_some_and(|held| held.tab != id)
                && let Some(other) = held.take()
            {
                take_back(desk, other);
            }
            let tab = desk.tab_mut(id)?;
            let letters = rows(tab);
            if held.as_ref().is_none_or(|held| held.after != letters) {
                let line = if stand.tool == Tool::Text { tab.caret().line } else { tab.line_now() };
                let (first, count) = start.unwrap_or((line, 1));
                *held = Some(Held { tab: id, before: tab.clone(), first, count, after: letters });
            }
            let held = held.as_mut()?;
            let now = held.before.open_place().and_then(|open| held.before.letter(open));
            let lines = match lines_of(session, &text, now.unwrap_or("n")) {
                Ok(lines) => lines,
                Err(problem) => return Some(problem),
            };
            let (place, is_placeholder) = place_of(&lines, held.first, now);
            let count = lines.len();
            tab.replace_lines(held.first, held.count, lines);
            if let Some(place) = place {
                // The letter one edits is then the one in the placeholders, also after the Text tool.
                if is_placeholder {
                    tab.set_caret(Caret { line: place.line, at: place.letter });
                }
                if is_placeholder || stand.tool != Tool::Text {
                    tab.open_at(place);
                }
            }
            if tab.view() == View::Letter {
                tab.go(View::Line);
            }
            if count > 1 {
                tab.go(View::AllLines);
            }
            (held.count, held.after) = (count, rows(tab));
            None
        });
    }

    fn choose(&mut self, list: usize, text: usize) {
        (self.list, self.text, self.reveal) = (list, text, true);
    }

    /// The text `on` the chosen one or before it; from one list it goes on to the next.
    fn step(&mut self, on: bool) {
        let count = |list: usize| self.lists.get(list).map_or(0, |(_, texts)| texts.len());
        if on && self.text.saturating_add(1) < count(self.list) {
            self.choose(self.list, self.text.saturating_add(1));
        } else if !on && self.text > 0 {
            self.choose(self.list, self.text.saturating_sub(1));
        } else if on {
            if let Some(next) = (self.list.saturating_add(1)..self.lists.len()).find(|list| count(*list) > 0) {
                self.choose(next, 0);
            }
        } else if let Some(before) = (0..self.list).rev().find(|list| count(*list) > 0) {
            self.choose(before, count(before).saturating_sub(1));
        }
    }

    /// ↑ and ↓ go through the texts; the list has the keys from the start. Says whether Return and whether Esc was pressed: craft
    /// leaves these keys to what has the focus of egui.
    fn keys(&mut self, ui: &Ui, texts: Rect) -> (bool, bool) {
        // A dialog is measured in the window it was opened from, whose keys are for the line.
        if measure::active(ui.ctx()) {
            return (false, false);
        }
        let keys = ui.scope_id().with("sample texts");
        ui.interact(texts, keys, Sense::focusable_noninteractive());
        let has = ui.memory(|memory| memory.has_focus(keys));
        if has {
            let filter = EventFilter { vertical_arrows: true, escape: true, ..EventFilter::default() };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(keys, filter));
            self.keyed = true;
        } else if !self.keyed {
            ui.memory_mut(|memory| memory.request_focus(keys));
            ui.ctx().request_repaint();
        }
        if fresh(ui) {
            let (down, up) = ui.input(|input| (input.num_presses(Key::ArrowDown), input.num_presses(Key::ArrowUp)));
            for _ in 0..down {
                self.step(true);
            }
            for _ in 0..up {
                self.step(false);
            }
        }
        let own = has && fresh(ui);
        (own && ui.input(|input| input.key_pressed(Key::Enter)), own && field_escape(ui))
    }

    fn lists(&mut self, ui: &mut Ui, cx: &Cx<'_>, height: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let room = (height - size::CONTROL - gap::S).max(size::CONTROL);
        let mut taken = None;
        ScrollArea::vertical().id_salt("lists").auto_shrink(false).max_height(room).min_scrolled_height(room).show(ui, |ui| {
            for (at, (name, _)) in self.lists.iter().enumerate() {
                let chosen = at == self.list;
                let (rect, response) = list_row(ui, ("list", at), chosen, size::CONTROL);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
                let look = Look::of(ui);
                words(ui, rect, name, if chosen { look.hold } else { look.text });
                if response.clicked() && !chosen {
                    taken = Some(at);
                }
            }
        });
        if let Some(at) = taken {
            self.choose(at, 0);
            self.keyed = false;
        }
        ui.add_space(gap::S);
        if button(ui, "Edit Lists…") {
            // Settings begins with the page these lists are on.
            ui.data_mut(|data| data.insert_temp(egui::Id::unique("22.2.2.page"), "Sample Texts".to_owned()));
            cx.open(SETTINGS);
        }
    }

    /// `true` when a text was double-clicked.
    fn texts(&mut self, ui: &mut Ui, height: f32) -> bool {
        let texts = self.lists.get(self.list).map_or(&[][..], |(_, texts)| texts.as_slice());
        if texts.is_empty() {
            let sentence = if self.of.is_none() { "" } else { "This list has no texts" };
            ui.label(egui::RichText::new(sentence).color(Look::of(ui).quiet));
            return false;
        }
        let (mut taken, mut twice) = (None, false);
        let reveal = (!measure::active(ui.ctx()) && std::mem::take(&mut self.reveal)).then_some(self.text);
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = ScrollArea::vertical().id_salt(("texts", self.list)).auto_shrink(false).max_height(height).min_scrolled_height(height);
        scroll.show_rows(ui, size::CONTROL, texts.len(), |ui, seen| {
            // The chosen one can lie outside those drawn, so its place is counted from the first of them.
            if let Some(at) = reveal {
                let top = ui.cursor().top() + (at as f32 - seen.start as f32) * size::CONTROL;
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=top + size::CONTROL), None);
            }
            for (at, text) in texts.iter().enumerate().skip(seen.start).take(seen.len()) {
                let chosen = at == self.text;
                let (rect, response) = list_row(ui, ("text", at), chosen, size::CONTROL);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, text));
                let look = Look::of(ui);
                words(ui, rect, &text.replace("\\n", "   "), if chosen { look.hold } else { look.text });
                if response.clicked() {
                    taken = Some(at);
                }
                twice |= response.double_clicked();
                response.on_hover_text(as_text(text));
            }
        });
        if let Some(at) = taken {
            self.text = at;
            self.keyed = false;
        }
        twice
    }
}

/// Closes the dialog from inside. The list gives up the keys, which it asks for again when the dialog opens the next time.
fn leave(ui: &Ui, cx: &Cx<'_>) {
    ui.memory_mut(|memory| {
        if let Some(list) = memory.focused() {
            memory.surrender_focus(list);
        }
    });
    cx.close(ID);
}

impl Part for SampleText {
    fn room(&self) -> Room {
        Room::Size([560.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.tab().is_none() {
            ui.label(egui::RichText::new("Open a tab first").color(Look::of(ui).quiet));
            return;
        }
        self.read(ui, cx);
        let height = form::listing_room(ui, 0.0).max(LEAST);
        let column = Layout::top_down(Align::Min);
        let (mut twice, mut entered, mut escaped) = (false, false, false);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(vec2(LISTS, height), column, |ui| {
                ui.set_width(LISTS);
                self.lists(ui, cx, height);
            });
            let (rule, _) = ui.allocate_exact_size(vec2(gap::L, height), Sense::hover());
            ui.painter().vline(rule.center().x, rule.y_range(), Look::of(ui).rule());
            let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
            (entered, escaped) = self.keys(ui, room);
            ui.allocate_ui_with_layout(room.size(), column, |ui| {
                ui.set_width(room.width());
                twice = self.texts(ui, height);
            });
        });
        if escaped {
            self.closed(cx);
            leave(ui, cx);
            return;
        }
        self.give(cx);
        if (entered || twice && fresh(ui)) && self.ready("Use", cx) && self.press("Use", cx) {
            leave(ui, cx);
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Use" || cx.tab().is_some() && self.chosen().is_some()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Use" {
            self.closed(cx);
            return true;
        }
        let (Some(text), Some(doc)) = (self.chosen().cloned(), cx.doc()) else { return false };
        self.used = true;
        let (held, font) = (Rc::clone(&self.held), doc.id);
        cx.desk(move |_, _| {
            let Some(held) = held.borrow_mut().take() else { return };
            let letters = held.after.into_iter().skip(held.first).take(held.count).collect();
            LAST.set(Some(Last { font, tab: held.tab, first: held.first, letters, text }));
        });
        true
    }

    fn closed(&mut self, cx: &Cx<'_>) {
        if self.used {
            return;
        }
        let held = Rc::clone(&self.held);
        cx.desk(move |desk, _| {
            if let Some(held) = held.borrow_mut().take() {
                take_back(desk, held);
            }
        });
    }
}
