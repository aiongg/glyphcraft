//! What the row of a change says, and how it draws the glyphs of both fonts.

use std::sync::Arc;

use egui::{Color32, Rect, Ui};

use super::found::{About, EXPORTED, Fact, Kind, Letter, NOT_EXPORTED, Pair};
use super::kerning::{DOWN, signed};
use super::{Answer, Compare, CompareWords};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::{Way, number};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::store::Drawn;
use crate::places::shared::weights::Weight;
use crate::places::tokens::Look;

/// The room of the two pictures: the other font's glyph, then the font's own.
pub const PICTURES: f32 = 56.0;
/// The size of the glyphs, in points per em, and how far one may reach out of its room.
const SIZE: f32 = 24.0;
const OVER: f32 = 1.0;
/// How far two widths lie apart that count as different, in units.
const APART: f64 = 0.5;
/// Most characters of a value in the row; the tooltip has all of it.
const SHORT: usize = 14;

/// The words of a row: what differs, the values or the master where it does, and what the tooltip says: whose change it
/// is.
pub struct Told {
    pub name: String,
    pub quiet: String,
    pub tip: String,
}

impl About {
    fn title(self, words: &CompareWords) -> &str {
        match self {
            About::Name => words.names.as_str(),
            About::Height => words.heights.as_str(),
            About::Weight => words.masters.as_str(),
            About::Style => words.styles.as_str(),
            About::Feature => words.features.as_str(),
            About::Class => words.classes.as_str(),
            About::Code => words.code.as_str(),
        }
    }
}

/// In what a glyph differs, what says most first.
fn kinds(letter: &Letter, words: &CompareWords) -> String {
    let what = letter.what;
    let all = [
        (what.drawn, words.outline.as_str()),
        (what.moved, words.height.as_str()),
        (what.space, words.spacing.as_str()),
        (what.parts, words.components.as_str()),
        (what.anchors, words.anchors.as_str()),
        (what.codes, words.codes.as_str()),
    ];
    match letter.kind {
        Kind::New => words.new.as_str().to_string(),
        Kind::Gone => words.missing.as_str().to_string(),
        _ => all.into_iter().filter(|(on, _)| *on).map(|(_, words)| words).collect::<Vec<_>>().join(", "),
    }
}

fn short(text: &str) -> String {
    if text.chars().count() > SHORT { text.chars().take(SHORT).chain(['…']).collect() } else { text.to_string() }
}

/// The weight of the other font that goes with the held one.
pub fn weight_there(answer: &Answer, cx: &PlaceCx<'_>) -> Option<Weight> {
    cx.view.weight().and_then(|weight| answer.other.weight(weight, &answer.found.masters))
}

/// The names of the masters `ids`, in the order of the font.
fn masters<'a>(cx: &PlaceCx<'_>, ids: impl Iterator<Item = &'a str> + Clone) -> Vec<String> {
    let font = &cx.view.doc.font;
    font.masters.iter().filter(|m| ids.clone().any(|id| id == m.id)).map(|m| font.master_name(m).to_string()).collect()
}

impl Compare {
    /// What the row at `nth` says. `there` is the weight of the other font that goes with the held one.
    pub fn told(&self, answer: &Answer, nth: usize, there: Option<&Weight>, cx: &PlaceCx<'_>, words: &CompareWords) -> Option<Told> {
        if let Some(letter) = answer.letter(nth) {
            return Some(told_glyph(answer, letter, there, cx, words));
        }
        if let Some(pair) = answer.pair(nth) {
            return Some(self.told_pair(answer, pair, cx, words));
        }
        answer.fact(nth).map(|fact| told_fact(fact, words, &cx.app.tongue))
    }

    fn told_pair(&self, answer: &Answer, pair: &Pair, cx: &PlaceCx<'_>, words: &CompareWords) -> Told {
        let held = cx.view.weight().and_then(|w| w.drawn.as_deref());
        let at = masters(cx, pair.values.iter().map(|v| v.master.as_str()));
        let here = pair.values.iter().find(|v| held.is_none_or(|id| v.master == id));
        let show = |value: Option<f64>| value.map_or_else(|| "–".to_string(), signed);
        let quiet = match (here, at.first()) {
            (Some(v), _) => format!("{} \u{2192} {}", show(v.then), show(v.now)),
            (None, first) => first.cloned().unwrap_or_default(),
        };
        let mut tip = self.pair_name(answer, &cx.view, pair, words);
        if at.len() < answer.found.masters.len() {
            tip = format!("{tip}  {}", at.join(", "));
        }
        Told { name: words.kerning.as_str().to_string(), quiet, tip }
    }

    /// Draws both glyphs, or both pairs, of the row at `nth` in `room`.
    pub fn draw(&self, ui: &Ui, room: Rect, answer: &Answer, nth: usize, there: Option<&Weight>, cx: &PlaceCx<'_>) {
        let look = &Look::of(ui);
        // The other font stands first, as one reads.
        let (left, right) = room.split_left_right_at_x(room.center().x);
        let (then, now) = (Way::of(room).rect(left), Way::of(room).rect(right));
        let em = cx.view.em() as f32;
        let painter = ui.painter();
        if let Some(letter) = answer.letter(nth) {
            let glyph = |drawn: &Drawn, room: Rect, colour: Color32| {
                let cell = Cell { room: room.shrink(1.0), base: room.center().y + SIZE * DOWN, scale: SIZE / em };
                let (at, scale) = cell::stand(drawn, cell, OVER);
                cx.ink.letter(painter, drawn, at, scale, colour);
            };
            if let Some((name, weight)) = letter.there.as_deref().zip(there) {
                glyph(&answer.other.letter(weight, name), then, look.between);
            }
            if letter.here {
                glyph(&cx.view.get(&letter.name), now, look.ink);
            }
        } else if let Some(pair) = answer.pair(nth) {
            let [old, new] = self.both_pairs(answer, &cx.view, there, pair);
            old.draw(painter, cx.ink, (then.shrink(1.0), SIZE / em, em), look.between);
            new.draw(painter, cx.ink, (now.shrink(1.0), SIZE / em, em), look.ink);
        }
    }

    /// What the menu of the row at `nth` says before one takes the change over: the glyphs that come along, how many are
    /// made of it, and those that get their group back.
    pub fn before(&mut self, nth: usize, cx: &PlaceCx<'_>, words: &CompareWords) -> Vec<String> {
        const NAMED: usize = 12;
        let list = |names: &mut dyn Iterator<Item = String>| {
            let mut named: Vec<String> = names.take(NAMED + 1).collect();
            if named.len() > NAMED {
                named.truncate(NAMED);
                named.push("…".to_string());
            }
            named.join(" ")
        };
        let mut told = Vec::new();
        let there: Option<Arc<str>> = self.answer.as_ref().and_then(|a| a.letter(nth)).and_then(|l| l.there.clone());
        if let Some(plan) = there.and_then(|there| self.plan(&there, cx)) {
            if !plan.along.is_empty() {
                told.push(words.along.fill(&[("names", list(&mut plan.along.iter().cloned()).as_str())]));
            }
            if !plan.follow.is_empty() {
                told.push(words.follow.fill(&[("n", cx.app.tongue.count(plan.follow.len()).as_str())]));
            }
        }
        if let Some((answer, pair)) = self.answer.as_ref().and_then(|a| Some((a, a.pair(nth)?))) {
            let back = self.regrouped(answer, pair);
            if !back.is_empty() {
                told.push(words.regrouped.fill(&[("names", list(&mut back.iter().map(|n| cx.view.doc.show(n))).as_str())]));
            }
        }
        told
    }

    /// Where the change at `nth` is worked on.
    pub fn leads(&self, answer: &Answer, nth: usize, cx: &PlaceCx<'_>) -> Option<Lead> {
        if let Some(letter) = answer.letter(nth) {
            let held = cx.view.weight().and_then(|w| w.drawn.as_ref());
            let master = letter.masters.first().filter(|_| held.is_some_and(|id| !letter.masters.contains(id)));
            return letter.here.then(|| Lead::Glyph { name: Arc::clone(&letter.name), master: master.cloned() });
        }
        if let Some(pair) = answer.pair(nth) {
            return self.pair_glyphs(answer, pair).map(Lead::Pair);
        }
        answer.fact(nth).map(|fact| match fact.about {
            About::Name => Lead::Info,
            About::Height | About::Weight | About::Style => Lead::Masters,
            About::Feature | About::Class | About::Code => Lead::Features,
        })
    }
}

/// Where one works on a change.
#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    /// The glyph, at this master when it is the same at the held one.
    Glyph {
        name: Arc<str>,
        master: Option<String>,
    },
    Pair([Arc<str>; 2]),
    Info,
    Masters,
    Features,
}

impl Lead {
    pub fn title(&self, words: &CompareWords) -> String {
        let title = match self {
            Lead::Glyph { .. } => &words.open_glyph,
            Lead::Pair(_) => &words.open_pair,
            Lead::Info => &words.open_info,
            Lead::Masters => &words.open_masters,
            Lead::Features => &words.open_features,
        };
        title.as_str().to_string()
    }
}

fn told_glyph(answer: &Answer, letter: &Letter, there: Option<&Weight>, cx: &PlaceCx<'_>, words: &CompareWords) -> Told {
    let renamed = letter.there.as_deref().filter(|name| *name != &*letter.name);
    let at = masters(cx, letter.masters.iter().map(String::as_str));
    let held = cx.view.weight().and_then(|w| w.drawn.as_ref());
    let widths = letter
        .there
        .as_deref()
        .zip(there)
        .filter(|_| letter.kind == Kind::Space)
        .map(|(name, weight)| (answer.other.letter(weight, name).width, cx.view.get(&letter.name).width));
    let quiet = match (widths, at.first()) {
        (Some((then, now)), _) if (then - now).abs() > APART => format!("{} \u{2192} {}", number(then.round()), number(now.round())),
        // The same at the master one holds: it differs in this one.
        (_, Some(first)) if held.is_some_and(|id| !letter.masters.contains(id)) => first.clone(),
        _ => renamed.unwrap_or_default().to_string(),
    };
    let mut tip = renamed.map_or_else(|| letter.name.to_string(), |old| format!("{old} \u{2192} {}", letter.name));
    if !at.is_empty() && at.len() < answer.found.masters.len() {
        tip = format!("{tip}  {}", at.join(", "));
    }
    Told { name: kinds(letter, words), quiet, tip }
}

fn told_fact(fact: &Fact, words: &CompareWords, t: &Tongue) -> Told {
    let show = |value: &Option<String>| match (fact.about, value.as_deref()) {
        (_, None) => "–".to_string(),
        (About::Style, Some(EXPORTED)) => words.exported.as_str().to_string(),
        (About::Style, Some(NOT_EXPORTED)) => words.not_exported.as_str().to_string(),
        (_, Some(value)) => value.to_string(),
    };
    let (then, now) = (show(&fact.then), show(&fact.now));
    let tip = format!("{}  {then} \u{2192} {now}", fact.about.title(words));
    if fact.about == About::Style {
        return Told {
            name: words.style.as_str().to_string(),
            quiet: words.style_is.fill(&[("style", fact.what.as_str()), ("value", short(&now).as_str())]),
            tip,
        };
    }
    // The rest are names out of the font.
    let name = match (fact.about, &fact.at) {
        (About::Height, Some(master)) => words.height_at.fill(&[("height", &*t.name(&fact.what)), ("master", master.as_str())]),
        (About::Name, _) => t.name(&fact.what).into_owned(),
        _ => fact.what.clone(),
    };
    Told { name, quiet: short(&now), tip }
}
