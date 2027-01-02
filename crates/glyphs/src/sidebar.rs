//! 18.2 The sidebar of the Glyphs view, in the place of the panel Glyphs: search, the entries that narrow the view,
//! and the tags of the font. 21.2.15 is its menu.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::OnceLock;

use egui::{Align2, Rect, ScrollArea, Sense, pos2, vec2};
use glyphcraft_glyphquery::default_filters;
use glyphcraft_kit::controls::{icon_button, keys_free, list_row, search_entered, words, words_in};
use glyphcraft_kit::engine::cmd::font_view::{FONT_FILTERS, filter_named};
use glyphcraft_kit::menu::{context_menu, menu_button, menu_button_on, menu_check, menu_row};
use glyphcraft_kit::tongue::{self, Label, ours, own};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, icons, json, plain, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::asked::{Answer, COMPARED, settings_changed};

use crate::filing::Filing;
use crate::{other_filters, own_filters, parts};

const FIND: &str = "edit.find-glyph";
/// Return in the search field: the view opens the glyph that was found.
pub(crate) const OPEN_FOUND: &str = "find.open";
const INDENT: f32 = 12.0;

/// One entry, as the query answers it.
struct Item {
    path: String,
    label: String,
    kind: String,
    count: u64,
    /// How many glyphs of a fixed set the font has, and how many the set holds.
    have: Option<(u64, u64)>,
    /// It can be taken off the sidebar.
    removable: bool,
    children: Vec<Item>,
}

impl Item {
    /// What the row is called: a filter as the person named it, the rest and the ready filters in the language of the window.
    fn name(&self) -> Label<'_> {
        if matches!(self.kind.as_str(), "list" | "smart" | "folder") && !is_ready_filter(&self.label) { own(&self.label) } else { ours(&self.label) }
    }
}

/// Whether the app gave a filter that name.
fn is_ready_filter(name: &str) -> bool {
    static READY: OnceLock<Vec<String>> = OnceLock::new();
    READY.get_or_init(|| default_filters().iter().map(|filter| filter.name().to_owned()).collect()).iter().any(|ready| ready == name)
}

fn items(list: &Value) -> Vec<Item> {
    list.as_array().into_iter().flatten().filter_map(item).collect()
}

fn item(value: &Value) -> Option<Item> {
    let path: Vec<&str> = value.get("path")?.as_array()?.iter().filter_map(Value::as_str).collect();
    let number = |key| value.get(key).and_then(Value::as_u64);
    Some(Item {
        path: path.join("/"),
        label: value.get("label")?.as_str()?.to_owned(),
        kind: value.get("kind")?.as_str()?.to_owned(),
        count: number("count").unwrap_or(0),
        have: number("present").zip(number("expected")),
        removable: value.get("removable").and_then(Value::as_bool).unwrap_or(false),
        children: value.get("children").map(items).unwrap_or_default().into_iter().filter(stands_there).collect(),
    })
}

/// Whether a child stands under its parent. While none is chosen for a script the query answers all of its languages, for Latin
/// hundreds: here only those stand that were added with Add Glyph Sets, which can be taken off again.
fn stands_there(child: &Item) -> bool {
    child.kind != "language" || child.removable
}

/// The tags of the font and how many glyphs have each.
#[derive(Default)]
struct Tags {
    of: Option<(u64, u64)>,
    counts: BTreeMap<String, usize>,
}

impl Tags {
    fn read(&mut self, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of == Some((doc.id, doc.revision)) {
            return;
        }
        self.of = Some((doc.id, doc.revision));
        self.counts.clear();
        for tag in doc.font.glyphs.iter().flat_map(|glyph| glyph.info.tags.iter()) {
            match self.counts.get_mut(tag) {
                Some(count) => *count += 1,
                None => {
                    self.counts.insert(tag.clone(), 1);
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Sidebar {
    asked: Asked,
    from: Option<Rc<Value>>,
    items: Vec<Item>,
    /// The entries whose fold differs from how they start: the sections open, the rest closed.
    folded: BTreeSet<String>,
    tags: Tags,
    filing: Filing,
    /// The filter clicked last, which ⌫ deletes until something else is clicked.
    in_hand: Option<String>,
    own: own_filters::Rows,
    parts: parts::Parts,
    /// Whether the set that is selected lists what the font lacks.
    missing: Asked,
    /// The font and its state for which the selected filters were looked for.
    seen: Option<(u64, u64)>,
}

impl Part for Sidebar {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let show_missing = self.show_missing(ui, cx);
        search_row(ui, cx, show_missing);
        self.delete_key(ui, cx);
        let Some(master) = cx.master() else { return };
        let params = json!({ "sidebar": true, "knownCompatibility": true, "work": COMPARED, "master": master });
        let answer = self.asked.get(ui, cx, "fontView.queryGlyphs", &params);
        if answer.as_ref().is_some_and(Answer::compares_on) {
            self.asked.ask_when_compared(ui, cx);
        }
        if let Some(answer) = answer
            && self.from.as_ref().is_none_or(|from| !Rc::ptr_eq(from, &answer.value))
        {
            self.items = answer.get("sidebar").map(items).unwrap_or_default();
            self.from = Some(answer.value);
        }
        self.tags.read(cx);
        self.let_go(cx);
        let items = std::mem::take(&mut self.items);
        self.filing.begin();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for item in &items {
                if item.path == "filters" {
                    self.components(ui, cx);
                }
                if item.kind == "section" {
                    self.section(ui, cx, item);
                } else {
                    self.entry(ui, cx, item, 0);
                }
            }
            self.filing.end(ui, cx);
            self.tag_section(ui, cx);
        });
        self.items = items;
    }
}

impl Sidebar {
    /// Undo and a change of font can take away a filter that is selected; the view goes on without it.
    fn let_go(&mut self, cx: &Cx<'_>) {
        let now = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.seen == now {
            return;
        }
        self.seen = now;
        let in_font = |path: &str| path.split('/').next() == Some(FONT_FILTERS);
        if cx.stand.overview.entries.iter().any(|path| in_font(path)) {
            cx.work(move |session, _, stand| {
                let there = |path: &str| filter_named(session, &path.split('/').map(str::to_owned).collect::<Vec<_>>()).is_some();
                stand.overview.entries.retain(|path| !in_font(path) || there(path));
                None
            });
        }
    }

    /// The entry that Show Missing is about and whether it is on: one set, language or block with a fixed list, selected alone.
    fn show_missing(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<(String, bool)> {
        fn fixed(items: &[Item], path: &str) -> bool {
            items.iter().any(|item| (item.path == path && (item.have.is_some() || item.kind == "block")) || fixed(&item.children, path))
        }
        let [path] = cx.stand.overview.entries.as_slice() else { return None };
        if !(path.starts_with("languages/") && fixed(&self.items, path)) {
            return None;
        }
        let answer = self.missing.get(ui, cx, "fontView.showMissing", &json!({ "entry": path }))?;
        Some((path.clone(), answer.get("on").and_then(Value::as_bool)?))
    }

    /// ⌫ deletes the filter in hand.
    fn delete_key(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if ui.input(|input| input.pointer.any_pressed()) {
            self.in_hand = None;
        }
        let Some(path) = self.in_hand.as_ref().filter(|path| cx.stand.overview.entries.contains(path)) else { return };
        let pressed = |key| ui.input(|input| input.key_pressed(key) && input.modifiers.is_none());
        if keys_free(ui) && (pressed(egui::Key::Backspace) || pressed(egui::Key::Delete)) {
            remove(cx, path, &self.asked);
            self.in_hand = None;
        }
    }

    fn flip(&mut self, path: &str) {
        if !self.folded.remove(path) {
            self.folded.insert(path.to_owned());
        }
    }

    /// The heading of a section: whether the section is open, and the room for a button at the right.
    fn heading(&mut self, ui: &mut Ui, path: &str, label: Label<'_>) -> (bool, Ui) {
        let open = !self.folded.contains(path);
        ui.add_space(gap::s());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        // What adds to the section stands at the right of its heading, beside what folds it: over it, it gets no clicks.
        let way = Way::of(rect);
        let (fold, end) = rect.split_left_right_at_x(rect.right() - 26.0);
        let response = ui.interact(way.rect(fold), ui.scope_id().with(("fold", path)), Sense::click());
        let look = Look::of(ui);
        chevron(ui, way.pos(pos2(rect.left() + 8.0, rect.center().y)), open, look.quiet);
        let name = Rect::from_min_max(pos2(rect.left() + 18.0, rect.top()), fold.max);
        words_in(ui, way.rect(name), label, egui::FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        if response.clicked() {
            self.flip(path);
        }
        (open, ui.new_child(egui::UiBuilder::new().max_rect(way.rect(end)).id_salt(path)))
    }

    /// A section with its entries under it.
    fn section(&mut self, ui: &mut Ui, cx: &Cx<'_>, item: &Item) {
        let (open, mut end) = self.heading(ui, &item.path, ours(&item.label));
        match item.path.as_str() {
            "languages" => {
                if icon_button(&mut end, "plus", "Add Glyph Sets", true) {
                    cx.open("23.2.3");
                }
            }
            "filters" => {
                menu_button(&mut end, "plus", "New Filter", true, |ui| {
                    if menu_row(ui, "List Filter", true) {
                        cx.desk(|_, stand| stand.overview.entries.clear());
                        cx.open("23.2.12");
                    }
                    if menu_row(ui, "Smart Filter", true) {
                        cx.desk(|_, stand| stand.overview.entries.clear());
                        cx.open("23.2.13");
                    }
                    if menu_row(ui, "New Folder", true) {
                        cx.run("fontView.addFilterFolder", json!({ "name": "New Folder", "parent": FONT_FILTERS }));
                    }
                    if menu_row(ui, "Add Ready Filters", true) {
                        cx.run("fontView.addReadyFilters", json!({}));
                        self.asked.forget();
                    }
                    other_filters::show(ui, cx, &self.asked);
                });
            }
            _ => {}
        }
        if open {
            if item.path == "filters" {
                self.own.show(ui, cx);
            }
            for child in &item.children {
                self.entry(ui, cx, child, 0);
            }
        }
    }

    fn entry(&mut self, ui: &mut Ui, cx: &Cx<'_>, item: &Item, depth: usize) {
        let all = item.path == "all";
        let chosen = if all { cx.stand.overview.shows_all() } else { cx.stand.overview.entries.contains(&item.path) };
        let open = self.folded.contains(&item.path);
        let (rect, response) = list_row(ui, &item.path, chosen, size::control());
        let look = Look::of(ui);
        let way = Way::of(rect);
        let left = rect.left() + depth as f32 * INDENT;
        let fold = way.rect(Rect::from_min_size(pos2(left - 4.0, rect.top()), vec2(16.0, rect.height())));
        if !item.children.is_empty() {
            chevron(ui, fold.center(), open, look.quiet);
        }
        let name = item.name();
        let cut = match item.have {
            Some((have, all)) if have >= all && all > 0 => {
                let sign = Rect::from_min_max(pos2(rect.right() - size::ICON, rect.top()), rect.max);
                icons::paint(ui.painter(), way.rect(sign).center(), "check", size::ICON, look.quiet);
                name_in(ui, way.rect(Rect::from_min_max(pos2(left + 14.0, rect.top()), pos2(sign.left() - gap::xs(), rect.bottom()))), &name)
            }
            Some((have, all)) => name_and_count(ui, rect, left + 14.0, &name, &format!("{}/{}", number(have), number(all))),
            None => name_and_count(ui, rect, left + 14.0, &name, &number(item.count)),
        };
        let response = if cut { response.on_hover_text(name.shown()) } else { response };

        if response.clicked() {
            let on_fold = !item.children.is_empty() && response.interact_pointer_pos().is_some_and(|at| fold.contains(at));
            if on_fold {
                self.flip(&item.path);
            } else {
                choose(ui, cx, &item.path, all);
                self.in_hand = is_own_filter(&item.path).then(|| item.path.clone());
            }
        }
        if matches!(item.kind.as_str(), "script" | "language" | "country" | "set" | "block" | "list" | "smart" | "folder") {
            if matches!(item.kind.as_str(), "list" | "smart" | "folder") && is_own_filter(&item.path) {
                self.filing.row(rect, &response, &item.path, item.kind == "folder");
            }
            if response.secondary_clicked() && !chosen {
                pick_alone(cx, &item.path);
            }
            let asked = &self.asked;
            context_menu(ui, &response, "Sidebar of the Glyphs view", |ui| entry_menu(ui, cx, item, asked));
        }
        if open {
            for child in &item.children {
                self.entry(ui, cx, child, depth.saturating_add(1));
            }
        }
    }

    /// The glyphs that only serve as parts of others, by kind. Under a kind stand its components in the order chosen, each with
    /// the number of glyphs that need it.
    fn components(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if !self.parts.any(cx) {
            return;
        }
        let (open, mut end) = self.heading(ui, "components", "Components".into());
        menu_button(&mut end, "sort", "Order", true, |ui| {
            for (label, by_name) in [("Most Useful First", false), ("Name", true)] {
                if menu_check(ui, label, Some(cx.stand.overview.components_by_name == by_name)) {
                    cx.desk(move |_, stand| stand.overview.components_by_name = by_name);
                }
            }
        });
        if !open {
            return;
        }
        self.parts.read(ui, cx);
        let parts = std::mem::take(&mut self.parts);
        for group in parts.groups(cx) {
            let path = format!("components/{}", group.kind);
            let open = self.folded.contains(&path);
            let chosen = cx.stand.overview.components.as_ref() == Some(&group.kind);
            let (rect, response) = list_row(ui, &path, chosen, size::control());
            let fold = Way::of(rect).rect(Rect::from_min_size(pos2(rect.left() - 4.0, rect.top()), vec2(16.0, rect.height())));
            if !group.parts.is_empty() {
                chevron(ui, fold.center(), open, Look::of(ui).quiet);
            }
            let name = parts::label(&group.kind);
            let cut = name_and_count(ui, rect, rect.left() + 14.0, &name, &number(group.parts.len() as u64));
            let response = if cut { response.on_hover_text(name.shown()) } else { response };
            if response.clicked() {
                if !group.parts.is_empty() && response.interact_pointer_pos().is_some_and(|at| fold.contains(at)) {
                    self.flip(&path);
                } else {
                    parts::choose(ui, cx, &group.kind, chosen);
                }
            }
            if open {
                for part in &group.parts {
                    parts::row(ui, cx, &group.kind, part);
                }
            }
        }
        self.parts = parts;
    }

    fn tag_section(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.tags.counts.is_empty() && cx.stand.overview.tags.is_empty() {
            return;
        }
        let open = !self.folded.contains("tags");
        ui.add_space(gap::s());
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::click());
        let look = Look::of(ui);
        let way = Way::of(rect);
        chevron(ui, way.pos(pos2(rect.left() + 8.0, rect.center().y)), open, look.quiet);
        let name = Rect::from_min_max(pos2(rect.left() + 18.0, rect.top()), rect.max);
        words_in(ui, way.rect(name), "Tags", egui::FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        if response.clicked() {
            self.flip("tags");
        }
        if !open {
            return;
        }
        // A tag that is selected stays listed when its last glyph loses it, so that it can be taken off.
        let gone = cx.stand.overview.tags.iter().filter(|tag| !self.tags.counts.contains_key(*tag)).map(|tag| (tag, 0));
        for (tag, count) in self.tags.counts.iter().map(|(tag, count)| (tag, *count)).chain(gone) {
            let chosen = cx.stand.overview.tags.contains(tag);
            let (rect, response) = list_row(ui, ("tag", tag), chosen, size::control());
            let cut = name_and_count(ui, rect, rect.left() + 14.0, &own(tag), &number(count as u64));
            let response = if cut { response.on_hover_text(tag) } else { response };
            if response.clicked() {
                let add = ui.input(|input| input.modifiers.command);
                let tag = tag.clone();
                cx.desk(move |_, stand| {
                    let tags = &mut stand.overview.tags;
                    match tags.iter().position(|own| *own == tag) {
                        Some(at) if add || tags.len() == 1 => {
                            tags.remove(at);
                        }
                        _ if add => tags.push(tag),
                        _ => *tags = vec![tag],
                    }
                });
            }
        }
    }
}

fn chevron(ui: &Ui, at: egui::Pos2, open: bool, colour: egui::Color32) {
    icons::paint(ui.painter(), at, if open { "chevron-down" } else { "chevron-right" }, 10.0, colour);
}

/// A click shows the entry alone; with ⌘ it is added to what is shown, or taken away.
fn choose(ui: &Ui, cx: &Cx<'_>, path: &str, all: bool) {
    let add = ui.input(|input| input.modifiers.command);
    let path = path.to_owned();
    cx.desk(move |_, stand| {
        if all || !add {
            stand.overview.show_all();
        }
        let entries = &mut stand.overview.entries;
        match entries.iter().position(|own| *own == path) {
            Some(at) => {
                entries.remove(at);
            }
            None if !all => entries.push(path),
            None => {}
        }
    });
}

fn pick_alone(cx: &Cx<'_>, path: &str) {
    let path = path.to_owned();
    cx.desk(move |_, stand| {
        stand.overview.show_all();
        stand.overview.entries = vec![path];
    });
}

/// The menu of a row. Its dialogs work on the entry that is selected, which the right click made this one.
fn entry_menu(ui: &mut Ui, cx: &Cx<'_>, item: &Item, asked: &Asked) {
    match item.kind.as_str() {
        "script" | "language" | "country" | "set" | "block" => {
            if menu_row(ui, "Missing Glyphs…", item.have.is_some()) {
                pick_alone(cx, &item.path);
                cx.open("23.2.4");
            }
            if menu_row(ui, "Remove", item.removable) {
                take_off(cx, &item.path);
            }
        }
        kind => {
            // A filter from a file beside the font can't be changed here.
            let own = is_own_filter(&item.path);
            if menu_row(ui, "Edit…", own && kind != "folder") {
                pick_alone(cx, &item.path);
                cx.open(if kind == "list" { "23.2.12" } else { "23.2.13" });
            }
            if menu_row(ui, "Delete", own) {
                remove(cx, &item.path, asked);
            }
            other_filters::show(ui, cx, asked);
        }
    }
}

/// Takes a glyph set off the sidebar. The glyphs stay.
fn take_off(cx: &Cx<'_>, path: &str) {
    let Some(id) = path.strip_prefix("languages/").map(str::to_owned) else { return };
    let (path, under) = (path.to_owned(), format!("{path}/"));
    cx.work(move |session, _, stand| {
        if let Err(e) = session.execute("fontView.setVisibleScripts", &json!({ "hide": [id] })) {
            return Some(plain(&e));
        }
        settings_changed();
        // What no longer stands there can't be taken out of the view there.
        stand.overview.entries.retain(|own| *own != path && !own.starts_with(&under));
        None
    });
}

/// Deletes a filter or folder. The glyphs stay.
fn remove(cx: &Cx<'_>, path: &str, asked: &Asked) {
    cx.run("fontView.removeFilter", json!({ "filter": path }));
    let gone = path.to_owned();
    cx.desk(move |_, stand| stand.overview.entries.retain(|path| *path != gone));
    asked.forget();
}

/// Whether the path is that of a filter or folder made here: kept on this computer or in the font.
fn is_own_filter(path: &str) -> bool {
    path.split_once('/').is_some_and(|(section, _)| section == "filters" || section == FONT_FILTERS)
}

/// The search field, with what it looks at in the menu beside it.
fn search_row(ui: &mut Ui, cx: &Cx<'_>, show_missing: Option<(String, bool)>) {
    let overview = &cx.stand.overview;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let button = size::control() + gap::xs();
    let field_at = Rect::from_min_max(rect.min, pos2(rect.right() - button, rect.bottom()));
    let mut words = overview.search.clone();
    let find = overview.wish == Some(FIND);
    let way = Way::of(rect);
    let mut field = ui.new_child(egui::UiBuilder::new().max_rect(way.rect(field_at)).id_salt("search.field"));
    let (changed, entered) = search_entered(&mut field, "Find Glyph", &mut words, find, field_at.width());
    if changed {
        cx.desk(move |_, stand| stand.overview.search = words);
    }
    if entered {
        cx.desk(|_, stand| stand.overview.wish = Some(OPEN_FOUND));
    }
    if find {
        cx.desk(|_, stand| stand.overview.wish = None);
    }
    let end = Rect::from_min_max(pos2(field_at.right() + gap::xs(), rect.top()), rect.max);
    let mut end = ui.new_child(egui::UiBuilder::new().max_rect(way.rect(end)).layout(way::from_end(egui::Align::Center)).id_salt("search.end"));
    // Marked while an option narrows or changes the search.
    let on = overview.match_case || overview.regex || overview.field.is_some();
    menu_button_on(&mut end, "filter", "Search Options", on, |ui| {
        for (label, field) in [("Name", "name"), ("Unicode", "unicode"), ("Note", "note")] {
            let on = overview.field == Some(field);
            if menu_check(ui, label, Some(on)) {
                cx.desk(move |_, stand| stand.overview.field = (!on).then_some(field));
            }
        }
        if let Some((entry, on)) = &show_missing
            && menu_check(ui, "Show Missing", Some(*on))
        {
            let params = json!({ "entry": entry, "on": !on });
            cx.work(move |session, _, _| match session.execute("fontView.setShowMissing", &params) {
                Ok(_) => {
                    settings_changed();
                    None
                }
                Err(e) => Some(plain(&e)),
            });
        }
        if menu_check(ui, "Match Case", Some(overview.match_case)) {
            cx.desk(|_, stand| stand.overview.match_case = !stand.overview.match_case);
        }
        if menu_check(ui, "Regular Expression", Some(overview.regex)) {
            cx.desk(|_, stand| stand.overview.regex = !stand.overview.regex);
        }
    });
}

/// The name of a row in `rect`; `true` when it is cut there.
fn name_in(ui: &Ui, rect: Rect, name: &Label<'_>) -> bool {
    let color = Look::of(ui).text;
    words(ui, rect, name, color);
    ui.painter().layout_no_wrap(name.shown().to_owned(), egui::FontId::proportional(size::WORDS), color).size().x > rect.width()
}

/// A count as the region writes it.
pub(crate) fn number(count: u64) -> String {
    tongue::with(|tongue| tongue.count(usize::try_from(count).unwrap_or(usize::MAX)))
}

/// The name of a row and its count at the end, which takes the room it needs; `true` when the name is cut. `left` is where the
/// name begins, counted from the left in every language.
pub(crate) fn name_and_count(ui: &Ui, rect: Rect, left: f32, name: &Label<'_>, count: &str) -> bool {
    let look = Look::of(ui);
    let font = egui::FontId::proportional(size::SMALL);
    let wide = ui.painter().layout_no_wrap(count.to_owned(), font.clone(), look.quiet).size().x;
    words_in(ui, rect, own(count), font, look.quiet, Align2::RIGHT_CENTER);
    let name_at = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right() - wide - gap::xs(), rect.bottom()));
    name_in(ui, Way::of(rect).rect(name_at), name)
}
