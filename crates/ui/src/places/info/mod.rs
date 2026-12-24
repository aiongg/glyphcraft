//! Font Info: what is true of the font and its files, on pages, in a window beside the work (`font.info`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`window`] | the window: where it stands, its keys, opening it at a field |
//! | [`more`] | every other detail of the font, its weights and its styles, and adding one by name |
//! | [`font`] | units, grid, steps of the arrows, how names and parts behave |
//! | [`files`] | which styles become files, and the names in them |
//!
//! Names, Credits and Lines are the pages of Release ([`Pages`]). This module holds the list of the pages, the search over
//! all fields, and that list of fields, which Search reads too.

use craft::ui::runtime::env::Env;
use egui::{Align, Key, Layout, Modifiers, Rect, Response, ScrollArea, Ui, pos2, vec2};
use glyphcraft_engine::fontinfo::{Scope, catalog, fields};
use serde_json::{Value, json};

use super::frame::finds::{self, Thing, Typed};
use super::frame::search::Goal;
use super::kit;
use super::release::Pages;
use super::release::parts::{self, FIELD, Fields, Stand};
use super::tokens::{Look, bold, font as face, gap, size};
use super::{Place, PlaceCx, inset};
use crate::app::Msg;
use crate::panels::font_info::notes_tab;
use crate::shell::params::string;

pub mod files;
pub mod font;
pub mod more;
pub mod window;

craft::ui::words! {
    /// The words of Font Info.
    pub struct InfoWords {
        title: "glyphcraftInfo.title" = "Font Info";
        find: "glyphcraftInfo.find" = "Search all fields";
        nothing: "glyphcraftInfo.nothing" = "Nothing found";
        names: "glyphcraftInfo.names" = "Names";
        credits: "glyphcraftInfo.credits" = "Credits";
        lines: "glyphcraftInfo.lines" = "Lines";
        files: "glyphcraftInfo.files" = "Files";
        font: "glyphcraftInfo.font" = "Font";
        notes: "glyphcraftInfo.notes" = "Notes";
        more: "glyphcraftInfo.more" = "More";
        heights_for: "glyphcraftInfo.heightsFor" = "x-height, cap height, ascender and descender of each weight";
        axes_for: "glyphcraftInfo.axesFor" = "What a variable font changes, and where each drawing stands";
        weights_for: "glyphcraftInfo.weightsFor" = "The drawings of the font, from light to heavy";
    }
}

/// What the window's content is called among the places of a slot. It is no place of the bar.
pub const ID: &str = "fontInfo";

/// The width of the list of pages, and in a narrow window.
const LIST: f32 = 168.0;
const LIST_NARROW: f32 = 128.0;
const NARROW: f32 = 520.0;
/// Most answers of the search, and the height of one.
const MOST: usize = 60;
const ANSWER: f32 = 44.0;

/// The pages, in the order of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Names,
    Credits,
    Lines,
    Files,
    Font,
    Notes,
    More,
}

impl Page {
    pub const ALL: [Page; 7] = [Page::Names, Page::Credits, Page::Lines, Page::Files, Page::Font, Page::Notes, Page::More];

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
        let words = Env::of(ui).words::<InfoWords>();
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
    /// On More: whose details.
    pub scope: Option<Scope>,
    /// On More: which weight or style, by its place in the font.
    pub target: Option<usize>,
    /// The field or parameter to go to, as the engine calls it.
    pub key: String,
    /// On More: what its search holds.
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
        // Units, names and rights are the font's; a weight or a style that has its own has it on More.
        if let Some((page, own, ..)) = OWN.iter().find(|(page, own, ..)| *own == key && (scope == Scope::Font || *page == Page::Lines)) {
            return Some(Where::field(*page, Scope::Font, own));
        }
        let known = fields::field(scope, key).is_some() || catalog::lookup(key).is_some();
        known.then(|| Where::field(Page::More, scope, key))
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
        (Some(id), _) => Some(Page::of(id).ok_or("unknown page: use names, credits, lines, files, font, notes or more")?),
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
    pub others: Vec<String>,
    pub about: String,
    pub page: Page,
    pub at: Where,
}

/// The fields with a place of their own on a page: the key, the name, what others call it.
const OWN: &[(Page, &str, &str, &str)] = &[
    (Page::Names, "familyName", "Family name", "font name, typeface name, menu name"),
    (Page::Credits, "versionMajor", "Version", "version number, revision"),
    (Page::Credits, "date", "Date", "creation date, created"),
    (Page::Credits, "designers", "Designer", "author, creator, made by"),
    (Page::Credits, "designerURL", "Web page of the designer", "designer url, website"),
    (Page::Credits, "manufacturers", "Published by", "manufacturer, foundry, vendor, publisher, company"),
    (Page::Credits, "manufacturerURL", "Web page of the publisher", "vendor url, manufacturer url, foundry url"),
    (Page::Credits, "copyrights", "Copyright", "rights, owner"),
    (Page::Credits, "licenses", "License", "licence, eula, ofl, open font license, terms"),
    (Page::Credits, "licenseURL", "Web page of the license", "license url, licence url"),
    (Page::Credits, "trademarks", "Trademark", "registered name"),
    (Page::Credits, "descriptions", "About the font", "description"),
    (Page::Credits, "vendorID", "Maker's code", "vendor id, vendor code, achvendid, foundry code"),
    (Page::Credits, "fsType", "Embedding", "embedding, fstype, embed in pdf, installable, editable, restricted, rights"),
    (Page::Lines, "hheaAscender", "Line spacing", "line height, leading, vertical metrics, ascent, descent, line gap, typo, hhea, clipping, cut off"),
    (Page::Font, "unitsPerEm", "Units", "units per em, upm, em size, scale font, 1000, 2048"),
    (Page::Font, font::SCALE, "Scale glyphs to", "scale letters, scale font, change upm, convert units, resize"),
    (Page::Font, "gridSpacing", "Grid", "grid spacing, rounding, decimals, snap"),
    (Page::Font, "gridSubdivision", "Subdivision", "grid subdivision, decimals, finer grid"),
    (Page::Font, "keyboardIncrementShift", "Arrow with Shift", "arrow steps, nudge, keyboard increment, shift arrow, step size"),
    (Page::Font, "keyboardIncrementCmd", "Arrow with Ctrl", "arrow with cmd, arrow with command, nudge, keyboard increment, step size"),
    (Page::Font, "useCustomNaming", "Own glyph names", "custom naming, keep glyph names, nice names"),
    (
        Page::Font,
        "disableAutomaticAlignment",
        "Components placed by hand",
        "parts placed by hand, automatic alignment, auto alignment, component alignment",
    ),
    (Page::Font, "keepAlternatesNextToBase", "Alternates beside base glyph", "keep alternates next to base glyph, glyph order, sorting"),
    (Page::Font, "fileFormatVersion", "File format", "format version, source version, save for older version"),
    (Page::Font, "fontType", "Font type", "variable font, default"),
    (Page::Notes, NOTE, "Note", "comment, remarks, todo"),
];

/// The field of the page Notes.
const NOTE: &str = "note";

/// Every page and every field, a field of a page by its place there and the others under More.
pub fn entries(ui: &Ui) -> Vec<Entry> {
    let page_of = |page: Page| Where { page: Some(page), ..Where::default() };
    let mut out: Vec<Entry> =
        Page::ALL.into_iter().map(|page| Entry { name: page.name(ui), others: Vec::new(), about: String::new(), page, at: page_of(page) }).collect();
    let about = |key: &str| catalog::lookup(key).map(|spec| spec.summary.to_string()).unwrap_or_default();
    out.extend(OWN.iter().map(|(page, key, name, others)| Entry {
        name: (*name).to_string(),
        others: others.split(", ").map(str::to_string).chain([(*key).to_string()]).collect(),
        about: about(key),
        page: *page,
        at: Where::field(*page, Scope::Font, key),
    }));
    let own = |key: &str| OWN.iter().any(|(_, own, ..)| *own == key);
    let mut listed: Vec<&str> = Vec::new();
    for scope in [Scope::Font, Scope::Instance] {
        for field in fields::fields(scope).iter().filter(|f| (!f.built_in || more::BUILT_IN.contains(&(scope, f.key))) && !own(f.key)) {
            if listed.contains(&field.key) {
                continue;
            }
            listed.push(field.key);
            out.push(Entry {
                name: field.label.to_string(),
                others: vec![field.key.to_string()],
                about: about(field.key),
                page: Page::More,
                at: Where::field(Page::More, scope, field.key),
            });
        }
    }
    for spec in catalog::all().iter().filter(|spec| !own(spec.name) && !listed.contains(&spec.name)) {
        // Where it is set most: for the font where it may be, else for a style, else for a weight.
        let scope = [Scope::Font, Scope::Instance, Scope::Master].into_iter().find(|s| spec.scopes.allows(*s)).unwrap_or(Scope::Font);
        out.push(Entry {
            name: spec.name.to_string(),
            others: spec.aliases.iter().map(|alias| (*alias).to_string()).collect(),
            about: spec.summary.to_string(),
            page: Page::More,
            at: Where::field(Page::More, scope, spec.name),
        });
    }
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
    /// Every field with what it does, made when one first searches.
    things: Option<Vec<(Thing, String)>>,
    pages: Pages,
    font: font::Settings,
    files: files::Files,
    more: more::More,
}

impl Info {
    /// Starts afresh when another font came.
    fn enter(&mut self, cx: &PlaceCx<'_>) {
        let id = cx.view.doc.id;
        if self.doc != Some(id) {
            self.doc = Some(id);
            self.pages = Pages::default();
            self.font = font::Settings::default();
            self.files = files::Files::default();
            self.more = more::More::default();
        }
    }

    fn go(&mut self, at: &Where) {
        self.find.clear();
        if let Some(page) = at.page {
            self.page = page;
        }
        if self.page == Page::More {
            self.more.go(at);
        }
        if !at.key.is_empty() {
            self.pages.fields.seek(&at.key);
        }
    }

    /// The search and the pages under it, each with a mark when something on it is open.
    fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &InfoWords) -> Option<Goal> {
        // The keys that go through the answers, before the field takes them.
        let (mut up, mut down) = (false, false);
        if self.finding && !self.find.is_empty() {
            (up, down) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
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
        ui.add_space(gap::S);
        let searches = !self.find.trim().is_empty();
        for page in Page::ALL {
            let row = kit::row(ui, None, &page.name(ui), "", !searches && self.page == page);
            let stand = match page {
                Page::Names => self.pages.names_stand(ui, cx).1,
                Page::Credits => self.pages.credits_stand(ui, cx).1,
                Page::Lines => self.pages.lines_stand(ui, cx).1,
                _ => Stand::Done,
            };
            let at = pos2(row.rect.right() - gap::M, row.rect.center().y);
            if stand == Stand::Open {
                parts::mark(ui, at, stand);
            } else if page == Page::Notes && !cx.view.doc.font.note.trim().is_empty() {
                ui.painter().circle_filled(at, 3.0, Look::of(ui).quiet);
            }
            if row.clicked() {
                self.page = page;
                self.find.clear();
            }
        }
        let first = (enter && typed.has_focus && searches).then(|| self.answers(ui).get(self.at).map(|(at, ..)| at.clone()));
        first.flatten()
    }

    /// What the search finds, the best first: where it is, its name, its page, what it does.
    fn answers(&mut self, ui: &Ui) -> Vec<(Goal, String, String, String)> {
        let things = self.things.get_or_insert_with(|| {
            let thing = |entry: Entry| (finds::field_of(&entry, entry.page.name(ui)), entry.about);
            let words = Env::of(ui).words::<InfoWords>();
            let about = [&words.heights_for, &words.axes_for, &words.weights_for].map(|words| words.as_str().to_string());
            finds::beside_info(ui).into_iter().zip(about).chain(entries(ui).into_iter().map(thing)).collect()
        });
        let typed = Typed::new(&self.find);
        let mut found: Vec<(u8, &Thing, &String)> = things.iter().filter_map(|(thing, about)| Some((thing.rank(&typed)?, thing, about))).collect();
        found.sort_by_key(|(rank, ..)| *rank);
        let answer = |(_, thing, about): (u8, &Thing, &String)| (thing.goal.clone(), thing.name.clone(), thing.under.clone(), about.clone());
        let out: Vec<_> = found.into_iter().take(MOST).map(answer).collect();
        self.at = self.at.min(out.len().saturating_sub(1));
        out
    }

    /// The page of the search.
    fn found(&mut self, ui: &mut Ui, words: &InfoWords) -> Option<Goal> {
        let look = Look::of(ui);
        let answers = self.answers(ui);
        let mut chosen = None;
        ScrollArea::vertical().id_salt("found").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.add_space(gap::S);
            inset(ui, gap::S, |ui| {
                if answers.is_empty() {
                    parts::note(ui, words.nothing.as_str());
                }
                for (nth, (at, name, page, about)) in answers.iter().enumerate() {
                    let rect = ui.allocate_space(vec2(ui.available_width(), ANSWER)).1;
                    let on = nth == self.at;
                    let response = kit::press_on(ui, rect, ui.scope_id().with(("found", nth)), name, true, on);
                    if on || response.hovered() {
                        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                    }
                    kit::controls::focus_ring(ui, &response, rect, look);
                    detail(ui, rect.shrink2(vec2(gap::S, 0.0)), name, page, about);
                    if response.clicked() {
                        chosen = Some(at.clone());
                    }
                }
            });
        });
        chosen
    }

    fn notes(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &InfoWords) {
        parts::page(ui, words.notes.as_str(), |ui| {
            ui.add_space(gap::S);
            let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), size::control()));
            if self.pages.fields.reach(ui, NOTE, room) {
                self.pages.fields.found();
            }
            let doc = std::rc::Rc::clone(&cx.view.doc);
            let mut sent = Vec::new();
            notes_tab::view(ui, &doc.font.note, &mut sent);
            carry_out(cx, &mut self.pages.fields, NOTE, sent);
            self.pages.fields.fault(ui, NOTE);
        });
    }
}

/// A name with quiet words at the end of its line, and what it is for under it, inside `rect`.
fn detail(ui: &Ui, rect: Rect, name: &str, end: &str, about: &str) {
    let look = Look::of(ui);
    let (first, second) = (rect.center().y - 9.0, rect.center().y + 9.0);
    let first = if about.is_empty() { rect.center().y } else { first };
    let end = kit::say(ui, pos2(rect.right(), first), egui::Align2::RIGHT_CENTER, end, face(size::SMALL), look.quiet);
    kit::lay_line(ui, pos2(rect.left(), first), name, bold(size::TEXT), look.text, end.left() - rect.left() - gap::S);
    kit::lay_line(ui, pos2(rect.left(), second), about, face(size::SMALL), look.quiet, rect.width());
}

impl Place for Info {
    /// The whole of the window.
    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        self.pages.keep(ui, cx);
        let words = Env::of(ui).words::<InfoWords>();
        let look = Look::of(ui);
        let room = ui.max_rect();
        let wide = if room.width() < NARROW { LIST_NARROW } else { LIST };
        let left = Rect::from_min_max(room.min, pos2(room.left() + wide, room.bottom()));
        let right = Rect::from_min_max(pos2(left.right() + 1.0, room.top()), room.max);
        ui.painter().rect_filled(room, 0.0, look.pane);
        ui.painter().rect_filled(right, 0.0, look.paper);
        ui.painter().vline(left.right() + 0.5, room.y_range(), look.rule());
        let mut going = kit::part(ui, left.shrink(gap::S), "pages", Layout::top_down(Align::Min), |ui| self.list(ui, cx, &words));
        if !self.find.trim().is_empty() && going.is_none() {
            going = kit::part(ui, right, "answers", Layout::top_down(Align::Min), |ui| self.found(ui, &words));
        } else {
            kit::part(ui, right, self.page.id(), Layout::top_down(Align::Min), |ui| match self.page {
                Page::Names => self.pages.names(ui, cx),
                Page::Credits => self.pages.credits(ui, cx),
                Page::Lines => self.pages.lines(ui, cx),
                Page::Files => self.files.page(ui, cx, &self.pages),
                Page::Font => self.font.page(ui, cx, &mut self.pages.fields),
                Page::Notes => self.notes(ui, cx, &words),
                Page::More => self.more.page(ui, cx, &mut self.pages.fields),
            });
        }
        match going {
            Some(Goal::Info(at)) => self.go(&at),
            // The window closes for it.
            Some(Goal::Place(place, at)) => cx.go(place, at),
            _ => return,
        }
        ui.ctx().request_repaint();
    }

    /// `at` is a [`Where`].
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        self.go(&Where::read(at));
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, _: &mut PlaceCx<'_>) {
        if tag == FIELD {
            self.pages.fields.answer(out);
        }
    }
}

#[cfg(test)]
mod tests;
