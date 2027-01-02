//! The search above the list of features: it leaves the entries whose name or code has what was typed. While something is, the
//! button beside it says what is searched.

use std::collections::HashSet;
use std::sync::Arc;

use egui::Ui;
use glyphcraft_kit::controls::search;
use glyphcraft_kit::engine::features::registry;
use glyphcraft_kit::engine::model::Features as Entries;
use glyphcraft_kit::menu::{menu_button, menu_check, menu_line};
use glyphcraft_kit::{gap, size, t};

use crate::features::{Key, Kind};

/// What is searched.
#[derive(Clone, Copy, PartialEq)]
struct Where {
    prefixes: bool,
    classes: bool,
    features: bool,
    names: bool,
    code: bool,
    /// Capitals and small letters are different.
    exact: bool,
}

/// What was found, and for what.
struct Found {
    of: Arc<Entries>,
    typed: String,
    within: Where,
    keys: HashSet<(Kind, usize)>,
}

pub struct Sift {
    typed: String,
    within: Where,
    found: Option<Found>,
}

impl Default for Sift {
    fn default() -> Sift {
        let within = Where { prefixes: true, classes: true, features: true, names: true, code: true, exact: false };
        Sift { typed: String::new(), within, found: None }
    }
}

impl Sift {
    pub fn show(&mut self, ui: &mut Ui, all: &Arc<Entries>) {
        ui.horizontal(|ui| {
            // What is searched matters only while something is.
            let button = if self.typed.is_empty() { 0.0 } else { size::control() + gap::s() };
            search(ui, "Find", &mut self.typed, false, (ui.available_width() - button).max(size::control()));
            if button == 0.0 {
                return;
            }
            menu_button(ui, "filter", "What is searched", true, |ui| {
                let within = &mut self.within;
                let groups = [("Prefixes", &mut within.prefixes), ("Classes", &mut within.classes), ("Features", &mut within.features)];
                for (label, on) in groups {
                    turn(ui, label, on);
                }
                menu_line(ui);
                for (label, on) in [("Search in Names", &mut within.names), ("Search in Code", &mut within.code)] {
                    turn(ui, label, on);
                }
                menu_line(ui);
                turn(ui, "Case Sensitive", &mut within.exact);
            });
        });
        self.look(all);
    }

    /// Whether only a part of the list is shown.
    pub fn is_on(&self) -> bool {
        self.found.is_some()
    }

    pub fn has(&self, kind: Kind, index: usize) -> bool {
        self.found.as_ref().is_none_or(|found| found.keys.contains(&(kind, index)))
    }

    /// Searches again when the code, the words or what is searched is another.
    fn look(&mut self, all: &Arc<Entries>) {
        let typed = self.typed.trim();
        if typed.is_empty() {
            self.found = None;
            return;
        }
        if self.found.as_ref().is_some_and(|found| Arc::ptr_eq(&found.of, all) && found.typed == typed && found.within == self.within) {
            return;
        }
        let within = self.within;
        let small = typed.to_lowercase();
        let has = |text: &str| if within.exact { text.contains(typed) } else { text.to_lowercase().contains(&small) };
        let fits = |key: &Key| {
            let on = match key.kind {
                Kind::Prefix => within.prefixes,
                Kind::Class => within.classes,
                Kind::Feature => within.features,
            };
            let official = || registry::lookup(&key.name).filter(|_| key.kind == Kind::Feature);
            let known = || official().is_some_and(|known| has(known.name) || has(t(known.name)));
            on && (within.names && (has(&key.name) || known()) || within.code && key.entry(all).is_some_and(|entry| has(&entry.code)))
        };
        let keys = Key::all(all).filter(fits).map(|key| (key.kind, key.index)).collect();
        self.found = Some(Found { of: Arc::clone(all), typed: typed.to_owned(), within, keys });
    }
}

fn turn(ui: &mut Ui, label: &'static str, on: &mut bool) {
    if menu_check(ui, label, Some(*on)) {
        *on = !*on;
    }
}
