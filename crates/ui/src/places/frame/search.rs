//! Going to anything by typing (Ctrl K): a letter, a set of letters, a language, and all that [`finds`] lists, from
//! places and commands to the fields of Font Info. What can't run now shows in gray, with the reason in place of where it
//! stands.

use std::cmp::Reverse;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::keys;
use egui::{Align2, Context, Id, Key, Modifiers, Rect, Role, Sense, Ui, ViewportCommand, ViewportId, WidgetInfo, pos2, vec2};
use glyphcraft_engine::language_list::folded;
use serde_json::{Value, json};

use super::Places;
use super::finds::{self, Thing, Typed};
use crate::app::GlyphCraftApp;
use crate::places::glyphs::data::own_of;
use crate::places::info;
use crate::places::kit::{self, lay_line, say};
use crate::places::shared::language_list::key_of;
use crate::places::shared::ready_sets::{Ready, ReadyWords};
use crate::places::tokens::{Look, font, gap, size};
use crate::shell::dock::PanelId;

craft::ui::words! {
    /// The words of the search.
    pub struct SearchWords {
        field: "glyphcraftSearch.field" = "Search everything";
        place: "glyphcraftSearch.place" = "Place";
        letter: "glyphcraftSearch.letter" = "Glyph";
        setup: "glyphcraftSearch.setup" = "Workspace";
        tool: "glyphcraftSearch.tool" = "Tool";
        panel: "glyphcraftSearch.panel" = "Panel";
        info: "glyphcraftSearch.info" = "Font Info";
        settings: "glyphcraftSearch.settings" = "Settings";
        /// Why a thing in gray can't be chosen.
        no_font: "glyphcraftSearch.noFont" = "Open a font first";
        nothing: "glyphcraftSearch.nothing" = "Nothing found";
    }
}

/// Most answers in all, and how many show at once.
const MOST: usize = 60;
const ROWS: usize = 14;
/// Most letters: a word such as `acute` is in the names of hundreds.
const LETTERS: usize = 12;
/// Most sets, and most languages: hundreds have a common word in their names.
const FEW: usize = 6;
const ROW: f32 = 34.0;
const WIDTH: f32 = 580.0;
const TOP: f32 = 88.0;

/// The room of a sheet with `rows` answers.
fn sheet_size(rows: usize) -> egui::Vec2 {
    vec2(WIDTH, 54.0 + rows as f32 * size::row(ROW) + gap::S)
}

/// Where the search lies in the window at its longest.
pub fn room(ctx: &Context) -> Rect {
    Rect::from_min_size(pos2(ctx.content_rect().center().x - WIDTH / 2.0, TOP), sheet_size(ROWS))
}

/// The search's state.
#[derive(Default)]
pub struct Search {
    pub open: bool,
    text: String,
    at: usize,
    /// The first answer that shows, and what the wheel turned beyond whole rows.
    top: usize,
    turned: f32,
    fresh: bool,
    ready: Ready,
    /// What there is to find, and the menus it was read from.
    things: Option<(Menus, Vec<Thing>)>,
    /// What was found last, and for which text.
    found: Option<(String, Vec<Answer>)>,
}

/// Which state of the menus a list was made from.
type Menus = craft::ui::contract::Revision;

impl Search {
    pub fn begin(&mut self) {
        *self = Search { open: true, fresh: true, ..Search::default() };
    }
}

/// What an answer does.
#[derive(Clone)]
pub enum Goal {
    /// A place, at a thing it understands.
    Place(&'static str, Value),
    /// One of the ready changes of Change.
    Change(crate::places::change::recipe::Ready),
    Letter(std::sync::Arc<str>),
    /// The letters of a set, by what Glyphs opens it with.
    Set(Value),
    /// The letters of a language, by its key.
    Language(String),
    Setup(String),
    Command(CommandRef),
    /// A panel of Edit.
    Panel(PanelId),
    /// A field or a page of Font Info.
    Info(info::Where),
}

#[derive(Clone)]
struct Answer {
    words: String,
    end: String,
    /// Its key.
    key: String,
    /// It can't be chosen now, and `end` says why.
    off: bool,
    goal: Goal,
}

impl Answer {
    fn new(words: String, end: &str, goal: Goal) -> Answer {
        Answer { words, end: end.to_string(), key: String::new(), off: false, goal }
    }
}

/// How well `words` answers `text`, both [`folded`]: at its start, at the start of a word, inside. The numbers are those of
/// [`Thing::rank`].
fn rank(words: &str, text: &str) -> Option<u8> {
    if words == text {
        Some(0)
    } else if words.starts_with(text) {
        Some(1)
    } else if words.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(text)) {
        Some(2)
    } else {
        words.contains(text).then_some(4)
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
            sets.push((r, Answer::new(name.to_string(), words.set.as_str(), Goal::Set(at))));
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
        (r, Answer::new(name, words.language.as_str(), Goal::Language(key_of(l))))
    };
    sets.extend(languages.into_iter().take(FEW).map(row));
    sets
}

/// The answers to what is typed, the best first; with nothing typed the places. Worked out once for each text and each
/// state of the menus.
fn answers(ui: &Ui, places: &mut Places, app: &GlyphCraftApp) -> Vec<Answer> {
    let menus = app.catalog.menu.revision();
    if places.search.things.as_ref().is_none_or(|(read, _)| *read != menus) {
        places.search.things = Some((menus, finds::all(ui, places, app)));
        places.search.found = None;
    }
    let raw = places.search.text.trim().to_string();
    if let Some((_, found)) = places.search.found.as_ref().filter(|(text, _)| *text == raw) {
        return found.clone();
    }
    let found = find(ui, places, app, &raw);
    places.search.found = Some((raw, found.clone()));
    found
}

fn find(ui: &Ui, places: &mut Places, app: &GlyphCraftApp, raw: &str) -> Vec<Answer> {
    let words = Env::of(ui).words::<SearchWords>();
    let lists = lists(ui, places, app, raw);
    let typed = Typed::new(raw);
    let text = typed.text.as_str();
    let answer = |thing: &Thing| Answer {
        words: thing.name.clone(),
        end: thing.why.clone().unwrap_or_else(|| thing.under.clone()),
        key: thing.key.clone(),
        off: thing.why.is_some(),
        goal: thing.goal.clone(),
    };
    let things = places.search.things.as_ref().map(|(_, things)| things.as_slice()).unwrap_or_default();
    if text.is_empty() {
        // The places, in the order of the bar.
        let place = |id: &str| {
            let is = |thing: &&Thing| thing.why.is_none() && matches!(&thing.goal, Goal::Place(of, at) if *of == id && at.is_null());
            things.iter().find(is).map(answer)
        };
        return crate::places::PLACES.iter().filter(|def| def.shows).filter_map(|def| place(def.id)).collect();
    }
    // How well each answers, and how many of the typed words its own name lacks.
    let mut out: Vec<((u8, usize), Answer)> = Vec::new();
    if let Some(doc) = &places.doc {
        for i in doc.order.search(raw, LETTERS) {
            let Some(e) = doc.order.entries.get(i) else { continue };
            let shown = doc.show(&e.name);
            let words_of = if shown == *e.name { shown } else { format!("{shown}   {}", e.name) };
            // One character means the letter; longer words more likely something else.
            let r = if raw.chars().count() == 1 || *e.name == *raw { 0 } else { 3 };
            out.push(((r, 0), Answer::new(words_of, words.letter.as_str(), Goal::Letter(e.name.clone()))));
        }
        let names = Env::of(ui).words::<crate::places::change::ChangeWords>();
        for ready in crate::places::change::recipe::Ready::all() {
            let title = ready.title(&names);
            if let Some(r) = rank(&folded(title), text) {
                out.push(((r, 0), Answer::new(title.to_string(), names.title.as_str(), Goal::Change(ready))));
            }
        }
    }
    for setup in &places.setups.named {
        if let Some(r) = rank(&folded(&setup.name), text) {
            out.push(((r, 0), Answer::new(setup.name.clone(), words.setup.as_str(), Goal::Setup(setup.name.clone()))));
        }
    }
    out.extend(things.iter().filter_map(|thing| thing.rank(&typed).map(|r| ((r, thing.lacks(&typed, r)), answer(thing)))));
    out.extend(lists.into_iter().map(|(r, answer)| ((r + 1, 0), answer)));
    // Of as good answers those one can choose come first.
    out.sort_by_key(|(r, answer)| (*r, answer.off));
    out.into_iter().map(|(_, a)| a).take(MOST).collect()
}

/// Whether `key` with `mods` opens the search.
pub fn is_key(key: Key, mods: Modifiers) -> bool {
    key == Key::K && mods.command && !mods.shift && !mods.alt
}

pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if !places.search.open {
        return;
    }
    if places.search.fresh && ui.input(|i| i.viewport().focused == Some(false)) {
        // Its key was pressed in the window of a floating panel, which would keep what is typed.
        ui.ctx().send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
    }
    let words = Env::of(ui).words::<SearchWords>();
    let list = answers(ui, places, app);
    let shown = list.len().clamp(1, ROWS);
    let mut chosen = None;
    let mut close = false;
    let modal = egui::Modal::new(Id::unique("places.search"))
        .area(egui::Area::new(Id::unique("places.search.area")).order(egui::Order::Foreground).fixed_pos(room(ui.ctx()).min))
        .frame(egui::Frame::NONE)
        .backdrop_color(Look::of(ui).veil)
        .show(ui.ctx(), |ui| {
            let look = Look::of(ui);
            let sheet = ui.allocate_space(sheet_size(shown)).1;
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
                places.search.top = 0;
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
            let at = places.search.at;
            // The keys bring the held answer into view; the wheel turns the list under it.
            if up || down {
                places.search.top = places.search.top.clamp((at + 1).saturating_sub(ROWS), at);
            }
            let first = turn(ui, &mut places.search, list.len());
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
                let on = i == at;
                let name = if answer.off { format!("{}: {}", answer.words, answer.end) } else { answer.words.clone() };
                response.widget_info(|| WidgetInfo::selected(Role::Button, !answer.off, on, &name));
                if on || (response.hovered() && !answer.off) {
                    ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                }
                row(ui, rect, answer, look);
                if !answer.off && (response.clicked() || (on && enter)) {
                    chosen = Some(answer.goal.clone());
                }
            }
        });
    if modal.backdrop_response.clicked() || close {
        places.search.open = false;
    }
    if !places.search.open || chosen.is_some() {
        // What waited for it shows again.
        ui.ctx().request_repaint();
    }
    if let Some(goal) = chosen {
        places.search.open = false;
        let second = places.on_second && places.second.is_some();
        match goal {
            Goal::Place(id, at) => places.go(app, second, id, &at),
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
            Goal::Panel(panel) => {
                if let Err(why) = crate::places::edit::frame::show_panel(places, app, panel, Some(true)) {
                    app.status = why;
                }
            }
            Goal::Info(at) => info::window::open(places, app, &at),
        }
    }
}

/// The first answer that shows, after what the wheel did to the list of `count`.
fn turn(ui: &Ui, search: &mut Search, count: usize) -> usize {
    let tall = size::row(ROW).max(1.0);
    search.turned -= ui.input(|i| i.smooth_scroll_delta().y);
    let rows = (search.turned / tall).trunc();
    search.turned -= rows * tall;
    search.top = search.top.saturating_add_signed(rows as isize).min(count.saturating_sub(ROWS));
    search.top
}

/// An answer: its name, then where it stands or why it can't be chosen, and its key at the end.
fn row(ui: &Ui, rect: Rect, answer: &Answer, look: &Look) {
    let mut right = rect.right() - 10.0;
    if !answer.key.is_empty() {
        let key = kit::lay(ui.painter(), &answer.key, font(size::CAPTION), look.quiet);
        let cap = Rect::from_min_size(pos2(right - key.size().x - 10.0, rect.center().y - 8.5), vec2(key.size().x + 10.0, 17.0));
        ui.painter().rect(cap, gap::XS, look.paper, look.control_edge(false), egui::StrokeKind::Inside);
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(cap.center(), key.size()).min, key, look.quiet);
        right = cap.left() - gap::S;
    }
    let left = rect.left() + 10.0;
    let colour = if answer.off { look.quiet } else { look.text };
    let room = right - left - gap::L;
    let name = kit::lay(ui.painter(), &answer.words, font(size::TEXT), colour).size().x;
    // The name keeps at least half of the row.
    let end = kit::text::lay_in(ui.painter(), &answer.end, font(size::SMALL), look.quiet, (room - name).max(room / 2.0));
    lay_line(ui, pos2(left, rect.center().y), &answer.words, font(size::TEXT), colour, room - end.size().x);
    ui.painter().galley(Align2::RIGHT_CENTER.anchor_size(pos2(right, rect.center().y), end.size()).min, end, look.quiet);
}

/// The ground of a sheet that floats over the window.
pub fn sheet_ground(ui: &Ui, rect: Rect) {
    let look = Look::of(ui);
    let shadow = egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: look.shade };
    ui.painter().add(shadow.as_shape(rect, look.radius_menu));
    ui.painter().rect(rect, look.radius_menu, look.paper, look.rule(), egui::StrokeKind::Outside);
}
