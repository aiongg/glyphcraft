//! Add Glyphs: a dialog over Glyphs. One types glyphs or checks languages or glyph sets, sees what the font lacks of them, and
//! adds it in one step. What has its components in the font, or gets them in the same step, is built from them; the rest
//! comes in empty. From Font (`add/from_font.rs`) takes glyphs with their drawings from another font.

mod from_font;

use std::borrow::Cow;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Key, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::joined_letters::POSITIONAL_SUFFIXES;
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{GlyphData, MAX_NAME_BYTES, validate};

use self::from_font::Giving;
use super::data::{Cover, Item, MAX_WISHES, Plan, Set, SetCover, Wish};
use super::{Glyphs, GlyphsWords, dialog, fill};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, DialogPress, Row, RowTurn, Segment, Text};
use crate::places::kit::{self, Icon, Way, press_on, say};
use crate::places::shared::language_list::{Finder, Row as Listed};
use crate::places::shared::languages::MAX_FOLLOWED;
use crate::places::shared::ready_sets::{self, ReadySet, ReadyWords, SetRow};
use crate::places::tokens::{Look, font, part, size};

craft::ui::words! {
    /// The words of Add Glyphs.
    pub struct AddWords {
        title: "glyphcraftAddGlyphs.title" = "Add Glyphs";
        source: "glyphcraftAddGlyphs.type" = "Type";
        languages: "glyphcraftAddGlyphs.languages" = "Languages";
        sets: "glyphcraftAddGlyphs.sets" = "Glyph sets";
        from_font: "glyphcraftAddGlyphs.fromFont" = "From Font…";
        characters: "glyphcraftAddGlyphs.characters" = "Characters, /names or A–Z";
        find_language: "glyphcraftAddGlyphs.findLanguage" = "Find language";
        find_set: "glyphcraftAddGlyphs.findSet" = "Find glyph set";
        /// What the font lacks of a language or a set.
        lacks: "glyphcraftAddGlyphs.lacks" = "+ {count}";
        from_components: "glyphcraftAddGlyphs.fromComponents" = "From components: {count}";
        follow_full: "glyphcraftAddGlyphs.followFull" = "No more languages can be followed (limit: {count})";
        empty: "glyphcraftAddGlyphs.empty" = "Empty: {count}";
        add: count "glyphcraftAddGlyphs.add" = "Add {n} Glyph" | "Add {n} Glyphs";
        cancel: "glyphcraftAddGlyphs.cancel" = "Cancel";
    }
}

/// The width of the dialog.
const WIDE: f32 = 480.0;
/// The rows of the list of languages or sets that show at once.
const ROWS: f32 = 5.0;
/// A glyph of the preview, its size, and the fewest and the most lines of them that show at once.
const CELL: Vec2 = vec2(48.0, 50.0);
const SIGN: f32 = 30.0;
const LINES: (usize, usize) = (2, 4);
/// Most code points one range of them is read for.
const MAX_RANGE: usize = 4_096;

/// Where the glyphs to add come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Type,
    Languages,
    Sets,
    Font,
}

/// What the glyphs shown were looked up for.
#[derive(PartialEq)]
struct Asked {
    from: Source,
    text: String,
    /// The languages by their keys, or the sets by their ids.
    picked: Vec<String>,
    /// The state of what is known beside the font.
    epoch: u64,
}

/// Says that no more languages can be followed.
pub(super) fn say_full(ui: &Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<AddWords>();
    cx.say(fill(words.follow_full.as_str(), "count", &Tongue::of(ui).count(MAX_FOLLOWED)));
}

/// The state of the dialog.
#[derive(Default)]
pub struct Adding {
    from: Source,
    text: String,
    /// What is searched among the languages or the sets.
    find: String,
    /// The field has had the keyboard.
    begun: bool,
    /// The languages and the sets that are checked.
    languages: Vec<String>,
    sets: Vec<String>,
    rows: Finder,
    asked: Option<(Arc<Font>, Asked)>,
    /// The glyphs the font lacks.
    lacks: Rc<Plan>,
    /// The glyphs one pressed to leave them out.
    without: HashSet<Arc<str>>,
    /// The glyphs that are added; `None` when what is left out changed.
    wanted: Option<Rc<Plan>>,
    /// The font glyphs are taken from.
    giving: Giving,
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    from: Option<Source>,
    /// A row of the list was pressed: the key or the id of what it stands for, and whether it is to be checked.
    check: Option<(String, bool)>,
    /// A glyph was pressed, and whether it is to be left out.
    leave: Option<(Arc<str>, bool)>,
    enter: bool,
    press: Option<DialogPress>,
}

/// The code points of `1E00-1EFF` or `U+1E00-U+1EFF`.
fn range_of(word: &str) -> Option<std::ops::RangeInclusive<u32>> {
    let (from, to) = word.split_once('-')?;
    let code = |t: &str| {
        let hex = t.strip_prefix("U+").or_else(|| t.strip_prefix("u+")).unwrap_or(t);
        Some(hex).filter(|h| (4..=6).contains(&h.len())).and_then(|h| u32::from_str_radix(h, 16).ok())
    };
    Some(code(from)?..=code(to)?)
}

/// The letters or figures of `A-Z`, `a-z`, `0-9`, and of several such ranges in a row (`A-Za-z`). Both ends of a range are
/// of one kind, and only what is of that kind comes between them: `А-Я` are the capitals.
fn span_of(word: &str) -> Option<Vec<u32>> {
    let kind = |c: char| c.is_alphanumeric().then(|| (c.is_uppercase(), c.is_lowercase(), c.is_numeric()));
    let chars: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    for range in chars.chunks(3) {
        let [from, '-' | '–', to] = range else { return None };
        let of = kind(*from).filter(|of| kind(*to) == Some(*of) && from <= to)?;
        let left = MAX_RANGE.saturating_sub(out.len());
        out.extend((*from..=*to).filter(|c| kind(*c) == Some(of)).take(left).map(u32::from));
    }
    (!out.is_empty()).then_some(out)
}

/// Whether `word` is the name of a letter, though the glyph data may not know it: a form or an alternate of a letter it
/// knows (`a.ss01`), or letters joined to one (`f_f_t`).
fn is_name(data: &GlyphData, word: &str) -> bool {
    let form = || word.split_once('.').is_some_and(|(base, form)| !form.is_empty() && !form.ends_with('.') && data.canonical_name(base).is_some());
    word.len() <= MAX_NAME_BYTES && validate(word, true).is_ok() && (word.contains('_') || form())
}

/// Whether the letter `name` is left out: it, or the letter it is a joined form of.
fn is_out(without: &HashSet<Arc<str>>, name: &str) -> bool {
    let base = || name.rsplit_once('.').filter(|(_, form)| POSITIONAL_SUFFIXES.contains(form)).map(|(base, _)| base);
    without.contains(name) || base().is_some_and(|base| without.contains(base))
}

impl Adding {
    /// Ready to choose from `from`.
    pub(super) fn from(from: Source) -> Adding {
        Adding { from, ..Adding::default() }
    }

    /// Whether the engine was asked for something and has not answered.
    pub(super) fn waits(&self) -> bool {
        self.giving.waits()
    }

    /// The engine did not add the glyphs, and says `why`.
    pub(super) fn refused(&mut self, why: &str) {
        self.giving.refused(why);
    }

    /// Goes to another segment.
    fn show(&mut self, from: Source) {
        self.from = from;
        self.find.clear();
        self.begun = false;
    }

    /// What is checked in the list that shows.
    fn picked(&self) -> &[String] {
        match self.from {
            Source::Type | Source::Font => &[],
            Source::Languages => &self.languages,
            Source::Sets => &self.sets,
        }
    }

    fn check(&mut self, key: String, on: bool) {
        let list = if self.from == Source::Languages { &mut self.languages } else { &mut self.sets };
        list.retain(|one| *one != key);
        if on {
            list.push(key);
        }
    }

    fn wanted(&mut self) -> Rc<Plan> {
        let (lacks, without) = (&self.lacks, &self.without);
        let make = || Rc::new(Plan::of(lacks.wishes.iter().filter(|w| !is_out(without, &w.name)).cloned()));
        Rc::clone(self.wanted.get_or_insert_with(make))
    }
}

/// The languages or the sets of the list, by their places.
struct Lists {
    every: Rc<Vec<Cover>>,
    ready: Rc<Vec<ReadySet>>,
    have: Rc<Vec<SetCover>>,
    rows: Vec<usize>,
}

impl Lists {
    /// The key, the name, how many glyphs the one at the place `nth` has and how many of them the font lacks.
    fn row<'a>(&'a self, from: Source, nth: usize, t: &'a Tongue) -> Option<(&'a str, Cow<'a, str>, usize, usize)> {
        let at = *self.rows.get(nth)?;
        if from == Source::Languages {
            let cover = self.every.get(at)?;
            return Some((&cover.key, cover.called(t), cover.all.len(), cover.lack.len()));
        }
        let (set, have) = (self.ready.get(at)?, self.have.get(at)?);
        Some((&set.id, t.name(&set.name), have.all, have.all.saturating_sub(have.has)))
    }
}

impl Glyphs {
    /// Opens Add Glyphs to choose from `from`.
    pub(super) fn open_add(&mut self, from: Source) {
        self.open = Some(dialog::Open::Add(Box::new(Adding::from(from))));
    }

    pub(super) fn add_dialog(&mut self, ui: &mut Ui, mut adding: Box<Adding>, cx: &mut PlaceCx<'_>, glyphs: &GlyphsWords) -> Option<Box<Adding>> {
        if adding.from == Source::Font {
            return Self::font_dialog(ui, adding, cx, glyphs);
        }
        let words = Env::of(ui).words::<AddWords>();
        let titles = Env::of(ui).words::<ReadyWords>();
        if adding.asked.is_none() {
            cx.languages.renew();
        }
        let lists = self.lists(&mut adding, cx);
        self.look_up(&mut adding, &lists.every, cx);
        let wanted = adding.wanted();
        let lacks = Rc::clone(&adding.lacks);
        let count = wanted.wishes.len();
        // A language can be followed for what the font lacks of it, without adding that now.
        let follows = self.known.followed();
        let new = adding.from == Source::Languages && adding.languages.iter().any(|key| !follows.contains(key));

        let from = adding.from;
        let picked = adding.picked().to_vec();
        let asks = !picked.is_empty() || (from == Source::Type && !adding.text.trim().is_empty());
        let t = Tongue::of(ui);
        let main = counted(&t, &words.add, count);
        let built = fill(words.from_components.as_str(), "count", &t.count(wanted.built.len()));
        let empty = fill(words.empty.as_str(), "count", &t.count(wanted.empty()));
        let tabs = tabs(&words);
        let Adding { text, find, begun, without, .. } = &mut *adding;
        let (done, closed) = dialog::show(ui, "glyphs.add", words.title.as_str(), WIDE, |ui| {
            let mut done = Done::default();
            // The field takes Enter for itself, so it is read before.
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            panel::dialog(ui, "add", |ui| {
                let rect = panel::one(ui);
                done.from = panel::segments(ui, rect, Some(from), &tabs);
                let rect = panel::one(ui);
                let (name, typed) = match from {
                    Source::Type => (words.characters.as_str(), &mut *text),
                    Source::Languages => (words.find_language.as_str(), &mut *find),
                    Source::Sets | Source::Font => (words.find_set.as_str(), &mut *find),
                };
                let typed = match from {
                    Source::Type => dialog::live(ui, rect, name, typed, !*begun),
                    _ => Text::new(name, None).placeholder(name).icon(Icon::Find).take(!*begun).live(ui, rect, typed),
                };
                *begun |= typed.has_focus;
                done.enter = enter && typed.has_focus && from == Source::Type;
                if from != Source::Type {
                    done.check = list(ui, from, &lists, &picked, &words, &titles);
                }
                done.leave = preview(ui, &lacks, without, if asks { glyphs.nothing_missing.as_str() } else { "" });
                counts(ui, &built, &empty);
            });
            let other = (from == Source::Languages).then(|| Button::new(glyphs.follow.as_str()).off(!new));
            done.press = panel::dialog_foot(ui, other, Button::new(words.cancel.as_str()), Button::new(&main).off(count == 0));
            done
        });
        let done = done.unwrap_or_default();
        if let Some(from) = done.from {
            adding.show(from);
        }
        if let Some((key, on)) = done.check {
            if on && from == Source::Languages {
                cx.languages.used(&key);
            }
            adding.check(key, on);
        }
        if let Some((name, out)) = done.leave {
            adding.wanted = None;
            if out {
                adding.without.insert(name);
            } else {
                adding.without.remove(&name);
            }
        }
        if closed || done.press == Some(DialogPress::Cancel) {
            return None;
        }
        if done.press == Some(DialogPress::Other) {
            if !self.follow_all(&adding.languages, cx) {
                say_full(ui, cx);
            }
            return None;
        }
        if count > 0 && (done.enter || done.press == Some(DialogPress::Main)) {
            match from {
                Source::Type | Source::Font => {}
                Source::Languages => {
                    if !self.follow_all(&adding.languages, cx) {
                        say_full(ui, cx);
                    }
                }
                // The set stays in view with what is to be drawn of it.
                Source::Sets => {
                    if let [id] = adding.sets.as_slice() {
                        self.show_set(Set::Ready(id.clone()), ui);
                    }
                }
            }
            Self::add_wishes(&wanted, "made", cx);
            return None;
        }
        Some(adding)
    }

    /// The rows of the list that shows, for what is searched: the languages in the order every list of them has, the usual
    /// sets first.
    fn lists(&mut self, adding: &mut Adding, cx: &mut PlaceCx<'_>) -> Lists {
        let every = self.known.languages(cx);
        let ready = self.known.ready_sets();
        let have = Rc::clone(&self.known.sets_have);
        let find = adding.find.trim();
        let rows = match adding.from {
            Source::Type | Source::Font => Vec::new(),
            Source::Languages => {
                let listing = cx.language_list();
                adding.rows.open = true;
                let rows = adding.rows.rows(&listing, find, None, None);
                rows.iter().filter_map(|row| if let Listed::Language(at) = row { Some(*at) } else { None }).collect()
            }
            Source::Sets => {
                let listing = cx.language_list();
                let usual = |at: usize, _: &ReadySet| have.get(at).is_some_and(|set| set.usual);
                let rows = ready_sets::rows(&cx.app.tongue, &ready, find, true, listing.scripts(), usual);
                rows.into_iter().filter_map(|row| if let SetRow::Set(at) = row { Some(at) } else { None }).collect()
            }
        };
        Lists { every, ready, have, rows }
    }

    /// Follows a language in the left pane, or no longer. The languages shown there become the person's choice.
    ///
    /// `false` where the list is full and `key` stays out.
    pub(super) fn set_followed(&self, key: &str, on: bool, cx: &mut PlaceCx<'_>) -> bool {
        let mut list = self.known.followed().to_vec();
        list.retain(|l| l != key);
        let full = on && list.len() >= MAX_FOLLOWED;
        if on && !full {
            list.push(key.to_string());
        }
        cx.languages.choose(list);
        !full
    }

    /// Follows all of `keys` beside the languages followed before; `false` where the list has no room for all of them.
    fn follow_all(&self, keys: &[String], cx: &mut PlaceCx<'_>) -> bool {
        let mut list = self.known.followed().to_vec();
        let mut all = true;
        for key in keys {
            if list.contains(key) {
                continue;
            }
            if list.len() < MAX_FOLLOWED {
                list.push(key.clone());
            } else {
                all = false;
            }
        }
        cx.languages.choose(list);
        all
    }

    /// Finds the glyphs asked for that the font lacks, once per change of what is asked or of the font.
    fn look_up(&mut self, adding: &mut Adding, every: &[Cover], cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let text = if adding.from == Source::Type { adding.text.trim().to_string() } else { String::new() };
        let asked = Asked { from: adding.from, text, picked: adding.picked().to_vec(), epoch: self.known.epoch };
        if adding.asked.as_ref().is_some_and(|(of, before)| Arc::ptr_eq(of, &font) && *before == asked) {
            return;
        }
        let mut second = HashSet::new();
        let mut items = Vec::new();
        match adding.from {
            Source::Type => {
                let mut lacks = 0;
                for word in asked.text.split_whitespace() {
                    self.look_up_word(word, &mut items, &mut second, &mut lacks, cx);
                }
            }
            Source::Languages => {
                for cover in asked.picked.iter().filter_map(|key| every.iter().find(|c| c.key == *key)) {
                    items.extend(self.known.letters_of_language(cx, &cover.all));
                }
            }
            Source::Sets => {
                for id in &asked.picked {
                    items.extend(self.known.letters_of_set(cx, id));
                }
            }
            Source::Font => {}
        }
        let mut seen = HashSet::new();
        let mut lacks: Vec<Rc<Wish>> = Vec::new();
        for item in items {
            if let Item::Lacks(wish) = item
                && font.glyph(&wish.name).is_none()
                && seen.insert(Arc::clone(&wish.name))
            {
                lacks.push(wish);
            }
        }
        // A ready-made set names the joined forms it has.
        if adding.from != Source::Sets {
            lacks = self.known.with_forms(cx, lacks);
        }
        adding.lacks = Rc::new(Plan::of(lacks));
        adding.without = second;
        adding.wanted = None;
        adding.asked = Some((font, asked));
    }

    /// A range of codes or letters, a name, or letters. At most [`MAX_WISHES`] the font lacks are looked up. Those in
    /// `second` are left out until one presses them: another letter stands before them.
    fn look_up_word(&mut self, word: &str, items: &mut Vec<Item>, second: &mut HashSet<Arc<str>>, lacks: &mut usize, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let several = word.chars().count() > 1;
        // `/a/b.ss01`: names with a slash before each.
        if several && let Some(names) = word.strip_prefix('/') {
            for name in names.split('/').filter(|name| !name.is_empty()) {
                self.look_up_word(name, items, second, lacks, cx);
            }
            return;
        }
        if several && let Some(glyph) = doc.font.glyph(word) {
            items.push(Item::Has(glyph.name.as_str().into()));
            return;
        }
        if let Some([letter, joined]) = self.known.standard(cx, word).filter(|_| *lacks < MAX_WISHES) {
            *lacks += 2;
            second.insert(Arc::clone(&joined.name));
            items.extend([letter, joined].map(Item::Lacks));
            return;
        }
        let code = word.strip_prefix("U+").or_else(|| word.strip_prefix("u+")).and_then(|h| u32::from_str_radix(h, 16).ok());
        let codes: Vec<u32> = if let Some(range) = range_of(word) {
            range.take(MAX_RANGE).collect()
        } else if let Some(span) = span_of(word) {
            span
        } else if let Some(code) = code {
            vec![code]
        } else if several && let Some(wish) = self.named_letter(word, cx) {
            // The font may have the letter under another name.
            match wish.code.and_then(char::from_u32).and_then(|c| doc.letter(c)) {
                Some(name) => items.push(Item::Has(Arc::clone(name))),
                None if *lacks < MAX_WISHES => {
                    *lacks += 1;
                    items.push(Item::Lacks(wish));
                }
                None => {}
            }
            return;
        } else {
            word.chars().map(u32::from).collect()
        };
        for c in codes.into_iter().filter_map(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace()) {
            if let Some(name) = doc.letter(c) {
                items.push(Item::Has(Arc::clone(name)));
            } else if *lacks < MAX_WISHES
                && let Some(wish) = self.known.wish(cx, u32::from(c)).filter(|w| w.known)
            {
                *lacks += 1;
                items.push(Item::Lacks(wish));
            }
        }
    }

    /// The letter called `word`, when that is a name.
    fn named_letter(&mut self, word: &str, cx: &mut PlaceCx<'_>) -> Option<Rc<Wish>> {
        let data = cx.old_window().session.glyph_data().ok()?;
        let named = is_name(&data, word);
        self.known.wish_named(cx, word).filter(|w| w.known || named)
    }
}

/// Where the glyphs can come from.
fn tabs(words: &AddWords) -> [Segment<'_, Source>; 4] {
    [
        Segment::words(Source::Type, words.source.as_str()),
        Segment::words(Source::Languages, words.languages.as_str()),
        Segment::words(Source::Sets, words.sets.as_str()),
        Segment::words(Source::Font, words.from_font.as_str()),
    ]
}

/// Says how many glyphs are built from components and how many come in empty.
fn counts(ui: &mut Ui, built: &str, empty: &str) {
    let line = ui.allocate_space(vec2(ui.available_width(), size::line(18.0))).1;
    let look = Look::of(ui);
    let way = Way::of(line);
    let anchor = way.anchor(Align2::LEFT_CENTER);
    let first = way.rect(say(ui, way.pos(line.left_center()), anchor, built, font(part::TEXT), look.quiet));
    let next = way.pos(pos2(first.right() + 2.0 * part::M, line.center().y));
    say(ui, next, anchor, empty, font(part::TEXT), look.quiet);
}

/// The list of languages or sets, each with what the font lacks of it. Gives the one pressed, and whether it is to be checked.
fn list(ui: &mut Ui, from: Source, lists: &Lists, picked: &[String], words: &AddWords, titles: &ReadyWords) -> Option<(String, bool)> {
    let mut pressed = None;
    let t = Tongue::of(ui);
    let high = ROWS * part::row();
    dialog::paper(ui, 1, |ui| {
        ui.set_min_height(high);
        panel::long_list(ui, ("add", from as u8), high, lists.rows.len(), |ui, nth| {
            let Some((key, name, all, lack)) = lists.row(from, nth, &t) else { return };
            let on = picked.iter().any(|one| one == key);
            let quiet = if lack == 0 { t.count(all) } else { fill(words.lacks.as_str(), "count", &t.count(lack)) };
            let (response, turn) = Row::new(("add", key), &name).plain().check(Some(on)).quiet(&quiet).show(ui);
            if from == Source::Sets
                && response.hovered()
                && let Some(set) = lists.rows.get(nth).and_then(|at| lists.ready.get(*at))
            {
                response.on_hover_text(set.about(titles, &t));
            }
            if matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open | RowTurn::Check(_))) {
                pressed = Some((key.to_string(), !on));
            }
        });
    });
    pressed
}

/// The glyphs the font lacks: those that are built from components in the color of the ink, the others pale, and those left
/// out paler still. Gives the one pressed, and whether it is to be left out. `nothing` stands there when there are none.
fn preview(ui: &mut Ui, lacks: &Plan, without: &HashSet<Arc<str>>, nothing: &str) -> Option<(Arc<str>, bool)> {
    let look = Look::of(ui);
    let mut pressed = None;
    cells(ui, lacks.wishes.len(), nothing, |ui, rect, nth| {
        let Some(wish) = lacks.wishes.get(nth) else { return };
        let out = is_out(without, &wish.name);
        let response = press_on(ui, rect, ui.scope_id().with(("lacks", &wish.name)), &wish.name, true, !out);
        if response.hovered() {
            ui.painter().rect_filled(rect, look.radius_chip, look.hover);
        }
        let ink = if lacks.built.contains(&wish.name) { look.ink } else { look.pale };
        let ink = if out { ink.gamma_multiply(part::OFF) } else { ink };
        let sign = wish.sign();
        if sign.is_empty() {
            // A form or an alternate has no character to show.
            name_in(ui, rect, &wish.name, ink);
        } else {
            say(ui, rect.center(), Align2::CENTER_CENTER, &sign, font(SIGN), ink);
        }
        if response.on_hover_text(&*wish.name).clicked() {
            pressed = Some((Arc::clone(&wish.name), !out));
        }
    });
    pressed
}

/// The paper with `count` glyphs in cells, each drawn by `cell` where it stands, by its place. `nothing` stands there when
/// there are none.
fn cells(ui: &mut Ui, count: usize, nothing: &str, mut cell: impl FnMut(&mut Ui, Rect, usize)) {
    dialog::paper(ui, part::M as i8, |ui| {
        let wide = ui.available_width();
        let columns = ((wide / CELL.x).floor() as usize).max(1);
        let lines = count.div_ceil(columns);
        let high = lines.clamp(LINES.0, LINES.1) as f32 * CELL.y;
        if lines == 0 {
            let room = ui.allocate_space(vec2(wide, high)).1;
            say(ui, room.center(), Align2::CENTER_CENTER, nothing, font(part::TEXT), Look::of(ui).quiet);
            return;
        }
        ui.set_min_height(high);
        kit::bare_scroll(ui);
        let scroll = ScrollArea::vertical().id_salt(kit::scroll_id(ui, "add.preview")).max_height(high).auto_shrink([false, true]);
        scroll.show_rows(ui, CELL.y, lines, |ui, seen| {
            for line in seen {
                let row = ui.allocate_space(vec2(ui.available_width(), CELL.y)).1;
                for (at, nth) in (line * columns..count).take(columns).enumerate() {
                    let rect = Rect::from_min_size(pos2(row.left() + at as f32 * CELL.x, row.top()), CELL);
                    cell(ui, Way::of(row).rect(rect), nth);
                }
            }
        });
    });
}

/// Writes the name of a glyph that has nothing to show in the middle of its cell.
fn name_in(ui: &Ui, rect: Rect, name: &str, ink: Color32) {
    let name = kit::text::lay_in(ui.painter(), name, font(size::CAPTION), ink, CELL.x - part::XS);
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(rect.center(), name.size()).min, name, ink);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_model::glyphdata::GlyphData;

    use super::{is_name, range_of, span_of};

    #[test]
    fn a_range_of_codes_is_read() {
        assert_eq!(range_of("U+1E00-1EFF"), Some(0x1E00..=0x1EFF));
        assert_eq!(range_of("00C0-00FF"), Some(0xC0..=0xFF));
        assert_eq!(range_of("a-cy"), None);
    }

    #[test]
    fn a_range_of_letters_or_figures_is_all_between_its_ends_of_their_kind() {
        let read = |word: &str| span_of(word).map(|codes| codes.into_iter().filter_map(char::from_u32).collect::<String>());
        for (word, letters) in [
            ("A-Z", Some("ABCDEFGHIJKLMNOPQRSTUVWXYZ")),
            ("a–e", Some("abcde")),
            ("0-9", Some("0123456789")),
            ("A-Ca-c", Some("ABCabc")),
            ("Α-Δ", Some("ΑΒΓΔ")),
            ("А-Г", Some("АБВГ")),
            ("٠-٣", Some("٠١٢٣")),
            ("א-ד", Some("אבגד")),
            ("n-n", Some("n")),
            ("Z-A", None),
            ("A-z", None),
            ("a-9", None),
            ("--a", None),
            ("a-cy", None),
            ("A-", None),
            ("", None),
        ] {
            assert_eq!(read(word).as_deref(), letters, "{word}");
        }
    }

    #[test]
    fn a_form_and_a_ligature_are_names_though_the_glyph_data_lacks_them() {
        let data = GlyphData::new().unwrap();
        for (word, name) in [("a.ss01", true), ("waw-ar.fina", true), ("f_f_t", true), ("Hamburg", false), ("end.", false), ("3.5", false)] {
            assert_eq!(is_name(&data, word), name, "{word}");
        }
    }
}
