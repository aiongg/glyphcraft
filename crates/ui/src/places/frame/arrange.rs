//! The arrangement of the window as plain data: which places stand where, their panes, folded sections and what the
//! bar shows. It is saved under a name and restored ([`Setups`]), and holds nothing of the font: a setup made with one
//! font opens with any other, and a place the font does not show is replaced by the first it does. The work, such as
//! texts, is kept once beside all arrangements (`work`).
//!
//! All of it goes into one file with the panels of the other window. Every part of it has a limit that is checked when
//! it is written, and together they fit into the file ([`MAX_LAYOUT`]).

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::work::{self, MAX_WORK, Work};
use crate::places::tokens::size;
use crate::places::{edit, moved};

/// Most setups kept and the longest name of one.
const MAX_SETUPS: usize = 64;
pub const MAX_NAME: usize = 60;
/// The most bytes as JSON of the state of one place, a setup, and all setups together. A window with every place made on
/// both sides takes about 6 KB.
const MAX_STATE: usize = 8 * 1024;
const MAX_SETUP: usize = 12 * 1024;
const MAX_NAMED: usize = 304 * 1024;
/// The same of the arrangement the window had last, the languages, and the places of the fonts.
pub const MAX_LAST: usize = 48 * 1024;
const MAX_LANGUAGES: usize = 48 * 1024;
const MAX_PLACES: usize = 48 * 1024;
/// The same of the panels of the window with panels (`shell::kept_layout`), which stand beside all this in the file.
pub const MAX_PANELS: usize = 48 * 1024;
/// The most bytes the layout of the window takes when every part is at its limit: 469 KB of work, 304 of setups, 192 of the
/// other four, and one for the names of the parts and what stands around them. The app's settings file takes 1 MB.
pub const MAX_LAYOUT: usize = MAX_WORK + MAX_NAMED + MAX_LAST + MAX_LANGUAGES + MAX_PLACES + MAX_PANELS + 1024;

/// A pane beside a place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pane {
    pub open: bool,
    pub width: f32,
}

impl Default for Pane {
    fn default() -> Self {
        Pane { open: true, width: size::LEFT }
    }
}

impl Pane {
    fn checked(self, default: f32) -> Pane {
        let width = if self.width.is_finite() { self.width.clamp(*size::PANE.start(), *size::PANE.end()) } else { default };
        Pane { width, ..self }
    }
}

/// One place in the window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotSetup {
    /// The place's id (`PlaceDef::id`).
    pub place: String,
    pub left: Pane,
    pub right: Pane,
    /// Whether it shows the letter and weight of the first place; else it keeps its own.
    pub linked: bool,
    /// How the place itself looks, by place id: `Place::save`.
    pub states: BTreeMap<String, Value>,
}

impl Default for SlotSetup {
    fn default() -> Self {
        SlotSetup {
            place: crate::places::edit::DEF.id.into(),
            left: Pane::default(),
            right: Pane { open: true, width: size::RIGHT },
            linked: true,
            states: BTreeMap::new(),
        }
    }
}

/// Where the second place stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Beside {
    #[default]
    Right,
    Below,
}

/// The window's arrangement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Arrangement {
    pub first: SlotSetup,
    pub second: Option<SlotSetup>,
    pub beside: Beside,
    /// The second place's part of the room, 0 to 1.
    pub share: f32,
    /// The panes are off for now (the button in the top bar); each keeps whether it is open.
    pub bare: bool,
    /// The sections a press folded, and those it opened of the ones that begin folded, as `place/section`.
    pub folded: BTreeSet<String>,
    /// The panels of Edit (`edit::frame::Dock::stored`); `None` as they came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock: Option<Value>,
    /// Places the person added to the bar or took out of it, against what the font asks for.
    pub shown: BTreeMap<String, bool>,
}

impl Default for Arrangement {
    fn default() -> Self {
        Arrangement {
            first: SlotSetup::default(),
            second: None,
            beside: Beside::Right,
            share: 0.42,
            bare: false,
            folded: BTreeSet::new(),
            dock: None,
            shown: BTreeMap::new(),
        }
    }
}

/// Reads a struct of which every field has a default: a field that cannot be read costs only itself.
fn read_fields<T: DeserializeOwned + Default>(value: &Value) -> T {
    let alone = |key: &String, value: &Value| Value::Object(Map::from_iter([(key.clone(), value.clone())]));
    let fields = value.as_object().into_iter().flatten().filter(|(key, value)| serde_json::from_value::<T>(alone(key, value)).is_ok());
    let fields = fields.map(|(key, value)| (key.clone(), value.clone())).collect();
    serde_json::from_value(Value::Object(fields)).unwrap_or_default()
}

impl Arrangement {
    /// Reads an arrangement; what it lacks or has wrong takes its default.
    pub fn read(value: &Value) -> Arrangement {
        let slot = |key: &str| value.get(key).filter(|slot| slot.is_object()).map(read_fields::<SlotSetup>);
        let mut rest = value.clone();
        if let Some(rest) = rest.as_object_mut() {
            rest.retain(|key, _| key != "first" && key != "second");
        }
        Arrangement { first: slot("first").unwrap_or_default(), second: slot("second"), ..read_fields(&rest) }.moved().checked()
    }

    pub fn write(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Edit stands where a place it took over stood, with the tool that does its work. What these places kept of how they
    /// looked goes over as far as Edit shows the same and has nothing of its own; their texts and marks are the work's
    /// ([`work::lift`]), which takes their states out.
    fn moved(mut self) -> Arrangement {
        /// The place, what it kept, and where Edit has it.
        const LOOKS: [(&str, &str, &str); 3] =
            [("draw", "stems", "/tools/outline/stems"), ("space", "words", "/tools/space/words"), ("kern", "words", "/tools/kern/words")];
        let id = edit::DEF.id;
        let mut old = false;
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut()) {
            let tool = moved::tool(&slot.place);
            old |= tool.is_some() || slot.states.keys().any(|place| moved::tool(place).is_some());
            for (place, key, at) in LOOKS {
                if let Some(look) = slot.states.get(place).and_then(|state| state.get(key)).cloned() {
                    let state = slot.states.entry(id.into()).or_default();
                    if state.pointer(at).is_none() {
                        work::put(state, at, look);
                    }
                }
            }
            if let Some(tool) = tool {
                slot.place = id.into();
                work::put(slot.states.entry(id.into()).or_default(), "/tool", tool.into());
            }
        }
        // The folds of their sections go with them.
        self.folded.retain(|key| key.split_once('/').is_none_or(|(place, _)| moved::tool(place).is_none()));
        for (place, ..) in moved::MOVED {
            old |= self.shown.remove(place).is_some();
        }
        if old {
            // Edit had been taken out of the bar beside them: now it is the way to their work.
            self.shown.remove(id);
        }
        self
    }

    fn checked(mut self) -> Arrangement {
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut()) {
            slot.left = slot.left.checked(size::LEFT);
            slot.right = slot.right.checked(size::RIGHT);
        }
        self.share = if self.share.is_finite() { self.share.clamp(0.2, 0.8) } else { 0.42 };
        self
    }

    /// The arrangement as it is kept, in `limit` bytes. What places keep of how they look takes far less: one that takes
    /// more than it may is left out, then all of them, then the folded sections and the panels.
    pub fn kept(mut self, limit: usize) -> Value {
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut()) {
            slot.states.retain(|_, state| work::size(state) <= MAX_STATE);
        }
        let whole = self.write();
        if work::size(&whole) <= limit {
            return whole;
        }
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut()) {
            slot.states.clear();
        }
        let bare = self.write();
        if work::size(&bare) <= limit {
            return bare;
        }
        let of = |slot: &SlotSetup| SlotSetup { place: crate::places::def(&slot.place).map_or("", |d| d.id).into(), ..slot.clone() };
        let (first, second) = (of(&self.first), self.second.as_ref().map(of));
        Arrangement { first, second, folded: BTreeSet::new(), dock: None, shown: BTreeMap::new(), ..self }.write()
    }

    /// Whether the section `section` of `place` is folded.
    pub fn is_folded(&self, place: &str, section: &str) -> bool {
        self.folded.contains(&format!("{place}/{section}"))
    }

    pub fn fold(&mut self, place: &str, section: &str, folded: bool) {
        let key = format!("{place}/{section}");
        if folded {
            self.folded.insert(key);
        } else {
            self.folded.remove(&key);
        }
    }
}

/// A named arrangement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub name: String,
    pub window: Value,
}

impl Setup {
    /// The bytes it takes among the others.
    fn size(&self) -> usize {
        // The names of its two fields and what stands around them.
        work::written(&self.name) + work::size(&self.window) + 20
    }
}

/// The saved setups and the arrangement the window had last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setups {
    pub last: Option<Value>,
    pub named: Vec<Setup>,
    /// The window's work, whatever arrangement is taken.
    pub work: Work,
    /// The languages chosen for each font (`Chosen::save`): they belong to the font, so a setup does not change them.
    pub languages: Value,
    /// The place each font file showed last ([`Visits::save`]).
    pub places: Value,
}

/// Most font files whose last place is kept.
const MAX_VISITS: usize = 100;

/// Which place each font file showed last, the one noted last at the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visits(Vec<(String, &'static str)>);

impl Visits {
    /// Reads what [`Visits::save`] gave; a place that is gone is left out, and Edit stands for those it took over.
    pub fn read(value: &Value) -> Visits {
        let one = |v: &Value| {
            let id = v.get("place")?.as_str()?;
            Some((v.get("file")?.as_str()?.to_string(), crate::places::def(moved::place(id))?.id))
        };
        Visits(value.as_array().into_iter().flatten().take(MAX_VISITS).filter_map(one).collect())
    }

    pub fn save(&self) -> Value {
        self.0.iter().map(|(file, place)| serde_json::json!({ "file": file, "place": place })).collect()
    }

    pub fn of(&self, file: &str) -> Option<&'static str> {
        self.0.iter().find(|(f, _)| f == file).map(|(_, place)| *place)
    }

    pub fn note(&mut self, file: &str, place: &'static str) {
        if self.0.last().is_some_and(|(f, p)| f == file && *p == place) {
            return;
        }
        self.0.retain(|(f, _)| f != file);
        self.0.push((file.to_string(), place));
        let over = self.0.len().saturating_sub(MAX_VISITS);
        self.0.drain(..over);
    }
}

impl Setups {
    /// Reads what [`Setups::write`] gave. An entry that cannot be read costs only itself.
    ///
    /// Files of windows that kept the work inside the arrangements open too: that of the window as it was left goes over
    /// into [`Setups::work`], where the next write has it. A named setup gives only its marks, and loses the rest.
    pub fn read(value: &Value) -> Setups {
        let of = |key: &str| value.get(key).cloned().unwrap_or_default();
        let mut work = Work::read(&of("work"));
        let last = value.get("last").filter(|last| last.is_object()).map(|last| {
            let mut last = Arrangement::read(last);
            work.take_over(work::lift(&mut last));
            last.kept(MAX_LAST)
        });
        let mut setups = Setups { last, languages: of("languages"), places: of("places"), ..Setups::default() };
        for one in value.get("named").and_then(Value::as_array).into_iter().flatten() {
            let (Some(name), Some(window)) = (one.get("name").and_then(Value::as_str), one.get("window").filter(|w| w.is_object())) else {
                log::warn!("a kept workspace cannot be read, and is left out");
                continue;
            };
            let mut window = Arrangement::read(window);
            work.take_marks(work::lift(&mut window));
            if !setups.save(name, &window) {
                log::warn!("there is no room for the kept workspace `{name}`");
            }
        }
        setups.work = work;
        setups
    }

    /// As it is kept: at most [`MAX_LAYOUT`] without the panels of the other window. The oldest languages and places of
    /// fonts go when there are too many.
    pub fn write(&self) -> Value {
        let mut languages = self.languages.clone();
        if let Some(fonts) = languages.get_mut("fonts") {
            *fonts = work::newest(fonts.take(), MAX_LANGUAGES - 4096);
        }
        if work::size(&languages) > MAX_LANGUAGES {
            languages = Value::Null;
        }
        json!({
            "last": self.last,
            "named": self.named,
            "work": self.work.write(),
            "languages": languages,
            "places": work::newest(self.places.clone(), MAX_PLACES),
        })
    }

    /// Keeps `window` under `name`, in place of a setup with that name. `false` when the name is empty or there is no room
    /// for one more. `window` has no work in it, as [`Places::arrangement`](super::Places::arrangement) gives it.
    pub fn save(&mut self, name: &str, window: &Arrangement) -> bool {
        let name: String = name.trim().chars().take(MAX_NAME).collect();
        if name.is_empty() {
            return false;
        }
        let setup = Setup { name, window: window.clone().kept(MAX_SETUP) };
        let others = self.named.iter().filter(|s| s.name != setup.name);
        let (count, bytes) = others.fold((0, 2), |(count, bytes), s| (count + 1, bytes + s.size()));
        if count >= MAX_SETUPS || bytes + setup.size() > MAX_NAMED {
            return false;
        }
        if let Some(kept) = self.named.iter_mut().find(|s| s.name == setup.name) {
            *kept = setup;
            return true;
        }
        self.named.push(setup);
        true
    }

    pub fn find(&self, name: &str) -> Option<Arrangement> {
        self.named.iter().find(|s| s.name == name).map(|s| Arrangement::read(&s.window))
    }

    pub fn remove(&mut self, name: &str) {
        self.named.retain(|s| s.name != name);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_arrangement_comes_back_as_it_was_saved() {
        let mut window = Arrangement { share: 0.3, beside: Beside::Below, ..Default::default() };
        window.second = Some(SlotSetup { place: "edit".into(), ..Default::default() });
        window.first.left = Pane { open: false, width: 300.0 };
        window.first.states.insert("marks".into(), json!({"size": 400.0}));
        window.fold("marks", "left", true);
        let mut setups = Setups::default();
        assert!(setups.save(" Two places ", &window));
        let read = Setups::read(&setups.write());
        assert_eq!(read.find("Two places"), Some(window));
    }

    #[test]
    fn a_broken_arrangement_takes_defaults() {
        assert_eq!(Arrangement::read(&json!("nonsense")), Arrangement::default());
        let odd = Arrangement::read(&json!({"share": 99.0, "first": {"place": "marks", "left": {"open": true, "width": -5.0}}}));
        assert_eq!((odd.share, odd.first.left.width, odd.first.place.as_str()), (0.8, *size::PANE.start(), "marks"));
        assert!(Setups::read(&json!([1])).named.is_empty());
    }

    #[test]
    fn the_last_place_of_a_file_is_kept_and_the_oldest_files_go() {
        let mut visits = Visits::default();
        for n in 0..MAX_VISITS + 1 {
            visits.note(&format!("/{n}"), "marks");
        }
        visits.note("/1", "edit");
        assert_eq!((visits.of("/0"), visits.of("/1"), visits.of("/2")), (None, Some("edit"), Some("marks")));
        assert_eq!(Visits::read(&visits.save()), visits);
        let odd = json!([{"file": "/a", "place": "gone"}, 7, {"file": "/b", "place": "marks"}]);
        assert_eq!(Visits::read(&odd).of("/a"), None);
        assert_eq!(Visits::read(&odd).of("/b"), Some("marks"));
    }

    #[test]
    fn a_setup_needs_a_name_and_replaces_its_own() {
        let mut setups = Setups::default();
        assert!(!setups.save("  ", &Arrangement::default()));
        assert!(setups.save("A", &Arrangement::default()));
        assert!(setups.save("A", &Arrangement { bare: true, ..Default::default() }));
        assert_eq!(setups.named.len(), 1);
        assert!(setups.find("A").unwrap().bare);
    }
}
