//! 23.3.1 Sample Text: the lists of ready texts beside the line, the texts in the letters of the font. The line with the cursor
//! shows the text that is chosen; closing the dialog gives back what stood there. Pinned, the dialog stays after Use.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::measure;
use egui::{Align, EventFilter, Key, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use glyphcraft_engine_core::sample_strings::{as_text, default_groups};
use glyphcraft_kit::controls::{field_escape, fresh, icon_toggle, list_row, longer, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::state::{Line, Tab};
use glyphcraft_kit::{
    Caret, Cx, Desk, Fit, Front, Label, Look, Part, Place, Room, RowDef, RowState, TabId, Tool, Ui, Value, Way, gap, json, ours, own, plain, size, t,
    way,
};
use glyphcraft_textlayout::{Item, MAX_ITEMS, parse};
use glyphcraft_widgets::blocks::drawn_word;
use glyphcraft_widgets::{Asked, form};

const ID: &str = "23.3.1";
const SETTINGS: &str = "22.2.2";
/// The room of the lists, the height of both columns and of a text.
const LISTS: f32 = 122.0;
const HEIGHT: f32 = 240.0;
const ROW: f32 = 36.0;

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

/// A list of ready texts.
struct List {
    name: String,
    /// It came with the app, not from the person.
    ready: bool,
    texts: Vec<String>,
}

impl List {
    fn label(&self) -> Label<'_> {
        if self.ready { ours(&self.name) } else { own(&self.name) }
    }
}

#[derive(Default)]
pub struct SampleText {
    asked: Asked,
    /// The answer the lists were made of.
    of: Option<Rc<Value>>,
    lists: Vec<List>,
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
    /// Use leaves the dialog open.
    pinned: bool,
    /// Edit Lists… was pressed.
    edit: bool,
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
        self.lists.get(self.list)?.texts.get(self.text)
    }

    /// Where a text stands in the lists.
    fn find(&self, text: &str) -> Option<(usize, usize)> {
        self.lists.iter().enumerate().find_map(|(at, list)| Some((at, list.texts.iter().position(|own| own == text)?)))
    }

    /// Reads the lists. The chosen text stays chosen while it is there.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(answer) = self.asked.get(ui, cx, "settings.listSampleStrings", &json!({})) else { return };
        if self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, &answer.value)) {
            return;
        }
        let before = self.chosen().cloned();
        let of_app = default_groups();
        let list = |list: &Value| {
            let texts = list["strings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
            let name = list["name"].as_str()?.to_owned();
            Some(List { ready: of_app.iter().any(|group| group.name == name), name, texts: texts.collect() })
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
        let first = || self.lists.iter().position(|list| !list.texts.is_empty()).map(|list| (list, 0));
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
            tab.replace_lines(&held.before, held.first, held.count, lines);
            if let Some(place) = place {
                // The letter one edits is then the one in the placeholders, also after the Text tool.
                if is_placeholder {
                    tab.set_caret(Caret { line: place.line, at: place.letter.saturating_add(1) });
                }
                if is_placeholder || stand.tool != Tool::Text {
                    tab.open_at(place);
                }
            }
            if count > 1 {
                tab.fit = Some(Fit::AllLines);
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
        let count = |list: usize| self.lists.get(list).map_or(0, |list| list.texts.len());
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

    fn lists(&mut self, ui: &mut Ui, height: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut taken = None;
        ScrollArea::vertical().id_salt("lists").auto_shrink(false).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            for (at, list) in self.lists.iter().enumerate() {
                let (chosen, label) = (at == self.list, list.label());
                let (rect, response) = list_row(ui, ("list", at), chosen, size::control());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, label.shown()));
                let look = Look::of(ui);
                words(ui, rect, label, look.text);
                if response.clicked() && !chosen {
                    taken = Some(at);
                }
            }
        });
        if let Some(at) = taken {
            self.choose(at, 0);
            self.keyed = false;
        }
    }

    /// `true` when a text was double-clicked.
    fn texts(&mut self, ui: &mut Ui, cx: &Cx<'_>, height: f32) -> bool {
        let texts = self.lists.get(self.list).map_or(&[][..], |list| list.texts.as_slice());
        if texts.is_empty() {
            let sentence = if self.of.is_none() { "" } else { t("This list has no texts") };
            ui.label(egui::RichText::new(sentence).color(Look::of(ui).quiet));
            return false;
        }
        let (mut taken, mut twice) = (None, false);
        let reveal = (!measure::active(ui.ctx()) && std::mem::take(&mut self.reveal)).then_some(self.text);
        let now = cx.tab().and_then(|tab| tab.open_letter()).map(str::to_owned);
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = ScrollArea::vertical().id_salt(("texts", self.list)).auto_shrink(false).max_height(height).min_scrolled_height(height);
        scroll.show_rows(ui, size::row(ROW), texts.len(), |ui, seen| {
            // The chosen one can lie outside those drawn, so its place is counted from the first of them.
            if let Some(at) = reveal {
                let top = ui.cursor().top() + (at as f32 - seen.start as f32) * size::row(ROW);
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=top + size::row(ROW)), None);
            }
            for (at, text) in texts.iter().enumerate().skip(seen.start).take(seen.len()) {
                let chosen = at == self.text;
                let (rect, response) = list_row(ui, ("text", at), chosen, size::row(ROW));
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, text));
                let look = Look::of(ui);
                match drawn(cx, text, now.as_deref()) {
                    Some((em, letters)) => {
                        let letters: Vec<(&BezPath, f64)> = letters.iter().map(|(path, width)| (&**path, *width)).collect();
                        // A long text is cut at the end of its row.
                        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                        let high = ROW - 4.0;
                        // As wide as `drawn_word` makes it.
                        let wide = letters.iter().map(|(_, width)| width).sum::<f64>() as f32 * high / (f32::from(em.max(1)) * 1.25);
                        let line = Way::of(rect).rect(rect.with_max_x(rect.left() + wide.min(rect.width()).max(0.0)));
                        let place = Rect::from_min_size(pos2(line.left(), rect.center().y - ROW / 2.0 + 3.0), vec2(f32::MAX / 4.0, high));
                        drawn_word(&painter, place, em, &letters, look.ink);
                    }
                    None => words(ui, rect, own(text.replace("\\n", "   ")), look.quiet),
                }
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

/// The most letters of a text that are drawn in its row.
const DRAWN: usize = 60;

/// The outlines and widths of a text in the master in view; nothing when the font lacks one of its letters or draws none.
fn drawn(cx: &Cx<'_>, text: &str, now: Option<&str>) -> Option<(u16, Vec<(Arc<BezPath>, f64)>)> {
    let (doc, font, master) = (cx.doc()?, cx.font()?, cx.master()?);
    let items = parse(font, &as_text(text), MAX_ITEMS).ok()?;
    let mut letters = Vec::new();
    for item in items.into_iter().take(DRAWN) {
        let name = match &item {
            Item::Glyph { name, .. } => name.to_string(),
            Item::Placeholder => now.unwrap_or("n").to_owned(),
            Item::LineBreak => "space".to_owned(),
            Item::Missing(letter) if letter.is_whitespace() => "space".to_owned(),
            Item::Missing(_) => return None,
        };
        let Some(width) = font.glyph(&name).and_then(|glyph| glyph.layer(master)).map(|layer| layer.width) else { continue };
        letters.push((cx.letters.outline(doc, &name, master).unwrap_or_default(), width));
    }
    letters.iter().any(|(path, _)| !path.elements().is_empty()).then_some((font.units_per_em, letters))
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
        Room::Size([400.0, HEIGHT])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.tab().is_none() {
            ui.label(egui::RichText::new(t("Open a tab first")).color(Look::of(ui).quiet));
            return;
        }
        if std::mem::take(&mut self.edit) {
            // Settings begins with the page these lists are on.
            ui.data_mut(|data| data.insert_temp(egui::Id::unique("22.2.2.page"), "Sample Texts".to_owned()));
            cx.open(SETTINGS);
            leave(ui, cx);
        }
        self.read(ui, cx);
        let height = form::listing_room(ui, 0.0).max(HEIGHT);
        let column = way::layout(Layout::top_down(Align::Min));
        let wider = longer(ui, &self.lists.iter().map(List::label).collect::<Vec<_>>());
        let lists = (LISTS + wider).min(ui.available_width() / 2.0).max(LISTS);
        let (mut twice, mut entered, mut escaped) = (false, false, false);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(vec2(lists, height), column, |ui| {
                ui.set_width(lists);
                self.lists(ui, height);
            });
            ui.add_space(gap::m());
            let room = Rect::from_min_size(way::next(ui), vec2(ui.available_width(), height));
            let look = Look::of(ui);
            ui.painter().rect(room, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            (entered, escaped) = self.keys(ui, room);
            ui.allocate_ui_with_layout(room.size(), column, |ui| {
                ui.set_width(room.width());
                egui::Frame::new().inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    twice = self.texts(ui, cx, height - 8.0);
                });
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

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if icon_toggle(ui, "pin", "Keep Open", self.pinned) {
            self.pinned = !self.pinned;
        }
        ui.label(egui::RichText::new(t("Keep Open")).color(Look::of(ui).text));
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Use" || cx.tab().is_some() && self.chosen().is_some()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == "Edit Lists…" {
            self.edit = true;
            return false;
        }
        if button != "Use" {
            self.closed(cx);
            return true;
        }
        let (Some(text), Some(doc)) = (self.chosen().cloned(), cx.doc()) else { return false };
        self.used = !self.pinned;
        if self.pinned {
            // The next text takes the place of this one.
            self.start = self.held.borrow().as_ref().map(|held| (held.first, held.count));
        }
        let (held, font) = (Rc::clone(&self.held), doc.id);
        cx.desk(move |_, _| {
            let Some(held) = held.borrow_mut().take() else { return };
            let letters = held.after.into_iter().skip(held.first).take(held.count).collect();
            LAST.set(Some(Last { font, tab: held.tab, first: held.first, letters, text }));
        });
        !self.pinned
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
