//! Going to anything by typing (Ctrl K): a letter, a set of letters, a language, and all that [`finds`] lists, from
//! places and commands to the fields of Font Info. What can't run now shows in gray, with the reason in place of where it
//! stands.

use std::cmp::Reverse;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::keys;
use egui::{Align2, Color32, Context, Id, Key, Modifiers, Rect, Role, Sense, Ui, ViewportCommand, ViewportId, WidgetInfo, pos2, vec2};
use glyphcraft_engine::language_list::folded;
use serde_json::{Value, json};

use super::Places;
use super::finds::{self, Thing, Typed};
use crate::app::GlyphCraftApp;
use crate::icons;
use crate::places::edit::frame::panels;
use crate::places::edit::tool::TOOLS;
use crate::places::glyphs::data::own_of;
use crate::places::kit::{self, Icon, Way, lay_line, say};
use crate::places::shared::language_list::key_of;
use crate::places::shared::ready_sets::{Ready, ReadyWords};
use crate::places::tokens::{Look, font, part, size};
use crate::places::{edit, info};
use crate::shell::dock::PanelId;

craft::ui::words! {
    /// The words of the search.
    pub struct SearchWords {
        field: "glyphcraftSearch.field" = "Search everything";
        place: "glyphcraftSearch.place" = "Screen";
        setup: "glyphcraftSearch.setup" = "Workspace";
        tool: "glyphcraftSearch.tool" = "Tool";
        panel: "glyphcraftSearch.panel" = "Panel";
        info: "glyphcraftSearch.info" = "Font Info";
        settings: "glyphcraftSearch.settings" = "Settings";
        /// Why a thing in gray can't be chosen.
        no_font: "glyphcraftSearch.noFont" = "Open a font first";
        nothing: "glyphcraftSearch.nothing" = "Nothing found";
        /// The heads over the answers.
        places: "glyphcraftSearch.places" = "Screens";
        letters: "glyphcraftSearch.letters" = "Glyphs";
        sets: "glyphcraftSearch.sets" = "Glyph sets";
        languages: "glyphcraftSearch.languages" = "Languages";
        setups: "glyphcraftSearch.setups" = "Workspaces";
        tools: "glyphcraftSearch.tools" = "Tools";
        panels: "glyphcraftSearch.panels" = "Panels";
        commands: "glyphcraftSearch.commands" = "Commands";
    }
}

/// Most answers in all, and how many lines show at once, the heads among them.
const MOST: usize = 60;
const ROWS: usize = 16;
/// Most letters: a word such as `acute` is in the names of hundreds.
const LETTERS: usize = 12;
/// Most sets, and most languages: hundreds have a common word in their names.
const FEW: usize = 6;
const ROW: f32 = 26.0;
const WIDTH: f32 = 480.0;
const TOP: f32 = 88.0;
/// Most answers under one head beside other heads.
const EACH: usize = 6;
/// The room around the field.
const AROUND: f32 = 10.0;

/// The height of the field with the room around it.
fn head() -> f32 {
    part::field() + 2.0 * AROUND
}

/// The room of a sheet with `rows` lines.
fn sheet_size(rows: usize) -> egui::Vec2 {
    vec2(WIDTH, head() + rows as f32 * size::row(ROW) + part::M)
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
    /// The first line that shows, and what the wheel turned beyond whole ones.
    top: usize,
    turned: f32,
    fresh: bool,
    ready: Ready,
    /// What there is to find, and the menus it was read from.
    things: Option<(Menus, Vec<Thing>)>,
    /// What was found last, and for which text.
    found: Option<(String, Vec<Answer>)>,
}

/// Which state of the menus a list was made from, and in which language.
type Menus = (craft::ui::contract::Revision, Option<u64>);

impl Search {
    pub fn begin(&mut self) {
        *self = Search { open: true, fresh: true, ..Search::default() };
    }

    /// Finds the same text anew: the answers were of another font.
    pub(super) fn another_font(&mut self) {
        (self.things, self.found) = (None, None);
        (self.at, self.top) = (0, 0);
    }
}

/// What an answer does.
#[derive(Clone)]
pub enum Goal {
    /// A place, at a thing it understands.
    Place(&'static str, Value),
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

/// What answers have in common that stand under one head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Places,
    Letters,
    Sets,
    Languages,
    Setups,
    Tools,
    Panels,
    Commands,
    Info,
    Settings,
}

impl Group {
    fn of(goal: &Goal) -> Group {
        match goal {
            Goal::Place(id, at) if *id == edit::DEF.id && at.get("tool").is_some() => Group::Tools,
            Goal::Place(id, at) if *id == edit::DEF.id && at.get("line").is_some() => Group::Commands,
            Goal::Place(..) => Group::Places,
            Goal::Letter(_) => Group::Letters,
            Goal::Set(_) => Group::Sets,
            Goal::Language(_) => Group::Languages,
            Goal::Setup(_) => Group::Setups,
            Goal::Panel(_) => Group::Panels,
            Goal::Info(_) => Group::Info,
            Goal::Command(command) if command.id.as_str() == SETTINGS && command.params.get("section").is_some() => Group::Settings,
            Goal::Command(command) if finds::panel_of(command).is_some() => Group::Panels,
            Goal::Command(_) => Group::Commands,
        }
    }

    fn title(self, words: &SearchWords) -> &str {
        match self {
            Group::Places => words.places.as_str(),
            Group::Letters => words.letters.as_str(),
            Group::Sets => words.sets.as_str(),
            Group::Languages => words.languages.as_str(),
            Group::Setups => words.setups.as_str(),
            Group::Tools => words.tools.as_str(),
            Group::Panels => words.panels.as_str(),
            Group::Commands => words.commands.as_str(),
            Group::Info => words.info.as_str(),
            Group::Settings => words.settings.as_str(),
        }
    }
}

/// The command that opens the settings, at a section.
const SETTINGS: &str = "app.settings";

/// The drawing an answer shows with; a command of the menus has none.
fn drawing(goal: &Goal) -> Option<&'static str> {
    let icon = match goal {
        Goal::Place(id, at) => {
            if let Some(tool) = at.get("tool").and_then(Value::as_str) {
                return TOOLS.iter().flat_map(|def| def.buttons).find(|button| button.id == tool).map(|button| button.icon.name());
            }
            if at.get("line").is_some() {
                return Some(Icon::LineAdd.name());
            }
            match *id {
                "start" => Icon::FontNew,
                "glyphs" => Icon::Grid,
                "edit" => Icon::Pen,
                "marks" => Icon::Marks,
                "features" => Icon::Joined,
                "weights" => Icon::Weights,
                "proof" => Icon::Print,
                "release" => Icon::Export,
                _ => return None,
            }
        }
        Goal::Letter(_) => Icon::OpenGlyph,
        Goal::Set(_) => Icon::Set,
        Goal::Language(_) => Icon::Language,
        Goal::Setup(_) => Icon::Setup,
        Goal::Panel(panel) => return panels::def(panel.id()).map(|def| def.icon),
        Goal::Info(_) => Icon::Info,
        Goal::Command(_) if Group::of(goal) == Group::Settings => Icon::Gear,
        Goal::Command(command) => return finds::panel_of(command).map(|def| def.icon),
    };
    Some(icon.name())
}

/// The answers under the heads of their groups, a few under each where there are several. The group with the best answer
/// comes first, then the commands, and in a group the best one.
fn grouped(mut found: Vec<Answer>) -> Vec<Answer> {
    let mut order: Vec<Group> = Vec::new();
    for answer in &found {
        let group = Group::of(&answer.goal);
        if !order.contains(&group) {
            order.push(group);
        }
    }
    if let Some(commands) = order.iter().skip(1).position(|group| *group == Group::Commands) {
        // `position` counts from the second one.
        if let Some(some) = order.get_mut(1..=commands + 1) {
            some.rotate_right(1);
        }
    }
    found.sort_by_key(|answer| order.iter().position(|group| *group == Group::of(&answer.goal)));
    if order.len() > 1 {
        let (mut before, mut many) = (None, 0_usize);
        found.retain(|answer| {
            let group = Some(Group::of(&answer.goal));
            many = if group == before { many + 1 } else { 1 };
            before = group;
            // A letter is looked for among those with its name.
            many <= if group == Some(Group::Letters) { LETTERS } else { EACH }
        });
    }
    found
}

/// A line of the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Head(Group),
    Answer(usize),
}

fn lines(list: &[Answer]) -> Vec<Line> {
    let mut out = Vec::with_capacity(list.len() + 8);
    let mut before = None;
    for (nth, answer) in list.iter().enumerate() {
        let group = Some(Group::of(&answer.goal));
        if group != before {
            out.extend(group.map(Line::Head));
            before = group;
        }
        out.push(Line::Answer(nth));
    }
    out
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
    let t = &app.tongue;
    // By the name that shows, and by the English one.
    let named = |name: &str, english: &str| {
        let ranks = [rank(&folded(name), &text), rank(&folded(english), &text)];
        ranks.into_iter().flatten().min()
    };
    let mut set = |name: &str, english: &str, at: Value| {
        if let Some(r) = named(name, english) {
            sets.push((r, Answer::new(name.to_string(), words.set.as_str(), Goal::Set(at))));
        }
    };
    for own in own_of(&app.session, &doc.font) {
        set(&own.name, &own.name, json!({ "own": own.path }));
    }
    if let Ok(data) = app.session.glyph_data() {
        for ready in places.search.ready.sets(&data).iter() {
            set(&t.name(&ready.name), &ready.name, json!({ "set": ready.id }));
        }
    }
    let all = app.session.languages().unwrap_or_default();
    let shown_of = |l: &glyphcraft_engine::language_list::Entry| if l.built_in { t.name(&l.name).into_owned() } else { l.name.clone() };
    let mut languages = Vec::new();
    for language in all.iter() {
        let code = (folded(&language.id) == text).then_some(0);
        if let Some(r) = [named(&shown_of(language), &language.name), rank(&folded(&language.own_name), &text), code].into_iter().flatten().min() {
            languages.push((r, language));
        }
    }
    languages.sort_by_key(|(r, l)| (*r, Reverse(l.speakers)));
    sets.sort_by_key(|(r, _)| *r);
    sets.truncate(FEW);
    let row = |(r, l): (u8, &glyphcraft_engine::language_list::Entry)| {
        let shown = shown_of(l);
        let name = if l.own_name.is_empty() || l.own_name == shown { shown } else { format!("{shown}   {}", l.own_name) };
        (r, Answer::new(name, words.language.as_str(), Goal::Language(key_of(l))))
    };
    sets.extend(languages.into_iter().take(FEW).map(row));
    sets
}

/// The answers to what is typed, the best first; with nothing typed the places. Worked out once for each text and each
/// state of the menus.
fn answers(ui: &Ui, places: &mut Places, app: &GlyphCraftApp) -> Vec<Answer> {
    let menus = (app.catalog.menu.revision(), app.tongue.generation());
    if places.search.things.as_ref().is_none_or(|(read, _)| *read != menus) {
        places.search.things = Some((menus, finds::all(ui, places, app)));
        places.search.found = None;
    }
    let raw = places.search.text.trim().to_string();
    if let Some((_, found)) = places.search.found.as_ref().filter(|(text, _)| *text == raw) {
        return found.clone();
    }
    let found = grouped(find(ui, places, app, &raw));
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
            let codes: Vec<u32> = e.code.into_iter().chain(e.more.iter().copied()).collect();
            let code = crate::places::properties::p02_glyph::shown_code(&codes).map(|code| format!("U+{code:04X}")).unwrap_or_default();
            out.push(((r, 0), Answer::new(words_of, &code, Goal::Letter(e.name.clone()))));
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
    let lines = lines(&list);
    let shown = lines.len().clamp(1, ROWS);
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
            let field = Rect::from_min_size(sheet.min + vec2(AROUND, AROUND), vec2(sheet.width() - 2.0 * AROUND, part::field()));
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
                let seat = lines.iter().position(|line| *line == Line::Answer(at)).unwrap_or(0);
                // The first of a group comes with its head.
                let headed = seat.checked_sub(1).filter(|above| matches!(lines.get(*above), Some(Line::Head(_))));
                places.search.top = places.search.top.clamp((seat + 1).saturating_sub(ROWS), headed.unwrap_or(seat));
            }
            let first = turn(ui, &mut places.search, lines.len());
            if list.is_empty() {
                let way = Way::of(sheet);
                say(
                    ui,
                    way.pos(sheet.min + vec2(part::S + part::M, head() + size::row(ROW) / 2.0)),
                    way.anchor(Align2::LEFT_CENTER),
                    words.nothing.as_str(),
                    font(part::TEXT),
                    look.quiet,
                );
            }
            for (n, line) in lines.iter().skip(first).take(ROWS).enumerate() {
                let rect = Rect::from_min_size(
                    sheet.min + vec2(part::S, head() + n as f32 * size::row(ROW)),
                    vec2(sheet.width() - 2.0 * part::S, size::row(ROW)),
                );
                let i = match *line {
                    Line::Answer(i) => i,
                    Line::Head(group) => {
                        let way = Way::of(rect);
                        let at = way.pos(rect.left_center() + vec2(part::M, 0.0));
                        say(ui, at, way.anchor(Align2::LEFT_CENTER), group.title(&words), font(part::OVER_LIST), look.quiet);
                        continue;
                    }
                };
                let Some(answer) = list.get(i) else { continue };
                let response = ui.interact(rect, ui.scope_id().with(("answer", i)), Sense::click());
                let on = i == at;
                let name = if answer.off { kit::named(ui, &answer.words, &answer.end) } else { answer.words.clone() };
                response.widget_info(|| WidgetInfo::selected(Role::Button, !answer.off, on, &name));
                if on || (response.hovered() && !answer.off) {
                    ui.painter().rect_filled(rect, look.radius_chip, if on { look.soft } else { look.hover });
                }
                row(ui, rect, answer, &words, look);
                // The key stands in place of the menu.
                let response = if answer.off || answer.key.is_empty() { response } else { response.on_hover_text(&answer.end) };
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
            Goal::Command(command) if super::covered::keeps_answer(places, app, &command) => {}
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

/// An answer: its drawing and its name, and at the end its key, else where it stands, or why it can't be chosen.
fn row(ui: &Ui, rect: Rect, answer: &Answer, words: &SearchWords, look: &Look) {
    // What the head over it says already.
    let kinds = [&words.place, &words.setup, &words.tool, &words.panel, &words.settings];
    let ready = Env::of(ui).words::<ReadyWords>();
    let told = kinds.into_iter().chain([&ready.set, &ready.language]).any(|kind| kind.as_str() == answer.end);
    let end = if answer.off || (answer.key.is_empty() && !told) { &answer.end } else { &answer.key };
    let faint = |colour: Color32| if answer.off { look.quiet } else { colour };
    let side = size::icon();
    let icon = Rect::from_min_size(pos2(rect.left() + part::M, rect.center().y - side / 2.0), vec2(side, side));
    let way = Way::of(rect);
    if let Some(name) = drawing(&answer.goal) {
        icons::paint(ui.painter(), way.pos(icon.center()), name, side, faint(look.icon));
    }
    let (left, right) = (icon.right() + part::M, rect.right() - part::M);
    let colour = faint(look.text);
    let room = right - left - part::L;
    let name = kit::lay(ui.painter(), &answer.words, font(part::TEXT), colour).size().x;
    // The name keeps at least half of the row.
    let whole = end;
    let end = kit::text::lay_in(ui.painter(), whole, font(part::TEXT), look.quiet, (room - name).max(room / 2.0));
    let line = way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2((room - end.size().x).max(0.0), rect.height())));
    lay_line(ui, line.left_center(), &answer.words, font(part::TEXT), colour, line.width());
    let at = way.rect(Align2::RIGHT_CENTER.anchor_size(pos2(right, rect.center().y), end.size()));
    kit::tell_cut(ui, at, &end, whole);
    ui.painter().galley(at.min, end, look.quiet);
}

/// The ground of a sheet that floats over the window.
fn sheet_ground(ui: &Ui, rect: Rect) {
    let look = Look::of(ui);
    let shadow = egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: look.shade };
    ui.painter().add(shadow.as_shape(rect, look.radius_menu));
    ui.painter().rect(rect, look.radius_menu, look.pane, look.rule(), egui::StrokeKind::Outside);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use craft::ui::runtime::commands::CommandRef;
    use serde_json::{Value, json};

    use super::{Answer, Goal, Group, Line, grouped, lines};

    /// The answers stand under the heads of their groups: the best one stays the first, which Enter takes, and none is lost.
    #[test]
    fn answers_stand_under_heads_and_the_best_stays_first() {
        let answer = |name: &str, goal: Goal| Answer::new(name.to_string(), "", goal);
        let found = grouped(vec![
            answer("Add Line", Goal::Command(CommandRef::new("text.addLine"))),
            answer("Line spacing", Goal::Command(CommandRef::with_params("app.settings", json!({"section": "text"})))),
            answer("underscore", Goal::Letter("underscore".into())),
            answer("Edit", Goal::Place("edit", Value::Null)),
            answer("Line", Goal::Place("edit", json!({"tool": "line"}))),
            answer("Add Guide", Goal::Command(CommandRef::new("guide.add"))),
        ]);
        let names: Vec<&str> = found.iter().map(|answer| answer.words.as_str()).collect();
        assert_eq!(names, ["Add Line", "Add Guide", "Line spacing", "underscore", "Edit", "Line"]);
        let many = (0..20).map(|n| answer(&format!("Command {n}"), Goal::Command(CommandRef::new(format!("a.{n}")))));
        let mut crowd = vec![answer("Edit", Goal::Place("edit", Value::Null)), answer("lines", Goal::Letter("lines".into()))];
        crowd.extend(many);
        let shown = grouped(crowd);
        let groups: Vec<Group> = shown.iter().map(|answer| Group::of(&answer.goal)).collect();
        assert_eq!((shown.len(), groups[0], groups[1], groups.last()), (8, Group::Places, Group::Commands, Some(&Group::Letters)));
        let heads: Vec<Group> = lines(&found).into_iter().filter_map(|line| if let Line::Head(group) = line { Some(group) } else { None }).collect();
        assert_eq!(heads, [Group::Commands, Group::Settings, Group::Letters, Group::Places, Group::Tools]);
        assert_eq!(lines(&found).len(), found.len() + heads.len());
    }
}
