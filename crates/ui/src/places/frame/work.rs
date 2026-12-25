//! The work the window keeps on this computer: texts, marks of what was looked at, recipes, files. It is kept once for
//! the window, outside every arrangement (`arrange`), so that taking, saving or deleting a workspace leaves it alone.
//!
//! It has named [`PARTS`], each with a limit of its own: one that is too large costs only itself. A place gives its
//! parts with [`Place::work`] and takes them back with [`Place::take_work`]. Two sides of the window can show the same
//! place, and the rule of each part says what is kept of the two. The texts of the panel Scripts ([`SCRIPTS`]) are the same
//! wherever it shows: the window gives them itself ([`Work::keep`]) and takes them back (`app::script_texts`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use egui::Id;
use glyphcraft_engine::file_access;
use serde_json::{Map, Value, json};

use super::arrange::Arrangement;
use crate::places::compare;
use crate::places::edit::kern::seen;
use crate::places::edit::texts::MAX_TEXTS;
use crate::places::edit::words::MOST as MAX_OWN;
use crate::places::proof::{self, templates, text_file};
use crate::places::{Place, def, moved};

/// What is kept when both sides have a part, and when it is too large.
#[derive(Clone, Copy)]
enum Rule {
    /// The side that changed it last says what is kept. One that is too large leaves what was kept before.
    Last,
    /// An object whose entries have nothing to do with one another: of each entry the side that changed it last says what
    /// is kept. Too large, it stays as it was before.
    Each,
    /// A list with the one used last in front, and how many it has at most: what a side brings to the front comes first,
    /// what the other one has follows.
    Recent(usize),
    /// The marks of both sides and those kept before are joined. The newer one of a pair counts, and the oldest go when
    /// there are too many.
    Marks { join: fn(&Value, &Value) -> Value, cut: fn(&Value, usize) -> (Value, bool) },
    /// A list of texts: when a side changes, all it has is kept, and what it took out goes. The texts that do not fit are
    /// left out.
    Own,
    /// The texts on the canvases of both sides, those of the first one before, the same words once. The texts that do not
    /// fit are left out.
    Texts,
}

/// A part of the work.
pub struct Part {
    /// Its name in the settings file and for [`Place::take_work`].
    pub name: &'static str,
    /// The places that have it, each with where it stands in the state of the place that `ui.inspect` gives. Files of
    /// windows that kept the work inside the arrangement have it there too.
    at: &'static [(&'static str, &'static str)],
    /// The most bytes it takes as JSON.
    limit: usize,
    rule: Rule,
}

const KB: usize = 1024;

/// The most bytes that what stands behind in the fonts takes.
pub const BEHIND: usize = 48 * KB;

const fn part(name: &'static str, at: &'static [(&'static str, &'static str)], limit: usize, rule: Rule) -> Part {
    Part { name, at, limit, rule }
}

/// The part with the texts of the panel Scripts that the scripts folder lacks.
pub const SCRIPTS: &str = "edit.scripts";

/// Every part of the work.
pub const PARTS: &[Part] = &[
    part("start.text", &[("start", "/text")], 12 * KB, Rule::Last),
    part("edit.texts", &[("edit", "/texts")], 64 * KB, Rule::Texts),
    part("edit.own", &[("edit", "/textPanel/own")], 64 * KB, Rule::Own),
    part("edit.beside", &[("edit", "/tools/space/compare")], 24 * KB, Rule::Each),
    part("edit.behind", &[("edit", "/layers/behind")], BEHIND, Rule::Each),
    part("edit.previewWeight", &[("edit", "/preview/weight")], 2 * KB, Rule::Last),
    // They belong to the window, not to a place, so `ui.inspect` does not show them.
    part(SCRIPTS, &[("edit", "/scripts")], 256 * KB, Rule::Own),
    part("edit.batch", &[("edit", "/batch")], 24 * KB, Rule::Last),
    part("kern.seen", &[("edit", "/tools/kern/seen"), ("kern", "/seen")], 48 * KB, Rule::Marks { join: seen::join, cut: seen::cut }),
    part("features.text", &[("features", "/text")], 12 * KB, Rule::Last),
    part("weights.text", &[("weights", "/text")], 12 * KB, Rule::Last),
    part("weights.place", &[("weights", "/place")], KB, Rule::Last),
    part("compare.files", &[("edit", "/compare/files"), ("compare", "/files")], 28 * KB, Rule::Recent(compare::FILES)),
    // Five texts of 20,000 characters each, at 3 bytes a character.
    part("proof.texts", &[("proof", "/texts")], 320 * KB, Rule::Each),
    part(templates::PART, &[("proof", "/templates")], templates::MAX_BYTES, Rule::Each),
    part("release.formats", &[("release", "/files/formats")], KB, Rule::Last),
    part("release.folders", &[("release", "/files/folders")], 56 * KB, Rule::Each),
];

/// The texts one typed in the places Edit took over: their names among the parts, and where they stood in the state of the
/// place. They are among the person's own texts now.
const TYPED: [(&str, &str, &str); 3] = [("space.own", "space", "/own"), ("kern.own", "kern", "/own"), ("draw.word", "draw", "/word")];
/// The text Kern began with, which nobody typed.
const KERN_FIRST: &str = "Tomorrow AVAILABLE Type";

/// `text`, typed in one of these places, as a part of the work. `None` when nobody typed it.
fn typed(text: &Value) -> Option<Found> {
    let text = text.as_str().filter(|text| !text.trim().is_empty() && *text != KERN_FIRST)?;
    let part = PARTS.iter().find(|part| part.name == "edit.own")?;
    Some(Found { part, value: json!([text]) })
}

const fn sum(parts: &[Part]) -> usize {
    match parts {
        [] => 0,
        // The name, its quotes, the colon and the comma take less than 64.
        [first, rest @ ..] => first.limit + 64 + sum(rest),
    }
}

/// The most bytes all parts take together.
pub const MAX_WORK: usize = sum(PARTS);

/// How many bytes `value` takes in the settings file.
pub fn size(value: &Value) -> usize {
    value.to_string().len()
}

/// How many bytes `text` takes there, with its quotes.
pub fn written(text: &str) -> usize {
    let of = |c: char| match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    };
    2 + text.chars().map(of).sum::<usize>()
}

/// Of `list` the last ones that fit in `limit` bytes. One that is too large by itself costs only itself.
pub fn newest(list: Value, limit: usize) -> Value {
    let Value::Array(all) = list else { return Value::Array(Vec::new()) };
    let mut fits = fits_in(limit);
    let mut kept: Vec<Value> = all.into_iter().rev().filter(|one| fits(one)).collect();
    kept.reverse();
    Value::Array(kept)
}

/// Whether one more value has room in a list of `limit` bytes.
fn fits_in(limit: usize) -> impl FnMut(&Value) -> bool {
    let mut bytes = 2_usize;
    move |one| {
        let with = bytes.saturating_add(size(one) + 1);
        let fits = with <= limit;
        if fits {
            bytes = with;
        }
        fits
    }
}

/// Which of the list `all` are kept: at most `most` of them, as far as they fit in `room` bytes.
fn fitting(all: &[Value], most: usize, room: usize) -> Vec<bool> {
    let (mut fits, mut count) = (fits_in(room), 0);
    let stays = |one| {
        let stays = count < most && fits(one);
        count += usize::from(stays);
        stays
    };
    all.iter().map(stays).collect()
}

/// Which texts of the list `all` the part with the rule [`Rule::Own`] keeps.
fn own_fitting(part: &Part, all: &[Value]) -> Vec<bool> {
    fitting(all, MAX_OWN, part.limit)
}

/// Which of all the texts of the panel Scripts [`Work::keep`] keeps.
pub fn scripts_fitting(all: &[Value]) -> Vec<bool> {
    PARTS.iter().find(|part| part.name == SCRIPTS).map(|part| own_fitting(part, all)).unwrap_or_default()
}

/// Nothing is there to keep. An empty text is something: somebody may have typed it.
fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(all) => all.is_empty(),
        Value::Object(all) => all.is_empty(),
        _ => false,
    }
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// The texts of two canvases. The same words in another size or weight are the same text.
fn texts(one: &Value, other: &Value) -> Value {
    let words = |text: &Value| (text.get("text").cloned(), text.get("features").cloned());
    let mut all = list(one.get("texts")).to_vec();
    let known: Vec<_> = all.iter().map(words).collect();
    all.extend(list(other.get("texts")).iter().filter(|text| !known.contains(&words(text))).cloned());
    json!({ "texts": all })
}

/// The list `kept` with the texts of `now`, and without those that were in `was` and are gone.
fn own(kept: Option<&Value>, was: Option<&Value>, now: Option<&Value>) -> Value {
    let (was, now) = (list(was), list(now));
    let mut all: Vec<Value> = list(kept).iter().filter(|text| now.contains(text) || !was.contains(text)).cloned().collect();
    for text in now {
        if !all.contains(text) {
            all.push(text.clone());
        }
    }
    Value::Array(all)
}

/// The entries `kept` with what changed from `was` to `now`.
fn each(kept: Option<&Value>, was: Option<&Value>, now: Option<&Value>) -> Value {
    let entries = |value: Option<&Value>| value.and_then(Value::as_object).cloned().unwrap_or_default();
    let (mut all, was, now) = (entries(kept), entries(was), entries(now));
    all.retain(|key, _| now.contains_key(key) || !was.contains_key(key));
    all.extend(now.into_iter().filter(|(key, value)| was.get(key) != Some(value)));
    Value::Object(all)
}

/// The list `kept` with what `now` has before the first one of `was` in front, without what was in `was` and is gone, and
/// at most `most` long.
fn recent(kept: Option<&Value>, was: Option<&Value>, now: Option<&Value>, most: usize) -> Value {
    let (was, now) = (list(was), list(now));
    let mut all: Vec<Value> = now.iter().take_while(|one| was.first() != Some(*one)).cloned().collect();
    for one in list(kept) {
        if !all.contains(one) && (now.contains(one) || !was.contains(one)) {
            all.push(one.clone());
        }
    }
    all.truncate(most);
    Value::Array(all)
}

/// The work as it is kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    parts: BTreeMap<&'static str, Value>,
    /// The parts of which not everything fitted the last time.
    over: BTreeSet<&'static str>,
    /// Those of them the person was not told of yet.
    untold: Vec<&'static str>,
}

impl Work {
    /// Reads what [`Work::write`] gave. A part that cannot be read costs only itself: the place that takes it checks it.
    pub fn read(value: &Value) -> Work {
        let mut work = Work::default();
        for part in PARTS {
            if let Some(value) = value.get(part.name) {
                work.add(part, value);
            }
        }
        work.take_over(TYPED.iter().filter_map(|(name, ..)| typed(value.get(*name)?)).collect());
        work
    }

    pub fn write(&self) -> Value {
        Value::Object(self.parts.iter().map(|(name, value)| ((*name).to_string(), value.clone())).collect::<Map<_, _>>())
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.parts.get(name)
    }

    /// The parts that `place` has.
    pub fn of<'a>(&'a self, place: &'a str) -> impl Iterator<Item = (&'static str, &'a Value)> + 'a {
        let has = move |part: &&Part| part.at.iter().any(|(id, _)| *id == place);
        PARTS.iter().filter(has).filter_map(|part| Some((part.name, self.parts.get(part.name)?)))
    }

    /// Takes over the work an arrangement had inside, as far as there is none yet; what can be joined is.
    pub fn take_over(&mut self, found: Vec<Found>) {
        for Found { part, value } in found {
            self.add(part, &value);
        }
    }

    /// As [`Work::take_over`], but only the marks. A workspace of an older version can have texts in it that the person
    /// took out since.
    pub fn take_marks(&mut self, found: Vec<Found>) {
        self.take_over(found.into_iter().filter(|found| matches!(found.part.rule, Rule::Marks { .. })).collect());
    }

    fn add(&mut self, part: &'static Part, value: &Value) {
        if empty(value) {
            return;
        }
        let kept = self.parts.get(part.name);
        let next = match (part.rule, kept) {
            (Rule::Marks { join, .. }, kept) => join(kept.unwrap_or(&Value::Null), value),
            (Rule::Own, kept) => own(kept, None, Some(value)),
            (Rule::Texts, Some(kept)) => texts(kept, value),
            // What is kept counts where both have an entry.
            (Rule::Each, kept) => each(Some(value), None, kept),
            (Rule::Recent(most), kept) => recent(Some(value), None, kept, most),
            (Rule::Last, Some(kept)) if kept.as_str() != Some("") => return,
            _ => value.clone(),
        };
        self.put(part, next);
    }

    /// Keeps `value` as the part `name` in place of what was kept, as far as its limit allows.
    pub fn keep(&mut self, name: &str, value: Value) {
        if let Some(part) = PARTS.iter().find(|part| part.name == name) {
            self.put(part, value);
        }
    }

    /// Keeps `value`, as far as the part's limit allows.
    fn put(&mut self, part: &'static Part, value: Value) {
        let some = |all: &[Value], stays: Vec<bool>| {
            let kept: Vec<Value> = all.iter().zip(stays).filter(|(_, stays)| *stays).map(|(one, _)| one.clone()).collect();
            let whole = kept.len() == all.len();
            (kept, whole)
        };
        let (value, whole) = match part.rule {
            Rule::Own => {
                let all = list(Some(&value));
                let (kept, whole) = some(all, own_fitting(part, all));
                (Some(Value::Array(kept)), whole)
            }
            Rule::Texts => {
                let all = list(value.get("texts"));
                // The object around the list takes 12 bytes.
                let (kept, whole) = some(all, fitting(all, MAX_TEXTS, part.limit.saturating_sub(12)));
                (Some(json!({ "texts": kept })), whole)
            }
            Rule::Marks { cut, .. } => {
                let (kept, whole) = cut(&value, part.limit);
                (Some(kept), whole)
            }
            Rule::Last | Rule::Each | Rule::Recent(_) => {
                let fits = size(&value) <= part.limit;
                (fits.then_some(value), fits)
            }
        };
        match value {
            Some(value) if empty(&value) => {
                self.parts.remove(part.name);
            }
            Some(value) => {
                self.parts.insert(part.name, value);
            }
            None => {}
        }
        if whole {
            self.over.remove(part.name);
        } else if self.over.insert(part.name) && !self.untold.contains(&part.name) {
            self.untold.push(part.name);
        }
    }

    /// The parts of which something was too large to keep, each once until everything of it fits again.
    pub fn untold(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.untold)
    }

    pub fn tells(&self) -> bool {
        !self.untold.is_empty()
    }
}

/// The place that the part `name` is of; the first one, when several have it.
pub fn place_of(name: &str) -> Option<&'static str> {
    PARTS.iter().find(|part| part.name == name)?.at.first().map(|(place, _)| *place)
}

/// What one instance of a place has of a part.
pub struct Given {
    slot: Id,
    place: &'static str,
    part: &'static Part,
    value: Option<Value>,
}

/// The work `made`, the place `id` in `slot`, has now: every part it can have.
pub fn given(slot: Id, id: &'static str, made: &dyn Place) -> Vec<Given> {
    let mut work: BTreeMap<&'static str, Value> = made.work().into_iter().filter(|(_, value)| !empty(value)).collect();
    let has = |part: &&Part| part.at.iter().any(|(place, _)| *place == id);
    PARTS.iter().filter(has).map(|part| Given { slot, place: id, part, value: work.remove(part.name) }).collect()
}

/// The work, and what the places of the window gave of it last.
#[derive(Default)]
pub struct Kept {
    pub work: Work,
    given: Vec<Given>,
}

impl Kept {
    pub fn new(work: Work) -> Kept {
        Kept { work, given: Vec::new() }
    }

    /// The places have what is kept, from here on: they were just handed it, or it was noted before they moved.
    pub fn begin(&mut self, now: Vec<Given>) {
        self.given = now;
    }

    /// A place that was just made and handed the work that is kept has it from here on.
    pub fn met(&mut self, new: Vec<Given>) {
        self.given.extend(new);
    }

    /// Follows what changed in the places since the last call. `now` is what all of them have, the first side before the
    /// second. A place that went away takes nothing with it.
    pub fn follow(&mut self, now: Vec<Given>) {
        for one in &now {
            let same = |g: &&Given| g.slot == one.slot && g.place == one.place && g.part.name == one.part.name;
            // A place that is new here has changed what differs from how every new one begins.
            let begins;
            let was = match self.given.iter().find(same) {
                Some(before) => before.value.as_ref(),
                None => {
                    begins = fresh(one.place, one.part.name);
                    begins.as_ref()
                }
            };
            if was == one.value.as_ref() {
                continue;
            }
            let kept = self.work.parts.get(one.part.name);
            let next = match (one.part.rule, &one.value) {
                (Rule::Own, now) => own(kept, was, now.as_ref()),
                (Rule::Each, now) => each(kept, was, now.as_ref()),
                (Rule::Recent(most), now) => recent(kept, was, now.as_ref(), most),
                (Rule::Last, Some(value)) => value.clone(),
                (Rule::Last, None) => Value::Null,
                (Rule::Marks { join, .. }, Some(value)) => join(value, kept.unwrap_or(&Value::Null)),
                (Rule::Texts, Some(_)) => {
                    let sides = now.iter().filter(|g| g.part.name == one.part.name).filter_map(|g| g.value.as_ref());
                    sides.fold(Value::Null, |all, side| texts(&all, side))
                }
                (Rule::Marks { .. } | Rule::Texts, None) => continue,
            };
            self.work.put(one.part, next);
        }
        self.given = now;
    }
}

/// What a new instance of `place` has of the part `name`.
fn fresh(place: &str, name: &str) -> Option<Value> {
    let made = (def(place)?.make)();
    made.work().into_iter().find(|(part, _)| *part == name).map(|(_, value)| value).filter(|value| !empty(value))
}

/// Work that stood inside an arrangement.
pub struct Found {
    part: &'static Part,
    value: Value,
}

/// Takes the work out of the states of `window`: files of windows that kept it there have it, and a command that hands
/// over what `ui.inspect` gave. The states of the places Edit took over go.
pub fn lift(window: &mut Arrangement) -> Vec<Found> {
    let mut found = Vec::new();
    for slot in std::iter::once(&mut window.first).chain(window.second.as_mut()) {
        for part in PARTS {
            for (place, at) in part.at {
                let value = slot.states.get_mut(*place).and_then(|state| take(state, at));
                found.extend(value.map(|value| Found { part, value }));
            }
        }
        for (_, place, at) in TYPED {
            found.extend(slot.states.get(place).and_then(|state| typed(state.pointer(at)?)));
        }
        slot.states.retain(|place, _| moved::tool(place).is_none());
    }
    found
}

/// What of `found` a request may hand over: a folder or a file of the work is used when the person presses something, long
/// after the request, so one outside the automation roots is left out here.
pub fn inside_roots(mut found: Vec<Found>) -> Vec<Found> {
    if file_access::current().is_none() {
        return found;
    }
    let inside = |path: &Value, check: fn(&Path) -> Result<(), String>| path.as_str().is_some_and(|path| check(Path::new(path)).is_ok());
    // The person would run the scripts as their own. No method gives them out either.
    found.retain(|found| found.part.name != SCRIPTS);
    for Found { part, value } in &mut found {
        match (part.name, value) {
            // The letters behind of each font, some from the file of another one.
            ("edit.behind", Value::Object(fonts)) => {
                let file = |entry: &Value| entry.pointer("/from/file").is_none_or(|file| inside(file, file_access::check_read));
                for list in fonts.values_mut() {
                    match list {
                        Value::Array(entries) => entries.retain(file),
                        other => *other = Value::Null,
                    }
                }
            }
            ("release.folders", Value::Object(folders)) => folders.retain(|_, folder| inside(folder, file_access::check_write)),
            (templates::PART, Value::Object(all)) => {
                all.retain(|_, one| one.get("file").is_none_or(|file| inside(file, file_access::check_read)));
            }
            ("compare.files", Value::Array(files)) => files.retain(|file| inside(file, file_access::check_read)),
            _ => {}
        }
    }
    found
}

/// `window` as a request hands it over. Proof would open its text files for the person later, so none stays that lies outside
/// the automation roots. A request that read the window was not told such a file: where Proof lacks it, it is `now`, the one
/// the Proof of the first and of the second side has.
pub fn without_outside(mut window: Arrangement, now: [Option<Value>; 2]) -> Arrangement {
    if file_access::current().is_none() {
        return window;
    }
    for (slot, now) in std::iter::once(&mut window.first).chain(window.second.as_mut()).zip(now) {
        let Some(proof) = slot.states.get_mut(proof::DEF.id).and_then(Value::as_object_mut) else { continue };
        let text = |key: &str| proof.get(key).and_then(Value::as_str);
        if text("file").is_some_and(|file| text_file::path(file).is_ok_and(|file| file_access::check_read(&file).is_ok())) {
            continue;
        }
        if text("text") != Some("file") && !proof.contains_key("file") {
            continue;
        }
        proof.insert("file".to_string(), now.unwrap_or_default());
    }
    window
}

/// Takes out of `state` what stands at the JSON pointer `at`.
fn take(state: &mut Value, at: &str) -> Option<Value> {
    let (parent, key) = at.rsplit_once('/')?;
    state.pointer_mut(parent)?.as_object_mut()?.remove(key)
}

/// The state of the place `id` with its work in it, as `ui.inspect` gives it.
pub fn whole(id: &str, made: &dyn Place) -> Value {
    let mut state = made.save();
    for (name, value) in made.work() {
        let at = PARTS.iter().find(|part| part.name == name).and_then(|part| part.at.iter().find(|(place, _)| *place == id));
        if let Some((_, at)) = at {
            put(&mut state, at, value);
        }
    }
    state
}

/// Puts `value` into `state` at the JSON pointer `at`.
pub fn put(state: &mut Value, at: &str, value: Value) {
    let mut here = state;
    for key in at.split('/').skip(1) {
        if !here.is_object() {
            *here = json!({});
        }
        let Some(fields) = here.as_object_mut() else { return };
        here = fields.entry(key).or_insert(Value::Null);
    }
    *here = value;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::places::frame::Places;
    use crate::places::frame::arrange::{MAX_LAST, MAX_LAYOUT, MAX_PANELS, Setups};

    /// An app for places of their own, which show none of its fonts.
    fn app() -> crate::app::GlyphCraftApp {
        crate::testing::TestApp::new().app
    }

    /// A small value of `part`, and one over its limit.
    fn values(part: &Part) -> (Value, Value) {
        let long = "x".repeat(part.limit);
        let lines = |n: usize| (0..n).map(|i| format!("{i:x}\ta{i}\tb\n")).collect::<String>();
        let looks = |n: usize| (0..n).map(|i| json!(["One", format!("a{i}"), i])).collect::<Value>();
        match (part.name, part.rule) {
            ("kern.seen", _) => (json!(format!("FOne\n{}", lines(2))), json!(format!("FOne\n{}", lines(part.limit / 8)))),
            (_, Rule::Marks { .. }) => (looks(2), looks(part.limit / 16)),
            (_, Rule::Own) => (json!(["noh"]), json!(["noh", long])),
            (_, Rule::Texts) => (json!({ "texts": [{ "text": "noh" }] }), json!({ "texts": [{ "text": "noh" }, { "text": long }] })),
            (_, Rule::Last) => (json!("noh"), json!(long)),
            (_, Rule::Each) => (json!({ "own": "noh" }), json!({ "own": long })),
            (_, Rule::Recent(_)) => (json!(["/noh"]), json!([long])),
        }
    }

    /// What a window writes, with a small value in every part.
    fn stored() -> Value {
        let window = json!({ "first": { "place": "marks", "states": { "marks": { "mode": "table" } } }, "share": 0.3 });
        let work: Map<String, Value> = PARTS.iter().map(|part| (part.name.to_string(), values(part).0)).collect();
        Setups::read(&json!({
            "last": window,
            "named": [{ "name": "One", "window": window }, { "name": "Two", "window": window }],
            "work": work,
            "languages": { "fonts": [{ "font": "/a", "languages": ["thai/th"] }], "used": [] },
            "places": [{ "file": "/a", "place": "marks" }],
        }))
        .write()
    }

    #[test]
    fn a_part_over_its_limit_costs_only_itself_and_is_told_once() {
        let whole = stored();
        for part in PARTS {
            let (small, large) = values(part);
            assert!(size(&large) > part.limit, "{}", part.name);
            assert_eq!(whole["work"][part.name], small, "{}", part.name);
            let mut now = whole.clone();
            now["work"][part.name] = large.clone();
            let mut setups = Setups::read(&now);
            let mut read = setups.write();
            let kept = read["work"].as_object_mut().unwrap().remove(part.name).unwrap_or_default();
            assert!(size(&kept) <= part.limit, "{}", part.name);
            match part.rule {
                Rule::Last | Rule::Each | Rule::Recent(_) => assert_eq!(kept, Value::Null, "{}", part.name),
                Rule::Own | Rule::Texts => assert_eq!(kept, small, "{}: what fits stays", part.name),
                Rule::Marks { .. } => assert!(size(&kept) > part.limit / 2, "{}: only the oldest go", part.name),
            }
            let mut others = whole.clone();
            others["work"].as_object_mut().unwrap().remove(part.name);
            assert_eq!(read, others, "{}", part.name);

            // The person is told, once until all of it fits.
            assert_eq!(setups.work.untold(), [part.name]);
            setups.work.put(part, large.clone());
            assert!(!setups.work.tells(), "{}", part.name);
            setups.work.put(part, small.clone());
            // What fitted last stays, and of marks the newest.
            setups.work.put(part, large);
            let stays = if matches!(part.rule, Rule::Marks { .. }) { &kept } else { &small };
            assert_eq!(setups.work.get(part.name), Some(stays), "{}", part.name);
            assert_eq!(setups.work.untold(), [part.name]);
        }
    }

    #[test]
    fn an_entry_that_cannot_be_read_costs_only_itself() {
        let whole = stored();
        let cases = [
            "/last",
            "/last/first",
            "/last/first/states",
            "/last/first/left",
            "/last/second",
            "/last/share",
            "/last/folded",
            "/named/0",
            "/named/0/name",
            "/named/0/window",
            "/languages",
            "/places",
            "/places/0",
            "/work",
        ];
        for case in cases {
            let mut now = whole.clone();
            *now.pointer_mut(case).unwrap() = json!([7]);
            let read = Setups::read(&now).write();
            for (key, value) in whole.as_object().unwrap() {
                if !case.trim_start_matches('/').starts_with(key.as_str()) {
                    assert_eq!(read[key], *value, "{key} without {case}");
                }
            }
            if case.starts_with("/named") {
                assert_eq!(read["named"], json!([whole["named"][1]]), "{case}");
            }
            if case == "/last/share" || case == "/last/folded" {
                assert_eq!(read["last"]["first"], whole["last"]["first"], "{case}");
            }
            if case == "/last/first/left" {
                assert_eq!(read["last"]["first"]["states"], whole["last"]["first"]["states"]);
            }
            // The window opens all the same.
            let setups = Setups::read(&now);
            let window = setups.last.as_ref().map(Arrangement::read).unwrap_or_default();
            assert!(Places::of(window, setups).stored_value().is_object(), "{case}");
        }
        for part in PARTS {
            let mut now = whole.clone();
            now["work"][part.name] = json!(7);
            let setups = Setups::read(&now);
            for other in PARTS.iter().filter(|other| other.name != part.name) {
                assert_eq!(setups.work.get(other.name), whole["work"].get(other.name), "{} without {}", other.name, part.name);
            }
            let _ = Places::of(Arrangement::default(), setups);
        }
    }

    /// A window that kept the work inside its arrangements, in the form it wrote then.
    #[test]
    fn a_file_with_the_work_inside_the_arrangements_opens_with_everything() {
        let edit = |texts: Value, own: Value, seen: &str| {
            json!({
                "faces": ["select", "text"], "tool": "text", "texts": texts,
                "layers": { "behind": [{ "from": "weights", "letter": null, "on": true, "tint": 0, "edge": "left" }] },
                "preview": { "source": "all", "every": false, "weight": null, "size": 32.0, "turned": false, "inverted": false, "blurred": false, "pixels": false },
                "textPanel": { "own": own, "source": "samples" },
                "tools": {
                    "hand": null, "typing": null,
                    "kern": { "seen": seen, "list": { "byValue": true }, "behind": false },
                    "outline": { "alone": true, "word": null, "words": "auto", "stems": true, "hints": "postscript", "note": "annotationText" },
                    "space": { "compare": { "Latin.lower": ["n", "o"] }, "words": "auto", "numbers": true, "between": "none", "level": { "on": false, "at": null } },
                },
            })
        };
        let zebra = json!({ "texts": [{ "text": "zebra", "size": 156.0, "features": [] }] });
        let both = json!({ "texts": [{ "text": "zebra", "size": 90.0, "features": [] }, { "text": "quagga", "size": 90.0, "features": [] }] });
        let pane = json!({ "open": true, "width": 300.0 });
        let kern = json!({ "mode": "own", "own": "Tomato", "seen": "FOne\n1\ta\ty\n", "share": true, "size": 200.0, "words": "auto" });
        let old = json!({
            "last": {
                "bare": false, "beside": "below", "folded": ["kern/left"], "share": 0.4, "shown": { "draw": true },
                "first": { "place": "space", "linked": true, "left": pane, "right": pane, "states": {
                    "edit": edit(zebra, json!(["hoho"]), "FOne\n2\ta\tw\n"), "kern": kern,
                    "space": { "text": "own", "own": "noh", "size": 150.0, "words": "auto" },
                }},
                "second": { "place": "edit", "linked": false, "left": pane, "right": pane, "states": { "edit": edit(both, json!(["nono"]), "") } },
            },
            "named": [{ "name": "Kerning", "window": { "share": 0.3, "first": { "place": "kern", "left": pane, "states": {
                "kern": { "mode": "groups", "own": "Old", "seen": "FTwo\n3\to\to\n" }, "edit": edit(json!({ "texts": [{ "text": "old" }] }), json!(["old"]), "FOne\n9\ta\tw\n"),
            }}}}],
            "languages": { "fonts": [], "used": ["latin/de"] },
            "places": [{ "file": "/a", "place": "kern" }],
        });
        let read = Setups::read(&old);
        let written = read.write();
        let work = &written["work"];
        let words: Vec<&str> = work["edit.texts"]["texts"].as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap()).collect();
        assert_eq!(words, ["zebra", "quagga"]);
        assert_eq!(work["edit.own"], json!(["hoho", "noh", "Tomato", "nono"]), "with what was typed in Space and Kern");
        assert_eq!(work["edit.beside"], json!({ "Latin.lower": ["n", "o"] }));
        assert_eq!(work["kern.seen"], json!("FOne\n2\ta\tw\n1\ta\ty\nFTwo\n3\to\to\n"), "those of the workspace are joined, and older");
        let arranged = format!("{}{}", written["last"], written["named"]);
        for gone in ["zebra", "hoho", "noh", "nono", "Tomato", "Old", "old"] {
            assert!(!arranged.contains(&format!("\"{gone}")), "{gone} in {arranged}");
        }
        assert_eq!(Setups::read(&written).write(), written, "it moves once");

        let window = read.last.as_ref().map(Arrangement::read).unwrap();
        let mut places = Places::of(window, read);
        assert_eq!((places.first.place, places.second.as_ref().unwrap().place, places.window.first.left.width), ("edit", "edit", 300.0));
        let state = whole("edit", places.first.made["edit"].as_ref());
        assert_eq!((&state["tool"], &state["textPanel"]["own"]), (&json!("space"), &json!(["hoho", "noh", "Tomato", "nono"])), "Space was open");
        assert_eq!((&state["textPanel"]["source"], &state["tools"]["space"]["showNumbers"]), (&json!("samples"), &json!(true)));
        assert_eq!((&places.stored_value()["work"], &places.stored_value()["places"]), (work, &json!([{ "file": "/a", "place": "edit" }])));

        // The workspace opens with its place and what it shows, and leaves the work.
        let kerning = places.setups.find("Kerning").unwrap();
        places.arrange(&mut app(), kerning);
        assert_eq!((places.first.place, places.window.share, places.second.is_none()), ("edit", 0.3, true));
        assert_eq!(whole("edit", places.first.made["edit"].as_ref())["tool"], json!("kern"));
        assert_eq!(places.stored_value()["work"], *work);
    }

    #[test]
    fn everything_at_its_limit_fits_into_the_file() {
        let mut setups = Setups::default();
        for part in PARTS {
            let fill = |around: usize| "x".repeat(part.limit - around);
            let value = match part.rule {
                Rule::Last => json!(fill(2)),
                Rule::Each => json!({ "own": fill(10) }),
                Rule::Recent(_) => json!([fill(4)]),
                Rule::Marks { .. } => values(part).1,
                Rule::Own => json!([fill(5)]),
                Rule::Texts => json!({ "texts": [{ "text": fill(12 + 2 + 11 + 1) }] }),
            };
            setups.work.add(part, &value);
            let takes = size(setups.work.get(part.name).unwrap());
            assert!(takes <= part.limit, "{}: {takes}", part.name);
            assert!(takes + 64 > part.limit || matches!(part.rule, Rule::Marks { .. }), "{}: {takes}", part.name);
        }
        setups.places = (0..1000).map(|i| json!({ "file": format!("/{i}/{}", "x".repeat(900)), "place": "edit" })).collect();
        let fonts: Value = (0..1000).map(|i| json!({ "font": format!("/{i}/{}", "x".repeat(900)), "languages": ["thai/th"] })).collect();
        setups.languages = json!({ "fonts": fonts, "used": [] });
        let mut window = Arrangement::default();
        for d in crate::places::PLACES {
            window.first.states.insert(d.id.into(), json!("x".repeat(850)));
        }
        setups.last = Some(window.clone().kept(MAX_LAST));
        let saved = (0..100).filter(|i| setups.save(&format!("{i}"), &window)).count();
        assert!((20..64).contains(&saved), "{saved}");
        assert!(size(&setups.write()) + MAX_PANELS + 64 <= MAX_LAYOUT);
        let read = Setups::read(&setups.write());
        assert_eq!((read.named.len(), read.write()), (saved, setups.write()));

        // One that is far too large is kept with its places alone.
        window.folded = (0..1000).map(|i| format!("marks/{i}{}", "x".repeat(50))).collect();
        assert!(size(&window.clone().kept(MAX_LAST)) <= MAX_LAST);
        assert_eq!(Arrangement::read(&window.kept(MAX_LAST)).first.place, "edit");
    }

    #[test]
    fn taking_and_saving_a_workspace_leaves_the_work() {
        let texts = json!({ "texts": [{ "text": "zebra", "features": [] }] });
        let work = json!({ "edit.texts": texts, "edit.own": ["hoho"], "kern.seen": "FOne\n1\ta\tb\n", "proof.texts": { "own": "noh" } });
        for second in [Value::Null, json!({ "place": "edit" }), json!({ "place": "marks" })] {
            let window = Arrangement::read(&json!({ "first": { "place": "edit" }, "second": second }));
            let mut places = Places::of(window, Setups::read(&json!({ "work": work })));
            assert_eq!(places.stored_value()["work"], work, "{second}");
            let arrangement = places.arrangement();
            assert!(places.setups.save("Mine", &arrangement));
            assert_eq!(places.stored_value()["work"], work, "saved with {second}");
            assert!(!places.setups.named[0].window.to_string().contains("hoho"));

            // Each side adds something, and one takes a text out.
            places.first.made.get_mut("edit").unwrap().take_work("edit.own", &json!(["nono"]));
            let side = places.second.as_mut().unwrap_or(&mut places.first);
            side.made.get_mut("edit").unwrap().take_work("kern.seen", &json!("FOne\n2\ta\tc\n"));
            let now = places.stored_value()["work"].clone();
            assert_eq!(now["edit.own"], json!(["nono"]), "{second}");
            assert!(["a\tb", "a\tc"].iter().all(|pair| now["kern.seen"].as_str().unwrap().contains(pair)), "{now}");
            for window in [places.setups.find("Mine").unwrap(), Arrangement::default(), places.setups.find("Mine").unwrap()] {
                places.arrange(&mut app(), window);
                assert_eq!(places.stored_value()["work"], now, "taken with {second}");
            }
        }
    }

    /// A place that shows for the first time on a side has what is kept, and what it changes takes nothing from the other
    /// side: after a restart both are there.
    #[test]
    fn a_side_that_opens_later_has_the_work_and_leaves_it() {
        use crate::places::frame::arrange::Beside;

        for begins_with in ["proof", "marks"] {
            let window = Arrangement::read(&json!({ "first": { "place": "proof" } }));
            let mut places = Places::of(window, Setups::default());
            let typed = |slot: &mut crate::places::frame::Slot, texts: Value| slot.made.get_mut("proof").unwrap().take_work("proof.texts", &texts);
            let has = |slot: &crate::places::frame::Slot| slot.made["proof"].work().remove(0).1;
            typed(&mut places.first, json!({ "own": "noh" }));
            let mut app = app();
            places.beside(&mut app, Some((begins_with, Beside::Right)));
            places.show_there(true, "proof");
            assert_eq!(has(places.second.as_ref().unwrap()), json!({ "own": "noh" }), "{begins_with}");

            // Both change something before anything is noted.
            typed(&mut places.first, json!({ "own": "nono" }));
            typed(places.second.as_mut().unwrap(), json!({ "own": "noh", "story": "hoho" }));
            let both = json!({ "own": "nono", "story": "hoho" });
            assert_eq!(places.stored_value()["work"]["proof.texts"], both, "{begins_with}");

            // What a side changed last is kept when the side goes.
            typed(places.second.as_mut().unwrap(), json!({ "own": "noh" }));
            places.beside(&mut app, None);
            let stored = places.stored_value();
            assert_eq!(stored["work"]["proof.texts"], json!({ "own": "nono" }), "{begins_with}");
            let again = Places::of(Arrangement::read(&json!({ "first": { "place": "proof" } })), Setups::read(&stored));
            assert_eq!(has(&again.first), json!({ "own": "nono" }), "{begins_with}");
        }
    }

    /// Many pairs checked at once are more than the marks may take before any of them was kept.
    #[test]
    fn marks_over_their_limit_are_told_of_also_when_they_come_at_once() {
        let part = PARTS.iter().find(|part| part.name == "kern.seen").unwrap();
        let mut places = Places::of(Arrangement::read(&json!({ "first": { "place": "edit" } })), Setups::default());
        let mark = |places: &mut Places, marks: Value| {
            places.first.made.get_mut("edit").unwrap().take_work("kern.seen", &marks);
            size(&places.stored_value()["work"]["kern.seen"])
        };
        let (small, large) = values(part);
        assert_eq!((mark(&mut places, small.clone()), places.work_too_large()), (size(&small), false));
        let kept = mark(&mut places, large);
        assert!((part.limit / 2..=part.limit).contains(&kept), "{kept}");
        assert!(places.work_too_large());
    }

    /// Every page of Proof at its longest, in a script whose letters take 3 bytes each.
    #[test]
    fn the_longest_proof_texts_are_all_kept() {
        let long = "\u{e19}".repeat(20_000);
        let texts: Map<String, Value> = ["own", "story", "languages", "capitals", "sizes"].iter().map(|id| ((*id).into(), json!(long))).collect();
        let mut places = Places::of(Arrangement::read(&json!({ "first": { "place": "proof" } })), Setups::default());
        places.first.made.get_mut("proof").unwrap().take_work("proof.texts", &json!(texts));
        assert!(places.stored_value()["work"]["proof.texts"] == json!(texts));
        assert!(!places.work_too_large());
    }

    /// What two sides have of one place, and what is kept of it.
    #[test]
    fn two_sides_are_joined_or_the_last_change_counts() {
        let slots = [Id::unique("first"), Id::unique("second")];
        let given = |name: &str, sides: [Value; 2]| -> Vec<Given> {
            let part = PARTS.iter().find(|part| part.name == name).unwrap();
            let one = |(slot, value): (Id, Value)| Given { slot, place: "edit", part, value: Some(value).filter(|v| !empty(v)) };
            slots.into_iter().zip(sides).map(one).collect()
        };
        let text = |words: &str, size: f32| json!({ "text": words, "size": size, "features": [] });
        let texts = |all: &[Value]| json!({ "texts": all });
        // The part, what both sides have to begin with, what they have next, and what is kept then.
        let cases = [
            ("edit.own", [json!(["a", "b"]), json!(["a", "b"])], [json!(["b"]), json!(["a", "b", "c"])], json!(["b", "a", "c"])),
            ("edit.own", [json!(["a", "b"]), json!(["a", "b"])], [json!(["a", "b"]), json!(["a"])], json!(["a"])),
            (
                "edit.texts",
                [texts(&[text("a", 1.0)]), json!(null)],
                [texts(&[text("a", 2.0)]), texts(&[text("a", 1.0), text("b", 1.0)])],
                texts(&[text("a", 2.0), text("b", 1.0)]),
            ),
            ("features.text", [json!("a"), json!("a")], [json!("a"), json!("b")], json!("b")),
            ("features.text", [json!("a"), json!("b")], [json!("c"), json!("b")], json!("c")),
            // What one side changed stays when the other one changes something else.
            (
                "proof.texts",
                [json!({"story": "a", "own": "b"}), json!({"story": "a", "own": "b"})],
                [json!({"story": "a1", "own": "b"}), json!({"story": "a", "own": "b", "sizes": "c"})],
                json!({"story": "a1", "own": "b", "sizes": "c"}),
            ),
            (
                "proof.texts",
                [json!({"story": "a", "own": "b"}), json!({"story": "a", "own": "b"})],
                [json!({"own": "b"}), json!({"story": "a", "own": "b1"})],
                json!({"own": "b1"}),
            ),
            ("proof.texts", [json!({"own": "b"}), json!({"own": "b"})], [json!({"own": "b1"}), json!({"own": "b2"})], json!({"own": "b2"})),
            (
                "compare.files",
                [json!(["/a", "/b"]), json!(["/a", "/b"])],
                [json!(["/c", "/a", "/b"]), json!(["/d", "/a", "/b"])],
                json!(["/d", "/c", "/a", "/b"]),
            ),
            ("compare.files", [json!(["/a", "/b"]), json!(["/a", "/b"])], [json!(["/b", "/a"]), json!(["/a"])], json!(["/a"])),
            (
                "compare.files",
                [json!(["/1", "/2", "/3", "/4", "/5"]), json!(null)],
                [json!(["/1", "/2", "/3", "/4", "/5"]), json!(["/7", "/6"])],
                json!(["/7", "/6", "/1", "/2", "/3", "/4"]),
            ),
            ("kern.seen", [json!(""), json!("")], [json!("FOne\n1\ta\tb\n"), json!("FOne\n2\ta\tc\n")], json!("FOne\n2\ta\tc\n1\ta\tb\n")),
        ];
        for (name, begin, next, expected) in cases {
            let mut kept = Kept::default();
            kept.follow(given(name, begin));
            kept.follow(given(name, next.clone()));
            assert_eq!(kept.work.get(name), Some(&expected), "{name}: {next:?}");
            // A side that goes away takes nothing with it.
            kept.follow(given(name, next).into_iter().take(1).collect());
            assert_eq!(kept.work.get(name), Some(&expected), "{name}");
        }
    }
}
