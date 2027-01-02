//! 23.4.2 Add Instances: evenly spaced instances between the masters, a number of them for each axis.

use std::collections::{HashMap, HashSet};

use egui::Ui;
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Label, Part, Room, Value, gap, json, own, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::{NameGrid, Named, Tabs, axis_line, warning};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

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
    /// That stem is asked for, and its places are not there yet or can't be found.
    lacks_stems: bool,
    /// How many instances the button adds, and whether there would be more.
    adds: usize,
    more: bool,
}

/// Whether the weights can go by the stem of n, whether they do, and whether it can't be measured in every master.
struct Stems {
    can: bool,
    on: bool,
    failed: bool,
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

/// The instances of all places.
#[derive(Default)]
struct Places {
    /// All of them by name, also those the font has.
    names: Vec<Named>,
    new: Vec<New>,
    /// There are more than can be added at once.
    more: bool,
    /// The steps of the last axis that has several: so many names belong into one line.
    columns: usize,
}

/// An instance as it will be.
#[derive(Clone)]
struct New {
    name: String,
    place: Vec<f64>,
    weight: u16,
    width: usize,
}

impl Part for AddInstances {
    fn room(&self) -> Room {
        Room::Size([400.0, 520.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        // The dots stand where the stems say.
        let stems = self.stems(ui, cx, font);
        for (at, axis) in font.axes.iter().enumerate() {
            ui.push_id(axis.id, |ui| {
                let name = crate::axes::shown_name(&axis.tag, &axis.name);
                row(ui, own(name), |ui| {
                    if let Some(count) = Num::new(own(name), self.count(font, at) as f64).show(ui, size::FIELD) {
                        self.counts.insert(axis.tag.clone(), count.round().clamp(1.0, MOST as f64) as usize);
                        ui.ctx().request_repaint();
                    }
                    let places = places(font, at);
                    if let (Some(first), Some(last)) = (places.first(), places.last()) {
                        let mapping = axes::mapping(font, at);
                        let [from, to] = [first, last].map(|end| tidy(mapping.to_user(*end)).to_string().replace('-', "−"));
                        let long = last - first;
                        let share = |step: &Step| if long > 0.0 { ((step.place - first) / long) as f32 } else { 0.0 };
                        axis_line(ui, [&from, &to], &self.steps(font, at).iter().map(share).collect::<Vec<f32>>());
                    }
                });
            });
        }
        if let Some(stems) = stems {
            row(ui, "Steps", |ui| {
                let off: &[usize] = if stems.can { &[] } else { &[1] };
                if let Some(chosen) = Tabs::new("Steps", &["Even", "Even stems"], usize::from(stems.on)).fitted().off(off).show(ui) {
                    self.even = chosen == 1;
                    ui.ctx().request_repaint();
                }
                if stems.failed {
                    warning(ui, "No stem of n in every master");
                }
            });
        }
        ui.add_space(gap::s());
        let all = self.places(font);
        NameGrid::new("Instances", &all.names).columns(all.columns).show(ui);
        if (self.adds, self.more) != (all.new.len(), all.more) {
            (self.adds, self.more) = (all.new.len(), all.more);
            // The button says how many.
            ui.ctx().request_repaint();
        }
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if self.more {
            warning(ui, glyphcraft_kit::fill!("At most {most} at once", most = MOST));
        }
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        (button == "Add" && self.adds > 0).then(|| glyphcraft_kit::fill!("Add {adds}", adds = self.adds))
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || self.adds > 0 && !self.lacks_stems
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(font) = cx.font().filter(|_| button == "Add") else { return true };
        let tags: Vec<String> = font.axes.iter().map(|axis| axis.tag.clone()).collect();
        let new = self.places(font).new;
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

    /// The choice of even stems, for a font with a weight axis. While it is on, the engine is asked for the places.
    fn stems(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font) -> Option<Stems> {
        (self.evenly, self.lacks_stems) = (None, false);
        let axis = font.axes.iter().position(|axis| axis.tag == WEIGHT)?;
        let (ends, count) = (places(font, axis), self.count(font, axis));
        let (first, last) = (ends.first().copied()?, ends.last().copied()?);
        let can = count > 2 && first != last;
        let on = self.even && can;
        if !on {
            return Some(Stems { can, on, failed: false });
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
        self.lacks_stems = self.evenly.is_none();
        Some(Stems { can, on, failed })
    }

    /// The instances of all places, and which of them would be added.
    fn places(&self, font: &Font) -> Places {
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
        let taken: Vec<(Vec<f64>, &str)> = font
            .instances
            .iter()
            .filter(|instance| is_static(instance))
            .map(|instance| ((0..font.axes.len()).map(|at| instance.location.design(&font.axes, at)).collect(), instance.name.as_str()))
            .collect();
        let has = |new: &[&Step]| {
            let same = |place: &[f64]| place.iter().zip(new).all(|(there, step)| (there - step.place).abs() < SAME);
            taken.iter().find(|(place, _)| same(place)).map(|(_, name)| (*name).to_owned())
        };
        let mut names: HashSet<String> = font.instances.iter().map(|instance| instance.name.clone()).collect();
        let columns = steps.iter().rev().map(Vec::len).find(|count| *count > 1).unwrap_or_default();
        let mut found = Places { columns, ..Places::default() };
        for steps in all {
            if let Some(name) = has(&steps) {
                found.names.push(Named { name, there: true });
                continue;
            }
            if found.new.len() >= MOST {
                found.more = true;
                break;
            }
            let name = [false, true].map(|exact| called(font, &steps, exact));
            let [_, exact] = &name;
            let numbered = (2..=names.len().saturating_add(2)).map(|n| format!("{exact} {n}"));
            let name = name.iter().cloned().chain(numbered).find(|name| !names.contains(name)).unwrap_or_default();
            names.insert(name.clone());
            found.names.push(Named { name: name.clone(), there: false });
            let class = |tag: &str| font.axes.iter().zip(&steps).find(|(axis, _)| axis.tag == tag).map(|(_, step)| step.seen);
            found.new.push(New {
                name,
                place: steps.iter().map(|step| step.place).collect(),
                weight: class(WEIGHT).map_or(400, weight_of),
                width: class(WIDTH).map_or(NORMAL_WIDTH, width_of).saturating_add(1),
            });
        }
        found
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
