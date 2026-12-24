//! The arrangement of the window as plain data: which places stand where, their panes, folded sections and what the
//! bar shows. It is saved under a name and restored ([`Setups`]), and holds nothing of the font: a setup made with one
//! font opens with any other, and a place the font does not show is replaced by the first it does.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::places::tokens::size;

/// Most setups kept, the longest name of one, and the largest saved state of one place, in bytes.
const MAX_SETUPS: usize = 64;
pub const MAX_NAME: usize = 60;
const MAX_STATE: usize = 64 * 1024;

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
    /// What the place itself keeps, by place id: `Place::save`.
    pub states: BTreeMap<String, Value>,
}

impl Default for SlotSetup {
    fn default() -> Self {
        SlotSetup {
            place: "space".into(),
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

impl Arrangement {
    /// Reads an arrangement; what it lacks or has wrong takes its default.
    pub fn read(value: &Value) -> Arrangement {
        serde_json::from_value::<Arrangement>(value.clone()).unwrap_or_default().checked()
    }

    pub fn write(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    fn checked(mut self) -> Arrangement {
        for slot in std::iter::once(&mut self.first).chain(self.second.as_mut()) {
            slot.left = slot.left.checked(size::LEFT);
            slot.right = slot.right.checked(size::RIGHT);
            slot.states.retain(|_, v| v.to_string().len() <= MAX_STATE);
        }
        self.share = if self.share.is_finite() { self.share.clamp(0.2, 0.8) } else { 0.42 };
        self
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

/// The saved setups and the arrangement the window had last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setups {
    pub last: Option<Value>,
    pub named: Vec<Setup>,
    /// The languages chosen for each font (`Chosen::save`): they belong to the font, so a setup does not change them.
    pub languages: Value,
}

impl Setups {
    pub fn read(value: &Value) -> Setups {
        let mut setups: Setups = serde_json::from_value(value.clone()).unwrap_or_default();
        setups.named.truncate(MAX_SETUPS);
        setups
    }

    pub fn write(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Keeps `window` under `name`, in place of a setup with that name. `false` when the name is empty or there are too
    /// many setups.
    pub fn save(&mut self, name: &str, window: &Arrangement) -> bool {
        let name: String = name.trim().chars().take(MAX_NAME).collect();
        if name.is_empty() {
            return false;
        }
        let window = window.write();
        if let Some(setup) = self.named.iter_mut().find(|s| s.name == name) {
            setup.window = window;
            return true;
        }
        if self.named.len() >= MAX_SETUPS {
            return false;
        }
        self.named.push(Setup { name, window });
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
        window.second = Some(SlotSetup { place: "draw".into(), ..Default::default() });
        window.first.left = Pane { open: false, width: 300.0 };
        window.first.states.insert("space".into(), json!({"size": 400.0}));
        window.fold("space", "left", true);
        let mut setups = Setups::default();
        assert!(setups.save(" Two places ", &window));
        let read = Setups::read(&setups.write());
        assert_eq!(read.find("Two places"), Some(window));
    }

    #[test]
    fn a_broken_arrangement_takes_defaults() {
        assert_eq!(Arrangement::read(&json!("nonsense")), Arrangement::default());
        let odd = Arrangement::read(&json!({"share": 99.0, "first": {"place": "kern", "left": {"open": true, "width": -5.0}}}));
        assert_eq!((odd.share, odd.first.left.width, odd.first.place.as_str()), (0.8, *size::PANE.start(), "kern"));
        assert!(Setups::read(&json!([1])).named.is_empty());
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
