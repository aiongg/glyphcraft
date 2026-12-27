//! What was done to a component, and the same done to another one with the engine's commands.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_kit::engine::components::describe::{self, ComponentBox};
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, LayerSide, Shape};
use glyphcraft_kit::engine::{BaseSession, EngineError};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_widgets::changed_component::{ChangedComponent, component_at};

/// Less than this is no change: a number that was only calculated anew.
const LEAST: f64 = 1e-6;

/// The difference between a component before and now. Another one is moved by the same distance and made larger by the same
/// factor; it doesn't become a copy of the first.
#[derive(Clone, Debug, Default)]
pub struct Change {
    x: f64,
    y: f64,
    /// Factors; `None` when the size stayed.
    scale_x: Option<f64>,
    scale_y: Option<f64>,
    slant: f64,
    rotation: f64,
    /// The properties of a smart glyph: by how much each changed.
    properties: Vec<(String, f64)>,
    /// The axes of the font the component is drawn at: the value before and now.
    axes: Vec<(String, Option<f64>, Option<f64>)>,
}

/// What the change is about: the numbers of one component.
struct Numbers {
    fields: ComponentBox,
    properties: Vec<describe::SmartRow>,
    axes: BTreeMap<String, f64>,
}

impl Numbers {
    fn of(font: &Font, data: &GlyphData, glyph: &str, layer: &Layer, at: usize) -> Option<Numbers> {
        let component = component_at(layer, at)?;
        Some(Numbers {
            fields: describe::component_box(font, Some(data), glyph, layer, &[at])?,
            properties: describe::smart_model(font, glyph, layer, LayerSide::Foreground, &[at]).map(|model| model.rows).unwrap_or_default(),
            axes: component.location().unwrap_or_default(),
        })
    }
}

impl Change {
    /// What was done to the component in `master`; `None` when nothing was.
    pub fn in_master(source: &ChangedComponent, now: &Font, data: &GlyphData, master: &str) -> Option<Change> {
        let numbers = |font: &Font, at: usize| {
            let layer = font.glyph(&source.glyph)?.layer(master)?;
            Numbers::of(font, data, &source.glyph, layer, alike(layer, &source.base, at)?)
        };
        let (was, is) = (numbers(&source.before, source.was_at)?, numbers(now, source.at)?);
        let moved = |free: bool, was: Option<f64>, is: Option<f64>| {
            // The engine moves an aligned component by itself.
            was.zip(is).map(|(was, is)| is - was).filter(|by| free && by.abs() > LEAST).unwrap_or(0.0)
        };
        let factor = |was: Option<f64>, is: Option<f64>| {
            let (was, is) = was.zip(is)?;
            ((is - was).abs() > LEAST && was.abs() > LEAST).then(|| is / was)
        };
        let axes: BTreeSet<&String> = was.axes.keys().chain(is.axes.keys()).collect();
        let axes = axes.into_iter().map(|axis| (axis.clone(), was.axes.get(axis).copied(), is.axes.get(axis).copied()));
        let property = |row: &describe::SmartRow| {
            let old = was.properties.iter().find(|old| old.name == row.name)?.value?;
            let by = row.value? - old;
            (by.abs() > LEAST).then(|| (row.name.clone(), by))
        };
        let (old, new) = (&was.fields, &is.fields);
        let change = Change {
            x: moved(new.x_free, old.x, new.x),
            y: moved(new.y_free, old.y, new.y),
            scale_x: factor(old.scale_x, new.scale_x),
            scale_y: factor(old.scale_y, new.scale_y),
            slant: moved(true, old.slant, new.slant),
            rotation: moved(true, old.rotation, new.rotation),
            properties: is.properties.iter().filter_map(property).collect(),
            axes: axes.filter(|(_, was, is)| was != is).collect(),
        };
        (!change.is_nothing()).then_some(change)
    }

    fn is_nothing(&self) -> bool {
        let numbers = [self.x, self.y, self.slant, self.rotation];
        numbers.iter().all(|number| *number == 0.0) && self.scale_x.or(self.scale_y).is_none() && self.properties.is_empty() && self.axes.is_empty()
    }

    /// The commands that do the same to the component `at` in `layer`, or why it can't be done.
    fn commands(&self, font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, at: usize) -> Result<Vec<(&'static str, Value)>, String> {
        let locked = glyph.info.locked || component_at(layer, at).is_none_or(|component| component.info.locked);
        let numbers = Numbers::of(font, data, &glyph.name, layer, at).filter(|_| !locked).ok_or("locked")?;
        let now = &numbers.fields;
        let mut commands = Vec::new();
        if self.x != 0.0 && !now.x_free || self.y != 0.0 && !now.y_free {
            // The first one was taken out of its alignment to be moved.
            commands.push(("component.disableAutomaticAlignment", json!({ "glyph": glyph.name, "layer": layer.id, "components": [at] })));
        }
        let mut set = Vec::new();
        let mut put = |key: &'static str, now: Option<f64>, to: &dyn Fn(f64) -> f64| -> Result<(), String> {
            let now = now.ok_or("can’t be resized or turned")?;
            set.push((key, json!(rounded(to(now)))));
            Ok(())
        };
        if self.x != 0.0 {
            put("x", now.x, &|x| x + self.x)?;
        }
        if self.y != 0.0 {
            put("y", now.y, &|y| y + self.y)?;
        }
        if let Some(factor) = self.scale_x {
            put("scaleX", now.scale_x, &|scale| scale * factor)?;
        }
        if let Some(factor) = self.scale_y {
            put("scaleY", now.scale_y, &|scale| scale * factor)?;
        }
        if self.slant != 0.0 {
            put("slant", now.slant, &|slant| slant + self.slant)?;
        }
        if self.rotation != 0.0 {
            put("rotation", now.rotation, &|angle| (angle + self.rotation) % 360.0)?;
        }
        let at_component = |values: Vec<(&str, Value)>| {
            let mut params = json!({ "glyph": glyph.name, "layer": layer.id, "component": at });
            if let Some(params) = params.as_object_mut() {
                params.extend(values.into_iter().map(|(key, value)| (key.to_owned(), value)));
            }
            params
        };
        if !set.is_empty() {
            commands.push(("component.setTransform", at_component(set)));
        }
        for (name, by) in &self.properties {
            let Some((row, value)) = numbers.properties.iter().find(|row| row.name == *name).and_then(|row| Some((row, row.value?))) else {
                continue;
            };
            let (low, high) = (row.min.min(row.max), row.min.max(row.max));
            // One that goes beyond its range by hand stays there.
            let to = rounded((value + by).clamp(low.min(value), high.max(value)));
            commands.push(("smartComponent.setValue", at_component(vec![("property", json!(name)), ("value", json!(to))])));
        }
        if !self.axes.is_empty() {
            let mut location = numbers.axes;
            for (axis, was, is) in &self.axes {
                match is {
                    Some(is) => {
                        let by = was.map_or(0.0, |was| is - was);
                        let to = was.and_then(|_| location.get(axis)).map_or(*is, |own| own + by);
                        location.insert(axis.clone(), rounded(to));
                    }
                    None => {
                        location.remove(axis);
                    }
                }
            }
            commands.push(("component.setInstanceLocation", at_component(vec![("location", json!(location))])));
        }
        Ok(commands)
    }

    /// Does the same to the component `at` of a glyph in `master`.
    pub fn make(&self, session: &mut BaseSession, data: &GlyphData, glyph: &str, master: &str, at: usize) -> Result<(), String> {
        let font = session.font().map_err(|e| plain(&e))?;
        let own = font.glyph(glyph).ok_or("not in the font")?;
        let layer = own.layer(master).ok_or("not in this master")?;
        let commands = self.commands(font, data, own, layer, at)?;
        commands.iter().try_for_each(|(command, params)| session.execute(command, params).map(|_| ())).map_err(|e: EngineError| plain(&e))
    }
}

/// Without the last digits of a calculation.
fn rounded(number: f64) -> f64 {
    (number * 1e4).round() / 1e4
}

/// The place in another master's layer of the component that is at `at` in one: the same place, or that of the only component
/// with this base.
pub fn alike(layer: &Layer, base: &str, at: usize) -> Option<usize> {
    let is = |at: &usize| component_at(layer, *at).is_some_and(|component| component.glyph == base);
    if is(&at) {
        return Some(at);
    }
    let of_base = |(at, shape): (usize, &Shape)| matches!(shape, Shape::Component(own) if own.glyph == base).then_some(at);
    let mut all = layer.shapes.iter().enumerate().filter_map(of_base);
    all.next().filter(|_| all.next().is_none())
}
