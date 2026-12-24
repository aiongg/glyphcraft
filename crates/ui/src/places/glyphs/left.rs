//! The left pane of Glyphs: a field to find a letter, a set or a language, the rules that narrow the letters, the letters
//! by kind, the states, the tags, and the sets and languages with how much of each is drawn. A press with Cmd (Ctrl) shows
//! one more row along with what shows.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Align, Align2, Color32, Key, Layout, Rect, Response, ScrollArea, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::language_list::folded;

use super::add::Adding;
use super::data::{Cover, FOUND as FOUND_MOST, Item, Set, Wish};
use super::rules::RuleWords;
use super::{Glyphs, GlyphsWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon, icon, press, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::language_list::Row;
use crate::places::shared::letters::LetterWords;
use crate::places::shared::order::{Kind, Order};
use crate::places::shared::ready_sets::{ReadyWords, share};
use crate::places::tokens::{Look, bold, font, gap, size};

const ROW: f32 = 27.0;
/// Where the words of a row begin, from its left end, and the size of the letters before them.
const WORDS: f32 = 50.0;
const SAMPLE: f32 = 23.0;
/// Most languages a search shows here; the page with all of them has the others.
const FOUND: usize = 12;
/// Most tags listed; the search finds the others.
const MAX_TAGS: usize = 100;

/// What stands before the words of a row.
enum Before {
    Letters(Vec<Arc<str>>),
    /// A dot; `None` for a ring.
    Dot(Option<Color32>),
    Sign(Icon, Color32),
    Plus,
    Nothing,
}

/// A row of the pane.
struct Line<'a> {
    before: Before,
    words: &'a str,
    end: String,
    on: bool,
    /// How much of the set the font has, where it lacks some.
    part: Option<f32>,
}

fn line(ui: &mut Ui, cx: &PlaceCx<'_>, id: impl std::hash::Hash + std::fmt::Debug, line: &Line<'_>) -> Response {
    let look = Look::of(ui);
    let room = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
    let rect = Rect::from_min_max(pos2(room.left() + gap::S, room.top()), pos2(room.right() - gap::S, room.bottom()));
    let response = press_on(ui, rect, ui.scope_id().with(id), line.words, true, line.on);
    if line.on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, if line.on { look.soft } else { look.hover });
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let colour = if line.on { look.hold } else { look.text };
    let middle = rect.center().y;
    let mut x = rect.left() + WORDS;
    match &line.before {
        Before::Letters(names) => {
            // The letters stand in the weight the font starts from, whatever weight one holds.
            let view = cx.view.at(cx.view.doc.start);
            let scale = SAMPLE / (view.em() as f32 * 1.14);
            let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(rect.min, pos2(x - 2.0, rect.bottom()))));
            let mut at = rect.left() + gap::S;
            for name in names.iter().filter(|name| view.doc.font.glyph(name).is_some()) {
                if !cell::stands(&view, name) {
                    let wide = cell::width(&clip, look, &view, name, SAMPLE / 1.14, scale).min(x - 2.0 - at);
                    cell::pale(&clip, look, &view, name, Rect::from_min_size(pos2(at, rect.top()), vec2(wide, rect.height())));
                    at += wide.max(4.0);
                    continue;
                }
                let letter = view.get(name);
                // A mark without a width stands left of its origin.
                let back = letter.bounds.map_or(0.0, |b| b.x0.min(0.0)) as f32 * scale;
                cx.ink.letter(&clip, &letter, pos2(at - back, middle + SAMPLE * 0.28), scale, colour);
                at += (letter.width as f32 * scale - back).max(4.0);
            }
        }
        Before::Dot(fill) => {
            let at = pos2(rect.left() + gap::L, middle);
            match fill {
                Some(fill) => ui.painter().circle_filled(at, 4.5, *fill),
                None => ui.painter().circle_stroke(at, 3.5, Stroke::new(1.5, look.quiet)),
            };
        }
        Before::Sign(sign, colour) => {
            let at = Rect::from_center_size(pos2(rect.left() + gap::L, middle), Vec2::splat(size::icon()));
            icon::paint(ui.painter(), at, *sign, size::icon(), *colour);
        }
        Before::Plus => {
            let at = Rect::from_center_size(pos2(rect.left() + gap::XL, middle), Vec2::splat(size::icon()));
            icon::paint(ui.painter(), at, Icon::Plus, size::icon(), look.quiet);
        }
        Before::Nothing => x = rect.left() + gap::S,
    }
    let end_colour = if line.on { look.hold } else { look.quiet };
    let end = say(ui, pos2(rect.right() - gap::S, middle), Align2::RIGHT_CENTER, &line.end, font(size::SMALL), end_colour);
    let words_colour = if matches!(line.before, Before::Plus) { look.quiet } else { colour };
    kit::lay_line(ui, pos2(x, middle), line.words, font(size::TEXT), words_colour, end.left() - x - gap::XS);
    if let Some(part) = line.part {
        let track = Rect::from_min_max(pos2(rect.left() + gap::S, rect.bottom() - 4.0), pos2(rect.right() - gap::S, rect.bottom() - 1.0));
        ui.painter().rect_filled(track, 1.5, look.track);
        let done = Rect::from_min_max(track.min, pos2(track.left() + track.width() * part.clamp(0.0, 1.0), track.bottom()));
        ui.painter().rect_filled(done, 1.5, look.marks.get(2).copied().unwrap_or(look.hold));
    }
    response
}

/// Two letters that stand for all of them: the first of the first two kinds of plain letters, or the first two where there
/// is one kind.
fn sample(order: &Order) -> Vec<Arc<str>> {
    let mut kinds = order.sections.iter().filter(|(k, _)| matches!(k, Kind::Upper | Kind::Lower | Kind::Letter)).map(|(_, r)| r.start);
    let first = kinds.next().unwrap_or(0);
    let second = kinds.next().unwrap_or(first + 1);
    [first, second].iter().filter_map(|i| order.entries.get(*i)).map(|e| Arc::clone(&e.name)).collect()
}

/// How much of a list is drawn, for its line, where something is still to do.
fn part(drawn: usize, all: usize) -> Option<f32> {
    (drawn < all).then(|| drawn as f32 / all as f32)
}

fn head(ui: &mut Ui, words: &str) {
    ui.add_space(gap::M);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
    say(ui, pos2(rect.left() + gap::L, rect.center().y), Align2::LEFT_CENTER, words, bold(size::TEXT), Look::of(ui).text);
}

impl Glyphs {
    pub(super) fn sets(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.left_showed = true;
        let words = Env::of(ui).words::<GlyphsWords>();
        let kinds = Env::of(ui).words::<LetterWords>();
        let width = ui.available_width();
        let whole = Rect::from_min_size(ui.cursor().min + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let field = Rect::from_min_max(whole.min, whole.max - vec2(size::icon_button() + gap::XS, 0.0));
        let button = Rect::from_min_max(pos2(field.right() + gap::XS, whole.top()), whole.max);
        let filter = Env::of(ui).words::<RuleWords>();
        let turn = kit::part(ui, button, "filter", Layout::left_to_right(Align::Center), |ui| {
            kit::icon_button(ui, Icon::Setup, filter.filter.as_str(), "", Some(self.rules.open), true).clicked()
        });
        if turn {
            self.turn_rules(ui);
        }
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
            self.adding = None;
            ui.ctx().request_repaint();
        }
        // The middle takes it, once it has laid out what the field finds.
        self.enter_find = enter && typed.has_focus;
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        kit::bare_scroll(ui);
        ScrollArea::vertical().id_salt("sets").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            self.rule_rows(ui, cx, &words, &kinds);
            self.letters_of(ui, cx, &kinds);
            self.states(ui, cx, &words, &kinds);
            self.tags_in_use(ui, cx, &words);
            self.sets_of_letters(ui, cx, &words);
            self.languages(ui, cx, &words);
            ui.add_space(gap::L);
        });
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
            self.adding = None;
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
        self.adding = None;
        ui.ctx().request_repaint();
    }

    fn letters_of(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, kinds: &LetterWords) {
        let doc = Rc::clone(&cx.view.doc);
        let mut go = None;
        if let Set::Shown(shown) = self.show.set.clone() {
            let set = Set::Shown(Rc::clone(&shown));
            let before = Before::Letters(shown.names.iter().take(2).cloned().collect());
            let row = Line { before, words: &shown.title, end: shown.names.len().to_string(), on: self.shows(&set), part: None };
            if line(ui, cx, "shown", &row).clicked() {
                go = Some(set);
            }
        }
        let row = Line {
            before: Before::Letters(sample(&doc.order)),
            words: kinds.all.as_str(),
            end: doc.order.entries.len().to_string(),
            on: self.shows(&Set::All),
            part: None,
        };
        if line(ui, cx, "all", &row).clicked() {
            go = Some(Set::All);
        }
        for (kind, range) in &doc.order.sections {
            let some = doc.order.entries.get(range.clone()).unwrap_or_default();
            // The box of `.notdef` would pass for a drawing that is missing.
            let plain = some.iter().filter(|e| !e.name.starts_with('.'));
            let set = Set::Kind(*kind);
            let row = Line {
                before: Before::Letters(plain.take(2).map(|e| Arc::clone(&e.name)).collect()),
                words: kinds.kind(*kind),
                end: range.len().to_string(),
                on: self.shows(&set),
                part: None,
            };
            if line(ui, cx, ("kind", *kind), &row).clicked() {
                go = Some(set);
            }
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    fn states(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) {
        let look = Look::of(ui);
        let facts = Rc::clone(&self.known.facts);
        head(ui, words.state.as_str());
        let lacks = self.known.missing.len();
        let mut rows = Vec::new();
        // What is missing is missing for the languages one follows.
        if lacks > 0 || self.shows(&Set::Missing) || !self.known.followed().is_empty() {
            rows.push((Set::Missing, words.missing.as_str(), Before::Dot(Some(look.pale)), lacks));
        }
        let marks = facts.marks.iter().zip(look.marks).enumerate();
        rows.extend(marks.map(|(i, (count, colour))| (Set::Mark(i), kinds.mark(i), Before::Dot(Some(colour)), *count)));
        // These come up once there is something in them.
        for (set, name, count) in [
            (Set::Stale, words.stale.as_str(), self.known.stale.len()),
            (Set::Noted, words.noted.as_str(), facts.noted),
            (Set::Changed, words.changed.as_str(), facts.changed),
            (Set::Off, words.off.as_str(), facts.off),
        ] {
            if count > 0 || self.shows(&set) {
                let before = if set == Set::Stale { Before::Sign(Icon::Chain, look.warn) } else { Before::Dot(None) };
                rows.push((set, name, before, count));
            }
        }
        let mut go = None;
        for (set, name, before, count) in rows {
            let row = Line { before, words: name, end: count.to_string(), on: self.shows(&set), part: None };
            let mut response = line(ui, cx, ("state", name), &row);
            if set == Set::Missing && response.hovered() && !self.known.followed().is_empty() {
                response = response.on_hover_text(self.known.followed_names());
            }
            if response.clicked() {
                go = Some(set);
            }
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    /// The tags in use, with how many letters have each.
    fn tags_in_use(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let facts = Rc::clone(&self.known.facts);
        let query = self.query();
        let finds = |tag: &str| query.as_ref().is_none_or(|q| folded(tag).contains(q.as_str()));
        let found: Vec<(&String, &usize)> = facts.tags.iter().filter(|(tag, _)| finds(tag)).take(MAX_TAGS).collect();
        if found.is_empty() {
            return;
        }
        head(ui, words.tags.as_str());
        let mut go = None;
        for (tag, count) in found {
            let set = Set::Tag(tag.clone());
            let row = Line { before: Before::Nothing, words: tag, end: count.to_string(), on: self.shows(&set), part: None };
            if line(ui, cx, ("tag", tag), &row).clicked() {
                go = Some(set);
            }
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    /// What one searches for among the sets and languages. One character is a letter.
    fn query(&self) -> Option<String> {
        let find = self.show.find.trim();
        (find.chars().count() > 1).then(|| folded(find))
    }

    /// The person's own sets, then the ready-made ones.
    fn sets_of_letters(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let look = Look::of(ui);
        let query = self.query();
        let finds = |name: &str| query.as_ref().is_none_or(|q| folded(name).contains(q.as_str()));
        let (mut go, mut rules) = (None, None);
        head(ui, words.sets.as_str());
        let (own, own_drawn) = (Rc::clone(&self.known.own), Rc::clone(&self.known.own_drawn));
        for (i, one) in own.iter().enumerate().filter(|(_, one)| finds(&one.name)) {
            let set = Set::Own(one.path.clone());
            if one.rules.is_some() {
                // It fills itself, so nothing of it is missing. The gear stands where other sets show two of their letters.
                let before = Before::Sign(Icon::Gear, look.quiet);
                let row = Line { before, words: &one.name, end: one.names.len().to_string(), on: self.shows(&set), part: None };
                let response = line(ui, cx, ("own", &one.path), &row);
                let gear = Rect::from_min_max(response.rect.min, pos2(response.rect.left() + 2.0 * gap::L, response.rect.bottom()));
                let title = fill(words.rules_of.as_str(), "name", &one.name);
                let gear = press(ui, gear, ui.scope_id().with(("rules", &one.path)), &title, true);
                if gear.on_hover_text(title.as_str()).clicked() {
                    rules = Some(one.path.clone());
                } else if response.clicked() {
                    go = Some(set);
                }
                continue;
            }
            let there = one.names.iter().filter_map(|n| cx.view.doc.order.entry(n)).take(2).map(|e| Arc::clone(&e.name));
            let before = Before::Letters(there.collect());
            let (all, drawn) = (one.names.len(), own_drawn.get(i).copied().unwrap_or(0));
            let row = Line { before, words: &one.name, end: share(drawn, all), on: self.shows(&set), part: part(drawn, all) };
            if line(ui, cx, ("own", &one.path), &row).clicked() {
                go = Some(set);
            }
        }
        if let Some(path) = rules {
            self.open_rules(&path, ui);
        }
        let have = Rc::clone(&self.known.sets_have);
        let ready = self.known.ready_sets();
        let names = Env::of(ui).words::<ReadyWords>();
        for (one, ready) in have.iter().zip(ready.iter()) {
            let set = Set::Ready(one.id.clone());
            let on = self.shows(&set);
            if !query.as_ref().map_or(one.usual || on, |q| ready.finds(q)) {
                continue;
            }
            let row = Line { before: Before::Nothing, words: &one.name, end: share(one.drawn, one.all), on, part: part(one.drawn, one.all) };
            let mut response = line(ui, cx, ("ready", &one.id), &row);
            if response.hovered() {
                response = response.on_hover_text(ready.about(&names));
            }
            if response.clicked() {
                go = Some(set);
            }
        }
        let plus = |words| Line { before: Before::Plus, words, end: String::new(), on: false, part: None };
        if line(ui, cx, "all sets", &plus(words.all_sets.as_str())).clicked() {
            let mut adding = Adding::default();
            adding.sets_open = true;
            self.adding = Some(adding);
            ui.ctx().request_repaint();
        }
        if line(ui, cx, "new set", &plus(words.new_set.as_str())).clicked() {
            // Several chosen letters are the set; else one types or pastes them.
            if self.picked.len() > 1 {
                self.make_set(words.new_set.as_str(), cx);
            } else {
                self.adding = Some(Adding::default());
                ui.ctx().request_repaint();
            }
        }
        if let Some(set) = go {
            self.turn_set(set, ui);
        }
    }

    fn languages(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        head(ui, words.languages.as_str());
        let covers: Rc<Vec<Cover>> = if let Some(query) = self.query() {
            let listing = cx.language_list();
            let every = self.known.languages(cx);
            let rows = self.found.rows(&listing, &query, None, None);
            let found = rows.iter().filter_map(|row| match row {
                Row::Language(at) => every.get(*at).cloned(),
                _ => None,
            });
            Rc::new(found.take(FOUND).collect())
        } else {
            Rc::clone(&self.known.covers)
        };
        let mut go = None;
        for cover in covers.iter() {
            let set = Set::Language(cover.key.clone());
            let (all, drawn) = (cover.all.len(), cover.all.len().saturating_sub(cover.undrawn));
            let row = Line { before: Before::Nothing, words: &cover.name, end: share(drawn, all), on: self.shows(&set), part: part(drawn, all) };
            if line(ui, cx, ("language", &cover.key), &row).clicked() {
                go = Some(set);
            }
        }
        let more = if covers.is_empty() { &words.choose_languages } else { &words.all_languages };
        let row = Line { before: Before::Plus, words: more.as_str(), end: String::new(), on: false, part: None };
        let add = line(ui, cx, "all languages", &row).clicked();
        if let Some(set) = go {
            if let Set::Language(key) = &set {
                cx.languages.used(key);
            }
            self.turn_set(set, ui);
        } else if add {
            self.adding = Some(Adding::default());
            ui.ctx().request_repaint();
        }
    }
}
