//! Adding letters: a page over the grid. One names a set or a language or types the letters, sees what the font lacks of
//! them, and adds them in one step, or makes a set of one's own of them. What has its parts in the font, or gets them in
//! the same step, is built from them; the rest comes in empty.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::joined_letters::POSITIONAL_SUFFIXES;
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{GlyphData, MAX_NAME_BYTES, validate};

use super::data::{Cover, Item, MAX_WISHES, Plan, SetCover, Wish};
use super::{Glyphs, GlyphsWords, add_label, fill};
use crate::places::PlaceCx;
use crate::places::kit::{self, press_on, say};
use crate::places::shared::language_list::{Finder, Listing, Row};
use crate::places::shared::languages::MAX_FOLLOWED;
use crate::places::shared::ready_sets::{self, Pick, ReadySet, ReadyWords, SET_ROW, SetRow, seen_rows, title};
use crate::places::tokens::{Look, bold, font, gap, size};

/// The width of the list of sets and languages, a row of it, and the foot with the buttons.
const LIST: f32 = 280.0;
const ROW: f32 = 32.0;
const FOOT: f32 = 56.0;
/// A letter on the page.
const CELL: Vec2 = vec2(64.0, 68.0);
const SIGN: f32 = 30.0;
/// Most code points one range of them is read for.
const MAX_RANGE: usize = 4_096;
/// Most letters the page names that are there.
const NAMED: usize = 12;

/// What the letters shown were looked up for.
struct Asked {
    font: Arc<Font>,
    text: String,
    picked: Option<Pick>,
    /// The state of what is known beside the font.
    epoch: u64,
}

/// The state of the page.
#[derive(Default)]
pub struct Adding {
    text: String,
    /// The field has the keyboard.
    begun: bool,
    /// The set or the language one chose.
    picked: Option<Pick>,
    /// The sets behind "More sets" show.
    pub sets_open: bool,
    /// The rows of the languages.
    rows: Finder,
    asked: Option<Asked>,
    /// The letters the font lacks, and every letter asked for by its name.
    lacks: Rc<Plan>,
    names: Vec<Arc<str>>,
    /// The letters one pressed to leave them out.
    without: HashSet<Arc<str>>,
    /// The letters that are added; `None` when what is left out changed.
    wanted: Option<Rc<Plan>>,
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

/// Whether `text` can only be letters: single characters, ranges, a code, or anything beyond ASCII.
fn is_letters(text: &str) -> bool {
    let single = !text.is_empty() && text.split_whitespace().all(|w| w.chars().count() == 1 || span_of(w).is_some());
    single || !text.is_ascii() || text.starts_with("U+") || text.starts_with("u+") || range_of(text).is_some()
}

/// Whether the letter `name` is left out: it, or the letter it is a joined form of.
fn is_out(without: &HashSet<Arc<str>>, name: &str) -> bool {
    let base = || name.rsplit_once('.').filter(|(_, form)| POSITIONAL_SUFFIXES.contains(form)).map(|(base, _)| base);
    without.contains(name) || base().is_some_and(|base| without.contains(base))
}

impl Adding {
    /// The languages `text` names, those beside letters that may be a name too; the whole list while nothing is typed.
    fn named(&mut self, list: &Arc<Listing>) -> Arc<Vec<Row>> {
        let text = self.text.trim();
        if is_letters(text) && !list.names(text) {
            return Arc::default();
        }
        let held = match &self.picked {
            Some(Pick::Language(key)) => Some(key.as_str()),
            _ => None,
        };
        self.rows.rows(list, text, held, None)
    }

    fn wanted(&mut self) -> Rc<Plan> {
        let (lacks, without) = (&self.lacks, &self.without);
        let make = || Rc::new(Plan::of(lacks.wishes.iter().filter(|w| !is_out(without, &w.name)).cloned()));
        Rc::clone(self.wanted.get_or_insert_with(make))
    }
}

impl Glyphs {
    pub(super) fn add_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let Some(mut adding) = self.adding.take() else { return };
        let look = Look::of(ui);
        let whole = ui.max_rect();
        if adding.asked.is_none() {
            cx.languages.renew();
        }
        let listing = cx.language_list();
        let every = self.known.languages(cx);
        let list = Rect::from_min_max(whole.min, pos2((whole.left() + LIST).min(whole.center().x), whole.bottom()));
        let page = Rect::from_min_max(pos2(list.right(), whole.top()), whole.max);
        let foot = Rect::from_min_max(pos2(page.left(), page.bottom() - FOOT), page.max);
        let letters = Rect::from_min_max(page.min, pos2(page.right(), foot.top()));

        // The field takes Enter for itself, so it is read before.
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let field = Rect::from_min_size(list.min + Vec2::splat(gap::M), vec2(list.width() - 2.0 * gap::M, 30.0));
        let typed = kit::find(ui, field, cx.slot.with("add letters"), words.add_field.as_str(), &mut adding.text, !adding.begun);
        adding.begun |= typed.has_focus;
        if typed.entered.is_some() {
            adding.picked = None;
        }
        let languages = adding.named(&listing);
        let ready = self.known.ready_sets();
        let have = Rc::clone(&self.known.sets_have);
        let held = |id: &str| matches!(&adding.picked, Some(Pick::Set(set)) if set == id);
        let usual = |at: usize, set: &ReadySet| held(&set.id) || have.get(at).is_some_and(|s| s.usual);
        let text = adding.text.trim();
        let sets = if is_letters(text) { Vec::new() } else { ready_sets::rows(&ready, text, adding.sets_open, listing.scripts(), usual) };
        let lists = Lists { ready: &ready, have: &have, every: &every, sets: &sets, languages: &languages };
        if let Some(pick) = pick_list(ui, list.with_min_y(field.bottom() + gap::S), &mut adding, &lists) {
            if let Pick::Language(key) = &pick {
                cx.languages.used(key);
            }
            adding.picked = Some(pick);
        }
        ui.painter().vline(list.right() - 0.5, list.y_range(), look.rule());

        let typed_letters = (languages.is_empty() && sets.is_empty()) || is_letters(adding.text.trim());
        self.look_up(&mut adding, &every, typed_letters, cx);
        kit::part(ui, letters, "lacking", egui::Layout::top_down(egui::Align::Min), |ui| lacking(ui, &mut adding, words));

        let wanted = adding.wanted();
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, look.rule());
        let (mut close, mut add, mut set) = (false, enter && typed.has_focus, false);
        let make = if adding.names.is_empty() { words.new_set.as_str() } else { words.make_set.as_str() };
        let inside = foot.shrink2(vec2(gap::L, 0.0));
        kit::part(ui, inside, "foot", egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let label = add_label(words, wanted.built.len(), wanted.empty());
            add |= kit::button(ui, &label, false, !wanted.wishes.is_empty()).clicked();
            close = kit::button(ui, words.close.as_str(), false, true).clicked();
            set = kit::button(ui, make, false, true).clicked();
            if let Some(Pick::Language(key)) = &adding.picked {
                let on = self.known.followed().contains(key);
                let words = if on { words.unfollow.as_str() } else { words.follow.as_str() };
                if kit::button(ui, words, false, true).clicked() {
                    self.set_followed(key, !on, cx);
                }
            }
        });
        if set {
            let name = match &adding.picked {
                Some(Pick::Set(id)) => have.iter().find(|s| s.id == *id).map(|s| s.name.as_str()),
                Some(Pick::Language(key)) => every.iter().find(|c| c.key == *key).map(|c| c.name.as_str()),
                _ => None,
            };
            let names: Vec<Arc<str>> = adding.names.iter().filter(|n| !is_out(&adding.without, n)).cloned().collect();
            Self::make_set_of(&names, name, make, cx);
            close = true;
        } else if add && !wanted.wishes.is_empty() {
            match &adding.picked {
                Some(Pick::Language(key)) => self.set_followed(key, true, cx),
                // The set stays in view with what is to be drawn of it.
                Some(Pick::Set(id)) => self.show_set(super::data::Set::Ready(id.clone()), ui),
                _ => {}
            }
            Self::add_wishes(&wanted, "made", cx);
            close = true;
        }
        if close {
            ui.ctx().request_repaint();
        } else {
            self.adding = Some(adding);
        }
    }

    /// Follows a language in the left pane, or no longer. The languages shown there become the person's choice.
    pub(super) fn set_followed(&self, key: &str, on: bool, cx: &mut PlaceCx<'_>) {
        let mut list = self.known.followed().to_vec();
        list.retain(|l| l != key);
        if on && list.len() < MAX_FOLLOWED {
            list.push(key.to_string());
        }
        cx.languages.choose(list);
    }

    /// Finds the letters asked for that the font lacks, once per change of what is asked or of the font.
    fn look_up(&mut self, adding: &mut Adding, every: &[Cover], letters: bool, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let text = if letters { adding.text.trim().to_string() } else { String::new() };
        let epoch = self.known.epoch;
        let same = |a: &Asked| Arc::ptr_eq(&a.font, &font) && a.text == text && a.picked == adding.picked && a.epoch == epoch;
        if adding.asked.as_ref().is_some_and(same) {
            return;
        }
        let mut second = HashSet::new();
        let items = match &adding.picked {
            Some(Pick::Set(id)) => self.known.letters_of_set(cx, id),
            Some(Pick::Language(key)) => {
                let all = every.iter().find(|c| c.key == *key).map(|c| c.all.as_slice()).unwrap_or_default();
                self.known.letters_of_language(cx, all)
            }
            _ => {
                let mut items = Vec::new();
                let mut lacks = 0;
                for word in text.split_whitespace() {
                    self.look_up_word(word, &mut items, &mut second, &mut lacks, cx);
                }
                items
            }
        };
        let mut seen = HashSet::new();
        let items: Vec<Item> = items.into_iter().filter(|i| seen.insert(Arc::clone(i.name()))).collect();
        adding.names = items.iter().map(|i| Arc::clone(i.name())).collect();
        let mut lacks: Vec<Rc<Wish>> = Vec::new();
        for item in items {
            if let Item::Lacks(wish) = item
                && font.glyph(&wish.name).is_none()
            {
                lacks.push(wish);
            }
        }
        // A ready-made set names the joined forms it has.
        if !matches!(adding.picked, Some(Pick::Set(_))) {
            lacks = self.known.with_forms(cx, lacks);
            adding.names.extend(lacks.iter().map(|w| Arc::clone(&w.name)).filter(|n| seen.insert(Arc::clone(n))));
        }
        adding.lacks = Rc::new(Plan::of(lacks));
        adding.without = second;
        adding.wanted = None;
        adding.asked = Some(Asked { font, text, picked: adding.picked.clone(), epoch });
    }

    /// A range of codes or letters, a name, or letters. At most [`MAX_WISHES`] the font lacks are looked up. Those in
    /// `second` are left out until one presses them: another letter stands before them.
    fn look_up_word(&mut self, word: &str, items: &mut Vec<Item>, second: &mut HashSet<Arc<str>>, lacks: &mut usize, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let several = word.chars().count() > 1;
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

/// What the list of sets and languages is made of.
struct Lists<'a> {
    ready: &'a [ReadySet],
    /// What the font has of each of `ready`, and of every language.
    have: &'a [SetCover],
    every: &'a [Cover],
    sets: &'a [SetRow],
    languages: &'a [Row],
}

/// The row of a ready-made set: its name, the line about it, and at the `end` what the font lacks of it. Returns whether it
/// was pressed.
fn set_row(ui: &mut Ui, set: &ReadySet, end: &str, on: bool, words: &ReadyWords) -> bool {
    let look = Look::of(ui);
    let room = ui.allocate_space(vec2(ui.available_width(), size::row(SET_ROW))).1;
    if !ui.is_rect_visible(room) {
        return false;
    }
    let rect = room.shrink2(vec2(gap::S, 0.0));
    let about = set.about(words);
    let response = press_on(ui, rect, ui.scope_id().with(("set", &set.id)), &set.name, true, on).on_hover_text(about.as_str());
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
    }
    ready_sets::write(ui, rect, rect.left() + gap::S, (set.name.as_str(), end), &about, if on { look.hold } else { look.text });
    response.clicked()
}

/// The list of sets and languages, each with what the font lacks of it. Returns the one pressed.
fn pick_list(ui: &mut Ui, rect: Rect, adding: &mut Adding, lists: &Lists<'_>) -> Option<Pick> {
    let words = Env::of(ui).words::<GlyphsWords>();
    let titles = Env::of(ui).words::<ReadyWords>();
    let held = adding.picked.clone();
    let end = |all: usize, lack: usize| if lack == 0 { all.to_string() } else { fill(words.lack_count.as_str(), "count", &lack.to_string()) };
    let mut pressed = None;
    kit::part(ui, rect, "sets and languages", egui::Layout::top_down(egui::Align::Min), |ui| {
        kit::bare_scroll(ui);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Each list has a title while it has rows.
            if !lists.sets.is_empty() {
                title(ui, titles.sets.as_str());
            }
            for row in lists.sets {
                match row {
                    SetRow::Set(at) => {
                        let (Some(set), Some(have)) = (lists.ready.get(*at), lists.have.get(*at)) else { continue };
                        let pick = Pick::Set(set.id.clone());
                        let on = held.as_ref() == Some(&pick);
                        if set_row(ui, set, &end(have.all, have.all.saturating_sub(have.has)), on, &titles) {
                            pressed = Some(pick);
                        }
                    }
                    SetRow::More(count) => crate::places::inset(ui, gap::S, |ui| ready_sets::more(ui, &mut adding.sets_open, *count)),
                    SetRow::Script(at) => title(ui, lists.ready.get(*at).map_or("", |s| s.script_name.as_str())),
                }
            }
            if !lists.languages.is_empty() {
                title(ui, titles.languages.as_str());
            }
            seen_rows(ui, size::row(ROW), lists.languages.len(), |ui, at| match lists.languages.get(at) {
                Some(Row::Language(at)) => {
                    let Some(cover) = lists.every.get(*at) else { return };
                    let pick = Pick::Language(cover.key.clone());
                    let (end, on) = (end(cover.all.len(), cover.lack.len()), held.as_ref() == Some(&pick));
                    let row = ui.push_id(&pick, |ui| crate::places::inset(ui, gap::S, |ui| kit::row(ui, None, &cover.name, &end, on)));
                    if row.inner.clicked() {
                        pressed = Some(pick);
                    }
                }
                Some(Row::More(count)) => crate::places::inset(ui, gap::S, |ui| adding.rows.more(ui, *count)),
                Some(Row::LeftOut(_)) | None => {}
            });
        });
    });
    pressed
}

/// What the page says when nothing of what was asked for is missing: which letters that were, where they were typed.
fn nothing_lacks(adding: &Adding, words: &GlyphsWords) -> String {
    if adding.names.is_empty() {
        return words.add_hint.as_str().to_string();
    }
    if adding.picked.is_some() {
        return words.all_there.as_str().to_string();
    }
    let mut some = adding.names.iter().take(NAMED).map(|n| n.to_string()).collect::<Vec<String>>().join(", ");
    if adding.names.len() > NAMED {
        some.push('…');
    }
    fill(words.has_letters.as_str(), "letters", &some)
}

/// The letters the font lacks, those that can be made first. A press leaves one out.
fn lacking(ui: &mut Ui, adding: &mut Adding, words: &GlyphsWords) {
    let look = Look::of(ui);
    let lacks = Rc::clone(&adding.lacks);
    if lacks.wishes.is_empty() {
        let text = nothing_lacks(adding, words);
        let room = ui.max_rect();
        let galley = ui.painter().layout(text, font(size::TEXT), look.quiet, (room.width() - 2.0 * gap::XL).max(0.0));
        ui.painter().galley(room.center() - galley.size() / 2.0, galley, look.quiet);
        return;
    }
    kit::bare_scroll(ui);
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let left = ui.max_rect().left() + gap::XL;
        let columns = ((ui.available_width() - 2.0 * gap::XL) / CELL.x).floor().max(1.0) as usize;
        let group = |w: &Wish| if !lacks.built.contains(&w.name) { 2 } else { usize::from(!w.by_rule) };
        for (at, title) in [words.by_rule.as_str(), words.from_parts.as_str(), words.to_draw.as_str()].into_iter().enumerate() {
            let in_group = |w: &&Rc<Wish>| group(w) == at;
            let some: Vec<&Rc<Wish>> = lacks.wishes.iter().filter(in_group).collect();
            if some.is_empty() {
                continue;
            }
            let head = ui.allocate_space(vec2(ui.available_width(), 44.0)).1;
            let title = say(ui, pos2(left, head.center().y + gap::XS), Align2::LEFT_CENTER, title, bold(size::TEXT), look.text);
            let count = some.len().to_string();
            say(ui, pos2(title.right() + gap::S, title.center().y), Align2::LEFT_CENTER, &count, font(size::SMALL), look.quiet);
            for line in some.chunks(columns) {
                let row = ui.allocate_space(vec2(ui.available_width(), CELL.y)).1;
                if !ui.is_rect_visible(row) {
                    continue;
                }
                for (i, wish) in line.iter().enumerate() {
                    let rect = Rect::from_min_size(pos2(left + i as f32 * CELL.x, row.top()), CELL).shrink(1.0);
                    let on = !is_out(&adding.without, &wish.name);
                    let response = press_on(ui, rect, ui.scope_id().with(("lacks", &wish.name)), &wish.name, true, on);
                    if response.hovered() {
                        ui.painter().rect_filled(rect, look.radius_chip, look.band);
                    }
                    let ink = if on { look.ink } else { look.pale };
                    say(ui, pos2(rect.center().x, rect.top() + 24.0), Align2::CENTER_CENTER, &wish.sign(), font(SIGN), ink);
                    let name = kit::text::lay_in(ui.painter(), &wish.name, font(size::CAPTION), look.quiet, rect.width() - gap::XS);
                    let at = Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, rect.bottom() - 11.0), name.size()).min;
                    ui.painter().galley(at, name, if on { look.quiet } else { look.pale });
                    if response.clicked() {
                        adding.wanted = None;
                        if !adding.without.remove(&wish.name) {
                            adding.without.insert(Arc::clone(&wish.name));
                        }
                    }
                }
            }
        }
        ui.add_space(gap::XL);
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_model::glyphdata::GlyphData;

    use super::{is_letters, is_name, range_of, span_of};

    #[test]
    fn what_is_typed_is_a_range_letters_or_the_name_of_a_language() {
        assert_eq!(range_of("U+1E00-1EFF"), Some(0x1E00..=0x1EFF));
        assert_eq!(range_of("00C0-00FF"), Some(0xC0..=0xFF));
        assert_eq!(range_of("a-cy"), None);
        let letters = ["é", "ÄÖ", "U+00C4", "00C0-00FF", "x", "n a"].map(is_letters);
        assert_eq!((letters, is_letters("thai"), is_letters("")), ([true; 6], false, false));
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
            assert!(letters.is_none() || is_letters(word), "{word}");
        }
        assert!(is_letters("A-Z 0-9") && !is_letters("a-cy"));
    }

    #[test]
    fn a_form_and_a_ligature_are_names_though_the_glyph_data_lacks_them() {
        let data = GlyphData::new().unwrap();
        for (word, name) in [("a.ss01", true), ("waw-ar.fina", true), ("f_f_t", true), ("Hamburg", false), ("end.", false), ("3.5", false)] {
            assert_eq!(is_name(&data, word), name, "{word}");
        }
    }
}
