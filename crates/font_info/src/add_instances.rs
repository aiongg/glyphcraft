//! 23.4.2 Add Instances: evenly spaced instances between the masters, a number of them for each axis.

use std::collections::HashMap;

use egui::{Sense, Ui, vec2};
use glyphcraft_kit::controls::words;
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::{listing, row};

use crate::exports::{WEIGHTS, WIDTHS, is_static};

/// The most instances added at once.
const MOST: usize = 200;

#[derive(Default)]
pub struct AddInstances {
    /// How many instances an axis gets, by its tag; one that is missing gets as many as the masters have places on it.
    counts: HashMap<String, usize>,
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
                        words(ui, place, &format!("from {first} to {last}"), Look::of(ui).quiet);
                    }
                });
            });
        }
        ui.add_space(gap::S);
        let (new, there) = self.new_ones(font);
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

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(font) = cx.font().filter(|_| button == "Add") else { return true };
        let tags: Vec<String> = font.axes.iter().map(|axis| axis.tag.clone()).collect();
        let (new, _) = self.new_ones(font);
        cx.work(move |session, _, _| {
            let step = session.one_step("Add Instances", |session| {
                for new in &new {
                    let place: serde_json::Map<String, Value> = tags.iter().cloned().zip(new.place.iter().map(|value| json!(value))).collect();
                    let params = json!({"styleName": new.name, "axes": place, "weightClass": new.weight, "widthClass": new.width});
                    session.execute("font.instance.add", &params)?;
                }
                Ok(())
            });
            step.err().map(|e| glyphcraft_kit::plain(&e))
        });
        true
    }
}

impl AddInstances {
    fn count(&self, font: &Font, axis: usize) -> usize {
        let stated = font.axes.get(axis).and_then(|axis| self.counts.get(&axis.tag)).copied();
        stated.unwrap_or_else(|| places(font, axis).len()).clamp(1, MOST)
    }

    /// The instances that would be added, and how many places have one already.
    fn new_ones(&self, font: &Font) -> (Vec<New>, usize) {
        let mut all: Vec<Vec<f64>> = vec![Vec::new()];
        for axis in 0..font.axes.len() {
            let steps = spaced(&places(font, axis), self.count(font, axis));
            let longer = |place: &Vec<f64>| steps.iter().map(|step| place.iter().copied().chain([*step]).collect()).collect::<Vec<Vec<f64>>>();
            all = all.iter().flat_map(longer).take(MOST.saturating_mul(2)).collect();
        }
        let place_of = |instance: &glyphcraft_kit::engine::model::Instance| {
            (0..font.axes.len()).map(|at| instance.location.design(&font.axes, at)).collect::<Vec<f64>>()
        };
        let taken: Vec<Vec<f64>> = font.instances.iter().filter(|instance| is_static(instance)).map(place_of).collect();
        let before = all.len();
        all.retain(|place| !taken.contains(place));
        let there = before.saturating_sub(all.len());
        let mut names: Vec<String> = font.instances.iter().map(|instance| instance.name.clone()).collect();
        let mut new = Vec::new();
        for place in all.into_iter().take(MOST) {
            let (name, weight, width) = called(font, &place);
            let numbered = (2..=names.len().saturating_add(2)).map(|n| format!("{name} {n}"));
            let name = std::iter::once(name.clone()).chain(numbered).find(|name| !names.contains(name)).unwrap_or_default();
            names.push(name.clone());
            new.push(New { name, place, weight, width });
        }
        (new, there)
    }
}

/// The places of the masters on an axis, from the lowest.
fn places(font: &Font, axis: usize) -> Vec<f64> {
    let mut places: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, axis)).filter(|place| place.is_finite()).collect();
    places.sort_by(f64::total_cmp);
    places.dedup();
    places
}

/// Whether an axis goes from one whole number to another.
fn whole(places: impl IntoIterator<Item = f64>) -> bool {
    places.into_iter().all(|place| (place - place.round()).abs() < 1e-6)
}

/// `count` places at the same distance from each other, from the first of `places` to the last; whole numbers when both ends are.
fn spaced(places: &[f64], count: usize) -> Vec<f64> {
    let (Some(first), Some(last)) = (places.first().copied(), places.last().copied()) else { return vec![0.0] };
    if count < 2 || first == last {
        return vec![first];
    }
    let step = (last - first) / (count.saturating_sub(1)) as f64;
    let fine = if whole([first, last]) { 1.0 } else { 1000.0 };
    let mut steps: Vec<f64> = (0..count).map(|at| ((first + step * at as f64) * fine).round() / fine).collect();
    steps.dedup();
    steps
}

/// The name, weight class and width class of a place: from the numbers users see.
fn called(font: &Font, place: &[f64]) -> (String, u16, usize) {
    let (mut weight, mut width) = (400u16, 5usize);
    let (mut first, mut middle, mut last, mut rest) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for ((at, axis), design) in font.axes.iter().enumerate().zip(place) {
        let mapping = axes::mapping(font, at);
        let seen = mapping.to_user(*design);
        let masters = places(font, at);
        let ends = masters.first().into_iter().chain(masters.last()).map(|end| mapping.to_user(*end));
        let number = if whole(ends) { seen.round() } else { (seen * 10.0).round() / 10.0 };
        match axis.tag.as_str() {
            "wght" => {
                weight = seen.round().clamp(1.0, 1000.0) as u16;
                let near = WEIGHTS.iter().min_by_key(|(class, _)| class.abs_diff(weight));
                last.extend(near.filter(|(class, _)| *class != 400).map(|(_, name)| (*name).to_owned()));
            }
            "wdth" => {
                let near = WIDTHS.iter().enumerate().min_by(|(_, a), (_, b)| (a.1 - seen).abs().total_cmp(&(b.1 - seen).abs()));
                if let Some((at, (name, _))) = near.filter(|(at, _)| *at != 4) {
                    width = at.saturating_add(1);
                    middle.push((*name).to_owned());
                }
            }
            "opsz" => first.push(format!("{number}pt")),
            "ital" | "slnt" => rest.extend((seen != 0.0).then(|| "Italic".to_owned())),
            _ => middle.push(format!("{} {number}", axis.name)),
        }
    }
    if last.is_empty() && middle.is_empty() && rest.is_empty() {
        last.push("Regular".to_owned());
    }
    let words: Vec<String> = [first, middle, last, rest].into_iter().flatten().collect();
    (words.join(" "), weight, width)
}
