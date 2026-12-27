//! Part of `cmd::macro_chosen`: what more than one area uses of it.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

use super::targets::{self, Chosen, Front, GlyphLayers};
use super::{CommandSpec, find_command};
use crate::extensions::ExtensionState;
use crate::macros::BATCH;
use crate::model::Font;
use crate::params::Params;
use crate::selection_targets::{LayerParam, layer_param};

/// The parameter of `script.run` that says what is chosen, and the word that stands for it.
pub const CHOSEN: &str = "chosen";

/// The parts of a letter a command takes, with their names for a person.
pub const PARTS: &[(&str, &str)] = &[
    ("points", "points"),
    ("segments", "segments"),
    ("shapes", "shapes"),
    ("anchors", "anchors"),
    ("guides", "guides"),
    ("annotations", "annotations"),
    ("hints", "hints"),
    ("corners", "corners"),
    ("caps", "caps"),
    ("segmentComponents", "segment components"),
    ("brushes", "brushes"),
    ("extraNodes", "extra nodes"),
];
/// Parts that are left out where they do not apply: the foreground, and no image.
pub const QUIET_PARTS: &[&str] = &["side", "image"];

/// The chosen letters by layer: those of the choice, else the edited one.
pub fn held(font: &Font, chosen: &Chosen) -> Vec<GlyphLayers> {
    if !chosen.groups.is_empty() {
        return chosen.groups.clone();
    }
    let Some(name) = chosen.edited.filter(|_| chosen.front != Front::FontView) else { return Vec::new() };
    let (layer, master) = in_hand(font, chosen);
    vec![GlyphLayers { layer, master, glyphs: vec![name.to_string()] }]
}

/// The layer in hand and its master: the one the edited letter shows, else the current master's.
pub fn in_hand(font: &Font, chosen: &Chosen) -> (String, String) {
    let shown = chosen
        .edited
        .filter(|_| chosen.front != Front::FontView)
        .and_then(|name| font.glyph(name))
        .and_then(|glyph| glyph.layers.iter().find(|l| Some(l.id.as_str()) == chosen.layer));
    shown.map_or_else(|| (chosen.master.clone(), chosen.master.clone()), |l| (l.id.clone(), l.master.clone()))
}

/// What the parameter `layer` of `spec` names for the layer `layer` of `master`.
pub fn layer_of<'g>(spec: &CommandSpec, layer: &'g str, master: &'g str) -> &'g str {
    if layer_param(spec) == Some(LayerParam::LayerMaster) { master } else { layer }
}

// ---- Recording ----

/// `params` of `command`, which is about to run, with `$chosen` for each target that is what the host says is chosen.
/// `None` while nothing is recorded, when the host does not say, and when no target is the choice.
pub(crate) fn mark(font: &Font, ext: &ExtensionState, command: &str, params: &Value) -> Option<Value> {
    let recording = ext.recording.as_ref()?;
    let choice = ext.choice.as_ref()?;
    let p = Params::new("script.recordMacro", choice).ok()?;
    let chosen = targets::chosen(&p, font).ok()?;
    let marker = Marker { font, p: &p, choice, held: held(font, &chosen), hand: in_hand(font, &chosen), chosen, letters: recording.letters.as_ref() };
    let map = params.as_object()?;
    let out = if command == BATCH { marker.batch(map) } else { marker.step(command, map).filter(|m| m.whole(&marker)).map(|m| m.params) };
    out.map(Value::Object)
}

struct Marker<'m, 'v> {
    font: &'m Font,
    p: &'m Params<'v>,
    choice: &'v Value,
    chosen: Chosen<'v>,
    held: Vec<GlyphLayers>,
    hand: (String, String),
    /// The letters of the font as the recording began; `None`: not known.
    letters: Option<&'m HashSet<String>>,
}

/// A chosen letter: the place of its group in [`Marker::held`], and its place there.
type Place = (usize, usize);

/// The parameters of one step with `$chosen` in them.
struct Marked {
    params: Map<String, Value>,
    /// The chosen letters it names; `None` when it names none of them.
    names: Option<Vec<Place>>,
}

/// The steps of a batch that are the same but for their letters.
struct Form<'m> {
    /// The chosen letters they name together, and those the first of them names.
    all: HashSet<Place>,
    first: &'m [Place],
}

impl Marked {
    /// Whether the step alone names every chosen letter, or none.
    fn whole(&self, marker: &Marker) -> bool {
        self.names.as_ref().is_none_or(|names| names.len() == marker.count())
    }
}

fn placeholder(word: &str) -> Value {
    json!({ "$chosen": word })
}

/// Whether two parameters name the same things, in any order.
fn same_items(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            a == b || {
                let set = |list: &[Value]| list.iter().map(Value::to_string).collect::<HashSet<String>>();
                x.len() == y.len() && set(x) == set(y)
            }
        }
        _ => a == b,
    }
}

impl Marker<'_, '_> {
    fn count(&self) -> usize {
        self.held.iter().map(|group| group.glyphs.len()).sum()
    }

    /// The chosen letters `names` names, when every one is chosen and was there as the recording began. `layer`: the
    /// layer or master the step names, which picks the group where a letter is chosen in several.
    fn find(&self, names: &[&str], layer: Option<&str>) -> Option<Vec<Place>> {
        let wanted: HashSet<&str> = names.iter().copied().collect();
        if wanted.is_empty() || !names.iter().all(|name| self.letters.is_none_or(|letters| letters.contains(*name))) {
            return None;
        }
        let in_layer = |group: &GlyphLayers| layer.is_some_and(|l| l == group.layer || l == group.master);
        let by_layer = self.held.len() > 1 && self.held.iter().any(in_layer);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (g, group) in self.held.iter().enumerate().filter(|(_, group)| !by_layer || in_layer(group)) {
            for (i, name) in group.glyphs.iter().enumerate().filter(|(_, name)| wanted.contains(name.as_str())) {
                seen.insert(name.as_str());
                out.push((g, i));
            }
        }
        (seen.len() == wanted.len()).then_some(out)
    }

    /// The step `command` with `map`; `None` when nothing in it is the choice.
    fn step(&self, command: &str, map: &Map<String, Value>) -> Option<Marked> {
        let spec = find_command(command)?;
        let mut params = map.clone();
        if command.starts_with("script.") {
            // The letters of a macro in the macro are its own business.
            let same = map.get(CHOSEN).is_some_and(|given| given == self.choice);
            return same.then(|| {
                params.insert(CHOSEN.into(), placeholder(CHOSEN));
                Marked { params, names: None }
            });
        }
        let text = |key: &str| map.get(key).and_then(Value::as_str);
        let one_layer = map.get("layers").and_then(Value::as_array).filter(|l| l.len() == 1).and_then(|l| l.first()).and_then(Value::as_str);
        let layer = text("layer").or(one_layer).or(text("master"));
        let (key, names): (&str, Vec<&str>) = match (text("glyph"), map.get("glyphs")) {
            (Some(name), _) => ("glyph", vec![name]),
            (None, Some(Value::String(name))) => ("glyphs", vec![name.as_str()]),
            (None, Some(Value::Array(list))) => {
                let names: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
                // A list with something else in it is not one of names.
                ("glyphs", if names.len() == list.len() { names } else { Vec::new() })
            }
            _ => ("", Vec::new()),
        };
        let found = self.find(&names, layer);
        let mut marked = false;
        let mut put = |params: &mut Map<String, Value>, key: &str| {
            params.insert(key.to_string(), placeholder(key));
            marked = true;
        };
        if found.is_some() {
            put(&mut params, key);
        }
        // The layers those letters are chosen in; without them the one in hand.
        let hand = found.as_ref().and_then(|names| self.held.get(names.first()?.0)).map(|group| (&group.layer, &group.master));
        let (layer, master) = hand.unwrap_or((&self.hand.0, &self.hand.1));
        if text("layer") == Some(layer_of(spec, layer, master)) {
            put(&mut params, "layer");
        }
        if one_layer == Some(layer.as_str()) {
            put(&mut params, "layers");
        }
        if text("master") == Some(master.as_str()) {
            put(&mut params, "master");
        }
        if found.is_some()
            && self.chosen.groups.is_empty()
            && let Some(edited) = self.chosen.edited
            && map.keys().any(|key| is_part(key))
            && let Ok(now) = targets::canvas_targets(self.font, spec, edited, &self.chosen, self.p)
        {
            for (key, value) in map.iter().filter(|(key, _)| is_part(key)) {
                if now.get(key).is_some_and(|now| same_items(now, value)) {
                    put(&mut params, key);
                }
            }
        }
        marked.then_some(Marked { params, names: found })
    }

    /// A batch: steps that do the same to each chosen letter become one, which a run repeats for the letters chosen
    /// then. A step on some of the chosen letters keeps their names.
    fn batch(&self, map: &Map<String, Value>) -> Option<Map<String, Value>> {
        let steps = map.get("steps")?.as_array()?;
        let read = |step: &Value| -> Option<Marked> {
            let command = step.get("command")?.as_str().filter(|c| *c != BATCH)?;
            self.step(command, step.get("params")?.as_object()?)
        };
        let marked: Vec<Option<(String, Marked)>> = steps
            .iter()
            .map(|step| {
                let marked = read(step)?;
                let command = step.get("command").and_then(Value::as_str).unwrap_or_default();
                Some((format!("{command} {}", Value::Object(marked.params.clone())), marked))
            })
            .collect();
        let mut forms: HashMap<&str, Form> = HashMap::new();
        for (text, marked) in marked.iter().flatten() {
            let names = marked.names.as_deref().unwrap_or_default();
            forms.entry(text.as_str()).or_insert_with(|| Form { all: HashSet::new(), first: names }).all.extend(names);
        }
        let mut changed = false;
        let mut out = Vec::with_capacity(steps.len());
        for (step, marked) in steps.iter().zip(&marked) {
            let with = marked.as_ref().and_then(|(text, marked)| Some((marked, forms.get(text.as_str())?)));
            match with {
                Some((marked, form)) if marked.names.is_none() || form.all.len() == self.count() => {
                    changed = true;
                    if marked.names.as_deref().unwrap_or_default() == form.first {
                        let mut step = step.clone();
                        if let Some(params) = step.get_mut("params") {
                            *params = Value::Object(marked.params.clone());
                        }
                        out.push(step);
                    }
                }
                _ => out.push(step.clone()),
            }
        }
        changed.then(|| {
            let mut map = map.clone();
            map.insert("steps".into(), Value::Array(out));
            map
        })
    }
}

fn is_part(key: &str) -> bool {
    QUIET_PARTS.contains(&key) || PARTS.iter().any(|(word, _)| *word == key)
}
