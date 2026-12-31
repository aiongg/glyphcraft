//! Keys of a native file this build does not know (`roundtrip.unknownKeysPreserved`).
//!
//! A newer build may write a key without raising the format version when an older one can ignore
//! it. [`parse`] finds the keys the model's deserialisers skipped and *folds* each into the
//! [`Extra`](glyphcraft_model::Extra) of its object, as a native-family entry whose key starts with
//! [`UNKNOWN_KEY`]: it then follows the object through copies, renames, reordering and undo.
//! [`to_value`] puts every folded key back where it was. An object without an `extra` of its own (a
//! glyph's `info`) has its keys folded into the object around it, with the path to them. Between the
//! two there must be no list, whose items may move: a key in an item that has no `extra` (a
//! group, an axis label) cannot be kept, and `parse` reports it.
//!
//! The design is in `docs/spec/30-source-formats.md` › Unknown keys in a native file.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use glyphcraft_model::plist::{Str, Value as Plist, openstep};
use glyphcraft_model::{Extra, Family};
use serde::de::DeserializeOwned;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// The start of the entry key of a folded key; the rest is its path, for people reading it.
const UNKNOWN_KEY: &str = "com.glyphcraft.unknown.";
/// The same for a key beside `font` at the top of the file, held in the font's `extra`.
const HEADER_KEY: &str = "com.glyphcraft.unknownHeader.";
/// The field of an object that holds its entries.
const EXTRA: &str = "extra";
/// The most unknown keys a file may have; one with more is refused, not read without them.
pub const MAX_UNKNOWN: usize = 1_000_000;
/// The longest JSON made into a tree to keep the unknown keys in it: a tree takes many times the memory of its text.
/// This is a glyph of some 500,000 nodes. In anything longer the unknown keys are lost, and said to be.
pub const MAX_TREE: usize = 32 << 20;
/// Of trees of longer text than this there is one at a time, on however many threads a file is read.
const SMALL_TREE: usize = 256 << 10;

/// What the readers of the parts of one file share.
pub struct Budget {
    /// The unknown keys that may still be kept.
    keys: AtomicUsize,
    /// Held while a larger tree is there.
    tree: Mutex<()>,
}

impl Budget {
    pub fn new() -> Budget {
        Budget { keys: AtomicUsize::new(MAX_UNKNOWN), tree: Mutex::new(()) }
    }

    /// Whether one more key may be kept.
    fn take(&self) -> bool {
        self.keys.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1)).is_ok()
    }

    /// Held while there is a tree of `bytes` of text, if that is a larger one.
    pub fn alone(&self, bytes: usize) -> Option<std::sync::MutexGuard<'_, ()>> {
        (bytes > SMALL_TREE).then(|| self.tree.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
/// The most kinds of lost key listed one by one.
const MAX_LOST_LINES: usize = 50;

/// A folded key as the entry's text holds it: JSON, so every JSON value survives exactly.
#[derive(Serialize, Deserialize)]
struct Folded {
    /// The keys from the object holding the entry down to the unknown key.
    path: Vec<String>,
    value: Value,
}

fn folded_text(path: &[String], value: &Value) -> Result<String, serde_json::Error> {
    serde_json::to_string(&Folded { path: path.to_vec(), value: value.clone() })
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

/// A step to a skipped key, as the deserialiser reports it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Seen {
    Key(String),
    Index(usize),
    Variant,
}

/// A step in the file's JSON.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Step {
    Key(String),
    Index(usize),
    /// The key naming an enum's variant: the object it is in can hold no other key.
    Variant(String),
}

fn seen(path: &serde_ignored::Path<'_>) -> Vec<Seen> {
    use serde_ignored::Path;
    let mut out = Vec::new();
    let mut at = path;
    loop {
        at = match at {
            Path::Root => break,
            Path::Seq { parent, index } => {
                out.push(Seen::Index(*index));
                *parent
            }
            Path::Map { parent, key } => {
                out.push(Seen::Key(key.clone()));
                *parent
            }
            Path::NewtypeVariant { parent } => {
                out.push(Seen::Variant);
                *parent
            }
            Path::Some { parent } | Path::NewtypeStruct { parent } => *parent,
        };
    }
    out.reverse();
    out
}

/// A skipped key in words: its keys joined with dots, and `*` for a place in a list.
fn describe(path: &[Seen]) -> String {
    let words = path.iter().filter_map(|s| match s {
        Seen::Key(k) => Some(k.as_str()),
        Seen::Index(_) => Some("*"),
        Seen::Variant => None,
    });
    words.collect::<Vec<_>>().join(".")
}

/// The font or glyph, and the keys its deserialisers skipped.
fn read<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D, budget: &Budget) -> Result<(T, Vec<Vec<Seen>>), D::Error> {
    let mut skipped = Vec::new();
    let mut too_many = false;
    let item: T = serde_ignored::deserialize(d, |path: serde_ignored::Path<'_>| {
        if !too_many && budget.take() {
            skipped.push(seen(&path));
        } else {
            too_many = true;
        }
    })?;
    if too_many {
        return Err(D::Error::custom(format!("more than {MAX_UNKNOWN} keys this build does not know")));
    }
    Ok((item, skipped))
}

/// The one member of an enum's object.
fn only(v: &Value) -> Option<(&String, &Value)> {
    let map = v.as_object()?;
    if map.len() == 1 { map.iter().next() } else { None }
}

/// The JSON steps of a skipped key. The deserialiser does not name the variant it is in.
fn resolve(tree: &Value, path: &[Seen]) -> Option<Vec<Step>> {
    let mut at = tree;
    let mut out = Vec::with_capacity(path.len() + 1);
    for step in path {
        match step {
            Seen::Index(i) => {
                at = at.as_array()?.get(*i)?;
                out.push(Step::Index(*i));
            }
            Seen::Variant => {
                let (name, inner) = only(at)?;
                out.push(Step::Variant(name.clone()));
                at = inner;
            }
            Seen::Key(k) => {
                // A variant with named fields is not reported as a step at all.
                if !at.as_object()?.contains_key(k) {
                    let (name, inner) = only(at)?;
                    out.push(Step::Variant(name.clone()));
                    at = inner;
                }
                at = at.as_object()?.get(k)?;
                out.push(Step::Key(k.clone()));
            }
        }
    }
    Some(out)
}

fn object_mut<'a>(tree: &'a mut Value, path: &[Step]) -> Option<&'a mut Map<String, Value>> {
    let mut at = tree;
    for step in path {
        at = match step {
            Step::Key(k) | Step::Variant(k) => at.as_object_mut()?.get_mut(k)?,
            Step::Index(i) => at.as_array_mut()?.get_mut(*i)?,
        };
    }
    at.as_object_mut()
}

/// An unknown key on its way to an object with an `extra`.
struct Unknown {
    /// The object to hold it.
    holder: Vec<Step>,
    /// The keys from there to it.
    path: Vec<String>,
    value: Value,
    said: String,
}

impl Unknown {
    /// Moves to the object around the holder; false when a list is in between.
    fn hoist(&mut self) -> bool {
        loop {
            match self.holder.pop() {
                None | Some(Step::Index(_)) => return false,
                Some(Step::Key(k)) => {
                    self.path.insert(0, k);
                    return true;
                }
                // The object a variant's key is in is the enum itself, so go on to the next one.
                Some(Step::Variant(k)) => self.path.insert(0, k),
            }
        }
    }

    fn place(&self, tree: &mut Value) -> Result<(), serde_json::Error> {
        let text = openstep::canonical_string(&folded_text(&self.path, &self.value)?);
        let entry = serde_json::json!({ "family": "native", "key": format!("{UNKNOWN_KEY}{}", self.path.join(".")), "value": text });
        let list = object_mut(tree, &self.holder).map(|o| o.entry(EXTRA).or_insert_with(|| Value::Array(Vec::new())));
        match list {
            Some(Value::Array(entries)) => {
                entries.push(entry);
                Ok(())
            }
            _ => Err(serde_json::Error::custom("an object's `extra` is not a list")),
        }
    }
}

/// One line for each kind of place whose keys are lost.
pub fn lost_lines(lost: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for l in lost {
        *counts.entry(l).or_default() += 1;
    }
    let line = |(place, n): (String, usize)| match n {
        1 => format!("the key `{place}` is from a newer GlyphCraft and cannot be kept; saving the file drops it"),
        n => format!("{n} keys `{place}` are from a newer GlyphCraft and cannot be kept; saving the file drops them"),
    };
    let more = counts.len().saturating_sub(MAX_LOST_LINES);
    let mut out: Vec<String> = counts.into_iter().take(MAX_LOST_LINES).map(line).collect();
    if more > 0 {
        out.push(format!(
            "{more} {kinds} from a newer GlyphCraft and cannot be kept",
            kinds = glyphcraft_model::noun(more, "more kind of key is", "more kinds of key are")
        ));
    }
    out
}

/// What [`parse`] read.
pub struct Parsed<T> {
    pub item: T,
    /// The keys that have no place, in words ([`describe`]).
    pub lost: Vec<String>,
}

/// Reads the JSON of a font, or of one glyph, with the keys this build does not know folded into it.
pub fn parse<T: DeserializeOwned>(json: &str, budget: &Budget) -> Result<Parsed<T>, serde_json::Error> {
    let mut d = serde_json::Deserializer::from_str(json);
    let (item, skipped) = read(&mut d, budget)?;
    d.end()?;
    if skipped.is_empty() {
        return Ok(Parsed { item, lost: Vec::new() });
    }
    let _alone = budget.alone(json.len());
    let folded = if json.len() > MAX_TREE { None } else { fold(serde_json::from_str(json)?, &skipped).ok() };
    // It reads without them, so the file opens.
    let (item, lost) = folded.unwrap_or_else(|| (item, skipped.iter().map(|p| describe(p)).collect()));
    Ok(Parsed { item, lost })
}

/// Folds the skipped keys into `tree` and reads the font or glyph from it.
fn fold<T: DeserializeOwned>(mut tree: Value, skipped: &[Vec<Seen>]) -> Result<(T, Vec<String>), serde_json::Error> {
    let mut lost = Vec::new();
    let mut pending = Vec::new();
    let mut taken = HashSet::new();
    for path in skipped {
        // A key given twice is reported twice; the last value is the one in the tree.
        if !taken.insert(path) {
            continue;
        }
        let key = resolve(&tree, path).and_then(|steps| match steps.split_last() {
            Some((Step::Key(k), holder)) => Some((holder.to_vec(), k.clone())),
            _ => None,
        });
        let value = key.as_ref().and_then(|(holder, k)| object_mut(&mut tree, holder)?.remove(k));
        match (key, value) {
            (Some((holder, k)), Some(value)) => pending.push(Unknown { holder, path: vec![k], value, said: describe(path) }),
            _ => lost.push(describe(path)),
        }
    }
    // Which objects have an `extra` is the model's to say: one that has none skips the key, and what
    // was put there moves outwards. Every round shortens the paths of what is left.
    loop {
        for u in &pending {
            u.place(&mut tree)?;
        }
        // The keys put in the tree were counted when they were first read.
        let (item, skipped) = read(&tree, &Budget::new())?;
        if skipped.is_empty() {
            return Ok((item, lost));
        }
        let mut without: HashSet<Vec<Step>> = HashSet::new();
        for path in &skipped {
            match resolve(&tree, path).as_deref().and_then(<[Step]>::split_last) {
                Some((Step::Key(k), holder)) if k == EXTRA => {
                    without.insert(holder.to_vec());
                }
                _ => return Err(serde_json::Error::custom("a key was skipped only the second time")),
            }
        }
        for holder in &without {
            if let Some(o) = object_mut(&mut tree, holder) {
                o.remove(EXTRA);
            }
        }
        let mut moved = Vec::new();
        for mut u in pending {
            if !without.contains(&u.holder) {
                continue;
            }
            if u.hoist() { moved.push(u) } else { lost.push(u.said) }
        }
        pending = moved;
    }
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// The font, or one glyph of it, as JSON, every folded key back in its place. What is written reads back: where a key
/// put back would make the file unreadable (its object was replaced by another kind, or `valid` refuses what it reads
/// as), the entry stays folded in the file.
pub fn to_value<T: Serialize + DeserializeOwned>(item: &T, valid: impl Fn(&T) -> bool) -> Result<Value, serde_json::Error> {
    // First with the objects around a key made again where they are left out for being empty.
    for create in [true, false] {
        let mut v = serde_json::to_value(item)?;
        if !lift(&mut v, create) || T::deserialize(&v).is_ok_and(|item| valid(&item)) {
            return Ok(v);
        }
    }
    serde_json::to_value(item)
}

/// The path and value of a folded key; `None` for any other entry.
fn unfold(entry: &Value) -> Option<Folded> {
    if entry.get("family")?.as_str()? != "native" || !entry.get("key")?.as_str()?.starts_with(UNKNOWN_KEY) {
        return None;
    }
    let text = openstep::parse_fragment(entry.get("value")?.as_str()?).ok()?;
    serde_json::from_str(text.as_str()?).ok()
}

/// Puts the folded keys back, in `v` and everything in it; false when nothing changed.
fn lift(v: &mut Value, create: bool) -> bool {
    match v {
        // Every item is visited, changed or not.
        Value::Array(items) => {
            let mut changed = false;
            for item in items {
                changed |= lift(item, create);
            }
            changed
        }
        Value::Object(map) => {
            let mut changed = false;
            for item in map.values_mut() {
                changed |= lift(item, create);
            }
            if !matches!(map.get(EXTRA), Some(Value::Array(entries)) if entries.iter().any(|e| unfold(e).is_some())) {
                return changed;
            }
            let Some(Value::Array(entries)) = map.remove(EXTRA) else { return changed };
            let mut kept = Vec::new();
            for entry in entries {
                if unfold(&entry).is_some_and(|f| put(map, &f.path, f.value, create)) {
                    changed = true;
                } else {
                    kept.push(entry);
                }
            }
            if !kept.is_empty() {
                map.insert(EXTRA.into(), Value::Array(kept));
            }
            changed
        }
        _ => false,
    }
}

/// Writes `value` at `path` unless the key is there: then the model holds it, and what the model
/// says counts. False when there is no object for it.
fn put(map: &mut Map<String, Value>, path: &[String], value: Value, create: bool) -> bool {
    match path {
        [] => false,
        [key] => {
            map.entry(key.as_str()).or_insert(value);
            true
        }
        [key, rest @ ..] => {
            if create && !map.contains_key(key) {
                map.insert(key.clone(), Value::Object(Map::new()));
            }
            map.get_mut(key).and_then(Value::as_object_mut).is_some_and(|o| put(o, rest, value, create))
        }
    }
}

/// `item` without its folded keys, those beside `font` included, and their number; `None` when it has none.
pub fn without<T: Serialize + DeserializeOwned>(item: &T) -> Result<Option<(T, usize)>, serde_json::Error> {
    let mut v = serde_json::to_value(item)?;
    let dropped = strip(&mut v);
    if dropped == 0 { Ok(None) } else { T::deserialize(&v).map(|bare| Some((bare, dropped))) }
}

/// Removes the folded keys from `v` and everything in it; their number.
fn strip(v: &mut Value) -> usize {
    match v {
        Value::Array(items) => items.iter_mut().map(strip).sum(),
        Value::Object(map) => {
            let mut dropped: usize = map.values_mut().map(strip).sum();
            if let Some(Value::Array(entries)) = map.get_mut(EXTRA) {
                let before = entries.len();
                entries.retain(|e| {
                    let native = e.get("family").and_then(Value::as_str) == Some("native");
                    let folded = e.get("key").and_then(Value::as_str).is_some_and(|k| k.starts_with(UNKNOWN_KEY) || k.starts_with(HEADER_KEY));
                    !(native && folded)
                });
                let removed = before - entries.len();
                dropped += removed;
                if removed > 0 && entries.is_empty() {
                    map.remove(EXTRA);
                }
            }
            dropped
        }
        _ => 0,
    }
}

// ── beside the font ────────────────────────────────────────────────────────────────────────────

/// Keeps a key found beside `font` at the top of the file.
pub fn keep_header(extra: &mut Extra, key: &str, value: Value) -> Result<(), serde_json::Error> {
    let text = folded_text(&[key.to_string()], &value)?;
    extra.insert(Family::Native, format!("{HEADER_KEY}{key}").as_str(), Plist::String(Str::new(text)));
    Ok(())
}

/// Takes the keys [`keep_header`] kept out of the font's JSON, in order.
pub fn take_header(font: &mut Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let Some(map) = font.as_object_mut() else { return out };
    let Some(Value::Array(entries)) = map.get_mut(EXTRA) else { return out };
    entries.retain(|e| {
        let named = e.get("family").and_then(Value::as_str) == Some("native")
            && e.get("key").and_then(Value::as_str).is_some_and(|k| k.starts_with(HEADER_KEY));
        let text = e.get("value").and_then(Value::as_str).filter(|_| named).and_then(|t| openstep::parse_fragment(t).ok());
        let folded = text.as_ref().and_then(Plist::as_str).and_then(|t| serde_json::from_str::<Folded>(t).ok());
        match folded {
            Some(Folded { path, value }) if path.len() == 1 => {
                out.extend(path.into_iter().map(|k| (k, value.clone())));
                false
            }
            _ => true,
        }
    });
    if entries.is_empty() {
        map.remove(EXTRA);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::{Axis, AxisRange, Component, Font, Group, PerAxis, Shape, Transform};
    use serde_json::json;

    use super::*;
    use crate::{load, load_reporting, save};

    /// The limit is that of the file, however many parts it is read in.
    #[test]
    fn the_parts_of_a_file_share_the_limit_of_unknown_keys() {
        let budget = Budget { keys: AtomicUsize::new(3), tree: Mutex::new(()) };
        let glyph = r#"{"name": "a", "layers": [], "new1": 1, "new2": 2}"#;
        assert!(parse::<glyphcraft_model::Glyph>(glyph, &budget).is_ok());
        let error = parse::<glyphcraft_model::Glyph>(glyph, &budget).err().unwrap().to_string();
        assert!(error.contains("keys this build does not know"), "{error}");
    }

    /// A font with every kind of object the tests put a key in, as the file's JSON.
    fn file() -> Value {
        let mut font = Font::new("Future");
        std::sync::Arc::make_mut(&mut font.groups).push(Group { name: "round".into(), members: vec!["O".into()] });
        font.axes.edit().push(Axis {
            name: "Weight".into(),
            tag: "wght".into(),
            range: Some(AxisRange { minimum: 100.0, default: 400.0, maximum: 900.0 }),
            ..Default::default()
        });
        std::sync::Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        {
            let mut a = font.glyph_mut("A").unwrap();
            let transform = Transform::Decomposed { pos: (10.0, 0.0), scale: (1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) };
            a.layers[0].shapes.push(Shape::Component(Component {
                id: Default::default(),
                glyph: "B".into(),
                transform,
                info: Default::default(),
                extra: Extra::new(),
            }));
        }
        serde_json::from_slice(&save(&font).unwrap()).unwrap()
    }

    fn at<'a>(file: &'a mut Value, pointer: &str) -> &'a mut Map<String, Value> {
        file.pointer_mut(pointer).and_then(Value::as_object_mut).unwrap()
    }

    fn index(file: &Value, glyph: &str) -> usize {
        file["font"]["glyphs"].as_array().unwrap().iter().position(|g| g["name"] == glyph).unwrap()
    }

    fn saved(font: &Font) -> Value {
        serde_json::from_slice(&save(font).unwrap()).unwrap()
    }

    #[test]
    fn keys_of_a_newer_build_come_back_where_they_were() {
        let mut f = file();
        let (notdef, a) = (index(&f, ".notdef"), index(&f, "A"));
        let any = json!({ "deep": [1, 2.5, true, null, "x\"\r\ny"], "extra": 3 });
        f["later"] = any.clone();
        for place in [
            "/font".to_string(),
            "/font/source".into(),
            "/font/masters/0".into(),
            "/font/axes/0".into(),
            "/font/axes/0/range".into(),
            format!("/font/glyphs/{a}"),
            format!("/font/glyphs/{a}/layers/0"),
            format!("/font/glyphs/{a}/layers/0/shapes/0/component"),
            format!("/font/glyphs/{a}/layers/0/shapes/0/component/transform/decomposed"),
            format!("/font/glyphs/{notdef}/layers/0/shapes/0/path"),
            format!("/font/glyphs/{notdef}/layers/0/shapes/0/path/nodes/1"),
        ] {
            at(&mut f, &place).insert("later".into(), any.clone());
        }
        // The glyph has no metadata of its own, so its `info` holds the unknown key alone.
        at(&mut f, &format!("/font/glyphs/{a}")).insert("info".into(), json!({ "later": 1 }));
        let (font, lost) = load_reporting(f.to_string().as_bytes()).unwrap();
        assert_eq!(lost, Vec::<String>::new());
        let mut back = saved(&font);
        back["generator"] = f["generator"].clone();
        // Numbers compare by value: the file's layout writes 400.0 as 400.
        assert_eq!(back, serde_json::from_slice::<Value>(&save(&load(f.to_string().as_bytes()).unwrap()).unwrap()).unwrap());
        for place in ["/later", "/font/later", "/font/source/later", "/font/masters/0/later", "/font/axes/0/later", "/font/axes/0/range/later"] {
            assert_eq!(back.pointer(place), Some(&any), "{place}");
        }
        let glyph = &back["font"]["glyphs"][a];
        assert_eq!((&glyph["later"], &glyph["info"]), (&any, &json!({ "later": 1 })));
        let component = &glyph["layers"][0]["shapes"][0]["component"];
        assert_eq!((&component["later"], &component["transform"]["decomposed"]["later"]), (&any, &any));
        let path = &back["font"]["glyphs"][notdef]["layers"][0]["shapes"][0]["path"];
        assert_eq!((&path["later"], &path["nodes"][1]["later"], path["nodes"][0].get("later")), (&any, &any, None));
        assert!(!back.to_string().contains(UNKNOWN_KEY));
        assert_eq!(load(&save(&font).unwrap()).unwrap(), font);
    }

    #[test]
    fn a_key_follows_its_object_and_the_model_wins() {
        let mut f = file();
        let a = index(&f, "A");
        at(&mut f, &format!("/font/glyphs/{a}")).insert("later".into(), json!(7));
        at(&mut f, &format!("/font/glyphs/{a}/layers/0/shapes/0/component/transform/decomposed")).insert("later".into(), json!(8));
        let mut font = load(f.to_string().as_bytes()).unwrap();
        let glyphs: Vec<_> = font.glyphs.iter().rev().cloned().collect();
        font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
        glyphcraft_model::rename_glyphs(&mut font, &[("A".into(), "Alpha".into())]).unwrap();
        // The transform is now of the other kind, so the key in it has no place.
        if let Some(Shape::Component(c)) = font.glyph_mut("Alpha").unwrap().layers[0].shapes.first_mut() {
            c.transform = Transform::Matrix([1.0, 0.0, 0.0, 1.0, 5.0, 0.0]);
        }
        let back = saved(&font);
        let glyph = &back["font"]["glyphs"][index(&back, "Alpha")];
        assert_eq!(glyph["later"], 7);
        assert!(glyph["layers"][0]["shapes"][0]["component"].to_string().contains(UNKNOWN_KEY), "kept folded");
        let again = load(&save(&font).unwrap()).unwrap();
        assert_eq!(again, font);

        // An entry for a key the model knows: what the model says stays, and a value the model
        // could not read does not reach the file as that key.
        let entry = |key: &str, value: Value| Plist::String(Str::new(folded_text(&[key.into()], &value).unwrap()));
        let mut font = Font::new("Known");
        let extra = std::sync::Arc::make_mut(&mut font.extra);
        extra.push(Family::Native, "com.glyphcraft.unknown.family_name", entry("family_name", json!("Other")));
        assert_eq!(saved(&font)["font"]["family_name"], "Known");
        std::sync::Arc::make_mut(&mut font.extra).push(Family::Native, "com.glyphcraft.unknown.note", entry("note", json!(["bad"])));
        assert_eq!(load(&save(&font).unwrap()).unwrap().family_name, "Known");
    }

    #[test]
    fn a_key_with_no_place_is_reported() {
        let mut f = file();
        at(&mut f, "/font/groups/0").insert("later".into(), json!(1));
        at(&mut f, "/font").insert("later".into(), json!(2));
        let (font, lost) = load_reporting(f.to_string().as_bytes()).unwrap();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert!(lost[0].contains("`groups.*.later`"), "{lost:?}");
        assert_eq!(saved(&font)["font"]["later"], 2, "the others are kept");
    }

    #[test]
    fn an_extra_that_is_not_a_list_is_refused() {
        let mut f = file();
        at(&mut f, "/font/glyphs/0/layers/0").insert("extra".into(), json!(1));
        assert!(load(f.to_string().as_bytes()).is_err());
    }
}
