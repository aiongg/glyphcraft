//! Adding letters: a page over the grid. One names a language or types the letters, sees what the font lacks of them, and
//! adds them. What can be put together from parts comes out finished, the rest empty.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_model::Font;

use super::data::{Cover, MAX_WISHES, Wish};
use super::{Glyphs, GlyphsWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::{self, press_on, say};
use crate::places::shared::language_list::{Finder, Listing, Row};
use crate::places::shared::languages::MAX_FOLLOWED;
use crate::places::tokens::{Look, bold, font, gap, size};

/// The width of the list of languages, a row of it, and the foot with the buttons.
const LIST: f32 = 280.0;
const ROW: f32 = 32.0;
const FOOT: f32 = 56.0;
/// A letter on the page.
const CELL: Vec2 = vec2(64.0, 68.0);
const SIGN: f32 = 30.0;
/// Most code points one range of them is read for.
const MAX_RANGE: usize = 4_096;

/// What the letters shown were looked up for.
struct Asked {
    font: Arc<Font>,
    text: String,
    language: Option<String>,
}

/// The state of the page.
#[derive(Default)]
pub struct Adding {
    text: String,
    /// The field has the keyboard.
    begun: bool,
    /// The language one chose, by its key.
    language: Option<String>,
    /// The rows of the languages.
    rows: Finder,
    asked: Option<Asked>,
    /// The letters the font lacks, and how many of those asked for it has.
    lacks: Rc<Vec<Rc<Wish>>>,
    has: usize,
    /// The letters one pressed to leave them out.
    without: HashSet<Arc<str>>,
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

/// Whether `text` can only be letters: one character, a code, or anything beyond ASCII.
fn is_letters(text: &str) -> bool {
    text.chars().count() == 1 || !text.is_ascii() || text.starts_with("U+") || text.starts_with("u+") || range_of(text).is_some()
}

impl Adding {
    /// The languages `text` names, those beside letters that may be a name too; the whole list while nothing is typed.
    fn named(&mut self, list: &Arc<Listing>) -> Arc<Vec<Row>> {
        let text = self.text.trim();
        if is_letters(text) && !list.names(text) {
            return Arc::default();
        }
        self.rows.rows(list, text, self.language.as_deref(), None)
    }

    fn wanted(&self) -> impl Iterator<Item = &Rc<Wish>> {
        self.lacks.iter().filter(|w| !self.without.contains(&w.name))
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
            adding.language = None;
        }
        let named = adding.named(&listing);
        if let Some(key) = language_list(ui, list.with_min_y(field.bottom() + gap::S), &mut adding, &every, &named) {
            cx.languages.used(&key);
            adding.language = Some(key);
        }
        ui.painter().vline(list.right() - 0.5, list.y_range(), look.rule());

        let typed_letters = named.is_empty() || is_letters(adding.text.trim());
        self.look_up(&mut adding, &every, typed_letters, cx);
        kit::part(ui, letters, "lacking", egui::Layout::top_down(egui::Align::Min), |ui| lacking(ui, &mut adding, words));

        let wanted: Vec<Arc<str>> = adding.wanted().map(|w| Arc::clone(&w.name)).collect();
        let made = adding.wanted().filter(|w| w.made).count();
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, look.rule());
        let (mut close, mut add) = (false, enter && typed.has_focus);
        let inside = foot.shrink2(vec2(gap::L, 0.0));
        kit::part(ui, inside, "foot", egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let count = fill(words.add_count.as_str(), "count", &wanted.len().to_string());
            add |= kit::button(ui, &count, false, !wanted.is_empty()).clicked();
            close = kit::button(ui, words.close.as_str(), false, true).clicked();
            if let Some(key) = adding.language.clone() {
                let on = self.known.followed().contains(&key);
                let words = if on { words.unfollow.as_str() } else { words.follow.as_str() };
                if kit::button(ui, words, false, true).clicked() {
                    self.set_followed(&key, !on, cx);
                }
            }
            if !wanted.is_empty() {
                let text = fill(words.add_split.as_str(), "made", &made.to_string());
                let text = fill(&text, "drawn", &wanted.len().saturating_sub(made).to_string());
                let at = pos2(ui.max_rect().left(), ui.max_rect().center().y);
                kit::lay_line(ui, at, &text, font(size::TEXT), look.quiet, ui.available_width());
            }
        });
        if add && !wanted.is_empty() {
            if let Some(key) = &adding.language {
                self.set_followed(key, true, cx);
            }
            self.add_names(&wanted, "made", cx);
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
        let same = |a: &Asked| Arc::ptr_eq(&a.font, &font) && a.text == text && a.language == adding.language;
        if adding.asked.as_ref().is_some_and(same) {
            return;
        }
        let mut found = Vec::new();
        adding.has = 0;
        if let Some(cover) = every.iter().find(|c| Some(&c.key) == adding.language.as_ref()) {
            adding.has = cover.all.len().saturating_sub(cover.lack.len());
            found.extend(cover.lack.iter().take(MAX_WISHES).filter_map(|c| self.known.wish(cx, *c)));
        } else {
            for word in text.split_whitespace() {
                if found.len() >= MAX_WISHES {
                    break;
                }
                adding.has += self.look_up_word(word, &mut found, cx);
            }
        }
        let mut seen = HashSet::new();
        found.retain(|w: &Rc<Wish>| font.glyph(&w.name).is_none() && seen.insert(Arc::clone(&w.name)));
        found.truncate(MAX_WISHES);
        adding.lacks = Rc::new(found);
        adding.without.clear();
        adding.asked = Some(Asked { font, text, language: adding.language.clone() });
    }

    /// A range of codes, a name, or letters. Returns how many of them the font has.
    fn look_up_word(&mut self, word: &str, found: &mut Vec<Rc<Wish>>, cx: &mut PlaceCx<'_>) -> usize {
        let doc = Rc::clone(&cx.view.doc);
        let several = word.chars().count() > 1;
        if several && doc.font.glyph(word).is_some() {
            return 1;
        }
        let code = word.strip_prefix("U+").or_else(|| word.strip_prefix("u+")).and_then(|h| u32::from_str_radix(h, 16).ok());
        let codes: Vec<u32> = if let Some(range) = range_of(word) {
            range.take(MAX_RANGE).collect()
        } else if let Some(code) = code {
            vec![code]
        } else if let Some(wish) = several.then(|| self.known.wish_named(cx, word)).flatten().filter(|w| w.known) {
            found.push(wish);
            return 0;
        } else {
            word.chars().map(u32::from).collect()
        };
        let mut has = 0;
        for c in codes.into_iter().filter_map(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace()) {
            if doc.letter(c).is_some() {
                has += 1;
            } else if found.len() < MAX_WISHES {
                found.extend(self.known.wish(cx, u32::from(c)).filter(|w| w.known));
            }
        }
        has
    }
}

/// The list of languages, each with what the font lacks of it. Returns the key of the one pressed.
fn language_list(ui: &mut Ui, rect: Rect, adding: &mut Adding, every: &[Cover], named: &[Row]) -> Option<String> {
    let words = Env::of(ui).words::<GlyphsWords>();
    let mut pressed = None;
    kit::part(ui, rect, "languages", egui::Layout::top_down(egui::Align::Min), |ui| {
        kit::bare_scroll(ui);
        ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, size::row(ROW), named.len(), |ui, range| {
            for row in named.get(range).unwrap_or_default() {
                let at = match row {
                    Row::Language(at) => at,
                    Row::More(count) => {
                        crate::places::inset(ui, gap::S, |ui| adding.rows.more(ui, *count));
                        continue;
                    }
                    Row::LeftOut(_) => continue,
                };
                let Some(cover) = every.get(*at) else { continue };
                let end = match cover.lack.len() {
                    0 => cover.all.len().to_string(),
                    lack => fill(words.lack_count.as_str(), "count", &lack.to_string()),
                };
                let on = adding.language.as_ref() == Some(&cover.key);
                let row = ui.push_id(&cover.key, |ui| crate::places::inset(ui, gap::S, |ui| kit::row(ui, None, &cover.name, &end, on)));
                if row.inner.clicked() {
                    pressed = Some(cover.key.clone());
                }
            }
        });
    });
    pressed
}

/// The letters the font lacks, those that can be made first. A press leaves one out.
fn lacking(ui: &mut Ui, adding: &mut Adding, words: &GlyphsWords) {
    let look = Look::of(ui);
    let lacks = Rc::clone(&adding.lacks);
    if lacks.is_empty() {
        let text = if adding.has > 0 { words.all_there.as_str() } else { words.add_hint.as_str() };
        let room = ui.max_rect();
        let galley = ui.painter().layout(text.to_string(), font(size::TEXT), look.quiet, (room.width() - 2.0 * gap::XL).max(0.0));
        ui.painter().galley(room.center() - galley.size() / 2.0, galley, look.quiet);
        return;
    }
    kit::bare_scroll(ui);
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let left = ui.max_rect().left() + gap::XL;
        let columns = ((ui.available_width() - 2.0 * gap::XL) / CELL.x).floor().max(1.0) as usize;
        for (title, made) in [(words.from_parts.as_str(), true), (words.to_draw.as_str(), false)] {
            let some: Vec<&Rc<Wish>> = lacks.iter().filter(|w| w.made == made).collect();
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
                    let on = !adding.without.contains(&wish.name);
                    let response = press_on(ui, rect, ui.scope_id().with(("lacks", &wish.name)), &wish.name, true, on);
                    if response.hovered() {
                        ui.painter().rect_filled(rect, look.radius_chip, look.band);
                    }
                    let ink = if on { look.ink } else { look.pale };
                    say(ui, pos2(rect.center().x, rect.top() + 24.0), Align2::CENTER_CENTER, &wish.sign(), font(SIGN), ink);
                    let name = kit::text::lay_in(ui.painter(), &wish.name, font(size::CAPTION), look.quiet, rect.width() - gap::XS);
                    let at = Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, rect.bottom() - 11.0), name.size()).min;
                    ui.painter().galley(at, name, if on { look.quiet } else { look.pale });
                    if response.clicked() && !adding.without.remove(&wish.name) {
                        adding.without.insert(Arc::clone(&wish.name));
                    }
                }
            }
        }
        ui.add_space(gap::XL);
    });
}

#[cfg(test)]
mod tests {
    use super::{is_letters, range_of};

    #[test]
    fn what_is_typed_is_a_range_letters_or_the_name_of_a_language() {
        assert_eq!(range_of("U+1E00-1EFF"), Some(0x1E00..=0x1EFF));
        assert_eq!(range_of("00C0-00FF"), Some(0xC0..=0xFF));
        assert_eq!(range_of("a-cy"), None);
        let letters = ["é", "ÄÖ", "U+00C4", "00C0-00FF", "x"].map(is_letters);
        assert_eq!((letters, is_letters("thai"), is_letters("")), ([true; 5], false, false));
    }
}
