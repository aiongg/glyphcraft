//! The panel Features: what the font's features do in the text at hand. Its language, a switch per feature, a feature
//! shown without and with, the features that change the held letter, and a rule made from that letter.
//!
//! | Module | Holds |
//! |---|---|
//! | [`list`] | the features with their examples and switches; the two lines that compare |
//! | [`held`] | which features change the held letter, read from the rules |
//! | [`make`] | a rule made from the held letter, seen in a line before it is kept |
//! | [`tongue`] | the language of the text |
//!
//! A switch here changes the text and nothing in the font: it is the tag as a pill. The switch of the place Features
//! turns a rule off in the font.

mod held;
mod list;
mod make;
mod tongue;

use std::time::Duration;

use craft::ui::runtime::env::Env;
use egui::{Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_textlayout::Item;
use serde_json::{Value, json};

use self::held::Changes;
use self::list::Act;
use self::make::Make;
use super::Canvas;
use super::texts::{Text, TextId};
use crate::places::features::due::{self, Due, UPDATE};
use crate::places::features::files::Files;
use crate::places::features::language::Languages;
use crate::places::kit::{self, Icon};
use crate::places::proof::effects::{self, Effects};
use crate::places::proof::set::{Setting, Shapers};
use crate::places::shared::language_list::Finder;
use crate::places::shared::words::Words;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::font_info_tabs::select_entries;

craft::ui::words! {
    /// The words of the panel Features.
    pub struct EditFeaturesWords {
        features: "glyphcraftEditFeatures.features" = "Features";
        language: "glyphcraftEditFeatures.language" = "Language";
        /// The language goes by the letters.
        automatic: "glyphcraftEditFeatures.automatic" = "Automatic";
        find_language: "glyphcraftEditFeatures.findLanguage" = "Find a language";
        update: "glyphcraftEditFeatures.update" = "Update features";
        defaults: "glyphcraftEditFeatures.defaults" = "Defaults";
        font: "glyphcraftEditFeatures.font" = "This font";
        always: "glyphcraftEditFeatures.always" = "Always on";
        /// The switch of a feature; `{feature}` is its name.
        here: "glyphcraftEditFeatures.here" = "In this text: {feature}";
        compare: "glyphcraftEditFeatures.compare" = "Without and with: {feature}";
        off_in_font: "glyphcraftEditFeatures.offInFont" = "Off in this font";
        open: "glyphcraftEditFeatures.open" = "Open in Features";

        // A rule made from the held letter.
        make: "glyphcraftEditFeatures.make" = "Make a rule";
        kind: "glyphcraftEditFeatures.kind" = "Kind";
        form: "glyphcraftEditFeatures.form" = "Another form";
        join: "glyphcraftEditFeatures.join" = "Join letters";
        split: "glyphcraftEditFeatures.split" = "Split a letter";
        choice: "glyphcraftEditFeatures.choice" = "Choice of forms";
        beside: "glyphcraftEditFeatures.beside" = "Beside certain letters";
        not: "glyphcraftEditFeatures.not" = "Not here";
        feature: "glyphcraftEditFeatures.feature" = "Feature";
        only: "glyphcraftEditFeatures.only" = "For language";
        letters: "glyphcraftEditFeatures.letters" = "Letters";
        /// The letters that stand before, and those that stand after.
        before: "glyphcraftEditFeatures.before" = "After";
        after: "glyphcraftEditFeatures.after" = "Before";
        becomes: "glyphcraftEditFeatures.becomes" = "Becomes";
        keep: "glyphcraftEditFeatures.keep" = "Keep rule";
        cancel: "glyphcraftEditFeatures.cancel" = "Cancel";
        clear: "glyphcraftEditFeatures.clear" = "Clear";
        trying: "glyphcraftEditFeatures.trying" = "Trying";
        works: "glyphcraftEditFeatures.works" = "Works";
        refused: "glyphcraftEditFeatures.refused" = "Does not work";
        lacks_letters: "glyphcraftEditFeatures.lacksLetters" = "Letters missing";
        lacks_form: "glyphcraftEditFeatures.lacksForm" = "Form missing";
        lacks_beside: "glyphcraftEditFeatures.lacksBeside" = "Neighbor missing";
        lacks_glyph: "glyphcraftEditFeatures.lacksGlyph" = "Not in font: {letter}";
    }
}

/// Features the shaper leaves alone until a text asks for them, although no reader switches them.
const ASKED: [&str; 7] = ["aalt", "size", "vert", "vrt2", "vkrn", "rtlm", "rtla"];
/// Most tags the button in the options row names.
const NAMED: usize = 3;

/// The answer to the command that keeps a rule.
pub const KEPT: &str = "edit rule kept";

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// Whether a text has the feature `tag` unless it says otherwise.
fn default_on(tag: &str) -> bool {
    effects::ON.contains(&tag) || (!effects::optional(tag) && !ASKED.contains(&tag))
}

/// The tag of a feature as a text holds it: `-liga`, `aalt=2`.
fn tag_of(feature: &str) -> &str {
    feature.strip_prefix('-').unwrap_or(feature).split('=').next().unwrap_or_default()
}

/// Whether `tag` is on in a text with these features.
fn is_on(features: &[String], tag: &str) -> bool {
    match features.iter().rev().find(|f| tag_of(f) == tag) {
        Some(feature) => !feature.starts_with('-') && !feature.ends_with("=0"),
        None => default_on(tag),
    }
}

/// `features` with `tag` on or off; what is as it would be by itself is not written down.
fn turned(features: &[String], tag: &str, on: bool) -> Vec<String> {
    let mut out: Vec<String> = features.iter().filter(|f| tag_of(f) != tag).cloned().collect();
    if on != default_on(tag) {
        out.push(if on { tag.to_string() } else { format!("-{tag}") });
    }
    out
}

/// What the panel acts on: the text one works in, or the held line of it when that has features of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Hand {
    text: TextId,
    row: Option<usize>,
    features: Vec<String>,
    language: Option<String>,
    rtl: Option<bool>,
}

impl Hand {
    fn of(canvas: &Canvas) -> Option<Hand> {
        let text = canvas.text()?;
        let row = canvas.held_spot().filter(|spot| spot.text == text.id).map(|spot| text.row_of(spot.item));
        let row = row.filter(|row| text.own.get(row).is_some_and(|own| own.features.is_some()));
        let features = row.map_or(text.features.as_slice(), |row| text.features_of(row)).to_vec();
        Some(Hand { text: text.id, row, features, language: text.language.clone(), rtl: text.rtl })
    }

    fn set(&self, canvas: &mut Canvas, features: Vec<String>) {
        canvas.stack.look(self.text, |text| match self.row.and_then(|row| text.own.get_mut(&row)) {
            Some(own) => own.features = Some(features),
            None => text.features = features,
        });
    }
}

/// The characters of a text, for looking what a feature changes in it.
fn characters(text: &Text) -> String {
    let of = |item: &Item| match item {
        Item::Glyph { typed: Some(c), .. } => *c,
        _ => ' ',
    };
    text.items.items().iter().map(of).collect()
}

/// The state of the panel.
#[derive(Default)]
pub struct Features {
    shapers: Shapers,
    /// What texts are set with at the held weight, as of the last pass nothing was dragged in.
    setting: Setting,
    effects: Effects,
    files: Files,
    due: Due,
    /// The languages the feature code names.
    named: Languages,
    finder: Finder,
    find: String,
    /// The list of languages is open.
    choosing: bool,
    changes: Changes,
    make: Option<Make>,
    words: Words,
}

impl Features {
    pub fn show(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<EditFeaturesWords>();
        if let Some(wait) = self.due.step(cx) {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wait.clamp(0.05, 5.0)));
        }
        let Some(hand) = Hand::of(canvas) else { return };
        ui.add_space(gap::S);
        inset(ui, gap::S, |ui| self.head(ui, &hand, cx, &words));
        ui.add_space(gap::XS);
        if self.choosing {
            self.languages(ui, &hand, canvas, cx, &words);
            return;
        }
        self.read(ui, canvas, cx);
        if self.make.as_ref().is_some_and(|make| make.doc != cx.view.doc.id) {
            self.make = None;
        }
        if let Some(make) = &mut self.make {
            let mut cancelled = false;
            ScrollArea::vertical().id_salt("edit rule").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                inset(ui, gap::S, |ui| cancelled = make.show(ui, &self.setting, &hand, &self.named, &mut self.words, canvas, cx, &words));
            });
            if cancelled {
                self.make = None;
                if canvas.stack.strip().is_some_and(|offer| offer.by == make::BY) {
                    canvas.close(cx);
                }
            }
            return;
        }
        let mut act = None;
        ScrollArea::vertical().id_salt("edit features").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            act = self.list(ui, &hand, canvas, cx, &words);
            ui.add_space(gap::L);
        });
        match act {
            Some(Act::Switch(tag, on)) => hand.set(canvas, turned(&hand.features, &tag, on)),
            Some(Act::Compare(tag, title, sample)) => self.compare(&tag, title, sample.as_ref(), &hand, canvas, cx),
            Some(Act::Defaults) => hand.set(canvas, Vec::new()),
            Some(Act::Make) => {
                let glyph = std::sync::Arc::clone(&cx.focus.glyph);
                if canvas.stack.strip().is_some_and(|offer| offer.by == list::BY) {
                    canvas.close(cx);
                }
                self.make = Some(Make::of(&cx.view.doc, &glyph));
            }
            Some(Act::Open(key)) => {
                if let Some(key) = key {
                    cx.edit(select_entries(&[key]));
                }
                cx.go(crate::places::features::DEF.id, Value::Null);
            }
            None => {}
        }
    }

    /// Reads what the features do. While something is dragged the font changes in every pass, and the last look stays.
    fn read(&mut self, ui: &Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        if cx.changing() || ui.input(|i| i.pointer.any_down()) {
            return;
        }
        let weight = cx.focus.weight;
        self.setting = self.shapers.of(cx, weight);
        if let Some(wake) = self.setting.wake {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wake.clamp(0.01, 5.0)));
        }
        self.files.sync(cx.view.doc.id, &cx.view.doc.font.features, &self.setting);
        self.named.sync(&cx.view.doc.font.features);
        let glyph = if canvas.held().is_some() { std::sync::Arc::clone(&cx.focus.glyph) } else { "".into() };
        self.changes.sync(&glyph, cx);
        let tags: Vec<String> = self.listed(cx).into_iter().filter(|one| !one.off).map(|one| one.tag).collect();
        let text = canvas.text().map(characters).unwrap_or_default();
        let view = cx.view.clone();
        if self.effects.step(&view, &self.setting, &text, &tags) || self.effects.by_rules(cx) {
            ui.ctx().request_repaint();
        }
    }

    /// The language of the text, and the sign that says how many features are out of date.
    fn head(&mut self, ui: &mut Ui, hand: &Hand, cx: &mut PlaceCx<'_>, words: &EditFeaturesWords) {
        let look = Look::of(ui);
        let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        let late = self.due.list();
        let mut end = row.right();
        if !late.is_empty() {
            let count = late.len().to_string();
            let wide = kit::mark_width(ui, &count) + 2.0 * gap::XS;
            let rect = Rect::from_min_max(pos2(row.right() - wide, row.top()), row.max);
            end = rect.left() - gap::XS;
            let name = format!("{}: {count}", words.update.as_str());
            let response = kit::press(ui, rect, cx.slot.with("features due"), &name, true);
            if response.hovered() {
                ui.painter().rect_filled(rect, look.radius, look.hover);
            }
            kit::controls::focus_ring(ui, &response, rect, look);
            kit::mark(ui, pos2(rect.left() + gap::XS, rect.center().y), Icon::Refresh, &count, look.warn);
            let some: Vec<&str> = late.iter().take(NAMED).map(|(_, name)| name.as_str()).collect();
            if response.on_hover_text(format!("{}: {}", words.update.as_str(), some.join(" "))).clicked() {
                cx.run(UPDATE, due::params());
            }
        }
        let rect = Rect::from_min_max(row.min, pos2(end, row.bottom()));
        let list = cx.language_list();
        let now = hand.language.as_deref();
        let name = now.map(|key| list.place(key).and_then(|at| list.all.get(at)).map_or_else(|| key.to_string(), |l| l.name.clone()));
        let name = name.unwrap_or_else(|| words.automatic.as_str().to_string());
        let label = format!("{}: {name}", words.language.as_str());
        let response = kit::press_on(ui, rect, cx.slot.with("features language"), &label, true, self.choosing);
        if self.choosing || response.hovered() {
            ui.painter().rect_filled(rect, look.radius, if self.choosing { look.soft } else { look.hover });
        }
        kit::controls::focus_ring(ui, &response, rect, look);
        let side = size::icon();
        let square = |x: f32| Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(side));
        kit::icon::paint(ui.painter(), square(rect.left() + gap::XS + side / 2.0), Icon::Language, side, look.quiet);
        let from = rect.left() + gap::XS + side + gap::S;
        let to = rect.right() - side - gap::XS;
        let colour = if now.is_some() { look.hold } else { look.text };
        kit::lay_line(ui, pos2(from, rect.center().y), &name, font(size::TEXT), colour, (to - from).max(0.0));
        kit::icon::paint(ui.painter(), square(to + side / 2.0), Icon::Down, side, look.quiet);
        if response.on_hover_text(words.language.as_str()).clicked() {
            self.choosing = !self.choosing;
            self.find.clear();
        }
    }

    /// The reply to the command that keeps the rule: the text at hand shows it.
    pub fn answer(&mut self, out: &Result<Value, String>, canvas: &mut Canvas) {
        match out {
            Ok(_) => {
                canvas.stack.show_trial(None);
                if let Some((make, hand)) = self.make.take().zip(Hand::of(canvas)) {
                    hand.set(canvas, turned(&hand.features, &make.tag, true));
                }
            }
            Err(message) => {
                if let Some(make) = &mut self.make {
                    make.refused = Some(message.clone());
                }
            }
        }
    }
}

/// The button in the options row: what the text at hand has on or off beyond the defaults. It opens the panel.
pub fn button(ui: &mut Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<EditFeaturesWords>();
    let look = Look::of(ui);
    let Some(hand) = Hand::of(canvas) else { return };
    let mut says = hand.features.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(" ").replace('-', "\u{2212}");
    if hand.features.len() > NAMED {
        says.push_str(&format!(" +{}", hand.features.len() - NAMED));
    }
    let wide = (kit::mark_width(ui, &says) + 2.0 * gap::S).max(size::icon_button());
    let rect = ui.allocate_space(vec2(wide, size::control())).1;
    let name = if says.is_empty() { words.features.as_str().to_string() } else { format!("{}: {says}", words.features.as_str()) };
    let response = kit::press(ui, rect, cx.slot.with("text features"), &name, true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let left = rect.center().x - kit::mark_width(ui, &says) / 2.0;
    kit::mark(ui, pos2(left, rect.center().y), Icon::Joined, &says, if says.is_empty() { look.icon } else { look.hold });
    if response.on_hover_text(words.features.as_str()).clicked() {
        cx.run("window.togglePanel", json!({ "panel": "edit.features", "show": true }));
    }
}

#[cfg(test)]
mod tests;
