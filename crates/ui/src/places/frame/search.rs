//! Going to a place, a letter, a set of letters, a language or a command by typing (Ctrl K).

use std::cmp::Reverse;

use craft::menu::Node;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::keys;
use egui::{Align2, Id, Key, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::language_list::folded;
use serde_json::{Value, json};

use super::Places;
use crate::app::GlyphCraftApp;
use crate::places::edit::tool::TOOLS;
use crate::places::glyphs::data::own_of;
use crate::places::kit::{self, lay_line, say};
use crate::places::shared::language_list::key_of;
use crate::places::shared::ready_sets::{Ready, ReadyWords};
use crate::places::tokens::{Look, font, gap, size};

craft::ui::words! {
    /// The words of the search.
    pub struct SearchWords {
        field: "glyphcraftSearch.field" = "Go to a place, a letter or a command";
        place: "glyphcraftSearch.place" = "Place";
        letter: "glyphcraftSearch.letter" = "Letter";
        tool: "glyphcraftSearch.tool" = "Tool";
        setup: "glyphcraftSearch.setup" = "Workspace";
        nothing: "glyphcraftSearch.nothing" = "Nothing found";
    }
}

/// Most answers of each kind, and in all.
const EACH: usize = 40;
const ROWS: usize = 14;
/// Most sets, and most languages: hundreds have a common word in their names.
const FEW: usize = 6;
const ROW: f32 = 34.0;

/// The search's state.
#[derive(Default)]
pub struct Search {
    pub open: bool,
    text: String,
    at: usize,
    fresh: bool,
    ready: Ready,
    /// What was found last among the sets and languages, and for which text.
    lists: Option<(String, Vec<(u8, Answer)>)>,
}

impl Search {
    pub fn begin(&mut self) {
        *self = Search { open: true, fresh: true, ..Search::default() };
    }
}

#[derive(Clone)]
enum Goal {
    Place(&'static str),
    /// A tool of Edit, by its button.
    Tool(&'static str),
    /// One of the ready changes of Change.
    Change(crate::places::change::recipe::Ready),
    Letter(std::sync::Arc<str>),
    /// The letters of a set, by what Glyphs opens it with.
    Set(Value),
    /// The letters of a language, by its key.
    Language(String),
    Setup(String),
    Command(CommandRef),
}

#[derive(Clone)]
struct Answer {
    words: String,
    end: String,
    goal: Goal,
}

fn commands(nodes: &[Node], under: &str, out: &mut Vec<(String, String, CommandRef)>) {
    for node in nodes {
        match node {
            Node::Item(item) if item.enabled => {
                out.push((item.label.clone(), under.to_string(), item.command.clone()));
            }
            Node::Submenu { label, children, .. } => commands(children, label, out),
            _ => {}
        }
    }
}

/// How well `words` answers `text`: at its start, at the start of a word, inside.
fn rank(words: &str, text: &str) -> Option<u8> {
    let words = words.to_lowercase();
    if words.starts_with(text) {
        Some(0)
    } else if words.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(text)) {
        Some(1)
    } else {
        words.contains(text).then_some(2)
    }
}

/// The sets and languages called `raw`, a language also by its own name or its code. Of as good answers the languages more
/// people use come first.
fn lists(ui: &Ui, places: &mut Places, app: &GlyphCraftApp, raw: &str) -> Vec<(u8, Answer)> {
    let text = folded(raw);
    // One character is a letter.
    let Some(doc) = places.doc.as_ref().filter(|_| text.chars().count() > 1) else { return Vec::new() };
    let words = Env::of(ui).words::<ReadyWords>();
    let mut sets: Vec<(u8, Answer)> = Vec::new();
    let mut set = |name: &str, at: Value| {
        if let Some(r) = rank(&folded(name), &text) {
            sets.push((r, Answer { words: name.to_string(), end: words.set.as_str().into(), goal: Goal::Set(at) }));
        }
    };
    for own in own_of(&app.session, &doc.font) {
        set(&own.name, json!({ "own": own.path }));
    }
    if let Ok(data) = app.session.glyph_data() {
        for ready in places.search.ready.sets(&data).iter() {
            set(&ready.name, json!({ "set": ready.id }));
        }
    }
    let all = app.session.languages().unwrap_or_default();
    let mut languages = Vec::new();
    for language in all.iter() {
        let code = (folded(&language.id) == text).then_some(0);
        if let Some(r) = [rank(&folded(&language.name), &text), rank(&folded(&language.own_name), &text), code].into_iter().flatten().min() {
            languages.push((r, language));
        }
    }
    languages.sort_by_key(|(r, l)| (*r, Reverse(l.speakers)));
    sets.sort_by_key(|(r, _)| *r);
    sets.truncate(FEW);
    let row = |(r, l): (u8, &glyphcraft_engine::language_list::Entry)| {
        let name = if l.own_name.is_empty() || l.own_name == l.name { l.name.clone() } else { format!("{}   {}", l.name, l.own_name) };
        (r, Answer { words: name, end: words.language.as_str().into(), goal: Goal::Language(key_of(l)) })
    };
    sets.extend(languages.into_iter().take(FEW).map(row));
    sets
}

/// [`lists`], worked out once for each text.
fn known_lists(ui: &Ui, places: &mut Places, app: &GlyphCraftApp) -> Vec<(u8, Answer)> {
    let raw = places.search.text.trim().to_string();
    if let Some((_, found)) = places.search.lists.as_ref().filter(|(text, _)| *text == raw) {
        return found.clone();
    }
    let found = lists(ui, places, app, &raw);
    places.search.lists = Some((raw, found.clone()));
    found
}

fn answers(ui: &Ui, places: &Places, app: &GlyphCraftApp, words: &SearchWords, lists: Vec<(u8, Answer)>) -> Vec<Answer> {
    let raw = places.search.text.trim();
    let text = raw.to_lowercase();
    let mut out: Vec<(u8, Answer)> = Vec::new();
    for d in super::super::PLACES.iter().filter(|d| places.doc.is_some() || d.id == super::super::start::DEF.id) {
        let title = (d.title)(ui);
        if let Some(r) = rank(&title, &text) {
            out.push((r, Answer { words: title, end: words.place.as_str().into(), goal: Goal::Place(d.id) }));
        }
    }
    if text.is_empty() {
        return out.into_iter().map(|(_, a)| a).collect();
    }
    if places.doc.is_some() {
        for button in TOOLS.iter().flat_map(|tool| tool.buttons) {
            let title = (button.name)(ui);
            if let Some(r) = rank(&title, &text) {
                out.push((r, Answer { words: title, end: words.tool.as_str().into(), goal: Goal::Tool(button.id) }));
            }
        }
        let names = Env::of(ui).words::<crate::places::change::ChangeWords>();
        for ready in crate::places::change::recipe::Ready::all() {
            let title = ready.title(&names);
            if let Some(r) = rank(title, &text) {
                out.push((r, Answer { words: title.to_string(), end: names.title.as_str().into(), goal: Goal::Change(ready) }));
            }
        }
    }
    if let Some(doc) = &places.doc {
        for i in doc.order.search(raw, EACH) {
            let Some(e) = doc.order.entries.get(i) else { continue };
            let shown = doc.show(&e.name);
            let words_of = if shown == *e.name { shown } else { format!("{shown}   {}", e.name) };
            // One letter means the letter; longer words more likely a place or a command.
            let r = if raw.chars().count() == 1 { 0 } else { 2 };
            out.push((r, Answer { words: words_of, end: words.letter.as_str().into(), goal: Goal::Letter(e.name.clone()) }));
        }
    }
    for setup in &places.setups.named {
        if let Some(r) = rank(&setup.name, &text) {
            out.push((r, Answer { words: setup.name.clone(), end: words.setup.as_str().into(), goal: Goal::Setup(setup.name.clone()) }));
        }
    }
    let mut all = Vec::new();
    for menu in &app.catalog.menu.menus {
        commands(&menu.children, &menu.title, &mut all);
    }
    let found = all.into_iter().filter_map(|(label, under, command)| {
        rank(&label, &text).map(|r| (r + 1, Answer { words: label, end: under, goal: Goal::Command(command) }))
    });
    out.extend(found.take(4 * EACH));
    out.extend(lists.into_iter().map(|(r, answer)| (r + 1, answer)));
    out.sort_by_key(|(r, _)| *r);
    out.into_iter().map(|(_, a)| a).take(EACH).collect()
}

pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if !places.search.open {
        return;
    }
    let words = Env::of(ui).words::<SearchWords>();
    let window = ui.ctx().content_rect();
    let lists = known_lists(ui, places, app);
    let list = answers(ui, places, app, &words, lists);
    let shown = list.len().clamp(1, ROWS);
    let mut chosen = None;
    let mut close = false;
    let modal = egui::Modal::new(Id::unique("places.search"))
        .area(egui::Area::new(Id::unique("places.search.area")).order(egui::Order::Foreground).fixed_pos(pos2(window.center().x - 230.0, 88.0)))
        .frame(egui::Frame::NONE)
        .backdrop_color(Look::of(ui).veil)
        .show(ui.ctx(), |ui| {
            let look = Look::of(ui);
            let sheet = ui.allocate_space(vec2(460.0, 54.0 + shown as f32 * size::row(ROW) + gap::S)).1;
            sheet_ground(ui, sheet);
            let field = Rect::from_min_size(sheet.min + vec2(gap::S, gap::S), vec2(sheet.width() - 2.0 * gap::S, 34.0));
            let mut text = std::mem::take(&mut places.search.text);
            // Before the field, which would keep them.
            let (up, down, enter, escape) = ui.input_mut(|i| {
                let mut hit = |key| i.consume_key(egui::Modifiers::NONE, key);
                (hit(Key::ArrowUp), hit(Key::ArrowDown), hit(Key::Enter), hit(Key::Escape))
            });
            // craft takes the Escape of its text field out of the events, which would only empty the field.
            let escape = escape || !keys::escape_places(ui.ctx()).is_empty();
            let typed = kit::find(ui, field, Id::unique("places.search.field"), words.field.as_str(), &mut text, places.search.fresh);
            if typed.entered.is_some() {
                places.search.at = 0;
            }
            places.search.text = text;
            // The field lets go of the keyboard on Escape and Tab, which it takes itself; a press elsewhere gives it back.
            let lost = !places.search.fresh && !typed.has_focus;
            close |= lost && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
            places.search.fresh = !typed.has_focus;
            let last = list.len().saturating_sub(1);
            if down {
                places.search.at = (places.search.at + 1).min(last);
            }
            if up {
                places.search.at = places.search.at.saturating_sub(1);
            }
            close |= escape;
            let first = places.search.at.saturating_sub(ROWS - 1);
            if list.is_empty() {
                say(
                    ui,
                    sheet.min + vec2(18.0, 54.0 + size::row(ROW) / 2.0),
                    Align2::LEFT_CENTER,
                    words.nothing.as_str(),
                    font(size::SMALL),
                    look.quiet,
                );
            }
            for (n, (i, answer)) in list.iter().enumerate().skip(first).take(ROWS).enumerate() {
                let rect = Rect::from_min_size(
                    sheet.min + vec2(gap::S, 50.0 + n as f32 * size::row(ROW)),
                    vec2(sheet.width() - 2.0 * gap::S, size::row(ROW)),
                );
                let response = ui.interact(rect, ui.scope_id().with(("answer", i)), Sense::click());
                let on = i == places.search.at;
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &answer.words));
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                }
                let end = say(ui, pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, &answer.end, font(size::SMALL), look.quiet);
                lay_line(ui, pos2(rect.left() + 10.0, rect.center().y), &answer.words, font(size::TEXT), look.text, end.left() - rect.left() - 18.0);
                if response.clicked() || (on && enter) {
                    chosen = Some(answer.goal.clone());
                }
            }
        });
    if modal.backdrop_response.clicked() || close {
        places.search.open = false;
    }
    if let Some(goal) = chosen {
        places.search.open = false;
        let second = places.on_second && places.second.is_some();
        match goal {
            Goal::Place(id) => places.go(app, second, id, &Value::Null),
            Goal::Tool(id) => places.go(app, second, crate::places::edit::DEF.id, &json!({ "tool": id })),
            Goal::Change(ready) => places.go(app, second, crate::places::change::DEF.id, &json!({ "ready": ready.id() })),
            Goal::Letter(name) => {
                let place = places.active().place;
                places.go(app, second, place, &json!({ "glyph": &*name }));
            }
            Goal::Set(at) => places.go(app, second, crate::places::glyphs::DEF.id, &at),
            Goal::Language(key) => {
                places.languages.used(&key);
                places.go(app, second, crate::places::glyphs::DEF.id, &json!({ "language": key }));
            }
            Goal::Setup(name) => places.take_setup(app, &name),
            Goal::Command(command) => super::fire(places, app, command),
        }
    }
}

/// The ground of a sheet that floats over the window.
pub fn sheet_ground(ui: &Ui, rect: Rect) {
    let look = Look::of(ui);
    let shadow = egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: look.shade };
    ui.painter().add(shadow.as_shape(rect, look.radius_menu));
    ui.painter().rect(rect, look.radius_menu, look.paper, look.rule(), egui::StrokeKind::Outside);
}
