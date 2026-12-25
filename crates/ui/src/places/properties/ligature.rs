//! The section Ligature: the letters a glyph joins, the feature that joins them, and that feature in the line on the canvas
//! (`docs/ui-canvas.md` › Ligatures). It is the first section of a ligature, stays on each of its letters while the feature is
//! off in their line, and offers to join letters that are selected with Text.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_model::Features;
use serde_json::{Value, json};

use super::p02_glyph::Way;
use super::p28_groups::down_from;
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::ligature::{LigatureWords, MAKE, MOVED, Span, is_on, with};
use crate::places::edit::texts::TextId;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Button, Choice, Feature, FeatureWords, List, Section, Strip, StripPick, feature_chips, one, row};
use crate::places::proof::effects;

const ASK: &str = "glyph.ligature";
/// The features a ligature can be moved to here. One that is in another keeps it in the list.
const OFFERED: [&str; 2] = ["liga", "dlig"];

/// What the engine is asked about.
#[derive(Clone, Debug, PartialEq)]
enum About {
    Glyph(Arc<str>),
    /// The letters of a line and the place of one of them.
    Beside(Vec<Arc<str>>, usize),
    Letters(Vec<Arc<str>>),
}

impl About {
    fn params(&self) -> Value {
        let names = |letters: &[Arc<str>]| letters.iter().map(|name| Value::from(&**name)).collect::<Vec<Value>>();
        match self {
            About::Glyph(name) => json!({ "glyph": **name }),
            About::Beside(letters, at) => json!({ "letters": names(letters), "at": at }),
            About::Letters(letters) => json!({ "letters": names(letters) }),
        }
    }
}

/// A ligature the font has.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    glyph: Arc<str>,
    letters: Vec<Arc<str>>,
    feature: String,
    /// A rule makes it, and not only its name says so.
    written: bool,
    /// Why its feature can't be changed.
    why: Option<String>,
}

impl Found {
    fn read(reply: &Value) -> Option<Found> {
        let it = reply.get("ligature")?;
        let text = |key: &str| it.get(key).and_then(Value::as_str);
        let letters = it.get("letters")?.as_array()?.iter().filter_map(Value::as_str).map(Arc::from).collect();
        Some(Found {
            glyph: Arc::from(text("glyph")?),
            letters,
            feature: text("feature")?.to_string(),
            written: it.get("written").and_then(Value::as_bool).unwrap_or_default(),
            why: text("why").map(str::to_string),
        })
    }
}

/// An answer, with the font it was read from: its features and the number of its glyphs.
struct Kept {
    font: (u64, Arc<Features>, usize),
    about: About,
    found: Option<Found>,
}

/// What the section keeps from pass to pass.
#[derive(Default)]
pub(super) struct Ligature {
    /// The glyph, and the letters beside it.
    kept: [Option<Kept>; 2],
}

impl Ligature {
    fn ask(&mut self, nth: usize, about: About, cx: &mut PlaceCx<'_>) -> Option<Found> {
        let kept = self.kept.get_mut(nth)?;
        let (id, font) = (cx.view.doc.id, &cx.view.doc.font);
        let same = |(of, features, glyphs): &(u64, Arc<Features>, usize)| {
            *of == id && (cx.changing() || (Arc::ptr_eq(features, &font.features) && *glyphs == font.glyphs.len()))
        };
        if let Some(kept) = kept.as_ref().filter(|kept| kept.about == about && same(&kept.font)) {
            return kept.found.clone();
        }
        let font = (id, Arc::clone(&font.features), font.glyphs.len());
        let found = cx.query(ASK, &about.params()).ok().as_ref().and_then(Found::read);
        *kept = Some(Kept { font, about, found: found.clone() });
        found
    }

    /// The section of a glyph. Nothing shows where it is no ligature and stands beside no letters of one that is off.
    pub fn of_glyph(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, canvas: Option<&mut Canvas>) -> Option<Way> {
        let place = canvas.as_deref().and_then(Canvas::held_row);
        if let Some(found) = self.ask(0, About::Glyph(Arc::clone(name)), cx) {
            return show(ui, cx, &found, canvas.zip(place));
        }
        let (canvas, place) = canvas.zip(place)?;
        let (letters, at) = canvas.held_among()?;
        let found = self.ask(1, About::Beside(letters, at), cx)?;
        let on = is_on(canvas.features_of(place), &found.feature);
        if on { None } else { show(ui, cx, &found, Some((canvas, place))) }
    }

    /// The section of letters that are selected with Text: their ligature, or the button that makes it.
    pub fn of_letters(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, span: &Span, canvas: &mut Canvas) -> Option<Way> {
        let about = match span.letters.as_slice() {
            [] => return None,
            [one] => About::Glyph(Arc::clone(one)),
            many => About::Letters(many.to_vec()),
        };
        // Without a rule there is one to make.
        if let Some(found) = self.ask(0, about, cx).filter(|found| found.written || span.letters.len() == 1) {
            return show(ui, cx, &found, Some((canvas, (span.text, span.row))));
        }
        if span.letters.len() < 2 {
            return None;
        }
        let mut way = None;
        let words = Env::of(ui).words::<LigatureWords>();
        Section::new("glyph.ligature", words.ligature.as_str()).show(ui, cx, |ui, cx| {
            way = from(ui, cx, &words, &span.letters);
            let rect = one(ui);
            if Button::new(words.make.as_str()).icon(Icon::Joined).show(ui, rect).clicked() {
                cx.fire(CommandRef::new(MAKE));
            }
        });
        way
    }
}

/// The row with the letters. Gives the one that was pressed.
fn from(ui: &mut Ui, cx: &PlaceCx<'_>, words: &LigatureWords, letters: &[Arc<str>]) -> Option<Way> {
    let rect = row(ui, words.from.as_str());
    match down_from(ui, rect, |ui| Strip::new("ligature.from", letters).wrap().show(ui, &cx.view, cx.ink)) {
        Some(StripPick::Glyph(name)) => Some(Way::To(name)),
        _ => None,
    }
}

fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>, found: &Found, line: Option<(&mut Canvas, (TextId, usize))>) -> Option<Way> {
    let mut way = None;
    let words = Env::of(ui).words::<LigatureWords>();
    Section::new("glyph.ligature", words.ligature.as_str()).show(ui, cx, |ui, cx| {
        way = from(ui, cx, &words, &found.letters);
        if let Some(to) = feature(ui, &words, found) {
            let params = json!({ "glyph": *found.glyph, "feature": to });
            // Edit switches the new feature on in the line, so that the glyph stays in view.
            if line.is_some() { cx.ask(MOVED, "glyph.setLigatureFeature", params) } else { cx.run("glyph.setLigatureFeature", params) }
        }
        let Some((canvas, (text, row_of))) = line else { return };
        let now = canvas.features_of((text, row_of)).to_vec();
        let doc = std::rc::Rc::clone(&cx.view.doc);
        let tag = found.feature.as_str();
        let chip = Feature { tag, own: effects::own_name(&doc, tag), on: is_on(&now, tag), stale: false };
        let rect = row(ui, words.in_line.as_str());
        let pressed = down_from(ui, rect, |ui| feature_chips(ui, cx, &[chip], &|_, _| {}));
        if pressed.switch.is_some() {
            canvas.set_features(text, row_of, with(&now, tag, !is_on(&now, tag)));
        }
    });
    way
}

/// The list of features. Gives the one that was chosen.
fn feature(ui: &mut Ui, words: &LigatureWords, found: &Found) -> Option<String> {
    let names = Env::of(ui).words::<FeatureWords>();
    let now = &found.feature;
    let other = (!OFFERED.contains(&now.as_str())).then_some(now.as_str());
    let choices: Vec<Choice<String>> = OFFERED
        .into_iter()
        .chain(other)
        .map(|tag| {
            let name = match tag {
                "liga" => names.liga.as_str(),
                "dlig" => names.dlig.as_str(),
                other => other,
            };
            let choice = Choice::new(tag.to_string(), name);
            match &found.why {
                Some(why) if tag != now => choice.off_for(why.as_str()),
                _ => choice,
            }
        })
        .collect();
    let rect = row(ui, words.feature.as_str());
    List::new(words.feature.as_str(), Some(now), &choices).show(ui, rect).filter(|to| to != now)
}
