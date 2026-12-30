//! What an export says of paths that go astray between the drawings ([`glyphcraft_interp::astray`]).
//! It writes the files, as fonts in use have such paths, and warns before all other warnings: first
//! of the glyphs with a path that runs the other way round, then of those that fold. Before them come the locked composites
//! that stay with a drawing the export leaves out ([`stale_composites`]).
//!
//! A person who means it says so on the result of `check.variations.wrongStartPoint`
//! (`audit.ignoreIssue`): the export then says nothing of that glyph.

use std::collections::{BTreeMap, HashMap};

use glyphcraft_audit::profile::{DocumentSettings, IgnoreEntry};
use glyphcraft_compile::Options;
use glyphcraft_interp::astray::{Astray, AstrayPath};
use glyphcraft_model::{Font, Target};

/// The check that finds such paths.
const CHECK: &str = "check.variations.wrongStartPoint";
/// Most glyphs told one by one.
const MAX_TOLD: usize = 20;
/// Most glyphs named that are built on one left-out drawing.
const MAX_NAMED: usize = 5;

/// The glyphs of a whole export with a path that goes astray, each with its text.
#[derive(Default)]
pub struct Folds {
    told: Vec<Told>,
    /// The warnings of [`stale_composites`], once an export was added.
    stale: Option<Vec<String>>,
}

pub struct Told {
    glyph: String,
    text: String,
    /// The path runs the other way round.
    opposite: bool,
}

impl Folds {
    /// Adds those on the way to the static font `target` of `font`; `prepared` is what
    /// `glyphcraft_compile::prepare_source` makes of it. A failure is the build's to report.
    pub fn add_static(&mut self, font: &Font, prepared: &Font, target: &Target, options: &Options) {
        self.stale.get_or_insert_with(|| stale_composites(font));
        self.add(font, glyphcraft_compile::left_out::astray_at(font, prepared, target, options).unwrap_or_default());
    }

    /// Adds those in the variable font of `setting`. A failure is the build's to report.
    pub fn add_variable(&mut self, font: &Font, setting: Option<usize>) {
        self.stale.get_or_insert_with(|| stale_composites(font));
        self.add(font, glyphcraft_compile::var::astray_paths(font, setting).unwrap_or_default());
    }

    /// Adds the glyphs of `paths` that no person accepted, each once: with a path that runs the other
    /// way round, if it has one.
    fn add(&mut self, font: &Font, paths: Vec<AstrayPath>) {
        if paths.is_empty() {
            return;
        }
        let ignored = DocumentSettings::read(font).0.ignored;
        for path in paths.iter().filter(|path| !ignored.iter().any(|entry| accepts(font, entry, path))) {
            let opposite = path.how == Astray::Opposite;
            let does = if opposite { "turns inside out" } else { "folds" };
            let told = Told { glyph: path.glyph.clone(), text: format!("glyph `{}` {does} between its masters: {path}", path.glyph), opposite };
            match self.told.iter_mut().find(|t| t.glyph == told.glyph) {
                Some(before) if opposite && !before.opposite => *before = told,
                Some(_) => {}
                None => self.told.push(told),
            }
        }
    }

    /// Puts them before `warnings`, those it has already left out.
    pub fn before(self, warnings: &mut Vec<String>) {
        let more = self.told.len().saturating_sub(MAX_TOLD);
        let (first, then): (Vec<Told>, Vec<Told>) = self.told.into_iter().partition(|t| t.opposite);
        let mut told: Vec<String> = first.into_iter().chain(then).map(|t| t.text).take(MAX_TOLD).collect();
        if more > 0 {
            told.push(format!(
                "{more} {glyphs}",
                glyphs = glyphcraft_model::noun(
                    more,
                    "more glyph turns inside out or folds between its masters",
                    "more glyphs turn inside out or fold between their masters"
                )
            ));
        }
        told.splice(0..0, self.stale.unwrap_or_default());
        told.retain(|text| !warnings.contains(text));
        warnings.splice(0..0, told);
    }
}

/// The locked glyphs aligned on a component whose drawing at a master is left out, one text for each such drawing: the export
/// draws the component from the other masters there. Glyphs without a lock follow that ([`glyphcraft_compile::followers`]),
/// while a lock keeps the width and the places of the components as the left-out drawing gave them. A glyph built on a locked
/// one keeps to it and is not named: the lock is what there is to take off.
fn stale_composites(font: &Font) -> Vec<String> {
    use glyphcraft_model::Shape;
    if !glyphcraft_interp::sources::has_inactive(font) {
        return Vec::new();
    }
    let mut out: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    let mut left: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        let ids = glyphcraft_interp::sources::left_out(font, glyph);
        let masters = glyph.layers.iter().filter(|layer| layer.id == layer.master && ids.contains(&layer.id.as_str()));
        let masters: Vec<&str> = masters.map(|layer| layer.master.as_str()).collect();
        if !masters.is_empty() {
            left.insert(glyph.name.as_str(), masters);
        }
    }
    if left.is_empty() {
        return Vec::new();
    }
    let Ok(data) = crate::glyph_data::builtin() else { return Vec::new() };
    for glyph in font.glyphs.iter().filter(|glyph| glyph.export) {
        for layer in glyph.layers.iter().filter(|layer| layer.id == layer.master) {
            let on = |shape: &Shape| match shape {
                Shape::Component(c) => {
                    left.get_key_value(c.glyph.as_str()).filter(|(_, at)| at.contains(&layer.master.as_str())).map(|(name, _)| *name)
                }
                _ => None,
            };
            let own_out = left.get(glyph.name.as_str()).is_some_and(|at| at.contains(&layer.master.as_str()));
            if own_out || !(glyph.info.locked || layer.is_held()) || !layer.shapes.iter().any(|shape| on(shape).is_some()) {
                continue;
            }
            for (shape, _) in glyphcraft_components::align::aligned_components(font, &data, glyph, layer) {
                if let Some(base) = layer.shapes.get(shape).and_then(on) {
                    let told = out.entry((base, layer.master.as_str())).or_default();
                    if !told.contains(&glyph.name.as_str()) {
                        told.push(glyph.name.as_str());
                    }
                }
            }
        }
    }
    let name = |id: &str| font.masters.iter().find(|m| m.id == id).map_or_else(|| id.to_string(), |m| m.name.clone());
    let mut texts: Vec<String> = out
        .iter()
        .map(|((base, master), glyphs)| {
            let named = glyphs.iter().take(MAX_NAMED).map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
            let more = glyphs.len().saturating_sub(MAX_NAMED);
            let more = if more == 0 { String::new() } else { format!(" and {more} more") };
            let master = name(master);
            format!(
                "the drawing of `{base}` in {master} is left out, but {named}{more}, locked, still take their width and the places of their parts from it there: unlock them, or leave them out in {master} too"
            )
        })
        .collect();
    let more = texts.len().saturating_sub(MAX_TOLD);
    if more > 0 {
        texts.truncate(MAX_TOLD);
        texts.push(format!("{more} more left-out drawings have locked letters built on them that still follow them"));
    }
    texts
}

/// Whether `entry` accepts `path`: it names the check, and the glyph and one of the two masters
/// where it names any.
fn accepts(font: &Font, entry: &IgnoreEntry, path: &AstrayPath) -> bool {
    let of_layer = |id: &str| font.glyph(&path.glyph).and_then(|g| g.layers.iter().find(|l| l.id == id)).map(|l| l.master.as_str());
    let masters = [of_layer(&path.layer_a), of_layer(&path.layer_b)];
    masters.into_iter().any(|master| entry.covers(CHECK, Some(&path.glyph), master, &Default::default()))
}
