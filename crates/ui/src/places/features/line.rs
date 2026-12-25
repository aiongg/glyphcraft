//! The same text without the chosen feature and with it (card F4).

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_textlayout::WidthCache;
use glyphcraft_textlayout::preview::Source;
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::strings::{self, Reach, Shown as Reached};
use serde_json::{Value, json};

use super::draft::sample_of;
use super::language::Language;
use super::trial::Want;
use super::{FeaturesPlace, FeaturesWords, features};
use crate::app::models::font_features::FeaturesModel;
use crate::places::PlaceCx;
use crate::places::kit::panel::banner;
use crate::places::kit::{self, Icon, Way, lay_line, say};
use crate::places::proof::lacking::{self, Lacking};
use crate::places::proof::set::{self, Letter, Room, SetLine, Setting};
use crate::places::proof::{Page, ProofWords, effects, texts};
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, part};
use crate::shell::font_info_tabs::EntryKind;

/// Letters many features change.
const USUAL: &str = "office flag fjord 1747";
/// The margin of a line, the room of the word before it, and its height in ems of its size.
const SIDE: f32 = 14.0;
const LABEL: f32 = 46.0;
const HEIGHT: f32 = 1.5;
/// How far the baseline lies under the middle of a line, in ems.
const MIDDLE: f32 = 0.35;
/// Rules looked at for a text the feature changes.
const LOOKED: usize = 20;
/// Most glyphs in the name of a line.
const NAMED: usize = 60;

/// The lines as they were last set.
pub struct Shown {
    doc: (u64, u64),
    setting: Setting,
    text: String,
    tag: Option<String>,
    /// The other features that are off in both lines.
    without: Vec<String>,
    width: f32,
    size: f32,
    /// Without the feature; `None` while no feature is chosen.
    off: Option<SetLine>,
    on: SetLine,
    /// The font with the rule that is being made or with the feature that is not exported, and the language of the rule at
    /// hand.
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
        if !letters.is_empty() {
            return if usual.contains(&letters) { usual } else { format!("{letters} {usual}") };
        }
        // A feature that does nothing to its example shows on the glyphs of its first rule that has characters.
        let of_rule = (0..self.rules.book.total.min(LOOKED)).find_map(|at| {
            let rule = self.rules.book.rule(at)?;
            Some(sample_of(&cx.view.doc, &rule)).filter(|own| !own.is_empty())
        });
        match of_rule {
            Some(own) if tag.is_some() && !usual.contains(&own) => format!("{own} {usual}"),
            _ => usual,
        }
    }

    /// Draws the lines at the top of the paper; returns where they end.
    pub(super) fn line(&mut self, ui: &mut Ui, model: &FeaturesModel, cx: &mut PlaceCx<'_>) -> f32 {
        let words = Env::of(ui).words::<FeaturesWords>();
        let look = &Look::of(ui);
        let paper = ui.max_rect();
        let weight = cx.view.weight;
        let setting = self.shapers.of(cx, weight);
        if let Some(wake) = setting.wake {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wake.clamp(0.01, 5.0)));
        }
        let entry = model.entry.as_ref().filter(|e| e.key.kind == EntryKind::Feature && !self.elsewhere());
        let tag = self.files.chosen.clone().or_else(|| entry.map(|e| e.key.name.clone()));
        let left = paper.left() + SIDE + LABEL;
        let width = (paper.right() - SIDE - left).max(40.0);
        let left = Way::of(paper).rect(Rect::from_min_size(pos2(left, paper.top()), vec2(width, 0.0))).left();
        let text = self.line_text(cx, tag.as_deref());
        // The font has a feature that is not exported only in a copy.
        let asleep = entry.filter(|e| self.rules.draft.is_none() && features(model).get(e.key.index).is_some_and(|row| row.disabled));
        let tried = match asleep {
            Some(entry) => {
                let want = Want {
                    doc: (cx.view.doc.id, cx.view.doc.revision, cx.view.doc.includes),
                    weight: cx.view.at(weight).key(),
                    command: "font.features.setDisabled",
                    params: json!({ "entries": [Value::Object(entry.key.params())], "disabled": false }),
                };
                if let Some(wake) = self.woken.step(&want, cx) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wake.clamp(0.01, 1.0)));
                }
                self.woken.of(&want).and_then(|tried| tried.setting(&setting))
            }
            None => self.rules.tried(&setting),
        };
        let language = self.rules.language();
        self.set_lines(cx, setting, tried, language, text, tag, width);
        let Some(shown) = &self.shown else { return paper.top() };

        let drawing = Drawing { shown, view: cx.view.clone(), ink: cx.ink, left };
        let mut y = paper.top();
        if let Some(off) = &shown.off {
            y = drawing.show(ui, off, (words.off.as_str(), look.quiet), y);
            ui.painter().hline(paper.x_range(), y - 0.5, Stroke::new(1.0, look.hair));
        }
        // Without a feature there is nothing to tell apart.
        let on = if shown.off.is_some() { (words.on.as_str(), look.hold) } else { ("", look.quiet) };
        y = drawing.show(ui, &shown.on, on, y);
        if shown.setting.error.is_some() {
            ui.allocate_space(vec2(paper.width(), y - paper.top()));
            banner(ui, Icon::Warning, words.broken.as_str(), Vec::new());
            y += part::head();
        } else if shown.setting.shaper().is_none() {
            lay_line(ui, pos2(left, y - part::over_list() / 2.0), words.reading.as_str(), font(part::OVER_LIST), look.quiet, width);
        }
        y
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
        let mut without: Vec<String> = self.files.off.iter().filter(|off| tag.as_ref() != Some(*off)).cloned().collect();
        without.sort();
        let same = |s: &Shown| {
            let one = s.doc == doc
                && s.setting.same(&setting)
                && s.text == text
                && s.tag == tag
                && s.without == without
                && s.width == width
                && s.size == self.size;
            one && s.language == language && alike(s.tried.as_ref(), tried.as_ref())
        };
        if self.shown.as_ref().is_some_and(same) {
            // The error is not part of how the text stands.
            if let Some(shown) = &mut self.shown {
                shown.setting = setting;
            }
            return;
        }
        let others: Vec<FeatureSetting> =
            without.iter().filter_map(|tag| glyphcraft_textlayout::tag(tag)).map(|tag| FeatureSetting::global(tag, false)).collect();
        let with = |tag, on: bool| -> Vec<FeatureSetting> { others.iter().cloned().chain([FeatureSetting::global(tag, on)]).collect() };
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
                let on = set(tried.as_ref().unwrap_or(&setting), &with(tag, true));
                (Some(set(&setting, &with(tag, false))), on)
            }
            None => (None, set(&setting, &others)),
        };
        self.shown = Some(Shown { doc, setting, text, tag, without, width, size: self.size, off, on, tried, language });
    }
}

struct Drawing<'a> {
    shown: &'a Shown,
    view: View,
    ink: &'a Ink,
    left: f32,
}

impl Drawing<'_> {
    /// Draws a line from `y` on, with the word before it; returns where it ends.
    fn show(&self, ui: &Ui, line: &SetLine, (word, tint): (&str, egui::Color32), y: f32) -> f32 {
        let look = &Look::of(ui);
        let size_ = self.shown.size;
        let scale = size_ / self.view.em() as f32;
        let end = (y + (HEIGHT * size_).max(part::field())).round();
        let middle = (y + end) / 2.0;
        let area = Rect::from_min_size(pos2(self.left, y), vec2(self.shown.width, end - y));
        // The word stands beside the room of the text. The text begins where its script does.
        let way = Way::of(area);
        say(ui, way.pos(pos2(self.left - LABEL, middle)), way.anchor(Align2::LEFT_CENTER), word, bold(part::TEXT), tint);
        // Named by its glyphs, so that tests, agents and screen readers read what the feature does.
        let names = line.letters.iter().take(NAMED).map(|letter| match &letter.source {
            Source::Glyph(name) => name.to_string(),
            Source::Fallback(c) => c.to_string(),
        });
        let name = kit::named(ui, word, &names.collect::<Vec<String>>().join(" "));
        let response = ui.interact(area, ui.scope_id().with(("features line", kit::key(ui, word))), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
        let mut lacking = Lacking::default();
        let base = middle + MIDDLE * size_;
        for letter in &line.letters {
            let x = self.left + letter.x as f32 * scale;
            match &letter.source {
                Source::Glyph(name) => {
                    let (drawn, y) = (self.view.get(name), base - letter.y as f32 * scale);
                    if let Some(why) = &drawn.lacks {
                        lacking.add(&self.view.doc, name, why, self.view.weight().map_or("", |weight| weight.name.as_str()));
                        lacking::sign(ui.painter(), (x, y), letter.advance as f32 * scale, size_, look.warn);
                    } else {
                        self.ink.letter(ui.painter(), &drawn, pos2(x, y), scale, look.ink);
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
    let weight = cx.view.weight;
    let setting = place.shapers.of(cx, weight);
    let text = place.usual(cx);
    let tags = place.tags(model);
    let view = cx.view.clone();
    place.effects.step(&view, &setting, &text, &tags) || place.effects.by_rules(cx)
}
