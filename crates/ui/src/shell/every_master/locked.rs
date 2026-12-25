//! What the window says of paths and components that are locked: that a command changed nothing because of them, or what stayed
//! as it is in all masters because it is locked in another one than the one in use.

use std::collections::BTreeSet;

use craft::i18n::fmt;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::every_master::{Lock, Locks, locks, respects, with_locked_paths};
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::model::{Font, Layer, Shape};
use serde_json::{Map, Value, json};

use super::{EveryMasterWords, Told, every_name, listed_names, with_sentences};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::shared::doc::Doc;
use crate::places::shared::part_names::{Outline, Part, PartWords, Sort};

/// They work at one spot: that a path is locked somewhere is said only when nothing else is there.
const AT_A_SPOT: &[&str] = &["path.addNodesAtLine", "path.cutWithLine", "path.erase", "path.findIntersections", "path.openAtLine"];

/// The commands that pass over a locked path without a word in their reply.
const SILENT: &[&str] =
    &["path.addNodesAtLine", "path.cutWithLine", "path.detectComponent", "path.erase", "path.findIntersections", "path.openAtLine"];

craft::ui::words! {
    /// What the window says of locked parts.
    pub struct LockedWords {
        /// Before the reason.
        nothing: template "glyphcraftLocked.nothing" = "Nothing changed. {why}";
        /// `{part}` is "The accent ´ (acutecomb)" or "The hole (path 2)".
        one: template "glyphcraftLocked.one" = "{part} is locked.";
        one_in: template "glyphcraftLocked.oneIn" = "{part} is locked in {master}.";
        one_stays: template "glyphcraftLocked.oneStays" = "{part} is locked in {master} and stays as it is.";
        components: "glyphcraftLocked.components" = "All components are locked.";
        shapes: "glyphcraftLocked.shapes" = "All shapes are locked.";
        components_in: template "glyphcraftLocked.componentsIn" = "All components are locked in {master}.";
        shapes_in: template "glyphcraftLocked.shapesIn" = "All shapes are locked in {master}.";
        some_components_in: count "glyphcraftLocked.someComponentsIn" = "{n} component is locked in {master}." | "{n} components are locked in {master}.";
        some_shapes_in: count "glyphcraftLocked.someShapesIn" = "{n} shape is locked in {master}." | "{n} shapes are locked in {master}.";
        components_stay: count "glyphcraftLocked.componentsStay" = "{n} component is locked in {master} and stays as it is." | "{n} components are locked in {master} and stay as they are.";
        shapes_stay: count "glyphcraftLocked.shapesStay" = "{n} shape is locked in {master} and stays as it is." | "{n} shapes are locked in {master} and stay as they are.";
        /// In place of the names of three masters or more.
        masters: count "glyphcraftLocked.masters" = "{n} master" | "{n} masters";
        /// Several glyphs.
        everything: count "glyphcraftLocked.everything" = "Everything is locked in {n} glyph." | "Everything is locked in all {n} glyphs.";
        /// `{names}` are glyphs, as in "a, b, c and 14 more".
        glyphs_in: template "glyphcraftLocked.glyphsIn" = "Locked in {master}: {names}.";
        glyphs: template "glyphcraftLocked.glyphs" = "Locked: {names}.";
        show: "glyphcraftLocked.show" = "Show in Layers";
    }
}

/// A button's label, and what it runs.
type Button = (String, Vec<CommandRef>);

/// What is locked in the glyphs that a command is about.
pub(super) struct Found<'a> {
    id: &'a str,
    lock: Lock,
    /// The font before the command.
    font: &'a Font,
    /// And after it.
    after: &'a Font,
    doc: Option<&'a Doc>,
    locks: Vec<Locks>,
    /// The glyphs with a part that a lock on another layer than the one in hand kept as it is.
    keep: BTreeSet<String>,
    /// The command names the components it is for.
    named: bool,
}

/// Whether one of `replies` says that a lock kept a path as it is, or kept the command from what it was to do.
fn names_a_lock(replies: &[&Value]) -> bool {
    replies.iter().any(|reply| reply.get("locked") == Some(&Value::Bool(true)) || !with_locked_paths(reply).is_empty())
}

impl<'a> Found<'a> {
    /// For the steps `params` of the command `id`, which went to all masters or, with `alone`, to the one in use: then a lock in
    /// another one has nothing to do with it. `None` for a command that asks for no lock.
    pub fn of(
        (font, after): (&'a Font, &'a Font),
        doc: Option<&'a Doc>,
        id: &'a str,
        alone: bool,
        params: impl Iterator<Item = &'a Map<String, Value>>,
    ) -> Option<Found<'a>> {
        let lock = respects(id)?;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut found = Found { id, lock, font, after, doc, locks: Vec::new(), keep: BTreeSet::new(), named: false };
        for params in params {
            let mut params = params.clone();
            found.named |= params.contains_key("components");
            if alone {
                params.insert("matchLayers".into(), Value::Bool(false));
            }
            // The first step for a glyph speaks for it.
            found.locks.extend(locks(font, id, &params).into_iter().filter(|locks| seen.insert(locks.glyph.clone())));
        }
        if !AT_A_SPOT.contains(&id) {
            found.keep = found.locks.iter().filter(|locks| !locks.elsewhere.is_empty()).map(|locks| locks.glyph.clone()).collect();
        }
        Some(found)
    }

    fn whole(&self, glyph: &str) -> bool {
        self.font.glyph(glyph).is_some_and(|glyph| glyph.info.locked)
    }

    /// Whether a lock on another layer than the one in hand kept a part of `glyph` as it is.
    pub fn keeps_part_of(&self, glyph: &str) -> bool {
        self.keep.contains(glyph)
    }

    /// Whether the command passes over what is locked and has found something so, by its `replies`. One that lists the components
    /// of a glyph takes the locked ones as well, and Flatten names those it would have replaced, but of components that were
    /// named to it those that have nothing to flatten.
    fn passed_over(&self, replies: &[&Value]) -> bool {
        let lists = |reply: &&Value| reply.get("skipped").and_then(Value::as_array).is_some_and(|list| list.iter().any(Value::is_number));
        match self.id {
            "glyph.setComponents" => false,
            "component.flatten" => !self.named && replies.iter().any(lists),
            id if self.lock == Lock::Path && !SILENT.contains(&id) => names_a_lock(replies),
            _ => true,
        }
    }

    /// After a command for `glyphs` glyphs that changed nothing, with what it answered. `None` when that is not because of a lock,
    /// and for glyphs that are locked as a whole, of which the window speaks by itself.
    pub fn nothing(&self, t: &Tongue, glyphs: usize, replies: &[&Value]) -> Option<Told> {
        let passed_over = self.passed_over(replies);
        let words = t.words::<LockedWords>();
        let told = |why: &str, button| Told::new(with_sentences(words.nothing.as_str(), &[("why", why)]), button);
        if glyphs > 1 {
            let all = self.locks.len() == glyphs && self.locks.iter().all(|locks| locks.is_all() || self.whole(&locks.glyph));
            let parts = self.locks.iter().any(|locks| !self.whole(&locks.glyph));
            return (all && parts && passed_over).then(|| told(&counted(t, &words.everything, glyphs), None));
        }
        let locks = self.locks.first().filter(|locks| !self.whole(&locks.glyph))?;
        // The engine says when a lock in another master alone has kept the command from what it was to do.
        let kept = names_a_lock(replies) && !locks.elsewhere.is_empty();
        // And when the paths that are free had nothing to change, but a locked one had.
        if !kept && !locks.is_all() && !locks.here.is_empty() && names_a_lock(replies) {
            return Some(told(&self.here(t, locks), self.show_here(t, locks)));
        }
        if !(kept || (locks.is_all() && passed_over)) {
            return None;
        }
        let paths = self.names_shapes();
        if locks.here.is_empty() || !locks.is_all() {
            let parts = elsewhere(locks);
            let master = self.masters(t, locks);
            let all = if paths { &words.shapes_in } else { &words.components_in };
            let some = if self.lock != Lock::Component { &words.some_shapes_in } else { &words.some_components_in };
            let why = match self.single(t, locks, &parts) {
                Some(part) => words.one_in.fill(&[("part", part.as_str()), ("master", master.as_str())]),
                None if locks.is_all() => all.fill(&[("master", master.as_str())]),
                None => fmt(&counted(t, some, parts.len()), &[("master", master.as_str())]),
            };
            return Some(told(&why, self.show_master(t, locks)));
        }
        Some(told(&self.here(t, locks), self.show_here(t, locks)))
    }

    /// After a command that was refused because of paths that are locked in the master in use.
    pub fn refused(&self, t: &Tongue) -> Option<Told> {
        let locks = self.locks.first().filter(|locks| self.locks.len() == 1 && !locks.here.is_empty())?;
        let why = self.here(t, locks);
        Some(Told::new(with_sentences(t.words::<LockedWords>().nothing.as_str(), &[("why", why.as_str())]), self.show_here(t, locks)))
    }

    /// What is locked in the master in use: the one part by its name, or that all are, or how many.
    fn here(&self, t: &Tongue, locks: &Locks) -> String {
        let words = t.words::<LockedWords>();
        if let Some(part) = self.single(t, locks, &locks.here) {
            return words.one.fill(&[("part", part.as_str())]);
        }
        let shapes = self.names_shapes();
        if locks.is_all() {
            let all = if shapes { &words.shapes } else { &words.components };
            return all.as_str().to_string();
        }
        let some = if shapes { &words.some_shapes_in } else { &words.some_components_in };
        fmt(&counted(t, some, locks.here.len()), &[("master", self.title(&locks.glyph, &locks.own).unwrap_or_default().as_str())])
    }

    /// The button that shows these parts in Layers.
    fn show_here(&self, t: &Tongue, locks: &Locks) -> Option<Button> {
        let show = t.words::<LockedWords>().show.as_str().to_string();
        Some((show, vec![self.rows(&locks.glyph, &locks.own, &locks.here, None), layers()]))
    }

    /// The sentence after what a command did to one glyph, with its button: what stayed as it is everywhere because it is locked
    /// in another master.
    pub fn stays(&self, t: &Tongue) -> Option<(String, Option<Button>)> {
        let locks = self.locks.first().filter(|locks| self.keeps_part_of(&locks.glyph))?;
        let words = t.words::<LockedWords>();
        let parts = elsewhere(locks);
        let master = self.masters(t, locks);
        let said = match self.single(t, locks, &parts) {
            Some(part) => words.one_stays.fill(&[("part", part.as_str()), ("master", master.as_str())]),
            None => {
                let many = if self.lock != Lock::Component { &words.shapes_stay } else { &words.components_stay };
                fmt(&counted(t, many, parts.len()), &[("master", master.as_str())])
            }
        };
        Some((said, self.show_master(t, locks)))
    }

    /// The sentence that names the glyphs among `left`, those that did not change in every master, in which something is locked:
    /// first those with a part that is locked in another master, then those that are all locked in the one in use. With the
    /// master it names.
    pub fn in_glyphs(&self, t: &Tongue, left: &BTreeSet<String>) -> Option<(String, Option<String>)> {
        let of = |locks: &&Locks| left.contains(&locks.glyph) && !self.whole(&locks.glyph);
        let elsewhere = self.locks.iter().filter(of).find_map(|locks| locks.elsewhere.first().map(|(layer, _)| layer));
        if let Some(layer) = elsewhere.filter(|_| !AT_A_SPOT.contains(&self.id)) {
            let there = |locks: &&Locks| of(locks) && locks.elsewhere.iter().any(|(id, _)| id == layer);
            let names: Vec<&str> = self.locks.iter().filter(there).map(|locks| locks.glyph.as_str()).collect();
            return Some((self.named_in(t, &names, layer), Some(layer.clone())));
        }
        let here: Vec<&Locks> = self.locks.iter().filter(|locks| of(locks) && locks.is_all()).collect();
        if let Some(first) = here.first() {
            let names: Vec<&str> = here.iter().map(|locks| locks.glyph.as_str()).collect();
            return Some((self.named_in(t, &names, &first.own), Some(first.own.clone())));
        }
        None
    }

    /// The sentence that names the glyphs among `left` that are locked as a whole, and no master.
    pub fn whole_glyphs(t: &Tongue, font: &Font, left: &BTreeSet<String>) -> Option<(String, Option<String>)> {
        let locked = |glyph: &&str| font.glyph(glyph).is_some_and(|glyph| glyph.info.locked);
        let names: Vec<&str> = left.iter().map(String::as_str).filter(locked).collect();
        let names = Some(listed_names(t, &names)).filter(|names| !names.is_empty())?;
        Some((t.words::<LockedWords>().glyphs.fill(&[("names", names.as_str())]), None))
    }

    fn named_in(&self, t: &Tongue, glyphs: &[&str], layer: &str) -> String {
        let names = listed_names(t, glyphs);
        let title = glyphs.first().and_then(|glyph| self.title(glyph, layer)).unwrap_or_default();
        t.words::<LockedWords>().glyphs_in.fill(&[("master", title.as_str()), ("names", names.as_str())])
    }

    /// Whether what the command works on is called shapes: paths, or paths and components.
    fn names_shapes(&self) -> bool {
        self.lock == Lock::Path || self.id.starts_with("transform.") || self.id == "path.transformations"
    }

    fn layer(&self, glyph: &str, id: &str) -> Option<&'a Layer> {
        self.font.glyph(glyph)?.layers.iter().find(|layer| layer.id == id)
    }

    fn title(&self, glyph: &str, id: &str) -> Option<String> {
        Some(layer_title(self.font, self.layer(glyph, id)?))
    }

    /// The masters in which something is locked and not in the one in use: "Bold", "Light and Bold", "3 masters".
    fn masters(&self, t: &Tongue, locks: &Locks) -> String {
        let mut names: Vec<String> = Vec::new();
        for title in locks.elsewhere.iter().filter_map(|(id, _)| self.title(&locks.glyph, id)) {
            if !names.contains(&title) {
                names.push(title);
            }
        }
        if names.len() > 2 {
            return counted(t, &t.words::<LockedWords>().masters, names.len());
        }
        every_name(t, &names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// What the only one of `parts` is called: "The accent ´ (acutecomb)", "The hole (path 2)". `None` when there are more.
    fn single(&self, t: &Tongue, locks: &Locks, parts: &BTreeSet<usize>) -> Option<String> {
        let at = parts.first().copied().filter(|_| parts.len() == 1)?;
        let layer = self.layer(&locks.glyph, &locks.own)?;
        let words = t.words::<PartWords>();
        match layer.shapes.get(at)? {
            Shape::Component(component) => {
                let name = component.glyph.as_str();
                let bare = || Part { name: name.to_string(), sort: Sort::Part, sign: None };
                let part = self.doc.map_or_else(bare, |doc| Part::of(doc, name));
                Some(part.begin(&words, &part.text(&words)))
            }
            Shape::Path(_) => {
                let before = layer.shapes.iter().take(at).filter(|shape| matches!(shape, Shape::Path(_))).count();
                Some(Outline::of(layer, before).begin(&words, before.saturating_add(1)))
            }
            _ => None,
        }
    }

    /// The button that shows the first master in which something is locked, with the rows of those parts lit.
    fn show_master(&self, t: &Tongue, locks: &Locks) -> Option<(String, Vec<CommandRef>)> {
        // A layer between the masters is none that can be in use.
        let (id, parts) = locks.elsewhere.iter().find(|(id, _)| self.font.masters.iter().any(|master| master.id == *id))?;
        let name = fmt(t.words::<EveryMasterWords>().show.as_str(), &[("master", self.title(&locks.glyph, id)?.as_str())]);
        Some((name, vec![self.rows(&locks.glyph, id, parts, Some(id)), layers()]))
    }

    /// Where the `shapes` of a layer, which the command left as they were, stand after it: among those that are alike by their order.
    fn places_now(&self, glyph: &str, layer: &str, shapes: &BTreeSet<usize>) -> BTreeSet<usize> {
        let of =
            |font: &'a Font| font.glyph(glyph).and_then(|glyph| glyph.layers.iter().find(|l| l.id == layer)).map(|layer| layer.shapes.as_slice());
        let (was, now) = (of(self.font).unwrap_or_default(), of(self.after).unwrap_or_default());
        let place = |at: &usize| {
            let shape = was.get(*at)?;
            let before = was.iter().take(*at).filter(|other| *other == shape).count();
            now.iter().enumerate().filter(|(_, other)| *other == shape).nth(before).map(|(at, _)| at)
        };
        shapes.iter().filter_map(place).collect()
    }

    /// Opens the glyph in Edit, at `master` if one is given, with the rows of these shapes lit in Layers: the canvas selects nothing
    /// that is locked.
    fn rows(&self, glyph: &str, layer: &str, shapes: &BTreeSet<usize>, master: Option<&str>) -> CommandRef {
        let shapes = self.places_now(glyph, layer, shapes);
        let rows = json!({ "layer": layer, "shapes": shapes });
        let at = json!({ "place": crate::places::edit::DEF.id, "glyph": glyph, "fit": false, "rows": rows, "master": master });
        CommandRef::with_params("places.go", at)
    }
}

/// The places of what is locked on another layer than the one in hand.
fn elsewhere(locks: &Locks) -> BTreeSet<usize> {
    locks.elsewhere.iter().flat_map(|(_, parts)| parts).copied().collect()
}

/// Brings the panel Layers to the front, in Edit.
fn layers() -> CommandRef {
    CommandRef::with_params("window.togglePanel", json!({ "panel": crate::places::edit::frame::panels::LAYERS.id(), "show": true }))
}
