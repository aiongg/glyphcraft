//! Font Info: what is true of the font and its files, on pages, in a window beside the work (`font.info`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`window`] | the window: where it stands, its keys, opening it at a field |
//! | [`font`] | units and grid, how names and components behave, the arrows, the version of the file |
//! | [`names`] | the names of the family and its styles, and which style is the bold one of which |
//! | [`credits`] | who made the font, its version, its license |
//! | [`lines`] | the room of a line, and where glyphs are cut off |
//! | [`files`] | the names in every file |
//! | [`more`] | every other field and parameter of the font, its masters and its styles, and adding one by name |
//! | [`fields`] | the fields the pages are made of |
//!
//! This module holds the list of the pages, the search over all fields, and that list of fields, which Search reads too.
//! A field is found by its name in the language of the window and by the English one. The names of parameters stay English.

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align, Key, Layout, Modifiers, Rect, Response, Ui, pos2, vec2};
use glyphcraft_engine::fontinfo::{Scope, catalog, fields as known};
use serde_json::{Value, json};

use super::frame::finds::{self, Thing, Typed};
use super::frame::search::Goal;
use super::kit::panel::{self, Row, RowTurn, Section};
use super::kit::{self, Icon, Way};
use super::release::work::Checked;
use super::tokens::{Look, part};
use super::{Place, PlaceCx, inset};
use crate::app::Msg;
use crate::app::tongue::Tongue;
use crate::panels::font_info::font_lists::{FontList, FontListWords};
use crate::panels::font_info::notes_tab;
use crate::shell::params::string;
use fields::{FIELD, Fields};
use names::Named;

pub mod credits;
pub mod fields;
pub mod files;
pub mod font;
pub mod lines;
pub mod more;
pub mod names;
pub mod window;

craft::ui::words! {
    /// The words of Font Info.
    pub struct InfoWords {
        title: "glyphcraftInfo.title" = "Font Info";
        find: "glyphcraftInfo.find" = "Find field";
        nothing: "glyphcraftInfo.nothing" = "Nothing found";
        font: "glyphcraftInfo.font" = "Font";
        names: "glyphcraftInfo.names" = "Names";
        credits: "glyphcraftInfo.credits" = "Credits";
        lines: "glyphcraftInfo.lines" = "Line spacing";
        files: "glyphcraftInfo.files" = "Files";
        notes: "glyphcraftInfo.notes" = "Note";
        more: "glyphcraftInfo.more" = "All parameters";
    }
}

/// What the window's content is called among the places of a slot. It is no place of the bar.
pub const ID: &str = "fontInfo";

/// The width of the list of pages, and in a narrow window.
const LIST: f32 = 180.0;
const LIST_NARROW: f32 = 132.0;
const NARROW: f32 = 520.0;
/// Most answers of the search.
const MOST: usize = 60;

/// The pages, in the order of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Font,
    Names,
    Credits,
    Lines,
    Files,
    Notes,
    More,
}

impl Page {
    pub const ALL: [Page; 7] = [Page::Font, Page::Names, Page::Credits, Page::Lines, Page::Files, Page::Notes, Page::More];

    /// Its name in commands.
    pub fn id(self) -> &'static str {
        match self {
            Page::Names => "names",
            Page::Credits => "credits",
            Page::Lines => "lines",
            Page::Files => "files",
            Page::Font => "font",
            Page::Notes => "notes",
            Page::More => "more",
        }
    }

    fn of(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.id() == id)
    }

    pub fn name(self, ui: &Ui) -> String {
        self.of_words(&Env::of(ui).words::<InfoWords>())
    }

    fn of_words(self, words: &InfoWords) -> String {
        let name = match self {
            Page::Names => &words.names,
            Page::Credits => &words.credits,
            Page::Lines => &words.lines,
            Page::Files => &words.files,
            Page::Font => &words.font,
            Page::Notes => &words.notes,
            Page::More => &words.more,
        };
        name.as_str().to_string()
    }
}

/// A place in the window. What it leaves out stays as one left it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Where {
    pub page: Option<Page>,
    /// On All parameters: whose they are.
    pub scope: Option<Scope>,
    /// On All parameters: which master or style, by its place in the font.
    pub target: Option<usize>,
    /// The field or parameter to go to, as the engine calls it.
    pub key: String,
    /// What the search holds.
    pub find: String,
}

impl Where {
    fn field(page: Page, scope: Scope, key: &str) -> Where {
        Where { page: Some(page), scope: Some(scope), key: key.to_string(), ..Where::default() }
    }

    /// Where the field `key` of `scope` stands; `None` for a name Font Info does not know.
    fn of_key(scope: Scope, key: &str) -> Option<Where> {
        let key = match (scope, catalog::canonical(key).unwrap_or(key)) {
            (Scope::Instance, "name") => return Some(Where { page: Some(Page::Names), ..Where::default() }),
            (Scope::Font, "versionMinor") => "versionMajor",
            (_, key) => key,
        };
        // Units, names and rights are the font's; a master or a style that has its own has it on All parameters.
        if let Some((page, own, ..)) = OWN.iter().find(|(page, own, ..)| *own == key && (scope == Scope::Font || *page == Page::Lines)) {
            return Some(Where::field(*page, Scope::Font, own));
        }
        let there = known::field(scope, key).is_some() || catalog::lookup(key).is_some();
        there.then(|| Where::field(Page::More, scope, key))
    }

    /// Where a check finds what it is about, from the name it gives the field: `master.customParameters.typoAscender`.
    fn of_source(field: &str) -> Option<Where> {
        let (scope, rest) = field.split_once('.')?;
        Where::of_key(Scope::from_name(scope)?, rest.rsplit('.').next()?)
    }

    fn value(&self) -> Value {
        json!({
            "page": self.page.map(Page::id),
            "scope": self.scope.map(Scope::name),
            "target": self.target,
            "key": self.key,
            "find": self.find,
        })
    }

    /// Reads [`Where::value`] and the parameters of `font.info`; what it cannot read it leaves out.
    fn read(value: &Value) -> Where {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
        Where {
            page: Page::of(text("page")),
            scope: Scope::from_name(text("scope")),
            target: value.get("target").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()),
            key: text("key").to_string(),
            find: text("find").to_string(),
        }
    }
}

/// Where the parameters of `font.info` lead in the window; `None` for a tab only the older panel has.
pub fn asked(params: &Value) -> Result<Option<Where>, String> {
    if let Some(at) = string(params, "field")?.and_then(Where::of_source) {
        return Ok(Some(at));
    }
    let page = match (string(params, "page")?, string(params, "tab")?) {
        (Some(id), _) => Some(Page::of(id).ok_or("unknown page: use font, names, credits, lines, files, notes or more")?),
        (None, Some("masters" | "exports" | "features")) => return Ok(None),
        (None, Some("font")) => Some(Page::Names),
        (None, Some("other")) => Some(Page::Font),
        (None, Some("notes")) => Some(Page::Notes),
        (None, Some(_)) => return Err("unknown tab: use font, masters, exports, features, other or notes".into()),
        (None, None) => None,
    };
    if let Some(scope) = string(params, "scope")?
        && Scope::from_name(scope).is_none()
    {
        return Err("unknown scope: use font, master or instance".into());
    }
    let given = Where { page, ..Where::read(params) };
    if page.is_some() || given.key.is_empty() {
        return Ok(Some(given));
    }
    let at = Where::of_key(given.scope.unwrap_or(Scope::Font), &given.key).ok_or("Font Info has no field with this `key`")?;
    Ok(Some(Where { target: given.target, ..at }))
}

/// A field of Font Info, for the searches.
pub struct Entry {
    pub name: String,
    pub english: String,
    pub others: Vec<String>,
    /// What it is for, in English.
    pub about: String,
    pub page: Page,
    pub at: Where,
}

/// The fields with a place of their own on a page: the key, the name, what others call it.
const OWN: &[(Page, &str, &str, &str)] = &[
    (Page::Font, "unitsPerEm", "Units per em", "units, upm, em size, scale font, 1000, 2048"),
    (Page::Font, font::SCALE, "Scale Font", "scale glyphs to, scale letters, change upm, convert units, resize"),
    (Page::Font, "gridSpacing", "Grid step", "grid spacing, rounding, decimals, snap"),
    (Page::Font, "gridSubdivision", "Subdivision", "grid subdivision, decimals, finer grid"),
    (Page::Font, "useCustomNaming", "Keep custom glyph names", "own glyph names, custom naming, keep glyph names, nice names"),
    (
        Page::Font,
        "disableAutomaticAlignment",
        "Align components automatically",
        "components placed by hand, parts placed by hand, automatic alignment, auto alignment, component alignment",
    ),
    (Page::Font, "keepAlternatesNextToBase", "Keep alternates beside base glyph", "keep alternates next to base glyph, glyph order, sorting"),
    (Page::Font, "keyboardIncrementShift", "Arrow with Shift", "arrow steps, nudge, keyboard increment, shift arrow, step size"),
    (Page::Font, "keyboardIncrementCmd", "Arrow with Ctrl", "arrow with cmd, arrow with command, nudge, keyboard increment, step size"),
    (Page::Font, "fileFormatVersion", "File format", "format version, source version, save for older version"),
    (Page::Font, "fontType", "Font type", "variable font, default"),
    (Page::Names, "familyName", "Family name", "font name, typeface name, menu name"),
    (Page::Credits, "designers", "Designer", "author, creator, made by"),
    (Page::Credits, "manufacturers", "Manufacturer", "published by, foundry, vendor, publisher, company"),
    (Page::Credits, "manufacturerURL", "Website", "vendor url, manufacturer url, foundry url, web page of the publisher"),
    (Page::Credits, "versionMajor", "Version", "version number, revision"),
    (Page::Credits, "vendorID", "Vendor ID", "maker's code, vendor code, achvendid, foundry code"),
    (Page::Credits, "copyrights", "Copyright", "rights, owner"),
    (Page::Credits, "trademarks", "Trademark", "registered name"),
    (Page::Credits, "fsType", "Embedding", "fstype, embed in pdf, installable, editable, restricted, rights"),
    (Page::Credits, "licenses", "License", "licence, license text, eula, ofl, open font license, terms"),
    (Page::Credits, "licenseURL", "License website", "license url, licence url, web page of the license"),
    (Page::Credits, "designerURL", "Designer website", "designer url, web page of the designer"),
    (Page::Credits, "date", "Date", "creation date, created"),
    (Page::Credits, "descriptions", "Description", "about the font"),
    (Page::Lines, "hheaAscender", "Line spacing", "line height, leading, vertical metrics, ascent, descent, line gap, typo, hhea, clipping, cut off"),
    (Page::Notes, NOTE, "Note", "comment, remarks, todo"),
];

/// The field of the page Note.
const NOTE: &str = "note";

/// Every page, every field, a field of a page by its place there and the others under All parameters, and the sections of
/// that page.
pub fn entries(ui: &Ui) -> Vec<Entry> {
    let t = Tongue::of(ui);
    let (words, english) = (Env::of(ui).words::<InfoWords>(), InfoWords::english());
    let page_of = |page: Page| Entry {
        name: page.of_words(&words),
        english: page.of_words(&english),
        others: Vec::new(),
        about: String::new(),
        page,
        at: Where { page: Some(page), ..Where::default() },
    };
    let mut out: Vec<Entry> = Page::ALL.into_iter().map(page_of).collect();
    let about = |key: &str| catalog::lookup(key).map(|spec| spec.summary.to_string()).unwrap_or_default();
    out.extend(OWN.iter().map(|(page, key, name, others)| Entry {
        name: t.name(name).into_owned(),
        english: (*name).to_string(),
        others: others.split(", ").map(str::to_string).chain([(*key).to_string()]).collect(),
        about: about(key),
        page: *page,
        at: Where::field(*page, Scope::Font, key),
    }));
    let own = |key: &str| OWN.iter().any(|(_, own, ..)| *own == key);
    let mut listed: Vec<&str> = Vec::new();
    for scope in [Scope::Font, Scope::Instance] {
        for field in known::fields(scope).iter().filter(|f| (!f.built_in || more::BUILT_IN.contains(&(scope, f.key))) && !own(f.key)) {
            if listed.contains(&field.key) {
                continue;
            }
            listed.push(field.key);
            out.push(Entry {
                name: t.name(field.label).into_owned(),
                english: field.label.to_string(),
                others: vec![field.key.to_string()],
                about: about(field.key),
                page: Page::More,
                at: Where::field(Page::More, scope, field.key),
            });
        }
    }
    for spec in catalog::all().iter().filter(|spec| !own(spec.name) && !listed.contains(&spec.name)) {
        // Where it is set most: for the font where it may be, else for a style, else for a master.
        let scope = [Scope::Font, Scope::Instance, Scope::Master].into_iter().find(|s| spec.scopes.allows(*s)).unwrap_or(Scope::Font);
        out.push(Entry {
            name: spec.name.to_string(),
            english: spec.name.to_string(),
            others: spec.aliases.iter().map(|alias| (*alias).to_string()).collect(),
            about: spec.summary.to_string(),
            page: Page::More,
            at: Where::field(Page::More, scope, spec.name),
        });
    }
    let (lists, english) = (Env::of(ui).words::<FontListWords>(), FontListWords::english());
    out.extend(FontList::ALL.into_iter().map(|list| Entry {
        name: list.title(&lists).as_str().to_string(),
        english: list.title(&english).as_str().to_string(),
        others: list.other_words().split(", ").map(str::to_string).collect(),
        about: String::new(),
        page: Page::More,
        at: Where::field(Page::More, Scope::Font, list.key()),
    }));
    out
}

/// Runs what controls of the older panel sent: a command for the field `key`, or a dialog.
fn carry_out(cx: &mut PlaceCx<'_>, fields: &mut Fields, key: &str, sent: Vec<Msg>) {
    for msg in sent {
        match msg {
            Msg::Run(command) => fields.run(cx, key, &command.id, command.params),
            Msg::Shell(command) => cx.fire(command),
            other => cx.old_window().sent.push(other),
        }
    }
}

/// The content of the window.
#[derive(Default)]
pub struct Info {
    page: Page,
    /// The font the pages were last about.
    doc: Option<u64>,
    find: String,
    /// The answer that Enter goes to.
    at: usize,
    /// The search had the keyboard in the last pass.
    finding: bool,
    /// Every field, made when one first searches, and for which language.
    things: Option<(Option<u64>, Vec<Thing>)>,
    fields: Fields,
    /// The names every style writes.
    named: Checked<(u64, u64), Result<Vec<Named>, String>>,
    font: font::Settings,
    names: names::Shown,
    lines: lines::Measured,
    files: files::Files,
    more: more::More,
}

/// The names every style writes, as far as they are known.
fn known_names(named: &Checked<(u64, u64), Result<Vec<Named>, String>>) -> Option<&[Named]> {
    named.last().and_then(|names| names.as_ref().ok()).map(Vec::as_slice)
}

impl Info {
    /// Starts afresh when another font came. The page and the search stay.
    fn enter(&mut self, cx: &PlaceCx<'_>) {
        let id = cx.view.doc.id;
        if self.doc != Some(id) {
            let (page, find, things) = (self.page, std::mem::take(&mut self.find), self.things.take());
            *self = Info { page, doc: Some(id), find, things, ..Info::default() };
        }
    }

    fn go(&mut self, at: &Where, cx: &PlaceCx<'_>) {
        self.find.clone_from(&at.find);
        self.at = 0;
        if let Some(page) = at.page {
            self.page = page;
        }
        if self.page == Page::More {
            self.more.go(at, &cx.view.doc);
        }
        if at.key.is_empty() {
            self.fields.leave();
        } else {
            self.fields.seek(&at.key);
        }
    }

    /// What is open on `page`, in a few words.
    fn open_on(&self, ui: &Ui, cx: &PlaceCx<'_>, page: Page) -> Option<String> {
        let env = Env::of(ui);
        match page {
            Page::Names => names::open(cx, known_names(&self.named), &env.words::<names::NamesWords>()),
            Page::Credits => credits::open(cx, &env.words::<credits::CreditsWords>()),
            Page::Lines => {
                // A count of another state of the font would be read as one of this.
                let now = (cx.view.doc.id, cx.view.doc.revision);
                lines::open(cx, self.lines.last().filter(|_| self.lines.fresh(&now)), &env.words::<lines::LinesWords>())
            }
            _ => None,
        }
    }

    /// The search and the pages under it, each with a sign when something on it is open. Gives where Enter in the search
    /// goes.
    fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &InfoWords) -> Option<Goal> {
        // The keys that go through the answers, before the field takes them.
        let (mut up, mut down) = (false, false);
        if self.finding && !self.find.is_empty() {
            (up, down) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        ui.add_space(part::M);
        let rect = panel::one(ui);
        let typed = kit::find(ui, rect, cx.slot.with((cx.place, "find")), words.find.as_str(), &mut self.find, false);
        self.finding = typed.has_focus;
        if typed.entered.is_some() {
            self.at = 0;
        }
        if up {
            self.at = self.at.saturating_sub(1);
        }
        if down {
            self.at = self.at.saturating_add(1);
        }
        ui.add_space(part::M);
        let searches = !self.find.trim().is_empty();
        let warn = Look::of(ui).warn;
        for page in Page::ALL {
            let (name, open) = (page.name(ui), self.open_on(ui, cx, page));
            let mut row = Row::new(page.id(), &name).on(!searches && self.page == page);
            if let Some(open) = &open {
                row = row.sign(Icon::Warning, warn, open);
            }
            if row.show(ui).1.is_some() {
                self.page = page;
                self.find.clear();
                self.fields.leave();
            }
        }
        if !(enter && typed.has_focus && searches) {
            return None;
        }
        let at = self.at;
        self.answers(ui).get(at).map(|(goal, ..)| goal.clone())
    }

    /// What the search finds, the best first: where it is, its name, its page.
    fn answers(&mut self, ui: &Ui) -> Vec<(Goal, String, String)> {
        let t = Tongue::of(ui);
        if self.things.as_ref().is_some_and(|(of, _)| *of != t.generation()) {
            self.things = None;
        }
        let (_, things) = self.things.get_or_insert_with(|| {
            let thing = |entry: Entry| finds::field_of(&t, &entry, entry.page.name(ui));
            (t.generation(), finds::beside_info(ui).into_iter().chain(entries(ui).into_iter().map(thing)).collect())
        });
        let typed = Typed::new(&self.find);
        let mut found: Vec<(u8, &Thing)> = things.iter().filter_map(|thing| Some((thing.rank(&typed)?, thing))).collect();
        found.sort_by_key(|(rank, _)| *rank);
        let out: Vec<_> = found.into_iter().take(MOST).map(|(_, thing)| (thing.goal.clone(), thing.name.clone(), thing.under.clone())).collect();
        self.at = self.at.min(out.len().saturating_sub(1));
        out
    }

    /// The page of the search. Gives where a press on an answer goes.
    fn found(&mut self, ui: &mut Ui, words: &InfoWords) -> Option<Goal> {
        let answers = self.answers(ui);
        let mut chosen = None;
        panel::body(ui, "found", |ui| {
            ui.add_space(part::M);
            Section::bare(ui, "info.found", |ui| {
                if answers.is_empty() {
                    panel::empty(ui, words.nothing.as_str());
                }
                panel::list(ui, |ui| {
                    for (nth, (goal, name, page)) in answers.iter().enumerate() {
                        if let Some(RowTurn::Press(_) | RowTurn::Open) = Row::new(nth, name).quiet(page).on(nth == self.at).show(ui).1 {
                            chosen = Some(goal.clone());
                        }
                    }
                });
            });
        });
        chosen
    }

    fn note(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        ui.add_space(part::L);
        let doc = std::rc::Rc::clone(&cx.view.doc);
        let mut sent = Vec::new();
        Section::bare(ui, "info.note", |ui| {
            let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::field()));
            if self.fields.reach(ui, NOTE, room) {
                self.fields.found();
            }
            notes_tab::view(ui, &doc.font.note, &mut sent);
            self.fields.fault(ui, NOTE);
        });
        carry_out(cx, &mut self.fields, NOTE, sent);
    }
}

impl Place for Info {
    /// The whole of the window.
    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let now = (cx.view.doc.id, cx.view.doc.revision);
        self.named.keep(cx, ui.ctx(), &now, "font info names", names::read);
        let words = Env::of(ui).words::<InfoWords>();
        let look = Look::of(ui);
        let room = ui.max_rect();
        let wide = if room.width() < NARROW { LIST_NARROW } else { LIST };
        let left = Rect::from_min_max(room.min, pos2(room.left() + wide, room.bottom()));
        let right = Rect::from_min_max(pos2(left.right() + 1.0, room.top()), room.max);
        ui.painter().rect_filled(room, 0.0, look.pane);
        // The list of pages comes first: from the right it stands at the right.
        let way = Way::of(room);
        ui.painter().vline(way.x(left.right() + 0.5), room.y_range(), look.rule());
        let (left, right) = (way.rect(left), way.rect(right));
        let mut going = kit::part(ui, left, "pages", Layout::top_down(Align::Min), |ui| inset(ui, part::SIDE, |ui| self.list(ui, cx, &words)));
        if !self.find.trim().is_empty() && going.is_none() {
            going = kit::part(ui, right, "answers", Layout::top_down(Align::Min), |ui| self.found(ui, &words));
        } else {
            let page = self.page;
            kit::part(ui, right, page.id(), Layout::top_down(Align::Min), |ui| {
                panel::body(ui, page.id(), |ui| {
                    let (fields, names) = (&mut self.fields, known_names(&self.named));
                    match page {
                        Page::Font => self.font.page(ui, cx, fields),
                        Page::Names => names::page(ui, cx, &mut self.names, fields, names),
                        Page::Credits => credits::page(ui, cx, fields),
                        Page::Lines => lines::page(ui, cx, &mut self.lines, fields),
                        Page::Files => self.files.page(ui, cx, fields, names),
                        Page::Notes => self.note(ui, cx),
                        Page::More => self.more.page(ui, cx, fields),
                    }
                });
            });
        }
        match going {
            Some(Goal::Info(at)) => self.go(&at, cx),
            // The window closes for it.
            Some(Goal::Place(place, at)) => cx.go(place, at),
            _ => return,
        }
        ui.ctx().request_repaint();
    }

    /// `at` is a [`Where`].
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        self.go(&Where::read(at), cx);
    }

    fn another_font(&mut self) {
        self.fields.another_font();
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, _: &mut PlaceCx<'_>) {
        if tag == FIELD {
            self.fields.answer(out);
        }
    }
}

#[cfg(test)]
mod tests;
