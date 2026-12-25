//! A line of text (card P18, [`Thing::Line`]): its size and line spacing, its place on the axes, its features, language and
//! direction, and its height lines. All of it belongs to the line on the canvas and changes nothing in the font.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_model::axes;
use serde_json::Value;

use super::{Of, Thing};
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::texts::{At, LEADS, SIZES, Text, TextId};
use crate::places::features::due::{self, Due, UPDATE};
use crate::places::features::files::Files;
use crate::places::frame::weights_row::new_style;
use crate::places::kit::Icon;
use crate::places::kit::panel::{
    Button, Choice, FindPick, HeadIcon, Kind, List, Number, Row, RowTurn, Section, Segment, Slider, chips, find_list, long_list, one, over_list,
    pair, row, segments, switch, what,
};
use crate::places::proof::effects;
use crate::places::proof::set::Shapers;
use crate::places::shared::axis_names;
use crate::places::shared::language_list::{self, Finder, Listing, key_of};
use crate::places::shared::turned;
use crate::places::shared::weights::{Scale, run};
use crate::places::tokens::part;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of the form of a line of text.
    pub struct LineWords {
        line: "glyphcraftLine.line" = "Line of text";
        duplicate: "glyphcraftLine.duplicate" = "Duplicate Line";
        delete: "glyphcraftLine.delete" = "Delete Line";
        size: "glyphcraftLine.size" = "Size";
        spacing: "glyphcraftLine.spacing" = "Line spacing";
        /// The list of the styles of a font without axes.
        style: "glyphcraftLine.style" = "Style";
        axes: "glyphcraftLine.axes" = "Axes";
        add_style: "glyphcraftLine.addStyle" = "Add Style";
        reset: template "glyphcraftLine.reset" = "Reset {axis}";
        features: "glyphcraftLine.features" = "Features";
        show_features: "glyphcraftLine.showFeatures" = "Show Features";
        reset_features: "glyphcraftLine.resetFeatures" = "Reset Features";
        update_features: "glyphcraftLine.updateFeatures" = "Update All Features";
        /// The features no reader switches.
        always: "glyphcraftLine.always" = "Always on";
        language: "glyphcraftLine.language" = "Language";
        /// The language goes by the letters.
        automatic: "glyphcraftLine.automatic" = "Automatic";
        find_language: "glyphcraftLine.findLanguage" = "Find Language";
        direction: "glyphcraftLine.direction" = "Direction";
        to_right: "glyphcraftLine.toRight" = "Left to right";
        to_left: "glyphcraftLine.toLeft" = "Right to left";
        down: "glyphcraftLine.down" = "Top to bottom";
        height_lines: "glyphcraftLine.heightLines" = "Height lines";
        full: "glyphcraftLine.full" = "No room for another line";
    }
}

/// The sizes and line spacings to choose from.
const COMMON_SIZES: [f64; 10] = [12.0, 18.0, 24.0, 36.0, 48.0, 72.0, 96.0, 128.0, 200.0, 400.0];
const COMMON_LEADS: [f64; 6] = [100.0, 110.0, 120.0, 130.0, 150.0, 200.0];
/// Features the shaper leaves alone until a text asks for them, although no reader switches them.
const ASKED: [&str; 7] = ["aalt", "size", "vert", "vrt2", "vkrn", "rtlm", "rtla"];
/// A drag of a number this long goes along a whole axis.
const ALONG: f64 = 200.0;

/// The way a line is read.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Right,
    Left,
    Down,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    shapers: Shapers,
    /// The features of files and shared code, which the font's own list lacks.
    files: Files,
    /// The automatic features whose code no longer fits the font.
    due: Due,
    finder: Finder,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Thing::Line(id) = *of.thing else { return };
        let Some(canvas) = of.canvas.as_deref_mut() else { return };
        let Some(text) = canvas.stack.get(id).cloned() else { return };
        let words = Env::of(ui).words::<LineWords>();
        let icons = vec![
            HeadIcon::new("duplicate", Icon::Copy, words.duplicate.as_str()).key("Ctrl D"),
            HeadIcon::new("delete", Icon::Trash, words.delete.as_str()).key("Delete"),
        ];
        match what(ui, Kind::Icon(Icon::Type), words.line.as_str(), "", icons) {
            Some("duplicate") => {
                if canvas.double_text(id, cx).is_none() {
                    cx.say(words.full.as_str());
                }
                return;
            }
            Some(_) => return canvas.remove_text(id, cx),
            None => {}
        }
        measures(ui, &text, canvas, cx, &words);
        places(ui, id, canvas, cx, &words);
        self.features(ui, &text, canvas, cx, &words);
        Section::bare(ui, "line.reading", |ui| {
            self.language(ui, &text, canvas, cx, &words);
            direction(ui, &text, canvas, &words);
            if let Some(on) = switch(ui, words.height_lines.as_str(), Some(text.heights), false) {
                canvas.look(id, |text| text.heights = on);
            }
        });
    }

    /// A chip for each feature: those a reader can switch, and folded those that always work.
    fn features(&mut self, ui: &mut Ui, text: &Text, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &LineWords) {
        self.read(ui, cx);
        let (listed, always): (Vec<_>, Vec<_>) = self.listed(cx).into_iter().partition(|(tag, _)| effects::optional(tag));
        // A line of a text can have features of its own.
        let row = canvas.held_spot().filter(|spot| spot.text == text.id).map_or(0, |spot| text.row_of(spot.item));
        let now = text.features_of(row);
        let mut section = Section::new("line.features", words.features.as_str()).empty(listed.is_empty());
        if !self.due.list().is_empty() {
            section = section.icon(HeadIcon::new("update", Icon::Refresh, words.update_features.as_str()));
        }
        section = section.icon(HeadIcon::new("reset", Icon::Reset, words.reset_features.as_str()).off(now.is_empty()));
        section = section.icon(HeadIcon::new("open", Icon::Joined, words.show_features.as_str()));
        let mut new = None;
        let mut show = |ui: &mut Ui, some: &[(String, String)]| {
            let all: Vec<(&str, bool)> = some.iter().map(|(tag, title)| (title.as_str(), is_on(now, tag))).collect();
            if let Some((tag, _)) = chips(ui, &all).and_then(|nth| some.get(nth)) {
                new = Some(with(now, tag, !is_on(now, tag)));
            }
        };
        let pressed = section.show(ui, cx, |ui, _| show(ui, &listed));
        if !always.is_empty() {
            Section::new("line.always", words.always.as_str()).shut().show(ui, cx, |ui, _| show(ui, &always));
        }
        match pressed {
            Some("open") => cx.go("features", Value::Null),
            Some("update") => cx.run(UPDATE, due::params()),
            Some("reset") => new = Some(Vec::new()),
            _ => {}
        }
        if let Some(new) = new {
            canvas.look(text.id, |text| match text.own.get_mut(&row).and_then(|own| own.features.as_mut()) {
                Some(own) => *own = new,
                None => text.features = new,
            });
        }
    }

    /// Reads which features files and shared code bring, while nothing is dragged.
    fn read(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        if let Some(wait) = self.due.step(cx) {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wait.clamp(0.05, 5.0)));
        }
        if cx.changing() || ui.input(|i| i.pointer.any_down()) {
            return;
        }
        let weight = cx.focus.weight;
        let setting = self.shapers.of(cx, weight);
        if let Some(wake) = setting.wake {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wake.clamp(0.01, 5.0)));
        }
        self.files.sync(cx.view.doc.id, &cx.view.doc.font.features, &setting);
    }

    /// The tags and names of the features: those of the font in the order of its code, those of files, and kerning. What is
    /// off in the font is left out, as no text can have it.
    fn listed(&self, cx: &PlaceCx<'_>) -> Vec<(String, String)> {
        let doc = &cx.view.doc;
        let own = doc.font.features.features.iter().filter(|entry| !entry.disabled).map(|entry| entry.name.trim());
        let filed = self.files.list.iter().map(|filed| filed.tag.as_str());
        let kern = doc.kerning.is_some().then_some("kern");
        let mut out: Vec<(String, String)> = Vec::new();
        for tag in own.chain(filed).chain(kern).filter(|tag| !tag.is_empty()) {
            if out.iter().all(|(there, _)| there != tag) {
                out.push((tag.to_string(), effects::title_in(&cx.app.tongue, doc, tag)));
            }
        }
        out
    }

    /// The language, of all there are.
    fn language(&mut self, ui: &mut Ui, text: &Text, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &LineWords) {
        let list = cx.language_list();
        let now = text.language.as_deref();
        let named = now.and_then(|key| list.place(key)).and_then(|place| list.all.get(place)).map(|one| one.name.as_str());
        let rect = row(ui, words.language.as_str());
        let opener = Button::new(named.unwrap_or(words.automatic.as_str())).list(0.0).show(ui, rect);
        let finder = &mut self.finder;
        finder.open = true;
        let rows = |ui: &mut Ui, find: &str| languages(ui, find, finder, &list, now, words.automatic.as_str());
        let picked = find_list(ui, &opener, words.language.as_str(), words.find_language.as_str(), rows, None);
        if let Some(FindPick::Row(language)) = picked {
            if let Some(key) = &language {
                cx.languages.used(key);
            }
            canvas.look(text.id, |text| text.language = language);
        }
    }
}

/// Size and line spacing.
fn measures(ui: &mut Ui, text: &Text, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &LineWords) {
    let (size, lead) = (f64::from(text.size), f64::from(text.lead) * 100.0);
    let (sizes, leads) = (f64::from(*SIZES.start())..=f64::from(*SIZES.end()), f64::from(*LEADS.start()) * 100.0..=f64::from(*LEADS.end()) * 100.0);
    let slot = cx.slot.with(("line", text.id));
    let (to_size, to_lead) = Section::bare(ui, "line.measures", |ui| {
        let ([first, second], _) = pair(ui);
        let of_size = Number::new(words.size.as_str(), Some(size)).icon(Icon::Size).unit("pt").common(&COMMON_SIZES).range(sizes);
        let of_lead = Number::new(words.spacing.as_str(), Some(lead)).icon(Icon::LineSpacing).unit("%").common(&COMMON_LEADS).range(leads);
        let to_size = of_size.show(ui, first).and_then(|turn| turned::value(ui, slot.with("size"), size, turn));
        let to_lead = of_lead.decimals(0).show(ui, second).and_then(|turn| turned::value(ui, slot.with("lead"), lead, turn));
        (to_size, to_lead)
    });
    if to_size.is_some() || to_lead.is_some() {
        canvas.measure(text.id, to_size.unwrap_or(size) as f32, (to_lead.unwrap_or(lead) / 100.0) as f32, cx);
    }
}

/// The axes in the order of the font: that of the weights, which each line has for itself, and the others, which the lines
/// share. A font without axes has the list of its styles.
fn places(ui: &mut Ui, id: TextId, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &LineWords) {
    let doc = Rc::clone(&cx.view.doc);
    let held = cx.view.weight;
    if doc.font.axes.is_empty() {
        if doc.weights.len() < 2 {
            return;
        }
        let choices: Vec<Choice<usize>> = doc.names.iter().enumerate().map(|(nth, name)| Choice::new(nth, name.as_str())).collect();
        let picked = Section::bare(ui, "line.style", |ui| {
            let rect = one(ui);
            List::new(words.style.as_str(), Some(&held), &choices).show(ui, rect)
        });
        if let Some(weight) = picked {
            canvas.adopt(id, cx);
            if let Some(at) = doc.weights.get(weight).map(At::of) {
                canvas.look(id, |text| {
                    text.at = at;
                    text.own.values_mut().for_each(|own| own.at = None);
                });
            }
            cx.hold_weight(weight);
        }
        return;
    }
    let along = doc.along.and_then(|_| run(&doc.font, &doc.weights, (doc.along, doc.passing), held, doc.start));
    let of_weights = along.as_ref().map(|scale| scale.axis);
    let mut scales: Vec<Scale> = along.into_iter().chain(doc.scales.iter().cloned()).collect();
    scales.sort_by_key(|scale| scale.axis);
    let style = new_style(ui, cx);
    let add = HeadIcon::new("add", Icon::Plus, words.add_style.as_str()).off(style.is_none());
    let mut to = None;
    let pressed = Section::new("line.axes", words.axes.as_str()).empty(scales.is_empty()).icon(add).show(ui, cx, |ui, cx| {
        for scale in &scales {
            // The dots are the drawings; along the weights there are styles between them.
            let dots: Vec<f64> = if of_weights == Some(scale.axis) {
                let drawn = doc.weights.iter().filter(|weight| weight.drawn.is_some());
                drawn.map(|weight| scale.shown(axes::design_value(&weight.location, scale.axis))).collect()
            } else {
                scale.stops.iter().map(|stop| scale.shown(*stop)).collect()
            };
            let name = axis_names::called(ui, &scale.tag, &scale.name);
            over_list(ui, &name, "");
            let reset = words.reset.fill(&[("axis", &name)]);
            let slider = Slider::new(scale.field(&name, ALONG)).dots(&dots).usual(scale.shown(scale.home), &reset);
            let turn = slider.show(ui);
            let slot = cx.slot.with(("line axis", scale.axis));
            if let Some(value) = turn.and_then(|turn| turned::value(ui, slot, scale.shown(scale.at), turn)) {
                to = Some((scale.axis, scale.placed(value)));
            }
        }
    });
    if let Some((axis, place)) = to {
        canvas.adopt(id, cx);
        let location = cx.view.weight().map(|weight| weight.location.clone());
        if let Some(mut location) = location
            && let Some(slot) = location.get_mut(axis)
            && *slot != place
        {
            *slot = place;
            cx.hold_at(&location);
        }
    }
    if let Some(style) = style.filter(|_| pressed.is_some()) {
        cx.edit(style);
    }
}

fn direction(ui: &mut Ui, text: &Text, canvas: &mut Canvas, words: &LineWords) {
    // Until one chooses, the letters say it.
    let to_left = text.rtl.or_else(|| canvas.laid.lines.iter().find(|line| line.text == text.id).map(|line| line.to_left));
    let now = if to_left == Some(true) { Way::Left } else { Way::Right };
    let all = [
        Segment::icon(Way::Right, Icon::LeftToRight, words.to_right.as_str()),
        Segment::icon(Way::Left, Icon::RightToLeft, words.to_left.as_str()),
        Segment::icon(Way::Down, Icon::TopToBottom, words.down.as_str()).off(true),
    ];
    let rect = row(ui, words.direction.as_str());
    if let Some(way) = segments(ui, rect, Some(now), &all) {
        canvas.look(text.id, |text| text.rtl = Some(way == Way::Left));
    }
}

/// The rows of the list of languages for what is searched. The first one leaves the language to the letters.
fn languages(ui: &mut Ui, find: &str, finder: &mut Finder, list: &Arc<Listing>, now: Option<&str>, automatic: &str) -> Option<Option<String>> {
    let rows = finder.rows(list, find, now, None);
    let first = usize::from(find.trim().is_empty());
    let mut picked = None;
    long_list(ui, "line languages", part::FIND_HEIGHT, rows.len() + first, |ui, nth| {
        let Some(at) = nth.checked_sub(first) else {
            let turn = Row::new("automatic", automatic).on(now.is_none()).plain().show(ui).1;
            if matches!(turn, Some(RowTurn::Press(_))) {
                picked = Some(None);
            }
            return;
        };
        let Some(language_list::Row::Language(place)) = rows.get(at) else {
            ui.allocate_space(egui::vec2(ui.available_width(), part::row()));
            return;
        };
        let Some(one) = list.all.get(*place) else { return };
        let key = key_of(one);
        let turn = Row::new(("language", *place), &one.name).on(now == Some(key.as_str())).plain().show(ui).1;
        if matches!(turn, Some(RowTurn::Press(_))) {
            picked = Some(Some(key));
        }
    });
    picked
}

/// The tag of a feature as a text holds it: `-liga`, `aalt=2`.
fn tag_of(feature: &str) -> &str {
    feature.strip_prefix('-').unwrap_or(feature).split('=').next().unwrap_or_default()
}

/// Whether a text has the feature `tag` unless it says otherwise.
fn default_on(tag: &str) -> bool {
    effects::ON.contains(&tag) || (!effects::optional(tag) && !ASKED.contains(&tag))
}

/// Whether `tag` is on in a text with these features.
fn is_on(features: &[String], tag: &str) -> bool {
    match features.iter().rev().find(|feature| tag_of(feature) == tag) {
        Some(feature) => !feature.starts_with('-') && !feature.ends_with("=0"),
        None => default_on(tag),
    }
}

/// `features` with `tag` on or off. What is as it would be by itself is not written down.
fn with(features: &[String], tag: &str, on: bool) -> Vec<String> {
    let mut out: Vec<String> = features.iter().filter(|feature| tag_of(feature) != tag).cloned().collect();
    if on != default_on(tag) {
        out.push(if on { tag.to_string() } else { format!("-{tag}") });
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde_json::{Value, json};

    use super::{is_on, with};
    use crate::places::testing::{chord, element, enter, found, go, key, press, rect, steps, window};
    use crate::testing::TestApp;

    /// Edit with "hoho" typed and the caret in it.
    fn open() -> TestApp {
        let mut t = window();
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        key(&mut t, "t", json!({}));
        chord(&mut t, "a");
        t.ok("ui.text", json!({"text": "hoho"}));
        t.frames(4);
        t
    }

    /// With the caret in a line Properties shows only what belongs to the line, and none of it is a change of the font.
    #[test]
    fn a_line_shows_its_own_settings_and_leaves_the_font_alone() {
        let mut t = open();
        let before = steps(&t);
        for name in ["Duplicate Line", "Line spacing", "Reset Weight", "Show Features", "Top to bottom"] {
            element(&mut t, name);
        }
        assert!(found(&mut t, "Left sidebearing").is_none());
        press(&mut t, "Right to left");
        enter(&mut t, "Line spacing", "150");
        assert_eq!(steps(&t), before);
    }

    /// The features of the first line on the canvas.
    fn features(t: &mut TestApp) -> Value {
        let app = &mut t.app;
        let mut places = app.places.take().unwrap();
        let out = places.with(app, false, |place, _| crate::places::frame::work::whole("edit", place)).unwrap();
        app.places = Some(places);
        out["texts"]["texts"][0]["features"].clone()
    }

    /// A chip has the same width on and off, so that the chips after it stay where they are.
    #[test]
    fn a_chip_switches_a_feature_of_the_line_and_keeps_its_width() {
        let mut t = open();
        t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": "ss01", "code": "sub n by o;"}}));
        t.frames(4);
        let before = rect(&mut t, "Stylistic Set 1");
        let off = found(&mut t, "Reset Features");
        press(&mut t, "Stylistic Set 1");
        assert_eq!(rect(&mut t, "Stylistic Set 1"), before);
        assert_eq!(found(&mut t, "Reset Features"), off);
        assert_eq!(features(&mut t), json!(["ss01"]));
        press(&mut t, "Reset Features");
        assert_eq!(features(&mut t), json!([]));
    }

    #[test]
    fn only_what_differs_from_the_usual_is_written_down() {
        let off = with(&[], "liga", false);
        assert_eq!(off, ["-liga"]);
        assert!(!is_on(&off, "liga") && is_on(&off, "kern") && !is_on(&off, "smcp"));
        assert!(is_on(&[], "locl") && !is_on(&[], "aalt") && !is_on(&["ss01".into(), "-ss01".into()], "ss01"));
        assert!(with(&off, "liga", true).is_empty());
        assert_eq!(with(&["aalt=2".into()], "smcp", true), ["aalt=2", "smcp"]);
    }
}
