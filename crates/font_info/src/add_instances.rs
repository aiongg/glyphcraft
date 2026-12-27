//! 23.4.2 Add Instances: evenly spaced instances between the masters, a number of them for each axis.

use std::collections::{HashMap, HashSet};

use egui::{Sense, Ui, vec2};
use glyphcraft_kit::controls::{check, words};
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::{listing, note, row};

use crate::exports::{WEIGHTS, WIDTHS, is_static};
use crate::sheet::batch;

/// The most instances added at once.
const MOST: usize = 200;

const WEIGHT: &str = "wght";
const WIDTH: &str = "wdth";
/// The index of the normal width in [`WIDTHS`].
const NORMAL_WIDTH: usize = 4;
/// Two places closer than this are one.
const SAME: f64 = 1e-4;

#[derive(Default)]
pub struct AddInstances {
    /// How many instances an axis gets, by its tag; one that is missing gets as many as the masters have places on it.
    counts: HashMap<String, usize>,
    /// The places on the weight axis are chosen by the stem of n.
    even: bool,
    ends: Asked,
    between: Asked,
    /// The places at which that stem grows by the same number of units, from the lightest master to the boldest.
    evenly: Option<Vec<f64>>,
    /// Every place has an instance already.
    none: bool,
}

/// A step on an axis.
struct Step {
    place: f64,
    /// The number people see there.
    seen: f64,
    /// The weight, width or slope it is called by; `None` where the number says it.
    word: Option<&'static str>,
    /// Whether the number is the one the word stands for.
    exact: bool,
}

/// An instance as it will be.
struct New {
    name: String,
    place: Vec<f64>,
    weight: u16,
    width: usize,
}

impl Part for AddInstances {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        for (at, axis) in font.axes.iter().enumerate() {
            ui.push_id(axis.id, |ui| {
                row(ui, &axis.name, |ui| {
                    let now = self.count(font, at);
                    if let Some(count) = Num::new(&axis.name, now as f64).show(ui, 64.0) {
                        self.counts.insert(axis.tag.clone(), count.round().clamp(1.0, MOST as f64) as usize);
                    }
                    let places = places(font, at);
                    if let (Some(first), Some(last)) = (places.first(), places.last()) {
                        let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
                        let mapping = axes::mapping(font, at);
                        let [first, last] = [first, last].map(|end| tidy(mapping.to_user(*end)));
                        words(ui, place, &format!("from {first} to {last}"), Look::of(ui).quiet);
                    }
                });
            });
        }
        self.even_stems(ui, cx, font);
        ui.add_space(gap::S);
        let (new, there) = self.new_ones(font);
        self.none = new.is_empty();
        let look = Look::of(ui);
        let say = |ui: &mut Ui, text: &str, colour| {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words(ui, place, text, colour);
        };
        let count = match new.len() {
            MOST.. => format!("{MOST} instances, the most that can be added at once"),
            1 => "1 new instance".to_owned(),
            n => format!("{n} new instances"),
        };
        say(ui, &if there == 0 { count } else { format!("{count}. {there} already there") }, look.quiet);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (list, height) = listing(ui, size::CONTROL, new.len());
        list.show_rows(ui, height, new.len(), |ui, rows| {
            for new in rows.filter_map(|at| new.get(at)) {
                let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                words(ui, place, &new.name, look.text);
            }
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || !self.none && (!self.even || self.evenly.is_some())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(font) = cx.font().filter(|_| button == "Add") else { return true };
        let tags: Vec<String> = font.axes.iter().map(|axis| axis.tag.clone()).collect();
        let (new, _) = self.new_ones(font);
        cx.work(move |session, _, _| {
            let step = |new: &New| {
                let place: serde_json::Map<String, Value> = tags.iter().cloned().zip(new.place.iter().map(|value| json!(value))).collect();
                ("font.instance.add", json!({"styleName": new.name, "axes": place, "weightClass": new.weight, "widthClass": new.width}))
            };
            batch(session, "Add Instances", new.iter().map(step).collect()).err()
        });
        true
    }
}

impl AddInstances {
    fn count(&self, font: &Font, axis: usize) -> usize {
        let stated = font.axes.get(axis).and_then(|axis| self.counts.get(&axis.tag)).copied();
        stated.unwrap_or_else(|| places(font, axis).len()).clamp(1, MOST)
    }

    /// The row Even Stems, where the weight axis gets instances between its ends; asks the engine for their places.
    fn even_stems(&mut self, ui: &mut Ui, cx: &Cx<'_>, font: &Font) {
        self.evenly = None;
        let Some(axis) = font.axes.iter().position(|axis| axis.tag == WEIGHT) else { return };
        let (ends, count) = (places(font, axis), self.count(font, axis));
        let (Some(first), Some(last)) = (ends.first().copied(), ends.last().copied()) else { return };
        if count < 3 || first == last {
            self.even = false;
            return;
        }
        row(ui, "", |ui| {
            if let Some(on) = check(ui, "Even Stems", self.even) {
                self.even = on;
            }
        });
        if !self.even {
            return;
        }
        let at_ends = json!({"glyph": "n", "axis": WEIGHT, "at": [first, last]});
        let thickness = self.ends.get(ui, cx, "interpolation.stems", &at_ends).filter(|answer| *answer.asked == at_ends);
        let thickness = thickness.map(|answer| numbers(&answer, "stems", "width"));
        let steps = |thin: f64, thick: f64| -> Vec<f64> {
            let step = (thick - thin) / count.saturating_sub(1) as f64;
            (1..count.saturating_sub(1)).map(|at| thin + step * at as f64).collect()
        };
        let failed = match thickness.as_deref() {
            Some([Some(thin), Some(thick)]) => {
                let wanted = json!({"glyph": "n", "axis": WEIGHT, "widths": steps(*thin, *thick)});
                let found = self.between.get(ui, cx, "interpolation.stems", &wanted).filter(|answer| *answer.asked == wanted);
                let found = found.map(|answer| numbers(&answer, "places", "at"));
                let all = found.as_ref().map(|found| found.iter().copied().collect::<Option<Vec<f64>>>());
                self.evenly = all.clone().flatten().map(|between| std::iter::once(first).chain(between).chain([last]).collect());
                matches!(all, Some(None)) || self.between.refused().is_some()
            }
            Some(_) => true,
            None => self.ends.refused().is_some(),
        };
        if failed {
            note(ui, "The stem of n can’t be measured in every style. Draw n in all masters first.", Look::of(ui).bad);
        }
    }

    /// The instances that would be added, and how many places have one already.
    fn new_ones(&self, font: &Font) -> (Vec<New>, usize) {
        let steps: Vec<Vec<Step>> = (0..font.axes.len()).map(|axis| self.steps(font, axis)).collect();
        let mut all: Vec<Vec<&Step>> = vec![Vec::new()];
        for steps in &steps {
            let mut longer: Vec<Vec<&Step>> = Vec::new();
            for place in &all {
                // One axis after the other, so that the list never grows far beyond what is added.
                let room = MOST.saturating_mul(2).saturating_sub(longer.len());
                longer.extend(steps.iter().take(room).map(|step| place.iter().copied().chain([step]).collect::<Vec<&Step>>()));
            }
            all = longer;
        }
        let place_of = |instance: &glyphcraft_kit::engine::model::Instance| {
            (0..font.axes.len()).map(|at| instance.location.design(&font.axes, at)).collect::<Vec<f64>>()
        };
        let taken: Vec<Vec<f64>> = font.instances.iter().filter(|instance| is_static(instance)).map(place_of).collect();
        let before = all.len();
        all.retain(|new| !taken.iter().any(|place| place.iter().zip(new).all(|(there, step)| (there - step.place).abs() < SAME)));
        let there = before.saturating_sub(all.len());
        let mut names: HashSet<String> = font.instances.iter().map(|instance| instance.name.clone()).collect();
        let mut new = Vec::new();
        for steps in all.into_iter().take(MOST) {
            let name = [false, true].map(|exact| called(font, &steps, exact));
            let [_, exact] = &name;
            let numbered = (2..=names.len().saturating_add(2)).map(|n| format!("{exact} {n}"));
            let name = name.iter().cloned().chain(numbered).find(|name| !names.contains(name)).unwrap_or_default();
            names.insert(name.clone());
            let class = |tag: &str| font.axes.iter().zip(&steps).find(|(axis, _)| axis.tag == tag).map(|(_, step)| step.seen);
            new.push(New {
                name,
                place: steps.iter().map(|step| step.place).collect(),
                weight: class(WEIGHT).map_or(400, weight_of),
                width: class(WIDTH).map_or(NORMAL_WIDTH, width_of).saturating_add(1),
            });
        }
        (new, there)
    }

    /// The steps on an axis: its ends are where the masters are, the others where the number people see is a round one.
    fn steps(&self, font: &Font, axis: usize) -> Vec<Step> {
        let ends = places(font, axis);
        let tag = font.axes.get(axis).map_or("", |axis| axis.tag.as_str());
        let places = self.evenly.clone().filter(|_| tag == WEIGHT).unwrap_or_else(|| spaced(&ends, self.count(font, axis)));
        let mapping = axes::mapping(font, axis);
        let seen: Vec<f64> = places.iter().map(|place| mapping.to_user(*place)).collect();
        let apart = seen.iter().zip(seen.iter().skip(1)).map(|(a, b)| (a - b).abs()).fold(f64::INFINITY, f64::min);
        let digits = [1.0, 10.0, 100.0].into_iter().find(|digits| 1.0 / digits <= apart / 4.0).unwrap_or(1000.0);
        let long = ends.first().zip(ends.last()).is_some_and(|(first, last)| last - first >= 10.0);
        let fine = if long { 1e3 } else { 1e5 };
        let mut steps: Vec<Step> = Vec::new();
        for (place, seen) in places.into_iter().zip(seen) {
            let round = (seen * digits).round() / digits;
            let there = (mapping.to_design(round) * fine).round() / fine;
            // Where the scale people see stands still or jumps, a round number is somewhere else.
            let agrees = !ends.contains(&place) && (mapping.to_user(there) - round).abs() < 0.5 / digits;
            let step = if agrees {
                Step { place: there, seen: round, word: None, exact: false }
            } else {
                Step { place, seen: tidy(seen), word: None, exact: false }
            };
            if steps.last().is_none_or(|last| (last.place - step.place).abs() >= SAME) {
                steps.push(step);
            }
        }
        let word = |seen: f64| -> Option<(&'static str, bool)> {
            match tag {
                WEIGHT => {
                    let class = weight_of(seen);
                    let (near, name) = WEIGHTS.iter().min_by_key(|(near, _)| near.abs_diff(class))?;
                    Some((*name, f64::from(*near) == seen))
                }
                WIDTH => WIDTHS.get(width_of(seen)).map(|(name, near)| (*name, *near == seen)),
                "ital" | "slnt" => Some(if seen == 0.0 { ("", true) } else { ("Italic", false) }),
                _ => None,
            }
        };
        let words: Vec<Option<(&str, bool)>> = steps.iter().map(|step| word(step.seen)).collect();
        for (step, own) in steps.iter_mut().zip(&words) {
            let Some((name, exact)) = own else { continue };
            // Of several steps nearest to one name, only the step right at it has the name; the others go by their number.
            let sharing = words.iter().flatten().filter(|(other, _)| other == name).count();
            step.word = (*exact || sharing == 1).then_some(name);
            step.exact = *exact;
        }
        steps
    }
}

/// The number `key` of each entry of the list `list` of an answer.
fn numbers(answer: &Value, list: &str, key: &str) -> Vec<Option<f64>> {
    answer.get(list).and_then(Value::as_array).into_iter().flatten().map(|one| one.get(key)?.as_f64()).collect()
}

/// The places of the masters on an axis, from the lowest.
fn places(font: &Font, axis: usize) -> Vec<f64> {
    let mut places: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, axis)).filter(|place| place.is_finite()).collect();
    places.sort_by(f64::total_cmp);
    places.dedup();
    places
}

/// `count` places at the same distance from each other, from the first of `places` to the last.
fn spaced(places: &[f64], count: usize) -> Vec<f64> {
    let (Some(first), Some(last)) = (places.first().copied(), places.last().copied()) else { return vec![0.0] };
    if count < 2 || first == last {
        return vec![first];
    }
    let between = count.saturating_sub(1);
    let step = (last - first) / between as f64;
    (0..between).map(|at| first + step * at as f64).chain([last]).collect()
}

/// A number as people read it.
fn tidy(number: f64) -> f64 {
    (number * 1000.0).round() / 1000.0
}

fn weight_of(seen: f64) -> u16 {
    seen.round().clamp(1.0, 1000.0) as u16
}

/// The index in [`WIDTHS`] of the class nearest to a width in percent.
fn width_of(seen: f64) -> usize {
    let near = WIDTHS.iter().enumerate().min_by(|(_, a), (_, b)| (a.1 - seen).abs().total_cmp(&(b.1 - seen).abs()));
    near.map_or(NORMAL_WIDTH, |(at, _)| at)
}

/// The style name of a place. With `exact` only a step right at the number of its word has the word, the others have the number.
fn called(font: &Font, steps: &[&Step], exact: bool) -> String {
    let (mut first, mut middle, mut last, mut rest) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (axis, step) in font.axes.iter().zip(steps) {
        let number = step.seen;
        let word = step.word.filter(|_| !exact || step.exact);
        let or_number = || word.map_or_else(|| format!("{} {number}", axis.name), str::to_owned);
        match axis.tag.as_str() {
            WEIGHT if word == Some("Regular") => {}
            WEIGHT => last.push(word.map_or_else(|| number.to_string(), str::to_owned)),
            WIDTH if word.is_some_and(|word| WIDTHS.get(NORMAL_WIDTH).is_some_and(|(normal, _)| *normal == word)) => {}
            WIDTH => middle.push(or_number()),
            "opsz" => first.push(format!("{number}pt")),
            "ital" | "slnt" if word == Some("") => {}
            "ital" | "slnt" => rest.push(or_number()),
            _ => middle.push(or_number()),
        }
    }
    if last.is_empty() && middle.is_empty() && rest.is_empty() {
        last.push("Regular".to_owned());
    }
    [first, middle, last, rest].into_iter().flatten().collect::<Vec<String>>().join(" ")
}
