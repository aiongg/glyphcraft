//! The page More: every detail of the font, of its weights and of its styles that has no place of its own, in one list one
//! can search. Under what is set stands all that can be added, with what it does in the engine's own words.
//!
//! The rows are those of the older panel ([`rows`]), so every kind of value has its editor and its dialog. With all weights
//! or styles chosen a row edits all of them, and one whose values differ says so.

use std::rc::Rc;

use craft::theme::variant::Tone;
use craft::ui::contract::{Entry, Props as _, Show as _, ShowContainer as _};
use craft::ui::display::Text;
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::{Env, Label};
use egui::{Rect, Ui, vec2};
use glyphcraft_engine::fontinfo::rows::RowKind;
use glyphcraft_engine::fontinfo::{ParamKind, Scope, catalog, fields as known};
use glyphcraft_engine::language_list::folded;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::{Where, carry_out, detail};
use crate::app::models::font_exports::sentence;
use crate::app::models::font_info::{Editor, RowModel, builtin, rows as rows_of};
use crate::app::models::font_lists::{self, FontLists};
use crate::panels::font_info::{font_lists as lists_view, rows, tools_menu};
use crate::places::frame::finds::{Thing, Typed, field_of};
use crate::places::release::parts::{self, Fields};
use crate::places::tokens::{Look, gap, size};
use crate::places::{PlaceCx, kit};
use crate::shell::font_info::Target;

craft::ui::words! {
    /// The words of the page More.
    pub struct MoreWords {
        title: "glyphcraftInfoMore.title" = "More";
        font: "glyphcraftInfoMore.font" = "Font";
        weight: "glyphcraftInfoMore.weight" = "Weight";
        style: "glyphcraftInfoMore.style" = "Style";
        all_weights: "glyphcraftInfoMore.allWeights" = "All weights";
        all_styles: "glyphcraftInfoMore.allStyles" = "All styles";
        no_styles: "glyphcraftInfoMore.noStyles" = "No styles";
        find: "glyphcraftInfoMore.find" = "Search or add";
        add: "glyphcraftInfoMore.add" = "Add";
        add_named: template "glyphcraftInfoMore.addNamed" = "Add {name}";
        yes_or_no: "glyphcraftInfoMore.yesOrNo" = "On or off";
        number: "glyphcraftInfoMore.number" = "Number";
        text: "glyphcraftInfoMore.text" = "Text";
        list: "glyphcraftInfoMore.list" = "List";
        table: "glyphcraftInfoMore.table" = "Table";
        languages: "glyphcraftInfoMore.languages" = "Text per language";
    }
}

/// The fields that are always there and have no page of their own.
pub const BUILT_IN: &[(Scope, &str)] = &[(Scope::Master, "name"), (Scope::Instance, "weightClass"), (Scope::Instance, "widthClass")];

/// The height of something one can add.
const ROW: f32 = 44.0;
/// What the choice of a weight or style calls all of them.
const ALL: i64 = -1;
/// What a refusal about names of axis values and variation sequences stands under.
const LISTS: &str = "lists";

/// Which weights or styles the rows are of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    All,
    One(usize),
}

/// Something that can be added.
struct Add {
    key: &'static str,
    name: &'static str,
    kind: ParamKind,
    about: &'static str,
    /// A field, not a parameter.
    field: bool,
    /// It may be there more than once.
    often: bool,
    thing: Thing,
}

/// The rows of a target, for one revision of the font.
struct Rows {
    of: (u64, u64),
    target: Target,
    rows: Vec<RowModel>,
    lists: FontLists,
    own_profiles: bool,
}

/// What the page remembers.
#[derive(Default)]
pub struct More {
    /// Whose details show; those of the font at first.
    scope: Option<Scope>,
    /// The chosen weight and style. Without a choice it is the held weight, and the first style.
    weight: Option<Which>,
    style: Option<Which>,
    find: String,
    adds: Option<(Scope, Rc<Vec<Add>>)>,
    shown: Option<Rc<Rows>>,
    /// What was pressed to be added. The way to it leads to its new row, not to the row that was pressed.
    adding: Option<&'static str>,
}

/// Everything `scope` takes, by name.
fn all(scope: Scope) -> Vec<Add> {
    let entry = |name: &'static str, key: &'static str, others: Vec<String>, about: &'static str| super::Entry {
        name: name.to_string(),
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
        out.push(Add {
            key: field.key,
            name: field.label,
            kind: if field.localizable { ParamKind::Localized } else { ParamKind::String },
            about,
            field: true,
            often: false,
            thing: field_of(&entry(field.label, field.key, others(spec.map(|spec| spec.aliases).unwrap_or_default()), about), String::new()),
        });
    }
    for spec in catalog::all().iter().filter(|spec| spec.scopes.allows(scope) && known::field(scope, spec.name).is_none()) {
        out.push(Add {
            key: spec.name,
            name: spec.name,
            kind: spec.kind,
            about: spec.summary,
            field: false,
            often: spec.repeatable,
            thing: field_of(&entry(spec.name, spec.name, others(spec.aliases), spec.summary), String::new()),
        });
    }
    out.sort_by_cached_key(|add| folded(add.name));
    out
}

/// The rows of `target`: the fields that are always there, the added ones, the parameters.
fn read(font: &Font, target: &Target) -> Vec<RowModel> {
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
    built_in.chain(rows_of(font, target, RowKind::Field)).chain(rows_of(font, target, RowKind::Param)).collect()
}

/// What a row is called on this page: rows of one name are told apart by their number.
fn key_of(key: &str, nth: usize) -> String {
    if nth == 0 { key.to_string() } else { format!("{key} {nth}") }
}

/// Whether a row answers the search, by its own name or by all that `add` is found by.
fn answers(row: &RowModel, adds: &[Add], find: &str, typed: &Typed) -> bool {
    find.is_empty()
        || adds.iter().find(|add| add.key == row.key).is_some_and(|add| add.thing.rank(typed).is_some())
        || folded(&row.label).contains(&typed.text)
        || folded(&row.key).contains(&typed.text)
}

impl More {
    /// Shows whose details `at` is about.
    pub fn go(&mut self, at: &Where) {
        self.scope = at.scope.or(self.scope);
        if let Some(target) = at.target {
            match self.scope {
                Some(Scope::Master) => self.weight = Some(Which::One(target)),
                Some(Scope::Instance) => self.style = Some(Which::One(target)),
                _ => {}
            }
        }
        self.find.clone_from(&at.find);
        self.adding = None;
    }

    /// The weights or styles the rows are of; `None` where the font has none.
    fn target(&self, cx: &PlaceCx<'_>, scope: Scope) -> Option<Target> {
        let font = &cx.view.doc.font;
        let (count, which) = match scope {
            Scope::Font => return Some(Target::font()),
            Scope::Master => {
                let held = cx.view.doc.weights.get(cx.focus.weight).and_then(|weight| weight.nearest());
                let held = held.and_then(|id| font.masters.iter().position(|master| master.id == id));
                (font.masters.len(), self.weight.unwrap_or(Which::One(held.unwrap_or(0))))
            }
            Scope::Instance => (font.instances.len(), self.style.unwrap_or(Which::One(0))),
        };
        let indices = match which {
            _ if count == 0 => return None,
            Which::All => (0..count).collect(),
            Which::One(at) => vec![at.min(count - 1)],
        };
        Some(Target { scope, indices })
    }

    /// The rows of `target`, read again when the font changed.
    fn shown(&mut self, cx: &mut PlaceCx<'_>, target: &Target) -> Rc<Rows> {
        let of = (cx.view.doc.id, cx.view.doc.revision);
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
            rows: read(&doc.font, target),
            lists: if of_font { font_lists::project(&doc.font) } else { FontLists::default() },
            own_profiles,
        });
        self.shown = Some(Rc::clone(&shown));
        shown
    }

    fn adds(&mut self, scope: Scope) -> Rc<Vec<Add>> {
        if let Some((_, adds)) = self.adds.as_ref().filter(|(of, _)| *of == scope) {
            return Rc::clone(adds);
        }
        let adds = Rc::new(all(scope));
        self.adds = Some((scope, Rc::clone(&adds)));
        adds
    }

    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields) {
        let words = Env::of(ui).words::<MoreWords>();
        let scope = self.scope.unwrap_or(Scope::Font);
        parts::page(ui, words.title.as_str(), |ui| {
            ui.add_space(gap::S);
            let target = self.target(cx, scope);
            let shown = target.as_ref().map(|target| self.shown(cx, target));
            let mut sent = Vec::new();
            parts::beside(ui, "whose", |ui| {
                let choices =
                    [(Scope::Font, words.font.as_str(), ""), (Scope::Master, words.weight.as_str(), ""), (Scope::Instance, words.style.as_str(), "")];
                if let Some(picked) = kit::segments(ui, scope, &choices) {
                    self.scope = Some(picked);
                    self.adding = None;
                }
                match (&shown, scope) {
                    (Some(shown), Scope::Font) => tools_menu::font(ui, &shown.rows, &mut sent),
                    (Some(_), Scope::Master) => tools_menu::masters(ui, &mut sent),
                    (Some(shown), Scope::Instance) => tools_menu::exports(ui, shown.own_profiles, &mut sent),
                    (None, _) => {}
                }
            });
            carry_out(cx, fields, "", sent);
            let (Some(target), Some(shown)) = (target, shown) else {
                ui.add_space(gap::S);
                parts::note(ui, words.no_styles.as_str());
                return;
            };
            self.which(ui, cx, fields, &target, &words);
            ui.add_space(gap::S);
            let field = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            kit::find(ui, field, cx.slot.with((cx.place, "more", "find")), words.find.as_str(), &mut self.find, false);
            ui.add_space(gap::S);
            self.rows(ui, cx, fields, &shown);
            if scope == Scope::Font && self.find.trim().is_empty() {
                let mut sent = Vec::new();
                let has_axes = !cx.view.doc.font.axes.is_empty();
                Stack::new().id_salt("lists").show(ui, |ui, _| lists_view::view(ui, &shown.lists, has_axes, &mut sent));
                carry_out(cx, fields, LISTS, sent);
                fields.fault(ui, LISTS);
            }
            self.addable(ui, cx, fields, &shown, &words);
        });
    }

    /// The choice of a weight or a style, or of all.
    fn which(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, fields: &mut Fields, target: &Target, words: &MoreWords) {
        let font = &cx.view.doc.font;
        let (title, every, names): (&Label, &Label, Vec<&str>) = match target.scope {
            Scope::Font => return,
            Scope::Master => (&words.weight, &words.all_weights, font.masters.iter().map(|m| m.name.as_str()).collect()),
            Scope::Instance => (&words.style, &words.all_styles, font.instances.iter().map(|i| i.name.as_str()).collect()),
        };
        let one = |(at, name): (usize, &&str)| Some(Entry::new(i64::try_from(at).ok()?, (*name).to_string()));
        let all = (names.len() > 1).then(|| Entry::new(ALL, every.clone()));
        let choices: Vec<Entry<i64>> = all.into_iter().chain(names.iter().enumerate().filter_map(one)).collect();
        let whole = names.len() > 1 && target.indices.len() == names.len();
        let now = if whole { ALL } else { i64::try_from(target.first()).unwrap_or_default() };
        if let Some(picked) = parts::choice(ui, fields, ("which", title.as_str()), &now, &choices) {
            // Only a place in the list is no negative number.
            let which = Some(usize::try_from(picked).map_or(Which::All, Which::One));
            if target.scope == Scope::Master {
                self.weight = which;
            } else {
                self.style = which;
            }
            self.adding = None;
        }
    }

    /// What is set, each with the editor of its value.
    fn rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, shown: &Rows) {
        let adds = self.adds(shown.target.scope);
        let typed = Typed::new(&self.find);
        let find = self.find.trim().to_string();
        let doc = Rc::clone(&cx.view.doc);
        let masters: Vec<(String, String)> = doc.font.masters.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
        let several = shown.rows.iter().any(|row| matches!(row.editor, Editor::Languages(_)));
        let languages = if several { rows::language_entries() } else { Vec::new() };
        Stack::new().id_salt("rows").show(ui, |ui, _| {
            for row in shown.rows.iter().filter(|row| answers(row, &adds, &find, &typed)) {
                let key = key_of(&row.key, row.occurrence);
                let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), size::control()));
                if fields.reach(ui, &key, room) {
                    fields.found();
                    self.adding = None;
                }
                if let Some(action) = rows::one_of(ui, row, &masters, &languages, shown.target.indices.len()) {
                    carry_out(cx, fields, &key, rows::commands(&shown.target, row, &action));
                }
                for warning in &row.warnings {
                    Text::new(sentence(warning)).tone(Tone::Warn).show(ui);
                }
                fields.fault(ui, &key);
            }
        });
    }

    /// What is not set yet, each with what it does; a press adds it and goes to it.
    fn addable(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, shown: &Rows, words: &MoreWords) {
        let adds = self.adds(shown.target.scope);
        let find = self.find.trim().to_string();
        let typed = Typed::new(&find);
        let held = |key: &str| shown.rows.iter().filter(|row| row.key == key).count();
        let mut list: Vec<(u8, &Add)> = adds
            .iter()
            .filter(|add| add.often || held(add.key) == 0)
            .filter_map(|add| Some((if find.is_empty() { 0 } else { add.thing.rank(&typed)? }, add)))
            .collect();
        list.sort_by_key(|(rank, _)| *rank);
        // A name the engine does not know is a parameter all the same: other programs read it.
        let own = !find.is_empty() && held(&find) == 0 && catalog::lookup(&find).is_none() && known::field(shown.target.scope, &find).is_none();
        if list.is_empty() && !own {
            return;
        }
        parts::head(ui, words.add.as_str());
        let mut chosen = None;
        for (_, add) in list {
            let rect = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
            if self.adding != Some(add.key) && fields.reach(ui, add.key, rect) {
                fields.found();
            }
            if ui.is_rect_visible(rect) && row(ui, rect, add.name, kind(add.kind, words), add.about, words) {
                chosen = Some(add);
            }
            fields.fault(ui, add.key);
        }
        if let Some(add) = chosen {
            let (command, name) = if add.field { ("font.info.addField", "key") } else { ("font.customParameters.add", "name") };
            let mut params = shown.target.params();
            params.insert(name.to_string(), json!(add.key));
            fields.run(cx, add.key, command, Value::Object(params));
            fields.seek(&key_of(add.key, held(add.key)));
            self.adding = Some(add.key);
            self.find.clear();
        }
        if own {
            let rect = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
            if row(ui, rect, &find, words.text.as_str(), "", words) {
                let mut params = shown.target.params();
                params.insert("name".to_string(), json!(find));
                params.insert("value".to_string(), json!(""));
                fields.run(cx, &find, "font.customParameters.add", Value::Object(params));
                fields.seek(&find);
                self.find.clear();
            }
            fields.fault(ui, &find);
        }
    }
}

/// The kind of a value in a word or two.
fn kind(kind: ParamKind, words: &MoreWords) -> &str {
    match kind {
        ParamKind::Bool => words.yes_or_no.as_str(),
        ParamKind::Number => words.number.as_str(),
        ParamKind::String => words.text.as_str(),
        ParamKind::List => words.list.as_str(),
        ParamKind::Dict => words.table.as_str(),
        ParamKind::Localized => words.languages.as_str(),
    }
}

/// Something one can add. Returns whether it was pressed.
fn row(ui: &Ui, rect: Rect, name: &str, kind: &str, about: &str, words: &MoreWords) -> bool {
    let look = Look::of(ui);
    let response = kit::press(ui, rect, ui.scope_id().with(("add", name)), &words.add_named.fill(&[("name", name)]), true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    detail(ui, rect.shrink2(vec2(gap::S, 0.0)), name, kind, about);
    response.clicked()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_engine::fontinfo::Scope;

    use super::{Typed, all};

    /// Every scope takes each name once, and a parameter is found by what other programs call it.
    #[test]
    fn what_can_be_added_is_listed_once_and_found_by_other_names() {
        for scope in Scope::ALL {
            let list = all(scope);
            for (at, add) in list.iter().enumerate() {
                assert!(list.iter().skip(at + 1).all(|other| other.key != add.key), "{scope:?}: {}", add.key);
            }
        }
        let list = all(Scope::Font);
        let found = |text: &str| {
            list.iter().filter(|add| add.thing.rank(&Typed::new(text)).is_some_and(|rank| rank < 3)).map(|add| add.key).collect::<Vec<_>>()
        };
        assert!(found("openTypeOS2TypoAscender").contains(&"typoAscender"), "{:?}", found("openTypeOS2TypoAscender"));
        assert!(found("Vendor").contains(&"vendorID"));
    }
}
