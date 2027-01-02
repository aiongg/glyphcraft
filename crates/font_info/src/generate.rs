//! 23.5.2 Generate Instances: which instances open as fonts of their own.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use egui::Ui;
use glyphcraft_kit::dialog::rows_apart;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Label, Part, Room, Value, json, plain, size, t};
use glyphcraft_widgets::blocks::{Count, Drawn, Entry, Fill, GlyphStrip, PickList, Rows, Sample, Sign, headline, headline_quiet, sample};
use glyphcraft_widgets::{Asked, sample_word};

use crate::exports::is_static;
use crate::sheet::warnings;

/// How many letters a sentence names.
const NAMED: usize = 12;
/// The most instances that are shown with a word.
const DRAWN: usize = 200;

/// The word of one instance, read once from its answer.
#[derive(Default)]
struct Word {
    asked: Asked,
    from: Option<Rc<Value>>,
    word: Option<Sample>,
}

#[derive(Default)]
pub struct Generate {
    /// The instances to tick, by their places in the font; at first the active ones.
    list: Option<PickList>,
    words: BTreeMap<usize, Word>,
    matching: Asked,
}

fn places(font: &Font) -> Vec<usize> {
    font.instances.iter().enumerate().filter(|(_, instance)| is_static(instance)).map(|(at, _)| at).collect()
}

fn listed(names: &[&str]) -> String {
    let shown = names.get(..NAMED).unwrap_or(names);
    match names.len().saturating_sub(shown.len()) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

fn list(font: &Font) -> PickList {
    let entries = places(font).into_iter().filter_map(|at| {
        let name = font.instances.get(at)?.name.clone();
        Some(Entry { id: at.to_string(), count: Count::Words(name.clone()), name, ..Entry::default() })
    });
    let active = places(font).into_iter().filter(|at| font.instances.get(*at).is_some_and(|one| one.exports)).map(|at| at.to_string());
    PickList::new(entries.collect()).rows(Rows::Sample).row_ticks().marked_by_keys().plain_end().ticking(active)
}

/// The glyphs that will be empty, as letters.
fn signs(font: &Font, names: &[&str]) -> Vec<Sign> {
    let sign = |name: &&str| {
        let letter = font.glyph(name).and_then(|glyph| glyph.unicodes.first()).and_then(|code| char::from_u32(*code));
        let letter = letter.filter(|letter| !letter.is_control() && !letter.is_whitespace()).map(String::from).unwrap_or_default();
        Sign { letter, name: (*name).to_owned(), there: true, note: t("Masters don’t match").to_owned(), bad: true }
    };
    names.iter().map(sign).collect()
}

impl Part for Generate {
    fn room(&self) -> Room {
        Room::Wide(400.0)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        let all = places(font);
        if all.is_empty() {
            return headline_quiet(ui, "No instances");
        }
        let names = sample_word::names(font);
        for at in all.iter().take(DRAWN) {
            let Some(instance) = font.instances.get(*at) else { continue };
            let location: BTreeMap<&str, f64> =
                font.axes.iter().map(|axis| axis.tag.as_str()).zip(instance.location.in_order(&font.axes).iter().copied()).collect();
            let own = self.words.entry(*at).or_default();
            let Some(answer) = own.asked.get(ui, cx, "font.glyphOutlines", &json!({ "glyphs": names, "location": location })) else { continue };
            if !own.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
                own.word = Some(sample_word::read(&names, font.units_per_em, &answer));
                own.from = Some(answer.value);
            }
        }
        let answer = self.matching.get(ui, cx, "interpolation.checkCompatibility", &json!({}));
        let empty: Vec<&str> =
            answer.as_ref().and_then(|answer| answer.get("incompatible")?.as_array()).into_iter().flatten().filter_map(Value::as_str).collect();
        let foot = if empty.is_empty() { 0.0 } else { size::control() + 2.0 * rows_apart() + GlyphStrip::height(1) };
        let shown = self.list.take().unwrap_or_else(|| list(font)).leaving(foot);
        let shown = self.list.insert(shown);
        let words = &self.words;
        let mut picture = |ui: &mut Ui, entry: &Entry| {
            sample(ui, entry.id.parse::<usize>().ok().and_then(|at| words.get(&at)).and_then(|own| own.word.as_ref()));
        };
        shown.show(ui, Fill::default().picture(&mut picture));
        if !empty.is_empty() {
            headline(ui, "Empty", &Count::Number(empty.len() as u64));
            GlyphStrip::new(&signs(font, &empty)).lines(1).show_large(ui, Drawn::of(cx));
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Open" || self.list.as_ref().is_some_and(|list| !list.ticked().is_empty())
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let ticked = self.list.as_ref()?.ticked().len();
        (button == "Open" && ticked > 0).then(|| glyphcraft_kit::fill!("Open {ticked}", ticked))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(list) = self.list.take().filter(|_| button == "Open") else { return true };
        let ticked: BTreeSet<usize> = list.ticked().iter().filter_map(|id| id.parse().ok()).collect();
        cx.work(move |session, _, _| match session.execute("file.generateInstances", &json!({"instances": ticked, "emptyMismatched": true})) {
            Ok(answer) => {
                let made = answer.get("documents").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let empty: BTreeSet<&str> = made.iter().filter_map(|one| one.get("empty")?.as_array()).flatten().filter_map(Value::as_str).collect();
                let mut said = vec![match made.len() {
                    1 => "1 font opened. It isn’t saved yet.".to_owned(),
                    n => format!("{n} fonts opened. They aren’t saved yet."),
                }];
                if !empty.is_empty() {
                    said.push(format!("Empty and marked red: {}.", listed(&empty.into_iter().collect::<Vec<_>>())));
                }
                said.extend(Some(warnings(&answer)).filter(|words| !words.is_empty()));
                Some(said.join(" "))
            }
            Err(e) => Some(plain(&e)),
        });
        true
    }

    fn closed(&mut self, _: &Cx<'_>) {
        self.list = None;
    }
}
