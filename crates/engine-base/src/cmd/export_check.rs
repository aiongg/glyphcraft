//! Part of `cmd::export_check`: what more than one area uses of it.

use std::collections::HashMap;

use glyphcraft_compile::preflight::SharedCode;
use glyphcraft_compile::{CompileError, Options};
use glyphcraft_features::left_out::one_per_name;
use glyphcraft_features::params::{apply_instance_params, brings};
use glyphcraft_features::{EntryDiagnostic, EntryKind};
use glyphcraft_interp::{InterpError, Mismatch};
use glyphcraft_model::{Features, Font, Target};
use serde_json::{Map, Value, json};

use super::compile::Job;
use super::features_compile::{entry_json, group, positions, snippet_of};
use crate::EngineError;

/// Most problems one check lists.
pub const MAX_PROBLEMS: usize = 20_000;
/// Most problems the message of a failed export spells out.
const MAX_IN_MESSAGE: usize = 50;
/// Most glyphs a skipped instance lists.
const MAX_SKIPPED_GLYPHS: usize = 256;

/// The problems found, each once.
#[derive(Default)]
pub struct Problems {
    pub list: Vec<Map<String, Value>>,
    /// Problems past [`MAX_PROBLEMS`].
    more: usize,
    /// Where each problem of the document being checked stands in [`Problems::list`].
    seen: HashMap<String, usize>,
    /// Where the problems of the document being checked start.
    from: usize,
}

impl Problems {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn has(&self, kind: &str) -> bool {
        self.list.iter().any(|p| p.get("kind").and_then(Value::as_str) == Some(kind))
    }

    /// Adds a problem of `kind`, or `instance` to the problem already listed.
    pub fn add(&mut self, kind: &str, message: String, instance: Option<&str>, details: Value) {
        let mut problem = Map::new();
        problem.insert("kind".into(), json!(kind));
        problem.insert("message".into(), json!(message));
        if let Value::Object(details) = details {
            problem.extend(details.into_iter().filter(|(_, v)| !v.is_null()));
        }
        let key = serde_json::to_string(&problem).unwrap_or_default();
        let at = match self.seen.get(&key) {
            Some(&at) => at,
            None if self.list.len() >= MAX_PROBLEMS => {
                self.more = self.more.saturating_add(1);
                return;
            }
            None => {
                self.list.push(problem);
                let at = self.list.len().saturating_sub(1);
                self.seen.insert(key, at);
                at
            }
        };
        let Some((instance, known)) = instance.zip(self.list.get_mut(at)) else { return };
        match known.get_mut("instances").and_then(Value::as_array_mut) {
            Some(names) if names.iter().any(|n| n.as_str() == Some(instance)) => {}
            Some(names) => names.push(json!(instance)),
            None => {
                known.insert("instances".into(), json!([instance]));
            }
        }
    }

    /// Says that the problems added since the last call are those of the document `title`, with
    /// its session id when it is open.
    pub fn in_document(&mut self, title: &str, id: Option<u64>) {
        for problem in self.list.iter_mut().skip(self.from) {
            problem.insert("document".into(), json!(title));
            if let Some(id) = id {
                problem.insert("documentId".into(), json!(id));
            }
        }
        self.from = self.list.len();
        self.seen.clear();
    }

    pub fn json(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("errors".into(), json!(self.list));
        if self.more > 0 {
            out.insert("more".into(), json!(self.more));
        }
        out
    }

    /// One text for all problems.
    pub fn message(&self) -> String {
        let texts: Vec<&str> = self.list.iter().filter_map(|p| p.get("message").and_then(Value::as_str)).collect();
        let count = texts.len().saturating_add(self.more);
        let listed = texts.iter().take(MAX_IN_MESSAGE).copied().collect::<Vec<_>>().join("; ");
        match count {
            0 | 1 => listed,
            n if n > MAX_IN_MESSAGE => format!("{n} problems stop the export: {listed}; and {} more", n - MAX_IN_MESSAGE),
            n => format!("{n} problems stop the export: {listed}"),
        }
    }
}

/// The code points `shared` that two glyphs of the font `instance` have.
pub fn add_shared(found: &mut Problems, instance: Option<&str>, shared: &[SharedCode]) {
    for shared in shared {
        let SharedCode { codepoint, first, second } = shared;
        let message = CompileError::from(shared.clone()).to_string();
        found.add("codepoint", message, instance, json!({ "codepoint": codepoint, "glyph": second, "glyphs": [first, second] }));
    }
}

/// `glyph` as an incompatible one: the text, and the layer that differs.
fn incompatible_text(glyph: &str, mismatches: &[Mismatch]) -> (String, Option<String>) {
    match mismatches.first() {
        Some(m) => (format!("glyph `{glyph}` has layers that do not match: {m}"), Some(m.layer_b.clone())),
        None => (format!("glyph `{glyph}` has layers that do not match"), None),
    }
}

/// `user`: a glyph built from this one, where this one is left out itself.
pub fn incompatible(found: &mut Problems, instance: Option<&str>, glyph: &str, mismatches: &[Mismatch], user: Option<&str>) {
    let (mut message, layer) = incompatible_text(glyph, mismatches);
    if let Some(user) = user {
        message.push_str(&format!("; it is left out, but `{user}` is built from it"));
    }
    found.add("incompatible", message, instance, json!({ "glyph": glyph, "layer": layer }));
}

/// The glyphs that keep `job` from being interpolated, for its entry in `skipped`: those that
/// cannot be interpolated and that the export with `options` needs. `font` is the job's source.
pub(super) fn skipped_glyphs(font: &Font, job: &Job, options: &Options) -> Vec<Value> {
    let list = glyphcraft_compile::left_out::incompatible_at(font, &job.target, options).unwrap_or_default();
    list.iter()
        .take(MAX_SKIPPED_GLYPHS)
        .map(|(glyph, mismatches)| {
            let (message, layer) = incompatible_text(glyph, mismatches);
            let mut out = Map::new();
            out.insert("glyph".into(), json!(glyph));
            out.insert("message".into(), json!(message));
            if let Some(layer) = layer {
                out.insert("layer".into(), json!(layer));
            }
            Value::Object(out)
        })
        .collect()
}

/// The incompatible glyphs that stop a strict export from building `job` of `font`, or the
/// failure `e` itself when none can be listed. `source` is `font` as the job builds it with
/// `options`.
pub(super) fn add_incompatible(found: &mut Problems, font: &Font, source: &Font, job: &Job, options: &Options, e: CompileError) {
    let glyphs = skipped_glyphs(source, job, options);
    if glyphs.is_empty() {
        add_error(found, font, Some(job), &EngineError::Compile(e));
    }
    for glyph in glyphs {
        let message = glyph.get("message").and_then(Value::as_str).unwrap_or_default().to_string();
        let details = json!({ "glyph": glyph.get("glyph"), "layer": glyph.get("layer") });
        found.add("incompatible", message, Some(job.label.as_str()), details);
    }
}

/// The errors among `list`, the diagnostics of the feature code as `job` compiles it. The entry
/// is the font's own; an entry that only the job's parameters write has no index.
pub fn features(found: &mut Problems, font: &Font, job: Option<&Job>, list: &[EntryDiagnostic]) {
    features_at(found, font, job, list, &[]);
}

/// [`features`], each error naming `masters` (by name) when there are any: the masters of a
/// variable font whose code meets it.
pub fn features_at(found: &mut Problems, font: &Font, job: Option<&Job>, list: &[EntryDiagnostic], masters: &[&str]) {
    let masters = if masters.is_empty() { Value::Null } else { json!(masters) };
    let params = job.and_then(|j| match j.target {
        Target::Instance(i) => font.instances.get(i).map(|i| &i.params),
        _ => None,
    });
    let edited = params.and_then(|p| apply_instance_params(&font.features, p).ok());
    let code: &Features = edited.as_ref().unwrap_or(&font.features);
    for d in one_per_name(list.to_vec()).iter().filter(|d| d.diagnostic.is_error()) {
        let place = d.place.as_ref().and_then(|place| Some((place, snippet_of(code, place.entry)?)));
        let Some((place, snippet)) = place else {
            found.add("features", format!("feature code: {}", d.message()), job.map(|j| j.label.as_str()), json!({ "masters": masters }));
            continue;
        };
        let (line, column) = positions(&snippet.code, &[place.range.start]).first().copied().unwrap_or((1, 1));
        let own = group(&font.features, place.entry.kind);
        let same = |e: &glyphcraft_model::Snippet| e.name == snippet.name && e.code == snippet.code;
        let index = if own.get(place.entry.index).is_some_and(same) { Some(place.entry.index) } else { own.iter().position(same) };
        let mut entry = entry_json(code, place.entry);
        if let Some(entry) = entry.as_object_mut() {
            match index {
                Some(index) => entry.insert("index".into(), json!(index)),
                None => entry.remove("index"),
            };
        }
        let kind = match place.entry.kind {
            EntryKind::Prefix => "prefix",
            EntryKind::Class => "class",
            EntryKind::Feature => "feature",
        };
        let place_in_code = format!("{kind} {}, line {line}: {}", snippet.name, d.message());
        // Code the font doesn't have itself comes from a setting of the instance.
        let setting = params.filter(|_| index.is_none()).and_then(|params| brings(params, place.entry.kind, snippet));
        let (message, setting) = match setting {
            Some((at, param)) => (format!("{}, {place_in_code}", param.name), json!({ "name": param.name.as_str(), "index": at })),
            None => (place_in_code, Value::Null),
        };
        let more = json!({ "entry": entry, "line": line, "column": column, "masters": masters, "parameter": setting });
        found.add("features", message, job.map(|j| j.label.as_str()), more);
    }
}

/// Adds the error `e` met while building `job`.
pub fn add_error(found: &mut Problems, font: &Font, job: Option<&Job>, e: &EngineError) {
    let instance = job.map(|j| j.label.as_str());
    match e {
        EngineError::Compile(CompileError::Features(list)) => features(found, font, job, list),
        EngineError::Compile(CompileError::DuplicateCodepoint { codepoint: cp, first, second }) => {
            add_shared(found, instance, &[SharedCode { codepoint: *cp, first: first.clone(), second: second.clone() }]);
        }
        EngineError::Compile(CompileError::Interp(InterpError::Incompatible { glyph, mismatches })) => {
            incompatible(found, instance, glyph, mismatches, None);
        }
        EngineError::Compile(CompileError::Glyph { glyph, .. }) => found.add("glyph", e.to_string(), instance, json!({ "glyph": glyph })),
        other => found.add("font", other.to_string(), instance, Value::Null),
    }
}

/// The error `e` met while building `job` in words that name what is wrong, such as the feature and the line.
pub fn told(font: &Font, job: &Job, e: &EngineError) -> String {
    let mut found = Problems::default();
    add_error(&mut found, font, Some(job), e);
    found.message()
}

/// The error of an export none of whose fonts could be built: why each was skipped.
pub fn nothing_built(skipped: &[Value]) -> EngineError {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("?").to_string();
    let reasons: Vec<String> = skipped.iter().map(|v| format!("{}: {}", text(v, "instance"), text(v, "reason"))).collect();
    let message = format!("nothing could be built ({})", reasons.join("; "));
    let mut found = Problems::default();
    for entry in skipped {
        let name = |v: &Value| v.as_str().map(str::to_string);
        let shared = entry.get("codepoints").and_then(Value::as_array).into_iter().flatten().filter_map(|shared| {
            let codepoint = shared.get("codepoint").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok())?;
            let glyphs = shared.get("glyphs")?.as_array()?;
            Some(SharedCode { codepoint, first: name(glyphs.first()?)?, second: name(glyphs.get(1)?)? })
        });
        add_shared(&mut found, entry.get("instance").and_then(Value::as_str), &shared.collect::<Vec<_>>());
    }
    EngineError::Problems { message, data: Box::new(json!({ "errors": found.list, "skipped": skipped })) }
}
