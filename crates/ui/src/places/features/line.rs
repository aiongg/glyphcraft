//! The line of text without the chosen feature and with it. The letters it changes have the accent.

use std::collections::{BTreeMap, HashSet};

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_textlayout::WidthCache;
use glyphcraft_textlayout::preview::Source;
use glyphcraft_textlayout::shaping::FeatureSetting;

use super::{FeaturesPlace, FeaturesWords, SIDE, features, fill};
use crate::app::models::font_features::FeaturesModel;
use crate::places::PlaceCx;
use crate::places::kit::{lay_line, say};
use crate::places::proof::set::{self, Room, SetLine, Setting};
use crate::places::proof::{Page, effects, texts};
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
}

impl FeaturesPlace {
    /// The features of the font that examples are looked for.
    pub(super) fn tags(model: &FeaturesModel) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for row in features(model) {
            if !row.disabled && !tags.contains(&row.name) {
                tags.push(row.name.clone());
            }
        }
        tags
    }

    /// The text one typed, else one that shows most fonts' features.
    pub(super) fn usual(&mut self, cx: &PlaceCx<'_>) -> String {
        if !self.text.trim().is_empty() {
            return self.text.clone();
        }
        if USUAL.chars().all(|c| c == ' ' || cx.view.doc.letter(c).is_some()) {
            return USUAL.into();
        }
        texts::first(&cx.view.doc, Page::Sizes, &self.words.text(cx)).lines().next().unwrap_or_default().to_string()
    }

    /// The text of the line: with nothing typed it begins with letters the feature changes.
    fn line_text(&mut self, cx: &PlaceCx<'_>, tag: Option<&str>) -> String {
        let usual = self.usual(cx);
        if !self.text.trim().is_empty() {
            return usual;
        }
        let code = |name: &std::sync::Arc<str>| cx.view.doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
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
        let entry = model.entry.as_ref().filter(|e| e.key.kind == EntryKind::Feature);
        let tag = entry.map(|e| e.key.name.clone());
        let disabled = entry.is_some_and(|e| features(model).get(e.key.index).is_some_and(|row| row.disabled));
        let width = (paper.width() - 2.0 * SIDE).max(40.0);
        let text = self.line_text(cx, tag.as_deref());
        self.set_lines(cx, setting, text, tag.clone(), width);
        let Some(shown) = &self.shown else { return paper.top() };

        let name = tag.as_deref().map(|t| title_of(model, t)).unwrap_or_default();
        let count = shown.changed.len();
        let with = match (&shown.off, count) {
            _ if tag.is_none() => words.plain.as_str().to_string(),
            _ if disabled => fill(words.off.as_str(), "feature", &name),
            (None, _) => fill(words.with.as_str(), "feature", &name),
            (Some(_), 0) => fill(words.nothing.as_str(), "feature", &name),
            (Some(_), 1) => fill(words.change.as_str(), "feature", &name),
            (Some(_), _) => fill(&fill(words.changes.as_str(), "feature", &name), "count", &count.to_string()),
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

    fn set_lines(&mut self, cx: &PlaceCx<'_>, setting: Setting, text: String, tag: Option<String>, width: f32) {
        let doc = (cx.view.doc.id, cx.view.doc.revision);
        let same = |s: &Shown| s.doc == doc && s.setting.same(&setting) && s.text == text && s.tag == tag && s.width == width && s.size == self.size;
        if self.shown.as_ref().is_some_and(same) {
            // The error is not part of how the text stands.
            if let Some(shown) = &mut self.shown {
                shown.setting = setting;
            }
            return;
        }
        let room = Room { width: f64::from(width) * cx.view.em() / f64::from(self.size.max(1.0)), wraps: false };
        let set = |features: &[FeatureSetting]| {
            let cache = WidthCache::new();
            set::set(&cx.view, &setting, &cache, &text, room, features).into_iter().next().unwrap_or_default()
        };
        let switched = tag.as_deref().and_then(glyphcraft_textlayout::tag).filter(|_| setting.shaper().is_some());
        let (off, on) = match switched {
            Some(tag) => (Some(set(&[FeatureSetting::global(tag, false)])), set(&[FeatureSetting::global(tag, true)])),
            None => (None, set(&[])),
        };
        let changed = off.as_ref().map(|off| changed(off, &on)).unwrap_or_default();
        self.shown = Some(Shown { doc, setting, text, tag, width, size: self.size, off, on, changed });
    }
}

/// What a feature is called: its own name in the font for a set, else the registered one, else its tag.
pub fn title_of(model: &FeaturesModel, tag: &str) -> String {
    let entry = model.entry.as_ref().filter(|e| e.key.name == tag);
    let own = entry.and_then(|e| e.labels.first()).map(|(_, name)| name.clone()).filter(|n| !n.trim().is_empty());
    own.unwrap_or_else(|| effects::name(tag).to_string())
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
        ui.interact(area, ui.scope_id().with(("features line", caption)), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, caption));
        let base = y + CAPTION + BASE * size_;
        for letter in &line.letters {
            let x = self.left + letter.x as f32 * scale;
            let colour = if self.shown.changed.contains(&letter.item) { look.hold } else { look.ink };
            match &letter.source {
                Source::Glyph(name) => {
                    self.ink.letter(ui.painter(), &self.view.get(name), pos2(x, base - letter.y as f32 * scale), scale, colour);
                }
                Source::Fallback(c) => {
                    let at = pos2(x + letter.advance as f32 * scale / 2.0, base - 0.35 * size_);
                    say(ui, at, Align2::CENTER_CENTER, &c.to_string(), font((size_ * 0.8).min(120.0)), look.pale);
                }
            }
        }
        end
    }
}

/// The font's preview at the held weight tries the features for their examples; `true` while there are more to try.
pub(super) fn try_features(place: &mut FeaturesPlace, model: &FeaturesModel, cx: &mut PlaceCx<'_>) -> bool {
    let weight = cx.focus.weight;
    let setting = place.shapers.of(cx, weight);
    let text = place.usual(cx);
    let tags = FeaturesPlace::tags(model);
    let view = cx.view.clone();
    place.effects.step(&view, &setting, &text, &tags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::proof::set::Letter;

    #[test]
    fn a_ligature_changes_every_letter_it_joins_and_nothing_else() {
        let letter = |name: &str, item: usize| Letter { source: Source::Glyph(name.into()), item, x: 0.0, y: 0.0, advance: 100.0 };
        let line = |letters: Vec<Letter>| SetLine { letters, text: String::new() };
        let off = line(vec![letter("o", 0), letter("f", 1), letter("i", 2), letter("n", 3)]);
        let on = line(vec![letter("o", 0), letter("f_i", 1), letter("n", 3)]);
        assert_eq!(changed(&off, &on), HashSet::from([1, 2]));
    }
}
