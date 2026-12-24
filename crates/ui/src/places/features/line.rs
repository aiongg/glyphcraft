//! The line of text without the chosen feature and with it. The letters it changes have the accent.

use std::collections::{BTreeMap, HashSet};

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_textlayout::WidthCache;
use glyphcraft_textlayout::preview::Source;
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::strings::{self, Reach, Shown as Reached};

use super::draft::sample_of;
use super::language::{self, Language};
use super::words::RuleWords;
use super::{FeaturesPlace, FeaturesWords, SIDE, features, fill};
use crate::app::models::font_features::FeaturesModel;
use crate::places::PlaceCx;
use crate::places::kit::{lay_line, say};
use crate::places::proof::lacking::{self, Lacking};
use crate::places::proof::set::{self, Letter, Room, SetLine, Setting};
use crate::places::proof::{Page, ProofWords, effects, texts};
use crate::places::shared::doc::Doc;
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};
use crate::shell::font_info_tabs::EntryKind;

/// Letters many features change.
const USUAL: &str = "office flag fjord 1747";
/// The room of the words over a line, and the height of a line in ems of its size.
const CAPTION: f32 = 22.0;
const HEIGHT: f32 = 1.3;
/// Where the baseline of a line lies, in ems from its top.
const BASE: f32 = 0.92;

/// The lines as they were last set.
pub struct Shown {
    doc: (u64, u64),
    setting: Setting,
    text: String,
    tag: Option<String>,
    width: f32,
    size: f32,
    /// Without the feature; `None` while no feature is chosen.
    off: Option<SetLine>,
    on: SetLine,
    /// The characters the feature changes.
    changed: HashSet<usize>,
    /// The font with the rule that is being made, and the language of the rule at hand.
    tried: Option<Setting>,
    language: Option<Language>,
}

/// Whether two settings, where there are any, set a text alike.
fn alike(a: Option<&Setting>, b: Option<&Setting>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    }
}

/// `text` on one line `width` units wide, shaped for a language.
fn in_language(view: &View, setting: &Setting, (script, language): &Language, text: &str, width: f64, features: &[FeatureSetting]) -> SetLine {
    let Some(shaper) = setting.shaper() else { return SetLine::default() };
    let known = shaper.nominal(text.chars());
    let items: Vec<Reach> = text.chars().zip(known).map(|(c, glyph)| if glyph.is_some() { Reach::Glyph(c) } else { Reach::Missing(c) }).collect();
    // The widths of a weight between two drawings come a pass later: until then those of the preview font stand.
    let drawn = view.weight().is_some_and(|w| w.drawn.is_some());
    let advance = |glyph: u16| shaper.glyph_name(glyph).filter(|_| drawn).map(|name| view.get(name).width.round() as i32);
    let tag = |t: &str, none: &str| glyphcraft_textlayout::tag(if t.is_empty() { none } else { t });
    let language = tag(script, "DFLT").zip(tag(language, "dflt")).and_then(|(s, l)| glyphcraft_textlayout::opentype_language(s, l));
    let look = strings::Look { shaper: shaper.as_ref(), language: language.as_deref(), features, advance: &advance, units_per_em: view.em() };
    let line = strings::shape_string(&items, None, &look);
    let shift = if line.rtl { width - line.length } else { 0.0 };
    let letters = line.glyphs.into_iter().map(|g| Letter {
        source: match g.shown {
            Reached::Glyph(name) => Source::Glyph(name),
            Reached::Missing(c) => Source::Fallback(c),
        },
        item: g.item,
        x: g.x + shift,
        y: g.y,
        advance: g.advance,
    });
    SetLine { letters: letters.collect(), text: text.to_string() }
}

impl FeaturesPlace {
    /// The features of the font that examples are looked for.
    pub(super) fn tags(&self, model: &FeaturesModel) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for row in features(model) {
            if !row.disabled && !tags.contains(&row.name) {
                tags.push(row.name.clone());
            }
        }
        tags.extend(self.files.list.iter().map(|f| f.tag.clone()));
        tags
    }

    /// The text one typed, else one that shows most fonts' features.
    pub(super) fn usual(&mut self, cx: &PlaceCx<'_>) -> String {
        if !self.text.trim().is_empty() {
            return self.text.clone();
        }
        let drawn = self.words.drawn(cx);
        if USUAL.chars().all(|c| c == ' ' || drawn.letters.contains(&c)) {
            return USUAL.into();
        }
        texts::first(&cx.view.doc, Page::Sizes, &drawn).lines().next().unwrap_or_default().to_string()
    }

    /// The text of the line: with nothing typed it begins with letters the feature changes.
    fn line_text(&mut self, cx: &PlaceCx<'_>, tag: Option<&str>) -> String {
        let usual = self.usual(cx);
        if !self.text.trim().is_empty() {
            return usual;
        }
        // The rule at hand comes first, on letters of its own.
        let doc = &cx.view.doc;
        let own = match (&self.rules.draft, &self.rules.chosen) {
            (Some(draft), _) => draft.sample(doc),
            (None, Some(chosen)) => sample_of(doc, &chosen.rule),
            (None, None) => String::new(),
        };
        if !own.is_empty() {
            return if usual.split_whitespace().any(|word| word == own) { usual } else { format!("{own} {usual}") };
        }
        let code = |name: &std::sync::Arc<str>| effects::character(&cx.view.doc, name);
        let sample = tag.and_then(|t| self.effects.of(t)).filter(|s| !s.here);
        let letters: String = sample.map(|s| s.before.iter().filter_map(code).collect()).unwrap_or_default();
        if letters.is_empty() || usual.contains(&letters) { usual } else { format!("{letters} {usual}") }
    }

    /// Draws the lines at the top of the paper; returns where they end.
    pub(super) fn line(&mut self, ui: &mut Ui, model: &FeaturesModel, cx: &mut PlaceCx<'_>) -> f32 {
        let words = Env::of(ui).words::<FeaturesWords>();
        let look = Look::of(ui);
        let paper = ui.max_rect();
        let weight = cx.focus.weight;
        let setting = self.shapers.of(cx, weight);
        if let Some(wake) = setting.wake {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wake.clamp(0.01, 5.0)));
        }
        let entry = model.entry.as_ref().filter(|e| e.key.kind == EntryKind::Feature && self.files.chosen.is_none());
        let tag = self.files.chosen.clone().or_else(|| entry.map(|e| e.key.name.clone()));
        let disabled = entry.is_some_and(|e| features(model).get(e.key.index).is_some_and(|row| row.disabled));
        let width = (paper.width() - 2.0 * SIDE).max(40.0);
        let text = self.line_text(cx, tag.as_deref());
        let tried = self.rules.tried(&setting);
        let making = self.rules.draft.is_some();
        let language = self.rules.language();
        self.set_lines(cx, setting, tried, language, text, tag.clone(), width);
        let Some(shown) = &self.shown else { return paper.top() };

        let name = tag.as_deref().map(|t| title_of(model, &cx.view.doc, t)).unwrap_or_default();
        let count = shown.changed.len();
        // A rule that is made is tried in a feature that is switched on.
        let disabled = disabled && !making;
        let with = match (&shown.off, count) {
            _ if tag.is_none() => words.plain.as_str().to_string(),
            _ if disabled => fill(words.off.as_str(), "feature", &name),
            (None, _) => fill(words.with.as_str(), "feature", &name),
            (Some(_), 0) => fill(words.nothing.as_str(), "feature", &name),
            (Some(_), 1) => fill(words.change.as_str(), "feature", &name),
            (Some(_), _) => fill(&fill(words.changes.as_str(), "feature", &name), "count", &count.to_string()),
        };
        let with = match &shown.language {
            Some(language) => {
                let rule_words = Env::of(ui).words::<RuleWords>();
                let name = language::name(&rule_words, language, &self.rules.languages.list);
                fill(&fill(rule_words.in_language.as_str(), "line", &with), "language", &name)
            }
            None => with,
        };
        let mut y = paper.top() + gap::M;
        let drawing = Drawing { shown, view: cx.view.clone(), ink: cx.ink, left: paper.left() + SIDE };
        if let Some(off) = &shown.off
            && !disabled
        {
            let caption = fill(words.without.as_str(), "feature", &name);
            y = drawing.show(ui, off, &caption, y);
        }
        y = drawing.show(ui, &shown.on, &with, y);
        let note = if shown.setting.error.is_some() {
            Some((words.broken.as_str(), look.warn))
        } else if shown.setting.shaper().is_none() {
            Some((words.reading.as_str(), look.quiet))
        } else {
            None
        };
        if let Some((note, colour)) = note {
            lay_line(ui, pos2(paper.left() + SIDE, y + CAPTION / 2.0), note, font(size::SMALL), colour, width);
            y += CAPTION;
        }
        y + gap::S
    }

    #[allow(clippy::too_many_arguments)]
    fn set_lines(
        &mut self,
        cx: &PlaceCx<'_>,
        setting: Setting,
        tried: Option<Setting>,
        language: Option<Language>,
        text: String,
        tag: Option<String>,
        width: f32,
    ) {
        let doc = (cx.view.doc.id, cx.view.doc.revision);
        let same = |s: &Shown| {
            let one = s.doc == doc && s.setting.same(&setting) && s.text == text && s.tag == tag && s.width == width && s.size == self.size;
            one && s.language == language && alike(s.tried.as_ref(), tried.as_ref())
        };
        if self.shown.as_ref().is_some_and(same) {
            // The error is not part of how the text stands.
            if let Some(shown) = &mut self.shown {
                shown.setting = setting;
            }
            return;
        }
        let room = Room { width: f64::from(width) * cx.view.em() / f64::from(self.size.max(1.0)), wraps: false };
        let set = |setting: &Setting, features: &[FeatureSetting]| {
            if let Some(language) = language.as_ref().filter(|_| setting.shaper().is_some()) {
                return in_language(&cx.view, setting, language, &text, room.width, features);
            }
            let cache = WidthCache::new();
            set::set(&cx.view, setting, &cache, &text, room, features).into_iter().next().unwrap_or_default()
        };
        let switched = tag.as_deref().and_then(glyphcraft_textlayout::tag).filter(|_| setting.shaper().is_some());
        let (off, on) = match switched {
            Some(tag) => {
                let on = set(tried.as_ref().unwrap_or(&setting), &[FeatureSetting::global(tag, true)]);
                (Some(set(&setting, &[FeatureSetting::global(tag, false)])), on)
            }
            None => (None, set(&setting, &[])),
        };
        let changed = off.as_ref().map(|off| changed(off, &on)).unwrap_or_default();
        self.shown = Some(Shown { doc, setting, text, tag, width, size: self.size, off, on, changed, tried, language });
    }
}

/// What a feature is called: the name it was given in the font, else the registered one, else its tag.
pub fn title_of(model: &FeaturesModel, doc: &Doc, tag: &str) -> String {
    let entry = model.entry.as_ref().filter(|e| e.key.name == tag);
    let own = entry.and_then(|e| e.labels.first()).map(|(_, name)| name.clone()).filter(|n| !n.trim().is_empty());
    own.unwrap_or_else(|| effects::title(doc, tag))
}

/// The characters whose glyphs or widths differ.
fn changed(off: &SetLine, on: &SetLine) -> HashSet<usize> {
    let of = |line: &SetLine| {
        let mut items: BTreeMap<usize, (Vec<Source>, f64)> = BTreeMap::new();
        for letter in &line.letters {
            let item = items.entry(letter.item).or_default();
            item.0.push(letter.source.clone());
            item.1 += letter.advance;
        }
        items
    };
    let (off, on) = (of(off), of(on));
    let differs = |i: &&usize| match (off.get(*i), on.get(*i)) {
        (Some(a), Some(b)) => a.0 != b.0 || (a.1 - b.1).abs() > 0.5,
        _ => true,
    };
    off.keys().chain(on.keys()).filter(differs).copied().collect()
}

struct Drawing<'a> {
    shown: &'a Shown,
    view: View,
    ink: &'a Ink,
    left: f32,
}

impl Drawing<'_> {
    /// Draws a line under its caption from `y` on; returns where it ends.
    fn show(&self, ui: &Ui, line: &SetLine, caption: &str, y: f32) -> f32 {
        let look = Look::of(ui);
        let size_ = self.shown.size;
        let scale = size_ / self.view.em() as f32;
        lay_line(ui, pos2(self.left, y + CAPTION / 2.0), caption, font(size::SMALL), look.quiet, self.shown.width);
        let end = y + CAPTION + HEIGHT * size_;
        // Named by its caption, so that tests, agents and screen readers read what the feature does.
        let area = Rect::from_min_size(pos2(self.left, y), vec2(self.shown.width, end - y));
        let response = ui.interact(area, ui.scope_id().with(("features line", caption)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, caption));
        let mut lacking = Lacking::default();
        let base = y + CAPTION + BASE * size_;
        for letter in &line.letters {
            let x = self.left + letter.x as f32 * scale;
            let colour = if self.shown.changed.contains(&letter.item) { look.hold } else { look.ink };
            match &letter.source {
                Source::Glyph(name) => {
                    let (drawn, y) = (self.view.get(name), base - letter.y as f32 * scale);
                    if let Some(why) = &drawn.lacks {
                        lacking.add(&self.view.doc, name, why, self.view.weight().map_or("", |weight| weight.name.as_str()));
                        lacking::sign(ui.painter(), (x, y), letter.advance as f32 * scale, size_, look.warn);
                    } else {
                        self.ink.letter(ui.painter(), &drawn, pos2(x, y), scale, colour);
                    }
                }
                Source::Fallback(c) => {
                    let at = pos2(x + letter.advance as f32 * scale / 2.0, base - 0.35 * size_);
                    say(ui, at, Align2::CENTER_CENTER, &c.to_string(), font((size_ * 0.8).min(120.0)), look.pale);
                }
            }
        }
        let says = lacking.says(&Env::of(ui).words::<ProofWords>());
        if !says.is_empty() {
            response.on_hover_text(says.join("\n"));
        }
        end
    }
}

/// The font's preview at the held weight tries the features for their examples; `true` while there are more to try.
pub(super) fn try_features(place: &mut FeaturesPlace, model: &FeaturesModel, cx: &mut PlaceCx<'_>) -> bool {
    let weight = cx.focus.weight;
    let setting = place.shapers.of(cx, weight);
    let text = place.usual(cx);
    let tags = place.tags(model);
    let view = cx.view.clone();
    place.effects.step(&view, &setting, &text, &tags) || place.effects.by_rules(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ligature_changes_every_letter_it_joins_and_nothing_else() {
        let letter = |name: &str, item: usize| Letter { source: Source::Glyph(name.into()), item, x: 0.0, y: 0.0, advance: 100.0 };
        let line = |letters: Vec<Letter>| SetLine { letters, text: String::new() };
        let off = line(vec![letter("o", 0), letter("f", 1), letter("i", 2), letter("n", 3)]);
        let on = line(vec![letter("o", 0), letter("f_i", 1), letter("n", 3)]);
        assert_eq!(changed(&off, &on), HashSet::from([1, 2]));
    }
}
