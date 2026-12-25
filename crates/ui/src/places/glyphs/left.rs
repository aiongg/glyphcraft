//! The left pane of Glyphs: a field to find a letter, a set or a language, the letters by kind, the states, the tags, and
//! the sets and languages with how much of each is drawn. A press with Cmd (Ctrl) shows one more row along with what shows.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Color32, Key, Rect, Response, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::cmd::font_view::FONT_FILTERS;
use glyphcraft_engine::language_list::folded;
use serde_json::{Value, json};

use super::add::{Source, say_full};
use super::data::{self, Cover, FOUND as FOUND_MOST, Item, Set, Wish};
use super::{Glyphs, GlyphsWords};
use crate::app::notices::counted;
use crate::app::sidebar::path_value;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::checks;
use crate::places::kit::panel::{self, HeadIcon, MenuRow, Row, Section};
use crate::places::kit::{self, Icon, Way, icon};
use crate::places::shared::cell;
use crate::places::shared::labels::LabelNames;
use crate::places::shared::language_list::Row as Listed;
use crate::places::shared::letters::LetterWords;
use crate::places::shared::mine::{self, Shelf};
use crate::places::shared::order::{Kind, Order};
use crate::places::shared::ready_sets::{ReadyWords, share};
use crate::places::tokens::{Look, gap, of_the_font, part, size};

/// The room of the letters before the name of a row, and their size.
const BEFORE: f32 = 26.0;
const SAMPLE: f32 = 16.0;
/// The bar under a language or a ready-made set.
const BAR: f32 = 2.0;
/// Most languages a search shows here; the page with all of them has the others.
const FOUND: usize = 12;
/// Most tags listed; the search finds the others.
const MAX_TAGS: usize = 100;
/// How far a set stands in for each folder it is in.
const INDENT: f32 = 12.0;

/// The letters `names` in `rect`, at the side where one begins to read, in the weight the font starts from, whatever weight
/// one holds. They keep their order in a window that reads from the right, as text of the font does.
fn letters(ui: &Ui, cx: &PlaceCx<'_>, rect: Rect, names: &[Arc<str>]) {
    let look = Look::of(ui);
    let view = cx.view.at(cx.view.doc.start);
    let scale = SAMPLE / (view.em() as f32).max(1.0);
    let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let mut taken = 0.0;
    let mut placed = Vec::new();
    for name in names.iter().filter(|name| view.doc.font.glyph(name).is_some()) {
        let letter = cell::stands(&view, name).then(|| view.shown(name).0);
        let wide = match &letter {
            // A mark without a width stands left of its origin.
            Some(letter) => letter.width as f32 * scale - before(letter.bounds.map(|b| b.x0), scale),
            None => cell::width(&clip, look, &view, name, SAMPLE, scale).min((rect.width() - taken).max(0.0)),
        };
        placed.push((name, letter, taken, wide));
        taken += wide.max(4.0);
    }
    let start = Way::of(rect).rect(Rect::from_min_size(rect.min, vec2(taken.min(rect.width()), rect.height()))).left();
    for (name, letter, at, wide) in placed {
        let left = start + at;
        match letter {
            Some(letter) => {
                let back = before(letter.bounds.map(|b| b.x0), scale);
                cx.ink.letter(&clip, &letter, pos2(left - back, rect.center().y + SAMPLE * 0.3), scale, look.text);
            }
            None => cell::pale(&clip, look, &view, name, Rect::from_min_size(pos2(left, rect.top()), vec2(wide, rect.height()))),
        }
    }
}

/// How far a letter whose drawing begins at `x0` reaches to the left of its origin: 0 or less.
fn before(x0: Option<f64>, scale: f32) -> f32 {
    x0.map_or(0.0, |x0| x0.min(0.0)) as f32 * scale
}

/// How much of a list is drawn, drawn under its row where something is still to do or nothing is.
fn bar(ui: &Ui, row: &Response, drawn: usize, all: usize) {
    if all == 0 {
        return;
    }
    let look = Look::of(ui);
    let track =
        Rect::from_min_max(pos2(row.rect.left() + part::SIDE, row.rect.bottom() - BAR), pos2(row.rect.right() - part::SIDE, row.rect.bottom()));
    ui.painter().rect_filled(track, 1.0, look.track);
    let part = (drawn as f32 / all as f32).clamp(0.0, 1.0);
    let done = Rect::from_min_max(track.min, pos2(track.left() + track.width() * part, track.bottom()));
    ui.painter().rect_filled(Way::of(track).rect(done), 1.0, look.marks.get(2).copied().unwrap_or(look.hold));
}

fn dot(ui: &Ui, rect: Rect, colour: Color32) {
    ui.painter().circle_filled(rect.center(), 4.5, colour);
}

/// Two letters that stand for all of them: the first of the first two kinds of plain letters, or the first two where there
/// is one kind.
fn sample(order: &Order) -> Vec<Arc<str>> {
    let mut kinds = order.sections.iter().filter(|(k, _)| matches!(k, Kind::Upper | Kind::Lower | Kind::Letter)).map(|(_, r)| r.start);
    let first = kinds.next().unwrap_or(0);
    let second = kinds.next().unwrap_or(first + 1);
    [first, second].iter().filter_map(|i| order.entries.get(*i)).map(|e| Arc::clone(&e.name)).collect()
}

impl Glyphs {
    pub(super) fn sets(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.left_showed = true;
        let words = Env::of(ui).words::<GlyphsWords>();
        let kinds = Env::of(ui).words::<LetterWords>();
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let menu = [
            MenuRow::new("set", words.new_set.as_str()),
            MenuRow::new("smart", words.new_smart_set.as_str()),
            MenuRow::new("folder", words.new_folder.as_str()),
            MenuRow::Line,
            MenuRow::new("languages", words.choose_languages.as_str()),
        ];
        let id = cx.slot.with("glyph sets");
        let (_, picked) = panel::tabs(ui, id, &[words.glyph_sets.as_str()], 0, (words.panel_menu.as_str(), &menu));
        if let Some(picked) = picked {
            self.pane_act(picked, ui, cx, &words);
        }
        let width = ui.available_width();
        let field = Rect::from_min_size(ui.cursor().min + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let typed = kit::find(ui, field, cx.slot.with("find"), kinds.find.as_str(), &mut self.show.find, self.focus_find);
        self.focus_find &= !typed.has_focus;
        self.in_find = typed.has_focus;
        if typed.has_focus {
            self.run = None;
        }
        if typed.escaped {
            // It is empty now, and the letters have the keys again.
            let _ = focus::request(ui.ctx(), FocusTarget::Id(cx.slot.with("canvas")));
        }
        if typed.entered.is_some() {
            ui.ctx().request_repaint();
        }
        // The middle takes it, once it has laid out what the field finds.
        self.enter_find = enter && typed.has_focus;
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        let removable = matches!(self.show.set, Set::Own(_)) && self.show.find.trim().is_empty();
        let ((), pressed) = panel::body_and_foot(
            ui,
            "glyphs.sets",
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                Section::bare(ui, "glyphs.kinds", |ui| {
                    panel::list(ui, |ui| self.letters_of(ui, cx, &kinds));
                });
                self.languages(ui, cx, &words);
                self.ready(ui, cx, &words);
                self.states(ui, cx, &words);
                self.labels(ui, cx, &words);
                self.own_sets(ui, cx, &words);
                self.tags_in_use(ui, cx, &words);
            },
            |ui| {
                panel::foot(
                    ui,
                    vec![
                        HeadIcon::new("set", Icon::Plus, words.new_set.as_str()),
                        HeadIcon::new("smart", Icon::Filter, words.new_smart_set.as_str()),
                    ],
                    vec![HeadIcon::new("delete", Icon::Trash, words.remove_set.as_str()).off(!removable)],
                )
            },
        );
        if let Some(pressed) = pressed {
            self.pane_act(pressed, ui, cx, &words);
        }
    }

    /// What the menu and the bottom row of the pane do.
    fn pane_act(&mut self, what: &str, ui: &Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        match what {
            // Several chosen letters are the set; else one types or pastes them.
            "set" if self.picked.len() > 1 => self.make_set(GlyphsWords::english().new_set.as_str(), cx),
            // A language or a ready-made set that shows gives the new set its glyphs and its name.
            "set" if matches!(self.show.set, Set::Language(_) | Set::Ready(_)) && self.show.find.trim().is_empty() => {
                let names: Vec<Arc<str>> = self.grid.items().map(|item| Arc::clone(item.name())).collect();
                let kinds = Env::of(ui).words::<LetterWords>();
                // What is kept is in English.
                let name = self.set_name(&self.show.set, words, &kinds, &LabelNames::default(), &Tongue::default());
                Self::make_set_of(&names, Some(&name), GlyphsWords::english().new_set.as_str(), cx);
            }
            "set" => Self::make_set_of(&[], None, GlyphsWords::english().new_set.as_str(), cx),
            "smart" => self.open_smart(cx),
            "folder" => self.new_folder(GlyphsWords::english().new_folder.as_str(), cx),
            "languages" => self.open_add(Source::Languages),
            "delete" => {
                if let Set::Own(path) = self.show.set.clone() {
                    self.remove_set(&path, cx);
                }
            }
            _ => {}
        }
        ui.ctx().request_repaint();
    }

    /// The sign in the search field, when the font lacks it and the letters show it pale.
    pub(super) fn sought_lacks(&self) -> Option<Rc<Wish>> {
        if self.show.find.trim().is_empty() {
            return None;
        }
        self.grid.items().find_map(|item| match item {
            Item::Lacks(wish) => Some(Rc::clone(wish)),
            Item::Has(_) => None,
        })
    }

    /// Enter in the search field: adds the sign the font lacks, else opens the letter that fits best of those that show.
    pub(super) fn open_found(&mut self, cx: &mut PlaceCx<'_>) {
        let name = self.sought_lacks().map(|wish| Arc::clone(&wish.name)).or_else(|| {
            let order = &cx.view.doc.order;
            let found = order.search(&self.show.find, FOUND_MOST).into_iter().filter_map(|at| order.entries.get(at));
            found.map(|entry| &entry.name).find(|name| self.grid.place_of(name).is_some()).cloned()
        });
        if let Some(name) = name {
            self.choose_one(&name, cx);
            self.open_chosen(cx);
        }
    }

    /// Whether the grid shows `set`.
    fn shows(&self, set: &Set) -> bool {
        self.show.find.trim().is_empty() && (self.show.set == *set || self.show.also.contains(set))
    }

    /// A press on a row shows its set; with Cmd (Ctrl) along with those that show, or no longer.
    fn turn_set(&mut self, set: Set, ui: &Ui) {
        let more = ui.input(|i| i.modifiers.command) && self.show.find.trim().is_empty();
        if !more || set == Set::All || self.show.set == Set::All {
            self.show_set(set, ui);
        } else if self.show.set == set {
            self.show.set = if self.show.also.is_empty() { Set::All } else { self.show.also.remove(0) };
        } else if self.show.also.contains(&set) {
            self.show.also.retain(|s| *s != set);
        } else {
            self.show.also.push(set);
        }
        ui.ctx().request_repaint();
    }

    fn letters_of(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, kinds: &LetterWords) {
        let doc = Rc::clone(&cx.view.doc);
        let mut go = None;
        let mut row = |ui: &mut Ui, set: Set, id: &str, name: &str, count: usize, names: Vec<Arc<str>>, on: bool| {
            let paint = |ui: &Ui, rect: Rect| letters(ui, cx, rect, &names);
            let count = Tongue::of(ui).count(count);
            let (response, _) = Row::new(("kind", id), name).paint(BEFORE, &paint).quiet(&count).on(on).show(ui);
            if response.clicked() {
                go = Some(set);
            }
        };
        if let Set::Shown(shown) = self.show.set.clone() {
            let set = Set::Shown(Rc::clone(&shown));
            let on = self.shows(&set);
            let name = Tongue::of(ui).message(&shown.title);
            row(ui, set, "shown", &name, shown.names.len(), shown.names.iter().take(2).cloned().collect(), on);
        }
        row(ui, Set::All, "all", kinds.all.as_str(), doc.order.entries.len(), sample(&doc.order), self.shows(&Set::All));
        for (kind, range) in &doc.order.sections {
            let some = doc.order.entries.get(range.clone()).unwrap_or_default();
            // The box of `.notdef` would pass for a drawing that is missing.
            let plain = some.iter().filter(|e| !e.name.starts_with('.'));
            let names = plain.take(2).map(|e| Arc::clone(&e.name)).collect();
            let set = Set::Kind(*kind);
            let on = self.shows(&set);
            let id = kit::key(ui, kinds.kind(*kind));
            row(ui, set, &id, kinds.kind(*kind), range.len(), names, on);
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    fn states(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let facts = Rc::clone(&self.known.facts);
        let mut rows = vec![
            (Set::Missing, words.missing_group.as_str(), Icon::Plus, self.known.missing.len()),
            (Set::Off, words.off.as_str(), Icon::ExportOff, facts.off),
            (Set::Empty, words.empty.as_str(), Icon::Empty, facts.empty),
            (Set::Changed, words.changed.as_str(), Icon::Changed, facts.changed),
            (Set::Noted, words.noted.as_str(), Icon::Note, facts.noted),
        ];
        // No number before the first look.
        rows.push((Set::Issues, words.issues.as_str(), Icon::Warning, self.known.issues.as_ref().map_or(0, |issues| issues.len())));
        // It comes up once there is something in it.
        if !self.known.stale.is_empty() || self.shows(&Set::Stale) {
            rows.push((Set::Stale, words.stale.as_str(), Icon::Warning, self.known.stale.len()));
        }
        if !self.known.unmatched.is_empty() || self.shows(&Set::Unmatched) {
            rows.push((Set::Unmatched, words.unmatched.as_str(), Icon::Warning, self.known.unmatched.len()));
        }
        let (mut go, mut right) = (None, false);
        Section::new("glyphs.status", words.state.as_str()).show(ui, cx, |ui, _| {
            panel::list(ui, |ui| {
                for (set, name, icon, count) in rows {
                    let unknown = set == Set::Issues && self.known.issues.is_none();
                    let quiet = if unknown { String::new() } else { Tongue::of(ui).count(count) };
                    let id = kit::key(ui, name);
                    let (mut response, _) = Row::new(("state", &*id), name).icon(icon).quiet(&quiet).on(self.shows(&set)).show(ui);
                    if set == Set::Missing && response.hovered() && !self.known.followed().is_empty() {
                        response = response.on_hover_text(self.known.followed_names(&Tongue::of(ui)));
                    }
                    if set == Set::Stale {
                        let update = counted(&Tongue::of(ui), &words.set_right, count);
                        let menu = [MenuRow::new("right", update)];
                        right |= panel::context_menu(ui, &response, name, &menu).is_some();
                    }
                    if response.clicked() {
                        go = Some(set);
                    }
                }
                for (def, count) in &facts.own {
                    let set = Set::Status(def.code);
                    let colour = of_the_font(def.color);
                    let paint = |ui: &Ui, rect: Rect| dot(ui, rect, colour);
                    let quiet = Tongue::of(ui).count(*count);
                    let row = Row::new(("own status", def.code), &def.name).paint(BEFORE, &paint).quiet(&quiet).on(self.shows(&set));
                    if row.show(ui).0.clicked() {
                        go = Some(set);
                    }
                }
            });
        });
        if right {
            // Letters that follow one of these are in step until it moves, so every letter is looked at.
            let all: Vec<Arc<str>> = cx.view.doc.font.glyphs.iter().map(|g| Arc::from(g.name.as_str())).collect();
            self.set_right(&all, cx);
        }
        if let Some(set) = go {
            let issues = set == Set::Issues;
            self.turn_set(set, ui);
            if issues && self.shows(&Set::Issues) {
                let font = &cx.view.doc;
                let (at, large) = ((font.id, font.revision, font.includes), checks::found::large(&font.font));
                cx.noted().ask(at, large);
            }
        }
    }

    fn labels(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let facts = Rc::clone(&self.known.facts);
        let (names, colors) = (LabelNames::of(ui), Look::of(ui).labels());
        let mut go = None;
        Section::new("glyphs.labels", words.labels.as_str()).show(ui, cx, |ui, _| {
            panel::list(ui, |ui| {
                for (i, (count, colour)) in facts.marks.iter().zip(colors).enumerate() {
                    let set = Set::Mark(i);
                    let paint = |ui: &Ui, rect: Rect| dot(ui, rect, colour);
                    let quiet = Tongue::of(ui).count(*count);
                    let row = Row::new(("label", i), names.label(i)).paint(BEFORE, &paint).quiet(&quiet).on(self.shows(&set));
                    if row.show(ui).0.clicked() {
                        go = Some(set);
                    }
                }
            });
        });
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    /// The tags in use, as chips.
    fn tags_in_use(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let facts = Rc::clone(&self.known.facts);
        let query = self.query();
        let finds = |tag: &str| query.as_ref().is_none_or(|q| folded(tag).contains(q.as_str()));
        let found: Vec<&String> = facts.tags.keys().filter(|tag| finds(tag)).take(MAX_TAGS).collect();
        if found.is_empty() {
            return;
        }
        let chips: Vec<(&str, bool)> = found.iter().map(|tag| (tag.as_str(), self.shows(&Set::Tag((*tag).clone())))).collect();
        let mut pressed = None;
        Section::new("glyphs.tags", words.tags.as_str()).show(ui, cx, |ui, _| {
            pressed = panel::chips(ui, &chips);
        });
        if let Some(tag) = pressed.and_then(|n| found.get(n)) {
            self.turn_set(Set::Tag((*tag).clone()), ui);
        }
    }

    /// What one searches for among the sets and languages. One character is a letter.
    fn query(&self) -> Option<String> {
        let find = self.show.find.trim();
        (find.chars().count() > 1).then(|| folded(find))
    }

    /// The person's own sets, those of a folder under it. A set dragged onto a folder goes into it.
    fn own_sets(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let query = self.query();
        let finds = |name: &str| query.as_ref().is_none_or(|q| folded(name).contains(q.as_str()));
        let (own, own_drawn) = (Rc::clone(&self.known.own), Rc::clone(&self.known.own_drawn));
        let folders = own.iter().any(|one| one.folder);
        let (mut go, mut asked, mut dropped) = (None, None, None);
        let mut targets: Vec<(Rect, Vec<String>)> = Vec::new();
        let add = HeadIcon::new("set", Icon::Plus, words.new_set.as_str());
        let pressed = Section::new("glyphs.mine", words.my_sets.as_str()).icon(add).show(ui, cx, |ui, _| {
            panel::list(ui, |ui| {
                for (i, one) in own.iter().enumerate().filter(|(_, one)| finds(&one.name)) {
                    let set = Set::Own(one.path.clone());
                    // How many folders it stands in: a path begins with its shelf.
                    let deep = one.path.len().saturating_sub(2);
                    // One that fills itself has nothing missing.
                    let (icon, count) = if one.folder {
                        (Icon::Folder, String::new())
                    } else if one.rules.is_some() {
                        (Icon::Filter, Tongue::of(ui).count(one.names.len()))
                    } else {
                        (Icon::Set, share(&Tongue::of(ui), own_drawn.get(i).copied().unwrap_or(0), one.names.len()))
                    };
                    let inset = deep as f32 * INDENT;
                    // In a folder the icon stands in with the name.
                    let within = |ui: &Ui, rect: Rect| {
                        let at = Rect::from_center_size(pos2(rect.left() + inset + size::icon() / 2.0, rect.center().y), Vec2::splat(size::icon()));
                        icon::paint(ui.painter(), Way::of(rect).rect(at), icon, size::icon(), Look::of(ui).icon);
                    };
                    let row = Row::new(("own", &one.path), &one.name).quiet(&count).on(self.shows(&set));
                    let mut row = if deep > 0 { row.paint(inset + size::icon(), &within) } else { row.icon(icon) };
                    if folders {
                        row = row.grip();
                    }
                    let (response, _) = row.show(ui);
                    let to = if data::shelf_of(&one.path) == Shelf::Font { Shelf::Computer } else { Shelf::Font };
                    let mut menu = vec![MenuRow::new("change", words.change_set.as_str())];
                    if !one.folder {
                        menu.push(MenuRow::new("keep", mine::label(ui, to)));
                    }
                    if deep > 0 {
                        menu.push(MenuRow::new("out", words.out_of_folder.as_str()));
                    }
                    let remove = if one.folder { &words.remove_folder } else { &words.remove_set };
                    menu.extend([MenuRow::Line, MenuRow::new("delete", remove.as_str())]);
                    if let Some(what) = panel::context_menu(ui, &response, &one.name, &menu) {
                        asked = Some((what, one.path.clone(), to));
                    }
                    if one.folder {
                        targets.push((response.rect, one.path.clone()));
                    }
                    if response.drag_stopped() {
                        dropped = response.interact_pointer_pos().map(|at| (one.path.clone(), at));
                    }
                    if response.clicked() {
                        go = Some(set);
                    }
                }
            });
        });
        if pressed.is_some() {
            self.pane_act("set", ui, cx, words);
        }
        match asked {
            Some(("change", path, _)) => self.change_set(&path, cx),
            Some(("keep", path, to)) => self.move_set(&path, to, cx),
            Some(("out", path, _)) => {
                // One level up: beside the folder that holds it.
                let parent: Vec<String> = path.iter().take(path.len().saturating_sub(2)).cloned().collect();
                self.move_into(&path, &parent, cx);
            }
            Some(("delete", path, _)) => self.remove_set(&path, cx),
            _ => {}
        }
        if let Some((path, at)) = dropped
            && let Some((_, folder)) = targets.iter().find(|(rect, _)| rect.contains(at))
        {
            self.move_into(&path, folder, cx);
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    /// Asks for the name of a new folder; it goes to the shelf of the set that shows.
    fn new_folder(&self, title: &str, cx: &mut PlaceCx<'_>) {
        let font = matches!(&self.show.set, Set::Own(path) if data::shelf_of(path) == Shelf::Font);
        let params = if font { json!({ "parent": [FONT_FILTERS] }) } else { json!({}) };
        cx.run("dialog.open", json!({ "command": "fontView.addFilterFolder", "params": params, "title": title }));
    }

    /// Moves the set or folder at `path` into `folder`, as its last entry. A folder takes neither itself nor what holds it,
    /// and nothing changes shelves this way.
    fn move_into(&mut self, path: &[String], folder: &[String], cx: &mut PlaceCx<'_>) {
        let held = path.len().checked_sub(1).and_then(|n| path.get(..n));
        if folder.starts_with(path) || held == Some(folder) || data::shelf_of(folder) != data::shelf_of(path) {
            return;
        }
        // First among the entries there: the only place every list has. Without `parent` that is the top of the shelf.
        let mut params = json!({ "filter": path_value(path), "index": 0 });
        if folder.len() > 1
            && let Some(params) = params.as_object_mut()
        {
            params.insert("parent".into(), path_value(folder));
        }
        if self.show.set == Set::Own(path.to_vec())
            && let Some(name) = path.last()
        {
            self.moving = Some(folder.iter().chain([name]).cloned().collect());
        }
        cx.ask("moved", "fontView.moveFilter", params);
    }

    pub(super) fn remove_set(&mut self, path: &[String], cx: &mut PlaceCx<'_>) {
        let remove = json!({ "command": "fontView.removeFilter", "params": { "filter": path_value(path) } });
        if !self.known.own.iter().any(|o| o.path == path && o.folder) {
            cx.ask("own", "fontView.removeFilter", json!({ "filter": path_value(path) }));
            return;
        }
        // A folder goes and what it holds stays, one level up: a set on this computer has no undo.
        let parent = path.get(..path.len().saturating_sub(1)).unwrap_or_default();
        let held = self.known.own.iter().filter(|o| o.path.len() == path.len() + 1 && o.path.starts_with(path));
        let mut steps: Vec<Value> = held
            .map(|o| {
                let mut params = json!({ "filter": path_value(&o.path), "index": 0 });
                if parent.len() > 1
                    && let Some(params) = params.as_object_mut()
                {
                    params.insert("parent".into(), path_value(parent));
                }
                json!({ "command": "fontView.moveFilter", "params": params })
            })
            .collect();
        steps.push(remove);
        cx.ask("own", "command.batch", json!({ "label": GlyphsWords::english().remove_folder.as_str(), "steps": steps }));
    }

    fn change_set(&mut self, path: &[String], cx: &mut PlaceCx<'_>) {
        if self.known.own.iter().any(|o| o.path == path && o.folder) {
            cx.run("dialog.open", json!({ "dialog": "dialog.filterFolder", "params": { "filter": path_value(path) } }));
        } else if self.known.own.iter().any(|o| o.path == path && o.rules.is_some()) {
            self.open_rules(path);
        } else {
            let params = json!({ "filter": path_value(path) });
            cx.run("dialog.open", json!({ "dialog": "dialog.listFilterEditor", "params": params }));
        }
    }

    /// The ready-made sets.
    fn ready(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let query = self.query();
        let have = Rc::clone(&self.known.sets_have);
        let ready = self.known.ready_sets();
        let (names, t) = (Env::of(ui).words::<ReadyWords>(), Tongue::of(ui));
        let mut go = None;
        let add = HeadIcon::new("add", Icon::Plus, words.all_sets.as_str());
        let pressed = Section::new("glyphs.ready", words.glyph_sets_of.as_str()).icon(add).show(ui, cx, |ui, _| {
            panel::list(ui, |ui| {
                for (one, ready) in have.iter().zip(ready.iter()) {
                    let set = Set::Ready(one.id.clone());
                    let on = self.shows(&set);
                    if !query.as_ref().map_or(one.usual || on, |q| ready.finds(q, &t)) {
                        continue;
                    }
                    let quiet = share(&t, one.drawn, one.all);
                    let (mut response, _) = Row::new(("ready", &one.id), &t.name(&one.name)).quiet(&quiet).on(on).show(ui);
                    bar(ui, &response, one.drawn, one.all);
                    if response.hovered() {
                        response = response.on_hover_text(ready.about(&names, &t));
                    }
                    if response.clicked() {
                        go = Some(set);
                    }
                }
            });
        });
        if pressed.is_some() {
            self.open_add(Source::Sets);
            ui.ctx().request_repaint();
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    fn languages(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let covers: Rc<Vec<Cover>> = if let Some(query) = self.query() {
            let listing = cx.language_list();
            let every = self.known.languages(cx);
            let rows = self.found.rows(&listing, &query, None, None);
            let found = rows.iter().filter_map(|row| match row {
                Listed::Language(at) => every.get(*at).cloned(),
                _ => None,
            });
            Rc::new(found.take(FOUND).collect())
        } else {
            Rc::clone(&self.known.covers)
        };
        let followed: Vec<String> = self.known.followed().to_vec();
        let (mut go, mut follow) = (None, None);
        let t = Tongue::of(ui);
        let add = HeadIcon::new("add", Icon::Plus, words.add_language.as_str());
        let pressed = Section::new("glyphs.languages", words.languages.as_str()).icon(add).show(ui, cx, |ui, _| {
            panel::list(ui, |ui| {
                for cover in covers.iter() {
                    let set = Set::Language(cover.key.clone());
                    let (all, drawn) = (cover.all.len(), cover.all.len().saturating_sub(cover.undrawn));
                    let quiet = share(&t, drawn, all);
                    let name = cover.called(&t);
                    let (response, _) = Row::new(("language", &cover.key), &name).quiet(&quiet).on(self.shows(&set)).show(ui);
                    bar(ui, &response, drawn, all);
                    let is = followed.contains(&cover.key);
                    let menu = [MenuRow::new("follow", if is { words.remove_language.as_str() } else { words.follow.as_str() })];
                    if panel::context_menu(ui, &response, &name, &menu).is_some() {
                        follow = Some((cover.key.clone(), !is));
                    }
                    if response.clicked() {
                        go = Some(set);
                    }
                }
            });
        });
        if let Some((key, on)) = follow {
            if !self.set_followed(&key, on, cx) {
                say_full(ui, cx);
            }
            if !on && self.show.set == Set::Language(key) {
                self.show_set(Set::All, ui);
            }
        }
        if let Some(set) = go {
            if let Set::Language(key) = &set {
                cx.languages.used(key);
            }
            self.turn_set(set, ui);
        } else if pressed.is_some() {
            self.open_add(Source::Languages);
            ui.ctx().request_repaint();
        }
    }
}
