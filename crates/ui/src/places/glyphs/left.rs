//! The left pane of Glyphs: a field to find a letter, the sets with two of their letters, the states and the languages.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Rect, Response, ScrollArea, Stroke, Ui, Vec2, pos2, vec2};

use super::data::Set;
use super::{Glyphs, GlyphsWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon, icon, press_on, say};
use crate::places::shared::letters::LetterWords;
use crate::places::shared::order::{Kind, Order};
use crate::places::tokens::{Look, bold, font, gap, size};

const ROW: f32 = 27.0;
/// Where the words of a row begin, from its left end, and the size of the letters before them.
const WORDS: f32 = 50.0;
const SAMPLE: f32 = 23.0;

/// What stands before the words of a row.
enum Before {
    Letters(Vec<Arc<str>>),
    /// A dot; `None` for a ring.
    Dot(Option<Color32>),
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
            for name in names {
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

fn head(ui: &mut Ui, words: &str) {
    ui.add_space(gap::M);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(ROW))).1;
    say(ui, pos2(rect.left() + gap::L, rect.center().y), Align2::LEFT_CENTER, words, bold(size::TEXT), Look::of(ui).text);
}

impl Glyphs {
    pub(super) fn sets(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<GlyphsWords>();
        let kinds = Env::of(ui).words::<LetterWords>();
        let width = ui.available_width();
        let field = Rect::from_min_size(ui.cursor().min + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let typed = kit::find(ui, field, cx.slot.with("find"), kinds.find.as_str(), &mut self.show.find, self.focus_find);
        self.focus_find &= !typed.has_focus;
        if typed.entered.is_some() {
            self.adding = None;
            ui.ctx().request_repaint();
        }
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        kit::bare_scroll(ui);
        ScrollArea::vertical().id_salt("sets").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            self.letters_of(ui, cx, &words, &kinds);
            self.states(ui, cx, &words, &kinds);
            self.languages(ui, cx, &words);
            ui.add_space(gap::L);
        });
    }

    /// Whether the grid shows `set`.
    fn shows(&self, set: &Set) -> bool {
        self.show.find.trim().is_empty() && self.show.set == *set
    }

    fn letters_of(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) {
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
            let set = Set::Kind(*kind);
            let row = Line {
                before: Before::Letters(some.iter().take(2).map(|e| Arc::clone(&e.name)).collect()),
                words: kinds.kind(*kind),
                end: range.len().to_string(),
                on: self.shows(&set),
                part: None,
            };
            if line(ui, cx, ("kind", *kind), &row).clicked() {
                go = Some(set);
            }
        }
        let own = Rc::clone(&self.known.own);
        for one in own.iter() {
            let set = Set::Own(one.path.clone());
            let there = one.names.iter().filter_map(|n| doc.order.entry(n)).take(2).map(|e| Arc::clone(&e.name));
            let row = Line {
                before: Before::Letters(there.collect()),
                words: &one.name,
                end: one.names.len().to_string(),
                on: self.shows(&set),
                part: None,
            };
            if line(ui, cx, ("own", &one.path), &row).clicked() {
                go = Some(set);
            }
        }
        let row = Line { before: Before::Plus, words: words.new_set.as_str(), end: String::new(), on: false, part: None };
        if line(ui, cx, "new set", &row).clicked() {
            self.make_set(cx);
        }
        if let Some(set) = go {
            self.show_set(set, ui);
        }
    }

    fn states(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) {
        let look = Look::of(ui);
        let facts = Rc::clone(&self.known.facts);
        head(ui, words.state.as_str());
        let mut rows = vec![(Set::Missing, words.missing.as_str(), Some(look.pale), self.known.missing.len())];
        rows.extend(facts.marks.iter().zip(look.marks).enumerate().map(|(i, (count, colour))| (Set::Mark(i), kinds.mark(i), Some(colour), *count)));
        // These come up once there is something in them.
        for (set, name, count) in [
            (Set::Noted, words.noted.as_str(), facts.noted),
            (Set::Changed, words.changed.as_str(), facts.changed),
            (Set::Off, words.off.as_str(), facts.off),
        ] {
            if count > 0 || self.shows(&set) {
                rows.push((set, name, None, count));
            }
        }
        let mut go = None;
        for (set, name, colour, count) in rows {
            let row = Line { before: Before::Dot(colour), words: name, end: count.to_string(), on: self.shows(&set), part: None };
            if line(ui, cx, ("state", name), &row).clicked() {
                go = Some(set);
            }
        }
        if let Some(set) = go {
            self.show_set(set, ui);
        }
    }

    fn languages(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let covers = Rc::clone(&self.known.covers);
        head(ui, words.languages.as_str());
        let mut go = None;
        for cover in covers.iter() {
            let set = Set::Language(cover.key.clone());
            let (all, lack) = (cover.all.len(), cover.lack.len());
            let end = if lack > 0 { fill(words.lack_count.as_str(), "count", &lack.to_string()) } else { all.to_string() };
            let part = (lack > 0).then(|| all.saturating_sub(lack) as f32 / all.max(1) as f32);
            let row = Line { before: Before::Nothing, words: &cover.name, end, on: self.shows(&set), part };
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
            self.show_set(set, ui);
        } else if add {
            self.adding = Some(super::add::Adding::default());
            ui.ctx().request_repaint();
        }
    }
}
