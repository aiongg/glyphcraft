//! What is chosen, in recorded macros and in runs (`script.recordMacro`, `script.run`).
//!
//! A host says what is chosen in the keys of `commands.resolveTargets` ([`targets::chosen`]): while a macro is recorded
//! in `ExtensionState::choice`, for a run in the parameter `chosen`. A recorded parameter that is the choice becomes
//! `{"$chosen": word}` ([`mark`]); a run puts what is chosen then in its place ([`On::expand`]).
//!
//! | Word | Stands for | A step with it runs |
//! |---|---|---|
//! | `glyph` | a chosen letter | once for each chosen letter |
//! | `glyphs` | the chosen letters | once for each layer they are chosen in |
//! | `layer`, `layers` | the layer in hand, in which those letters are chosen | |
//! | `master` | its weight | |
//! | `points`, `shapes` and the other parts | what is chosen in the edited letter, as the command takes it from a menu | once |
//! | `chosen` | all of it, for the macro a step runs | once |
//!
//! Everything is worked out before the first step, from the font as it is then.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

use super::targets::{self, Chosen, Front, GlyphLayers};
use super::{CommandSpec, find_command};
use crate::extensions::ExtensionState;
use crate::macros::{BATCH, GlyphScope, LayerScope, Macro, MacroError, Scope, Step, chosen_word};
use crate::model::Font;
use crate::params::Params;
use crate::selection_targets::{LayerParam, layer_param};
use crate::{Result, Session};

/// The parameter of `script.run` that says what is chosen, and the word that stands for it.
pub(super) const CHOSEN: &str = "chosen";
/// The words that stand for letters, layers and weights; every other word but [`CHOSEN`] is a part of a letter.
const WHERE: &[&str] = &["glyph", "glyphs", "layer", "layers", "master"];
/// The parts of a letter a command takes, with their names for a person.
const PARTS: &[(&str, &str)] = &[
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
const QUIET_PARTS: &[&str] = &["side", "image"];

/// The chosen letters by layer: those of the choice, else the edited one.
fn held(font: &Font, chosen: &Chosen) -> Vec<GlyphLayers> {
    if !chosen.groups.is_empty() {
        return chosen.groups.clone();
    }
    let Some(name) = chosen.edited.filter(|_| chosen.front != Front::FontView) else { return Vec::new() };
    let (layer, master) = in_hand(font, chosen);
    vec![GlyphLayers { layer, master, glyphs: vec![name.to_string()] }]
}

/// The layer in hand and its master: the one the edited letter shows, else the current master's.
fn in_hand(font: &Font, chosen: &Chosen) -> (String, String) {
    let shown = chosen
        .edited
        .filter(|_| chosen.front != Front::FontView)
        .and_then(|name| font.glyph(name))
        .and_then(|glyph| glyph.layers.iter().find(|l| Some(l.id.as_str()) == chosen.layer));
    shown.map_or_else(|| (chosen.master.clone(), chosen.master.clone()), |l| (l.id.clone(), l.master.clone()))
}

/// What the parameter `layer` of `spec` names for the layer `layer` of `master`.
fn layer_of<'g>(spec: &CommandSpec, layer: &'g str, master: &'g str) -> &'g str {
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

// ---- Running ----

/// What a run works on.
#[derive(Default)]
pub(super) struct On {
    held: Vec<GlyphLayers>,
    /// The layer in hand and its master; empty without a font.
    hand: (String, String),
    /// What the host said is chosen.
    value: Option<Value>,
    /// The host said it, or the macro has a scope: a run without letters is one a person started without any.
    person: bool,
}

/// The layers of the run argument `layers`: ids, or a word for some of `font`'s.
fn layer_ids(font: &Font, value: &Value) -> Option<Vec<String>> {
    match value {
        Value::Array(ids) => Some(ids.iter().filter_map(Value::as_str).map(str::to_string).collect()),
        Value::String(word) if word == "masters" => Some(font.masters.iter().map(|m| m.id.clone()).collect()),
        // `active` and `visible`: the host has not said which.
        _ => None,
    }
}

impl On {
    /// What a run of `m` works on, and its arguments `args` with `glyphs` and `layers` filled in: those given, else the
    /// letters and drawings the action set was made for, else what is chosen.
    pub fn of(s: &mut Session, m: &Macro, args: &mut Map<String, Value>, value: Option<Value>) -> Result<On> {
        let Ok(font) = s.doc().map(|doc| std::sync::Arc::clone(&doc.font)) else {
            return Ok(On { person: value.is_some() || m.scope.is_some(), value, ..On::default() });
        };
        let named = args.get("glyphs").is_some_and(|v| !v.is_null());
        let layered = args.get("layers").is_some_and(|v| !v.is_null());
        let (now, mut hand) = match &value {
            Some(value) => {
                let p = Params::new("script.run", value)?;
                let chosen = targets::chosen(&p, &font)?;
                (held(&font, &chosen), in_hand(&font, &chosen))
            }
            None => (Vec::new(), font.masters.first().map(|m| (m.id.clone(), m.id.clone())).unwrap_or_default()),
        };
        let mut on = On { held: now, hand: hand.clone(), person: value.is_some() || m.scope.is_some(), value };
        let scope = m.scope.as_ref().filter(|scope| !scope.is_choice());
        if let Some(scope) = scope.filter(|_| !named || !layered) {
            let given: Option<Vec<String>> = args.get("glyphs").filter(|_| named).and_then(names);
            let (glyphs, layers) = of_scope(s, &font, scope, &on, given)?;
            if glyphs.is_empty() {
                let of_category = scope.glyphs == GlyphScope::Category;
                return Err(if of_category { MacroError::EmptyCategory(scope.category.clone()) } else { MacroError::NothingChosen }.into());
            }
            if !named {
                args.insert("glyphs".into(), json!(glyphs));
            }
            if !layered {
                args.insert("layers".into(), json!(layers));
            }
        } else if !on.held.is_empty() {
            let mut seen = HashSet::new();
            let glyphs: Vec<&String> = on.held.iter().flat_map(|group| &group.glyphs).filter(|name| seen.insert(name.as_str())).collect();
            let layers: Vec<&String> = on.held.iter().map(|group| &group.layer).collect();
            if !named {
                args.insert("glyphs".into(), json!(glyphs));
            }
            if !layered {
                args.insert("layers".into(), json!(layers));
            }
        } else if on.person && !layered {
            args.insert("layers".into(), json!([on.hand.0]));
        }
        // Letters named for the run stand for the chosen ones, in the layers named or in the one in hand.
        if (named || scope.is_some())
            && let Some(glyphs) = args.get("glyphs").and_then(names)
        {
            let layers = args.get("layers").and_then(|v| layer_ids(&font, v)).filter(|l| !l.is_empty()).unwrap_or_else(|| vec![hand.0.clone()]);
            on.held = layers
                .into_iter()
                .map(|layer| {
                    let of = glyphs.iter().filter_map(|name| font.glyph(name)).flat_map(|g| g.layers.iter()).find(|l| l.id == layer);
                    let master = of.map_or_else(|| layer.clone(), |l| l.master.clone());
                    GlyphLayers { layer, master, glyphs: glyphs.clone() }
                })
                .collect();
            if let Some(first) = on.held.first() {
                hand = (first.layer.clone(), first.master.clone());
            }
            on.hand = hand;
            on.value = Some(on.as_choice(&font));
        }
        Ok(on)
    }

    /// The letters of the run as a host says what is chosen. No part of a letter is.
    fn as_choice(&self, font: &Font) -> Value {
        let glyphs: Vec<Value> = self.held.iter().flat_map(|g| g.glyphs.iter().map(move |name| json!({ "glyph": name, "layer": g.layer }))).collect();
        let mut out = json!({ "front": "text", "glyphs": glyphs });
        if let Value::Object(map) = &mut out
            && font.masters.iter().any(|m| m.id == self.hand.1)
        {
            map.insert("master".into(), json!(self.hand.1));
        }
        out
    }

    /// What is chosen as a host says it, for the macros this run runs.
    pub fn value(&self) -> Option<&Value> {
        self.value.as_ref()
    }

    /// `error` of filling in the arguments, in words for a person who started a run without letters.
    pub fn explain(&self, error: MacroError) -> MacroError {
        match error {
            MacroError::BadArg(name, _) if self.person && self.held.is_empty() && name == "glyphs" => MacroError::NothingChosen,
            other => other,
        }
    }

    /// Puts what is chosen into `step`, whose `$chosen` stand in `raw`, step `n` as the macro has it: one step, or a
    /// batch when it runs for several letters. With the number of steps of that batch, 0 for a step that stays as it is.
    /// `None`: nothing in it is chosen.
    pub fn expand(&self, font: Option<&Font>, raw: &Step, step: &Step, n: usize) -> std::result::Result<Option<(Step, usize)>, MacroError> {
        if step.command != BATCH {
            let Some(mut runs) = self.runs(font, &step.command, &raw.params, &step.params, n)? else { return Ok(None) };
            let count = runs.len();
            let params = match runs.pop() {
                Some(only) if runs.is_empty() => return Ok(Some((Step { command: step.command.clone(), params: only }, 0))),
                Some(last) => {
                    runs.push(last);
                    let label = find_command(&step.command).map_or("Batch", |spec| spec.label);
                    let steps: Vec<Value> = runs.into_iter().map(|params| json!({ "command": step.command, "params": params })).collect();
                    json!({ "label": label, "steps": steps })
                }
                None => return Err(MacroError::NothingChosen),
            };
            return Ok(Some((Step { command: BATCH.into(), params }, count)));
        }
        let list = |v: &Value| v.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
        let (raws, steps) = (list(&raw.params), list(&step.params));
        let mut out = Vec::with_capacity(steps.len());
        let mut changed = false;
        for (i, inner) in steps.into_iter().enumerate() {
            let id = inner.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
            let marks = raws.get(i).and_then(|r| r.get("params")).unwrap_or(&Value::Null);
            let runs = self.runs(font, &id, marks, inner.get("params").unwrap_or(&Value::Null), n)?;
            match runs {
                Some(runs) => {
                    changed = true;
                    out.extend(runs.into_iter().map(|params| json!({ "command": id, "params": params })));
                }
                None => out.push(inner),
            }
        }
        if !changed {
            return Ok(None);
        }
        let mut params = step.params.clone();
        if let Value::Object(map) = &mut params {
            // What the steps add goes to the other weights of the letters they work on now.
            if let Some(added) = map.remove("matchAdded")
                && let Some(added) = match_added(&added, &out)
            {
                map.insert("matchAdded".into(), added);
            }
            map.insert("steps".into(), Value::Array(out));
        }
        Ok(Some((Step { command: BATCH.into(), params }, 0)))
    }

    /// The parameters of each run of `command` for what is chosen; `None` when `raw` names nothing that is.
    fn runs(&self, font: Option<&Font>, command: &str, raw: &Value, params: &Value, n: usize) -> std::result::Result<Option<Vec<Value>>, MacroError> {
        let Some(raw) = raw.as_object() else { return Ok(None) };
        let words: Vec<(&str, &str)> = raw.iter().filter_map(|(key, value)| Some((key.as_str(), chosen_word(value)?))).collect();
        if words.is_empty() {
            return Ok(None);
        }
        let mut base = params.as_object().cloned().unwrap_or_default();
        let part = |word: &str| !WHERE.contains(&word) && word != CHOSEN;
        if words.iter().any(|(_, word)| part(word)) {
            let now = self.parts(font, command);
            for (key, word) in words.iter().filter(|(_, word)| part(word)) {
                match now.get(*word) {
                    Some(value) => _ = base.insert((*key).to_string(), value.clone()),
                    None if QUIET_PARTS.contains(word) => _ = base.remove(*key),
                    None => {
                        let what = PARTS.iter().find(|(w, _)| w == word).map_or("parts", |(_, what)| *what);
                        return Err(MacroError::PartNotChosen { step: n, what });
                    }
                }
            }
        }
        let has = |wanted: &str| words.iter().any(|(_, word)| *word == wanted);
        let units: Vec<(Value, Value, &str, &str)> = if has("glyph") {
            self.held
                .iter()
                .flat_map(|g| g.glyphs.iter().map(move |name| (json!(name), json!([name]), g.layer.as_str(), g.master.as_str())))
                .collect()
        } else if has("glyphs") {
            self.held.iter().map(|g| (Value::Null, json!(g.glyphs), g.layer.as_str(), g.master.as_str())).collect()
        } else {
            vec![(Value::Null, Value::Null, self.hand.0.as_str(), self.hand.1.as_str())]
        };
        if units.is_empty() || (has(CHOSEN) && self.value.is_none()) {
            return Err(MacroError::NothingChosen);
        }
        let spec = find_command(command);
        let out = units.into_iter().map(|(glyph, glyphs, layer, master)| {
            let mut map = base.clone();
            for (key, word) in &words {
                let value = match *word {
                    "glyph" => glyph.clone(),
                    "glyphs" => glyphs.clone(),
                    "layer" => json!(spec.map_or(layer, |spec| layer_of(spec, layer, master))),
                    "layers" => json!([layer]),
                    "master" => json!(master),
                    CHOSEN => self.value.clone().unwrap_or(Value::Null),
                    _ => continue,
                };
                map.insert((*key).to_string(), value);
            }
            Value::Object(map)
        });
        Ok(Some(out.collect()))
    }

    /// What is chosen in the edited letter, as `command` takes it from a menu. Empty when several letters are chosen.
    fn parts(&self, font: Option<&Font>, command: &str) -> Map<String, Value> {
        let read = || -> Option<Map<String, Value>> {
            let (font, spec) = (font?, find_command(command)?);
            let p = Params::new("script.run", self.value.as_ref()?).ok()?;
            let chosen = targets::chosen(&p, font).ok()?;
            let edited = chosen.edited.filter(|_| chosen.groups.is_empty() && chosen.front != Front::FontView)?;
            targets::canvas_targets(font, spec, edited, &chosen, &p).ok()
        };
        read().unwrap_or_default()
    }
}

fn names(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(name) => Some(vec![name.clone()]),
        Value::Array(list) => Some(list.iter().filter_map(Value::as_str).map(str::to_string).collect()),
        _ => None,
    }
}

/// `matchAdded` of a batch for the letters and the layer its `steps` name. `None` when they work on several layers: each
/// gets the change by itself.
fn match_added(asked: &Value, steps: &[Value]) -> Option<Value> {
    asked.as_object()?;
    let mut layers = steps.iter().filter_map(|step| step.pointer("/params/layer")?.as_str());
    let layer = layers.next()?;
    if layers.any(|other| other != layer) {
        return None;
    }
    let glyphs = named_letters(&[Step { command: BATCH.into(), params: json!({ "steps": steps }) }]);
    Some(json!({ "glyphs": glyphs, "layer": layer }))
}

/// The letters and layers of `scope`, as the Actions window works them out; `given` replaces the letters.
fn of_scope(s: &mut Session, font: &Font, scope: &Scope, on: &On, given: Option<Vec<String>>) -> Result<(Vec<String>, Vec<String>)> {
    let selected: Vec<String> = on.held.iter().flat_map(|group| group.glyphs.iter().cloned()).collect();
    // One letter in hand may show a layer of its own.
    let shown = match (selected.as_slice(), on.held.as_slice()) {
        ([one], [group]) if group.layer != group.master && font.glyph(one).is_some() => Some(group.layer.clone()),
        _ => None,
    };
    let window = json!({ "selected": selected, "category": scope.category, "master": on.hand.1 });
    let (glyphs, mut layers) = super::actions_plan::on_scope(s, scope, &window, given)?;
    if let (Some(shown), Some(first)) = (shown, layers.first_mut())
        && scope.layers != LayerScope::Masters
    {
        *first = shown;
    }
    Ok((glyphs, layers))
}

/// The letters the steps of `m` name themselves, each once.
pub(super) fn named_letters(steps: &[Step]) -> Vec<String> {
    fn add(params: &Value, seen: &mut HashSet<String>, out: &mut Vec<String>) {
        let one = params.get("glyph").and_then(Value::as_str);
        let list = params.get("glyphs").and_then(Value::as_array);
        for name in one.into_iter().chain(list.into_iter().flatten().filter_map(Value::as_str)) {
            if seen.insert(name.to_string()) {
                out.push(name.to_string());
            }
        }
    }
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for step in steps {
        if step.command == BATCH {
            for inner in step.params.get("steps").and_then(Value::as_array).into_iter().flatten() {
                add(inner.get("params").unwrap_or(&Value::Null), &mut seen, &mut out);
            }
        } else {
            add(&step.params, &mut seen, &mut out);
        }
    }
    out
}
