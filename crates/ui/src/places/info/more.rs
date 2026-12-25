//! The page All parameters (card I1): every field and parameter of the font, of its masters and of its styles that has no
//! place of its own. A button adds another one, which is found by name in a list.
//!
//! What a value takes, and the commands that change it, are those of the older panel ([`rows`]), and so are the editors of
//! values that are more than a word or a number. With all masters or styles chosen a row edits all of them, and one whose
//! values differ says so.

use std::borrow::Cow;
use std::rc::Rc;

use craft::ui::contract::{Entry, Props as _, ShowContainer as _};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use egui::{Align, Layout, Rect, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::fontinfo::rows::RowKind;
use glyphcraft_engine::fontinfo::{Scope, catalog, fields as known};
use glyphcraft_engine::language_list::folded;
use glyphcraft_model::{Font, StyleId};
use serde_json::{Value, json};

use super::fields::{self, Fields};
use super::{Where, carry_out};
use crate::app::Msg;
use crate::app::models::font_info::{Editor, RowModel, RowSort, builtin, rows as rows_of};
use crate::app::models::font_lists::{self, FontLists};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::panels::font_info::font_lists::{self as lists_view, FontList};
use crate::panels::font_info::param_value::{self, Edit, number_json};
use crate::panels::font_info::rows::{self, RowAction};
use crate::panels::font_info::tools_menu;
use crate::places::frame::finds::{Thing, Typed, field_of};
use crate::places::kit::panel::{self, Button, Choice, FindPick, IconButton, List, Number, Row, Section, Segment, Text, Turn};
use crate::places::kit::{self, Icon, Way};
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, font, part};
use crate::places::{PlaceCx, inset};
use crate::shell::font_info::Target;

craft::ui::words! {
    /// The words of the page All parameters.
    pub struct MoreWords {
        font: "glyphcraftInfoMore.font" = "Font";
        master: "glyphcraftInfoMore.master" = "Master";
        style: "glyphcraftInfoMore.style" = "Instance";
        all_masters: "glyphcraftInfoMore.allMasters" = "All masters";
        all_styles: "glyphcraftInfoMore.allStyles" = "All instances";
        no_styles: "glyphcraftInfoMore.noStyles" = "No instances";
        none: "glyphcraftInfoMore.none" = "No parameters";
        add: "glyphcraftInfoMore.add" = "Add Parameter…";
        find: "glyphcraftInfoMore.find" = "Find Parameter";
        add_own: "glyphcraftInfoMore.addOwn" = "Add Custom Parameter";
        add_named: template "glyphcraftInfoMore.addNamed" = "Add {name}";
        remove: "glyphcraftInfoMore.remove" = "Delete Parameter";
        used: template "glyphcraftInfoMore.used" = "Use {name}";
        on: "glyphcraftInfoMore.on" = "On";
        edit: "glyphcraftInfoMore.edit" = "Edit…";
        wrong: "glyphcraftInfoMore.wrong" = "A number";
        /// Why there is no section for the names of axis values.
        no_axes: "glyphcraftInfoMore.noAxes" = "The font has no axes.";
    }
}

/// The fields that are always there and have no page of their own.
pub const BUILT_IN: &[(Scope, &str)] = &[(Scope::Master, "name"), (Scope::Instance, "weightClass"), (Scope::Instance, "widthClass")];

/// The width of the switch between font, master and style.
const SEGMENTS: f32 = 200.0;
/// The part of a row that its field takes, and the least of it.
const SHARE: f32 = 0.4;
const FIELD: f32 = 130.0;
/// What a refusal about names of axis values and variation sequences stands under.
const LISTS: &str = "lists";

/// Which masters or styles the rows are of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    All,
    One(usize),
}

/// What was chosen in one document: a master by its id or a style by its number, or `None` for all.
type Held<K> = Option<(u64, Option<K>)>;

/// The place of what is `held` in the list `all` of the document `doc`. `None` when nothing is, or the font has it no longer.
fn which<K: PartialEq>(held: &Held<K>, doc: u64, mut all: impl Iterator<Item = K>) -> Option<Which> {
    match held.as_ref().filter(|(of, _)| *of == doc)? {
        (_, None) => Some(Which::All),
        (_, Some(one)) => all.position(|key| key == *one).map(Which::One),
    }
}

/// Something that can be added.
struct Add {
    key: &'static str,
    /// As it is drawn; the name of a parameter stays English.
    name: String,
    about: String,
    /// It may be there more than once.
    often: bool,
    thing: Thing,
}

/// The rows of a target, for one revision of the font and of the settings, where own export profiles are.
struct Rows {
    of: (u64, u64, u64),
    target: Target,
    rows: Vec<RowModel>,
    lists: FontLists,
    own_profiles: bool,
}

/// A scope and a language, and what can be added there.
type Adds = ((Scope, Option<u64>), Rc<Vec<Add>>);

/// What the page remembers.
#[derive(Default)]
pub struct More {
    /// Whose parameters show; those of the font at first.
    scope: Option<Scope>,
    /// The chosen master and style. Without a choice it is the held master, and the first style.
    master: Held<String>,
    style: Held<StyleId>,
    /// For a scope and a language.
    adds: Option<Adds>,
    shown: Option<Rc<Rows>>,
    /// What one was led to and the font does not have yet: it stands over the rows with a button that adds it.
    offer: Option<String>,
    /// The row that a command is adding. The way leads to it once it is there, and until then nothing is offered.
    adding: Option<String>,
    /// One was led to the names of axis values, and the font has no axes: a line says so.
    no_axes: bool,
}

/// Everything `scope` takes, by name in the language of `t`.
fn all(t: &Tongue, scope: Scope) -> Vec<Add> {
    let entry = |name: &str, english: &'static str, key: &'static str, others: Vec<String>, about: &'static str| super::Entry {
        name: name.to_string(),
        english: english.to_string(),
        others: std::iter::once(key.to_string()).chain(others).collect(),
        about: about.to_string(),
        page: super::Page::More,
        at: Where::field(super::Page::More, scope, key),
    };
    let others = |aliases: &[&str]| -> Vec<String> { aliases.iter().map(|alias| (*alias).to_string()).collect() };
    let mut out: Vec<Add> = Vec::new();
    for field in known::fields(scope).iter().filter(|field| !field.built_in) {
        let spec = catalog::lookup(field.key);
        let about = spec.map_or("", |spec| spec.summary);
        let name = t.name(field.label).into_owned();
        let known = entry(&name, field.label, field.key, others(spec.map(|spec| spec.aliases).unwrap_or_default()), about);
        out.push(Add { key: field.key, name, about: t.name(about).into_owned(), often: false, thing: field_of(t, &known, String::new()) });
    }
    for spec in catalog::all().iter().filter(|spec| spec.scopes.allows(scope) && known::field(scope, spec.name).is_none()) {
        out.push(Add {
            key: spec.name,
            name: spec.name.to_string(),
            about: t.name(spec.summary).into_owned(),
            often: spec.repeatable,
            thing: field_of(t, &entry(spec.name, spec.name, spec.name, others(spec.aliases), spec.summary), String::new()),
        });
    }
    out.sort_by_cached_key(|add| folded(&add.name));
    out
}

/// The rows of `target` in the font of the document `doc`: the fields that are always there, the added ones, the parameters.
fn read(doc: u64, font: &Font, target: &Target) -> Vec<RowModel> {
    let variable = target.scope == Scope::Instance && target.indices.iter().all(|at| font.instances.get(*at).is_some_and(|i| i.kind.is_some()));
    let built_in = BUILT_IN.iter().filter(|(scope, _)| *scope == target.scope && !variable).map(|(scope, key)| {
        // A style that states no class has a field for it all the same.
        builtin(font, target, key).unwrap_or_else(|| RowModel {
            key: (*key).to_string(),
            label: known::field(*scope, key).map_or(*key, |field| field.label).to_string(),
            enabled: true,
            editor: Editor::Number(None),
            ..RowModel::default()
        })
    });
    let mut rows: Vec<RowModel> = built_in.chain(rows_of(font, target, RowKind::Field)).chain(rows_of(font, target, RowKind::Param)).collect();
    rows.iter_mut().for_each(|row| row.of.doc = doc);
    rows
}

/// The name of `row` as it is drawn: a field has one of ours, a parameter the one it has in the file.
fn label_of<'a>(t: &'a Tongue, row: &'a RowModel) -> Cow<'a, str> {
    if row.sort == RowSort::Param { Cow::Borrowed(&row.label) } else { t.name(&row.label) }
}

/// What a row is called on this page: rows of one name are told apart by their number.
fn key_of(key: &str, nth: usize) -> String {
    if nth == 0 { key.to_string() } else { format!("{key} {nth}") }
}

impl More {
    /// Shows whose details `at` is about, in the font `doc`.
    pub fn go(&mut self, at: &Where, doc: &Doc) {
        self.scope = at.scope.or(self.scope);
        if let (Some(target), Some(scope)) = (at.target, self.scope) {
            self.hold(doc, scope, Which::One(target));
        }
        self.turned();
    }

    /// Chooses a master or a style, as `scope` says. A place the font lacks changes nothing.
    fn hold(&mut self, doc: &Doc, scope: Scope, chosen: Which) {
        let font = &doc.font;
        match (scope, chosen) {
            (Scope::Font, _) => {}
            (Scope::Master, Which::All) => self.master = Some((doc.id, None)),
            (Scope::Instance, Which::All) => self.style = Some((doc.id, None)),
            (Scope::Master, Which::One(at)) => {
                if let Some(master) = font.masters.get(at) {
                    self.master = Some((doc.id, Some(master.id.clone())));
                }
            }
            (Scope::Instance, Which::One(at)) => {
                if let Some(style) = font.instances.get(at) {
                    self.style = Some((doc.id, Some(style.style_id)));
                }
            }
        }
    }

    /// Others show from now on.
    fn turned(&mut self) {
        self.offer = None;
        self.adding = None;
        self.no_axes = false;
    }

    /// The masters or styles the rows are of; `None` where the font has none.
    fn target(&self, cx: &PlaceCx<'_>, scope: Scope) -> Option<Target> {
        let (doc, font) = (cx.view.doc.id, &cx.view.doc.font);
        let (count, which) = match scope {
            Scope::Font => return Some(Target::font()),
            Scope::Master => {
                let held = cx.view.doc.weights.get(cx.view.weight).and_then(|weight| weight.nearest());
                let held = held.and_then(|id| font.masters.iter().position(|master| master.id == id));
                let chosen = which(&self.master, doc, font.masters.iter().map(|m| m.id.clone()));
                (font.masters.len(), chosen.unwrap_or(Which::One(held.unwrap_or(0))))
            }
            Scope::Instance => {
                let chosen = which(&self.style, doc, font.instances.iter().map(|i| i.style_id));
                (font.instances.len(), chosen.unwrap_or(Which::One(0)))
            }
        };
        let indices = match which {
            _ if count == 0 => return None,
            Which::All => (0..count).collect(),
            Which::One(at) => vec![at],
        };
        Some(Target { scope, indices })
    }

    /// The rows of `target`, read again when the font changed.
    fn shown(&mut self, cx: &mut PlaceCx<'_>, target: &Target) -> Rc<Rows> {
        let of = (cx.view.doc.id, cx.view.doc.revision, cx.app.session.settings().revision());
        if let Some(shown) = self.shown.as_ref().filter(|shown| shown.of == of && shown.target == *target) {
            return Rc::clone(shown);
        }
        let doc = Rc::clone(&cx.view.doc);
        let of_font = target.scope == Scope::Font;
        let own_profiles = target.scope == Scope::Instance
            && glyphcraft_engine::cmd::export_profiles::profiles(&cx.old_window().session).0.iter().any(|profile| !profile.built_in);
        let shown = Rc::new(Rows {
            of,
            target: target.clone(),
            rows: read(doc.id, &doc.font, target),
            lists: if of_font { font_lists::project(&doc.font) } else { FontLists::default() },
            own_profiles,
        });
        self.shown = Some(Rc::clone(&shown));
        shown
    }

    fn adds(&mut self, t: &Tongue, scope: Scope) -> Rc<Vec<Add>> {
        let now = (scope, t.generation());
        if let Some((_, adds)) = self.adds.as_ref().filter(|(of, _)| *of == now) {
            return Rc::clone(adds);
        }
        let adds = Rc::new(all(t, scope));
        self.adds = Some((now, Rc::clone(&adds)));
        adds
    }

    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields) {
        let words = Env::of(ui).words::<MoreWords>();
        let scope = self.scope.unwrap_or(Scope::Font);
        let target = self.target(cx, scope);
        let shown = target.as_ref().map(|target| self.shown(cx, target));
        let mut sent = Vec::new();
        ui.add_space(part::M);
        let pick = Section::bare(ui, "info.whose", |ui| {
            let pick = self.bar(ui, scope, shown.as_deref(), &words, &mut sent);
            if let Some(target) = &target {
                self.which(ui, cx, target, &words);
            }
            pick
        });
        carry_out(cx, fields, "", sent);
        Section::bare(ui, "info.rows", |ui| {
            let Some(shown) = &shown else {
                panel::empty(ui, words.no_styles.as_str());
                return;
            };
            match pick {
                Some(FindPick::Row(nth)) => {
                    if let Some(add) = self.adds(&Tongue::of(ui), scope).get(nth) {
                        self.add(cx, fields, shown, add.key);
                    }
                }
                Some(FindPick::Foot(name)) if !name.is_empty() => {
                    let name = catalog::canonical(&name).unwrap_or(&name);
                    // One the engine knows and the font has is no second one.
                    if shown.held(name) > 0 { fields.seek(name) } else { self.add(cx, fields, shown, name) }
                }
                _ => {}
            }
            self.offered(ui, cx, fields, shown, &words);
            self.rows(ui, cx, fields, shown, &words);
            if scope == Scope::Font {
                let mut sent = Vec::new();
                let has_axes = !cx.view.doc.font.axes.is_empty();
                Stack::new().id_salt("lists").show(ui, |ui, _| {
                    for list in FontList::ALL {
                        let sought = fields.sought() == Some(list.key());
                        if !list.shows(has_axes) {
                            // The way led here in a font without axes.
                            self.no_axes |= sought;
                            if self.no_axes {
                                let line = panel::one(ui);
                                if fields.reach(ui, list.key(), line) {
                                    fields.found();
                                }
                                kit::lay_line(ui, line.left_center(), words.no_axes.as_str(), font(part::TEXT), Look::of(ui).quiet, line.width());
                            }
                            continue;
                        }
                        let head = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::field()));
                        if fields.reach(ui, list.key(), head) {
                            fields.found();
                        }
                        lists_view::section(ui, list, &shown.lists, &mut sent);
                    }
                });
                carry_out(cx, fields, LISTS, sent);
                fields.fault(ui, LISTS);
            }
        });
    }

    /// Whose parameters show, the button that adds one, and the menu of what cleans up. Gives what was picked to be added.
    fn bar(&mut self, ui: &mut Ui, scope: Scope, shown: Option<&Rows>, words: &MoreWords, sent: &mut Vec<Msg>) -> Option<FindPick<usize>> {
        let row = panel::one(ui);
        let way = Way::of(row);
        let side = part::icon();
        let tools = Rect::from_center_size(pos2(row.right() - side / 2.0, row.center().y), Vec2::splat(side));
        let button = Button::new(words.add.as_str()).icon(Icon::Plus).off(shown.is_none());
        let end = tools.left() - part::XS;
        let start = (end - button.width(ui)).max(row.left() + row.width() * 0.45);
        let whose = Rect::from_min_max(row.min, pos2((start - part::M).min(row.left() + SEGMENTS), row.bottom()));
        let choices = [
            Segment::words(Scope::Font, words.font.as_str()),
            Segment::words(Scope::Master, words.master.as_str()),
            Segment::words(Scope::Instance, words.style.as_str()),
        ];
        if let Some(picked) = panel::segments(ui, way.rect(whose), Some(scope), &choices) {
            self.scope = Some(picked);
            self.turned();
        }
        let opener = button.show(ui, way.rect(Rect::from_min_max(pos2(start, row.top()), pos2(end, row.bottom()))));
        let shown = shown?;
        kit::part(ui, way.rect(tools), "tools", Layout::left_to_right(Align::Center), |ui| match scope {
            Scope::Font => tools_menu::font(ui, &shown.rows, sent),
            Scope::Master => tools_menu::masters(ui, sent),
            Scope::Instance => tools_menu::exports(ui, shown.own_profiles, sent),
        });
        let adds = self.adds(&Tongue::of(ui), scope);
        let rows = |ui: &mut Ui, find: &str| {
            let (typed, all) = (Typed::new(find), find.trim().is_empty());
            let free = adds.iter().enumerate().filter(|(_, add)| add.often || shown.held(add.key) == 0);
            let mut list: Vec<(u8, usize, &Add)> =
                free.filter_map(|(nth, add)| Some((if all { 0 } else { add.thing.rank(&typed)? }, nth, add))).collect();
            list.sort_by_key(|(rank, ..)| *rank);
            let mut picked = None;
            for (_, nth, add) in list {
                let (response, turn) = Row::new(add.key, &add.name).plain().show(ui);
                if !add.about.is_empty() {
                    let _ = response.on_hover_text(add.about.as_str());
                }
                if turn.is_some() {
                    picked = Some(nth);
                }
            }
            picked
        };
        panel::find_list(ui, &opener, words.add.as_str(), words.find.as_str(), rows, Some(words.add_own.as_str()))
    }

    /// The choice of a master or a style, or of all.
    fn which(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, target: &Target, words: &MoreWords) {
        let font = &cx.view.doc.font;
        let (title, every, names): (&Label, &Label, Vec<&str>) = match target.scope {
            Scope::Font => return,
            Scope::Master => (&words.master, &words.all_masters, font.masters.iter().map(|m| m.name.as_str()).collect()),
            Scope::Instance => (&words.style, &words.all_styles, font.instances.iter().map(|i| i.name.as_str()).collect()),
        };
        let all = (names.len() > 1).then(|| Choice::new(Which::All, every.as_str()));
        let choices: Vec<Choice<Which>> =
            all.into_iter().chain(names.iter().enumerate().map(|(at, name)| Choice::new(Which::One(at), *name))).collect();
        let whole = names.len() > 1 && target.indices.len() == names.len();
        let now = if whole { Which::All } else { Which::One(target.first()) };
        let rect = panel::row(ui, title.as_str());
        if let Some(picked) = List::new(title.as_str(), Some(&now), &choices).show(ui, rect) {
            self.hold(&cx.view.doc, target.scope, picked);
            self.turned();
        }
    }

    /// Adds the field or parameter `key`, and leads to its row.
    fn add(&mut self, cx: &mut PlaceCx<'_>, fields: &mut Fields, shown: &Rows, key: &str) {
        let field = known::field(shown.target.scope, key).is_some();
        let (command, name) = if field { ("font.info.addField", "key") } else { ("font.customParameters.add", "name") };
        let mut params = shown.target.params();
        params.insert(name.to_string(), json!(key));
        // A name the engine does not know is a parameter all the same: other programs read it.
        if !field && catalog::lookup(key).is_none() {
            params.insert("value".to_string(), json!(""));
        }
        let row = key_of(key, shown.held(key));
        fields.run(cx, &row, command, Value::Object(params));
        fields.seek(&row);
        self.offer = None;
        self.adding = Some(row);
    }

    /// What one was led to and the font lacks, with the button that adds it; and why it was refused.
    fn offered(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, shown: &Rows, words: &MoreWords) {
        let adds = self.adds(&Tongue::of(ui), shown.target.scope);
        if let Some(sought) = fields.sought().filter(|sought| self.adding.as_deref() != Some(*sought))
            && shown.held(sought) == 0
            && adds.iter().any(|add| add.key == sought)
        {
            self.offer = Some(sought.to_string());
        }
        if let Some(adding) = &self.adding {
            fields.fault(ui, adding);
        }
        let Some(add) = self.offer.as_deref().and_then(|offer| adds.iter().find(|add| add.key == offer)) else { return };
        if shown.held(add.key) > 0 {
            self.offer = None;
            return;
        }
        let look = Look::of(ui);
        let row = panel::one(ui);
        if fields.reach(ui, add.key, row) {
            fields.found();
        }
        let name = words.add_named.fill(&[("name", add.name.as_str())]);
        let button = Button::new(&name);
        let at = Rect::from_min_max(pos2((row.right() - button.width(ui)).max(row.center().x), row.top()), row.max);
        let (way, wide) = (Way::of(row), at.left() - row.left() - part::M);
        let before = way.rect(Rect::from_min_max(row.min, pos2(row.left() + wide, row.bottom())));
        kit::lay_line(ui, before.left_center(), &add.name, font(part::TEXT), look.text, wide);
        let pressed = button.show(ui, way.rect(at)).clicked();
        if !add.about.is_empty() {
            fields::lines(ui, &add.about, look.quiet);
        }
        if pressed {
            self.add(cx, fields, shown, add.key);
        }
    }

    /// What is set, each with the editor of its value.
    fn rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, shown: &Rows, words: &MoreWords) {
        if shown.rows.is_empty() && self.offer.is_none() {
            panel::empty(ui, words.none.as_str());
        }
        let doc = Rc::clone(&cx.view.doc);
        let masters: Vec<(String, String)> = doc.font.masters.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
        let several = shown.rows.iter().any(|row| matches!(row.editor, Editor::Languages(_)));
        let languages = if several { rows::language_entries() } else { Vec::new() };
        let t = Tongue::of(ui);
        let of = RowsOf { target: &shown.target, masters: &masters, languages: &languages, words };
        for row in &shown.rows {
            let key = key_of(&row.key, row.occurrence);
            if self.adding.as_deref() == Some(key.as_str()) {
                self.adding = None;
            }
            ui.push_id((row.sort == RowSort::Param, row.key.as_str(), row.occurrence), |ui| of.show(ui, cx, fields, row, &key));
            for warning in &row.warnings {
                fields::lines(ui, &plain_text::refusal(&t, warning, None), Look::of(ui).warn);
            }
            fields.fault(ui, &key);
        }
    }
}

impl Rows {
    /// How many rows the field or parameter `key` has.
    fn held(&self, key: &str) -> usize {
        self.rows.iter().filter(|row| row.key == key).count()
    }
}

/// What the rows of a target have in common.
struct RowsOf<'a> {
    target: &'a Target,
    /// The masters as id and name, for a value that names one.
    masters: &'a [(String, String)],
    languages: &'a [Entry<String>],
    words: &'a MoreWords,
}

impl RowsOf<'_> {
    /// A row: whether a parameter is used, its name, its value, and the trash can. A value that needs more room has it under
    /// the row.
    fn show(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, row: &RowModel, key: &str) {
        let t = Tongue::of(ui);
        let (look, label) = (Look::of(ui), &*label_of(&t, row));
        let line = panel::one(ui);
        let short = !matches!(
            row.editor,
            Editor::Lines(_) | Editor::Choices { .. } | Editor::Dict(_) | Editor::Localized(_) | Editor::Languages(_) | Editor::Code { .. }
        ) && row.picker.is_none();
        let slot = Rect::from_center_size(pos2(line.right() + part::OUT - part::slot() / 2.0, line.center().y), Vec2::splat(part::slot()));
        let wide = if short { (line.width() * SHARE).max(FIELD).min(line.width() / 2.0) } else { 0.0 };
        let end = slot.left() - part::XS;
        let field = Rect::from_min_max(pos2(end - wide, line.top()), pos2(end, line.bottom()));
        let way = Way::of(line);
        let mut action = None;
        let mut left = line.left();
        if row.sort == RowSort::Param {
            let at = Rect::from_min_size(line.min, vec2(part::BOX, line.height()));
            let name = self.words.used.fill(&[("name", label)]);
            action = panel::check_at(ui, way.rect(at), &name, Some(row.enabled), false).map(RowAction::SetEnabled);
            left = at.right() + part::M;
        }
        // How many of the chosen masters or styles have it, when some lack it.
        let some = if row.holders.is_empty() { String::new() } else { format!(" ({}/{})", row.holders.len(), self.target.indices.len()) };
        let name = Rect::from_min_max(pos2(left, line.top()), pos2((field.left() - part::M).max(left), line.bottom()));
        let [name, field, slot] = [name, field, slot].map(|at| way.rect(at));
        kit::lay_line(ui, name.left_center(), &format!("{label}{some}"), font(part::TEXT), look.text, name.width());
        kit::tip(ui, "name", name, label);
        // The minus of the last language of a text takes the field away.
        if row.removable
            && !matches!(&row.editor, Editor::Languages(texts) if !texts.is_empty())
            && IconButton::new(Icon::Trash, self.words.remove.as_str()).show(ui, slot).clicked()
        {
            param_value::drop_refused(ui, row);
            action = Some(RowAction::Remove);
        }
        if short {
            action = self.value(ui, cx, fields, (row, key), field).map(RowAction::Edit).or(action);
        } else {
            if fields.reach(ui, key, line) {
                fields.found();
            }
            let edit = inset(ui, part::M, |ui| {
                let edit = param_value::editor(ui, row, self.masters, self.languages);
                let dialog = row.picker.filter(|_| fields::button(ui, Button::new(self.words.edit.as_str())).clicked());
                dialog.map(Edit::Dialog).or(edit)
            });
            action = edit.map(RowAction::Edit).or(action);
        }
        if let Some(action) = action {
            carry_out(cx, fields, key, rows::commands(self.target, row, &action));
        }
    }

    /// The field for a value of one word or number. Gives what is to be done; a number does it itself, for it is dragged.
    fn value(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, (row, key): (&RowModel, &str), rect: Rect) -> Option<Edit> {
        let t = Tongue::of(ui);
        let label = &*label_of(&t, row);
        // A number or a text takes the keyboard when the way leads to it.
        if !matches!(row.editor, Editor::Number(_) | Editor::Text(_)) && fields.reach(ui, key, rect) {
            fields.found();
        }
        match &row.editor {
            Editor::Bool(on) => {
                let at = Rect::from_min_size(rect.min, vec2(part::BOX, rect.height()));
                let way = Way::of(rect);
                let words = way.pos(pos2(at.right() + part::INSET, rect.center().y));
                kit::say(ui, words, way.anchor(egui::Align2::LEFT_CENTER), self.words.on.as_str(), font(part::TEXT), Look::of(ui).text);
                panel::check_at(ui, way.rect(at), label, (!row.mixed).then_some(*on), false).map(|on| Edit::Value(json!(on)))
            }
            Editor::Number(value) => {
                let number = Number::new(label, value.filter(|_| !row.mixed)).decimals(4);
                if let Some(turn) = fields.number(ui, key, number, rect, self.words.wrong.as_str()) {
                    self.turn(cx, fields, (row, key), turn);
                }
                None
            }
            Editor::Text(text) => {
                let typed = Value::String(fields.text(ui, key, Text::new(label, (!row.mixed).then_some(text.as_str())), rect)?);
                match refusal(row, &typed) {
                    Some(why) => {
                        fields.refuse(key, &why);
                        None
                    }
                    None => Some(Edit::Value(typed)),
                }
            }
            Editor::Choice { choices, value } => {
                let choices: Vec<Choice<String>> = choices.iter().map(|choice| Choice::new(choice.clone(), choice.as_str())).collect();
                let picked = List::new(label, (!row.mixed).then_some(value), &choices).show(ui, rect)?;
                Some(Edit::Value(param_value::choice_json(&picked)))
            }
            Editor::Master(id) => {
                let choices: Vec<Choice<String>> = self.masters.iter().map(|(id, name)| Choice::new(id.clone(), name.as_str())).collect();
                let picked = List::new(label, (!row.mixed).then_some(id), &choices).show(ui, rect)?;
                Some(Edit::Value(Value::String(picked)))
            }
            Editor::Dialog { summary, dialog } => {
                let words = if row.mixed || summary.is_empty() { self.words.edit.as_str() } else { summary.as_str() };
                Button::new(words).show(ui, rect).clicked().then_some(Edit::Dialog(*dialog))
            }
            Editor::Summary(text) => {
                kit::lay_line(ui, rect.left_center(), text, font(part::TEXT), Look::of(ui).quiet, rect.width());
                None
            }
            _ => None,
        }
    }

    /// Carries out `turn` for the number in `row`. A drag passes over the numbers the parameter does not take.
    fn turn(&self, cx: &mut PlaceCx<'_>, fields: &mut Fields, (row, key): (&RowModel, &str), turn: Turn<f64>) {
        let why = match turn {
            Turn::To(to) | Turn::Done(to) | Turn::Put(to) => refusal(row, &number_json(to)),
            Turn::Begin | Turn::Back => None,
        };
        match (why, turn) {
            (None, turn) => fields.turn(cx, key, &row.label, turn, |to| self.set(row, number_json(to))),
            (Some(why), Turn::Put(_)) => fields.refuse(key, &why),
            (Some(_), Turn::Done(_)) => cx.commit(),
            _ => {}
        }
    }

    /// The command that gives `row` the value `to`.
    fn set(&self, row: &RowModel, to: Value) -> CommandRef {
        let sent = rows::commands(self.target, row, &RowAction::Edit(Edit::Value(to)));
        let command = sent.into_iter().find_map(|msg| if let Msg::Run(command) = msg { Some(command) } else { None });
        command.unwrap_or_else(|| CommandRef::new("font.info.set"))
    }
}

/// Why the command would refuse `value` for the parameter in `row`.
fn refusal(row: &RowModel, value: &Value) -> Option<String> {
    (row.sort == RowSort::Param).then(|| param_value::refusal(&row.key, value)).flatten()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_engine::fontinfo::Scope;

    use super::{Tongue, Typed, Which, all, which};

    /// The rows stay those of the master or style that was chosen, whatever comes before it, and are of none in another font.
    #[test]
    fn what_was_chosen_is_found_by_what_it_is() {
        let (one, whole) = (Some((1, Some('b'))), Some((1, None)));
        let cases = [
            (one, 1, "abc", Some(Which::One(1))),
            (one, 1, "bac", Some(Which::One(0))),
            (one, 1, "ac", None),
            (one, 2, "abc", None),
            (whole, 1, "abc", Some(Which::All)),
            (whole, 2, "abc", None),
            (None, 1, "abc", None),
        ];
        for (held, doc, now, place) in cases {
            assert_eq!(which(&held, doc, now.chars()), place, "{held:?} in {now} of {doc}");
        }
    }

    /// Every scope takes each name once, and a parameter is found by what other programs call it.
    #[test]
    fn what_can_be_added_is_listed_once_and_found_by_other_names() {
        for scope in Scope::ALL {
            let list = all(&Tongue::default(), scope);
            for (at, add) in list.iter().enumerate() {
                assert!(list.iter().skip(at + 1).all(|other| other.key != add.key), "{scope:?}: {}", add.key);
            }
        }
        let list = all(&Tongue::default(), Scope::Font);
        let found = |text: &str| {
            list.iter().filter(|add| add.thing.rank(&Typed::new(text)).is_some_and(|rank| rank < 3)).map(|add| add.key).collect::<Vec<_>>()
        };
        assert!(found("openTypeOS2TypoAscender").contains(&"typoAscender"), "{:?}", found("openTypeOS2TypoAscender"));
        assert!(found("Vendor").contains(&"vendorID"));
    }
}
