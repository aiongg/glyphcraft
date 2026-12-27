//! Warnings for documents whose source is a UFO, a UFOZ or a designspace
//! (`source.ufoUnsupportedFeatureWarning`). A command that creates data the file cannot hold
//! still runs; [`attach`] adds `warnings` to its reply, naming
//! - what the next save would leave out that it did not before: the entries the save loss
//!   report ([`crate::io::save_losses`]) gained, and
//! - the editor features a UFO keeps only in glyph lib keys that other UFO tools ignore (corner
//!   components, caps, brushes, segments, smart components), when the command added some.
//!
//! An edit that changes only glyphs and kerning is compared on those glyphs, the glyphs tied to them
//! by components, and the kerning ([`scoped`]), so an edit in a large font costs what the edited glyph
//! costs. Only when that comparison finds a difference are the whole fonts' loss reports built
//! ([`crate::io::save_losses`], which saves the font's information on trial), for the exact wording.
//!
//! No commands live here: [`crate::Session`] calls [`attach`] after every editing command.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Weak;

use glyphcraft_model::attach::{BRUSH_HINT, CAP_HINT, SEGMENT_HINT};
use glyphcraft_model::corner::CORNER_HINT;
use glyphcraft_model::{Font, Glyph, GlyphTable, MAX_COMPONENT_DEPTH, Shape, SourceFormat};
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
use super::loss_report::Fresh;
use crate::DocState;

/// Most warnings one command's reply gains.
const MAX_WARNINGS: usize = 8;

/// Most glyphs an edit's fonts are cut down to; past this they are compared with all their glyphs.
pub const MAX_SCOPED: usize = 256;

/// Most new items one warning names.
#[cfg(not(target_arch = "wasm32"))]
const MAX_ITEMS: usize = 3;

/// Whether documents of this source format get the warnings.
fn is_ufo(format: SourceFormat) -> bool {
    matches!(format, SourceFormat::Ufo | SourceFormat::Ufoz | SourceFormat::Designspace)
}

/// `value` with the warnings for what command `id` created in the UFO documents of `docs` that
/// `before` (the documents as they were) did not have. Undo and redo put back what was there,
/// and the saves report their own `losses`, so they gain none; nor does a document the command
/// opened, or one it moved to or from a UFO.
///
/// The warnings extend the reply's `warnings` list, or become it; a reply whose `warnings` is
/// not a list gets them as `formatWarnings`.
pub(crate) fn attach(docs: &[DocState], before: &[DocState], id: &str, value: Value) -> Value {
    if matches!(id, "edit.undo" | "edit.redo" | "file.save" | "file.saveAs") {
        return value;
    }
    let mut warnings = Vec::new();
    for doc in docs {
        let Some(old) = before.iter().find(|d| d.id == doc.id) else { continue };
        // A native file keeps everything, whatever format its font was read from.
        let same_format = old.file_format() == doc.file_format() && old.font.source.format == doc.font.source.format;
        if std::sync::Arc::ptr_eq(&old.font, &doc.font) || !is_ufo(old.file_format()) || !is_ufo(old.font.source.format) || !same_format {
            continue;
        }
        warnings.extend(warnings_between(&old.font, &doc.font, Some(&doc.font)));
    }
    if warnings.is_empty() {
        return value;
    }
    warnings.truncate(MAX_WARNINGS);
    match value {
        Value::Object(mut map) => {
            let new: Vec<Value> = warnings.into_iter().map(Value::String).collect();
            match map.get_mut("warnings") {
                Some(Value::Array(list)) => list.extend(new),
                None => {
                    map.insert("warnings".into(), Value::Array(new));
                }
                Some(_) => {
                    map.insert("formatWarnings".into(), Value::Array(new));
                }
            }
            Value::Object(map)
        }
        other => {
            log::warn!("`{id}`: {}", warnings.join("; "));
            other
        }
    }
}

/// The warnings for the edit from `before` to `after`.
pub fn edit_warnings(before: &Font, after: &Font) -> Vec<String> {
    warnings_between(before, after, None)
}

/// [`edit_warnings`]. `shared` is `after` as a document holds it: its loss report is kept for the next edit ([`Reported`]).
fn warnings_between(before: &Font, after: &Font, shared: Option<&Arc<Font>>) -> Vec<String> {
    let Some((old, new)) = scoped(before, after) else {
        let mut out = new_features(before, after);
        out.extend(losses_between(before, after, shared));
        return out;
    };
    if new.glyphs.is_empty() && old.glyphs.is_empty() && old.kerning == new.kerning {
        // Nothing the reports read differs.
        return Vec::new();
    }
    // The feature counts add up glyph by glyph, so the scoped difference is the whole one.
    let mut out = new_features(&old, &new);
    // A loss line can carry a count over the whole font, so the wording comes from the whole
    // fonts, once the scoped reports show there is a difference to word.
    if loss_reports_may_differ(&old, &new) || orders_may_differ(before, after) {
        out.extend(losses_between(before, after, shared));
    }
    out
}

/// `before` and `after` cut down to the glyphs an edit that changed only glyphs and kerning is compared on:
/// the glyphs it changed, added or removed, the glyphs that use those as components, at any depth, the
/// colour layer glyphs named after them, which the save names from the same base, and the glyphs all of
/// these use. The counts the loss report and the feature count make add up glyph by
/// glyph, given the font-level data and the glyphs a glyph's components use, so the cut-down
/// fonts differ wherever the whole ones do. All glyphs stay when one of them has data whose losses reach
/// further (`losses_reach_other_glyphs`), and the glyph order is compared apart ([`orders_may_differ`]). Kerning that changed stays whole, else it is left out: what the report counts in it
/// depends on no glyph, and nothing it counts in glyphs depends on kerning. With more than
/// [`MAX_SCOPED`] glyphs tied to the edit, all glyphs stay. `None`: other font-level data changed, so
/// the whole reports have to be compared (masters decide which layers are lost).
pub fn scoped(before: &Font, after: &Font) -> Option<(Font, Font)> {
    let font_level_same = Font { glyphs: before.glyphs.clone(), kerning: before.kerning.clone(), ..after.clone() }.same_as(before);
    if !font_level_same {
        return None;
    }
    let Some(names) = scope(before, after) else { return Some((before.clone(), after.clone())) };
    let reach = |font: &Font| names.iter().filter_map(|n| font.glyphs.get(n)).any(|g| glyphcraft_io_ufo::ufo::losses_reach_other_glyphs(g));
    if reach(before) || reach(after) {
        return Some((before.clone(), after.clone()));
    }
    let only = |font: &Font| {
        let glyphs: Vec<Arc<Glyph>> = font.glyphs.iter().filter(|g| names.contains(&g.name)).cloned().collect();
        let kerning = if Arc::ptr_eq(&before.kerning, &after.kerning) { Arc::default() } else { font.kerning.clone() };
        Font { glyphs: GlyphTable::from_glyphs(glyphs), kerning, ..font.clone() }
    };
    Some((only(before), only(after)))
}

/// The names of the glyphs that differ between `before` and `after`: by position when both have
/// as many glyphs, else by identity. `None` past [`MAX_SCOPED`].
fn changed_names(before: &Font, after: &Font) -> Option<HashSet<String>> {
    let (old, new) = (before.glyphs.as_arcs(), after.glyphs.as_arcs());
    let mut out = HashSet::new();
    if old.len() == new.len() {
        for (a, b) in old.iter().zip(new) {
            if !Arc::ptr_eq(a, b) {
                out.insert(a.name.clone());
                out.insert(b.name.clone());
                if out.len() > MAX_SCOPED {
                    return None;
                }
            }
        }
        return Some(out);
    }
    let ids = |glyphs: &[Arc<Glyph>]| -> HashSet<*const Glyph> { glyphs.iter().map(Arc::as_ptr).collect() };
    let (had, has) = (ids(old), ids(new));
    out.extend(new.iter().filter(|g| !had.contains(&Arc::as_ptr(*g))).map(|g| g.name.clone()));
    out.extend(old.iter().filter(|g| !has.contains(&Arc::as_ptr(*g))).map(|g| g.name.clone()));
    (out.len() <= MAX_SCOPED).then_some(out)
}

/// The glyphs glyph `g` uses as components, in its layers and their backgrounds.
fn components(g: &Glyph) -> impl Iterator<Item = &str> {
    g.layers.iter().flat_map(|l| l.shapes.iter().chain(l.info.background.iter().flat_map(|b| b.shapes.iter()))).filter_map(|s| match s {
        Shape::Component(c) => Some(c.glyph.as_str()),
        _ => None,
    })
}

/// The glyph names `name` would be a colour layer glyph of (`B` for `B.color0`).
fn colour_bases(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices(".color").filter_map(move |(i, _)| name.get(..i))
}

/// The changed glyphs ([`changed_names`]), the glyphs whose counts can change with theirs, and the glyphs
/// all of those use, as [`scoped`] describes; `None` past [`MAX_SCOPED`] glyphs or ties deeper than the
/// model allows components to nest.
fn scope(before: &Font, after: &Font) -> Option<HashSet<String>> {
    let mut scope = changed_names(before, after)?;
    if scope.is_empty() {
        return Some(scope);
    }
    // What uses them, and the color layer glyphs and bases of the same name. The glyphs outside the scope
    // are the same in both fonts, so one is looked through.
    grow(&mut scope, |scope| {
        let bases = scope.iter().flat_map(|name| colour_bases(name)).filter(|b| !scope.contains(*b));
        let mut tied: Vec<String> = bases.filter(|b| [before, after].iter().any(|f| f.glyphs.get(b).is_some())).map(str::to_string).collect();
        let outside = after.glyphs.iter().filter(|g| !scope.contains(&g.name));
        let depends = |g: &Glyph| components(g).any(|c| scope.contains(c)) || colour_bases(&g.name).any(|b| scope.contains(b));
        tied.extend(outside.filter(|g| depends(g)).map(|g| g.name.clone()));
        tied
    })?;
    // What those use. Other users of these are the same before and after, and are not needed.
    grow(&mut scope, |scope| {
        let glyphs = scope.iter().flat_map(|name| [before, after].into_iter().filter_map(move |f| f.glyphs.get(name)));
        glyphs.flat_map(|g| components(g)).filter(|c| !scope.contains(*c)).map(str::to_string).collect()
    })?;
    Some(scope)
}

/// Adds to `scope` what `tied` finds for it until that is nothing new; `None` past [`MAX_SCOPED`] names or
/// more rounds than components may nest.
fn grow(scope: &mut HashSet<String>, tied: impl Fn(&HashSet<String>) -> Vec<String>) -> Option<()> {
    for _ in 0..=MAX_COMPONENT_DEPTH {
        let found = tied(scope);
        if found.is_empty() {
            return Some(());
        }
        scope.extend(found);
        if scope.len() > MAX_SCOPED {
            return None;
        }
    }
    None
}

/// The editor features a UFO keeps only in glyph lib keys, counted on the foreground of every
/// layer (a background's hints are lost outright, which the loss report names).
#[derive(Default)]
struct Features {
    corners: usize,
    caps: usize,
    brushes: usize,
    segments: usize,
    smart: usize,
}

impl Features {
    pub fn of(font: &Font) -> Self {
        let mut f = Features::default();
        font.glyphs.iter().for_each(|g| f.add(font, g));
        f
    }

    /// Counts the glyph `g` of `font`.
    fn add(&mut self, font: &Font, g: &Glyph) {
        for l in &g.layers {
            for h in &l.info.hints {
                match h.kind() {
                    Some(CORNER_HINT) => self.corners += 1,
                    Some(CAP_HINT) => self.caps += 1,
                    Some(BRUSH_HINT) => self.brushes += 1,
                    Some(SEGMENT_HINT) => self.segments += 1,
                    _ => {}
                }
            }
            for s in &l.shapes {
                if let Shape::Component(c) = s
                    && font.glyphs.get(&c.glyph).is_some_and(|g| !g.info.parts.is_empty())
                {
                    self.smart += 1;
                }
            }
        }
    }

    pub fn named(&self) -> [(usize, &'static str); 5] {
        [
            (self.corners, "corner components"),
            (self.caps, "caps"),
            (self.brushes, "brushes"),
            (self.segments, "segments"),
            (self.smart, "smart components"),
        ]
    }
}

/// The editor features of `font` a UFO keeps only in glyph lib keys, as entries of a loss report:
/// each kind that is there, how often and in which glyphs.
#[cfg(not(target_arch = "wasm32"))]
pub fn private_features(font: &Font) -> Vec<Value> {
    let mut kinds: Vec<(&'static str, crate::io::Lost)> = Features::default().named().iter().map(|(_, what)| (*what, Default::default())).collect();
    for g in font.glyphs.iter() {
        let mut f = Features::default();
        f.add(font, g);
        for ((_, lost), (n, _)) in kinds.iter_mut().zip(f.named()) {
            if n > 0 {
                lost.add(n, Some(&g.name));
            }
        }
    }
    let entry =
        |(what, lost): (&'static str, crate::io::Lost)| lost.entry("glyphs", &format!("{what}, kept in the glyph lib, which other UFO tools ignore"));
    kinds.into_iter().filter(|(_, lost)| !lost.is_empty()).map(entry).collect()
}

/// How many smart components `font` places, on the foreground of every layer.
#[cfg(not(target_arch = "wasm32"))]
pub fn smart_components(font: &Font) -> usize {
    Features::of(font).smart
}

pub fn new_features(before: &Font, after: &Font) -> Vec<String> {
    let (old, new) = (Features::of(before), Features::of(after));
    old.named()
        .iter()
        .zip(new.named())
        .filter(|((was, _), (now, _))| now > was)
        .map(|((was, _), (now, what))| {
            format!("a UFO has no standard place for {what} ({} added): they are kept in the glyph lib, which other UFO tools ignore", now - was)
        })
        .collect()
}

/// The loss report of the font an edit left behind, which is what the next edit begins with. A report of a font with several masters
/// takes a good part of a second.
///
/// A font a document shares never changes in place, and while a `Weak` to it is there, no other font can be at its address. So a
/// font at that address is that very state: one from undo, another document or a file read again is at another.
#[cfg(not(target_arch = "wasm32"))]
struct Reported {
    font: Weak<Font>,
    format: crate::io::SaveFormat,
    losses: Vec<Value>,
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static LAST: RefCell<Option<Reported>> = const { RefCell::new(None) };
}

/// What the save loss report of `after` names that the one of `before` did not: an entry with
/// more `entries`, or items it did not list.
pub fn new_losses(before: &Font, after: &Font) -> Vec<String> {
    losses_between(before, after, None)
}

#[cfg(not(target_arch = "wasm32"))]
fn losses_between(before: &Font, after: &Font, shared: Option<&Arc<Font>>) -> Vec<String> {
    let Some(format) = crate::io::SaveFormat::of_source(after.source.format) else { return Vec::new() };
    let kept = LAST.with(RefCell::take).filter(|last| std::ptr::eq(last.font.as_ptr(), before) && last.format == format);
    let old = kept.map_or_else(|| crate::io::save_losses(before, format), |last| last.losses);
    let new = crate::io::save_losses(after, format);
    let name = format.name();
    let warnings = super::loss_report::fresh(&old, &new, false)
        .into_iter()
        .map(|Fresh { entry, added, grew }| {
            let what = entry.get("what").and_then(Value::as_str).unwrap_or_default();
            if added.is_empty() {
                return format!("the next save as {name} leaves out {what} ({grew} more)");
            }
            let shown: Vec<&str> = added.iter().take(MAX_ITEMS).map(String::as_str).collect();
            let more = added.len().saturating_sub(shown.len());
            let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
            format!("the next save as {name} leaves out {what}: {}{tail}", shown.join("; "))
        })
        .collect();
    if let Some(font) = shared {
        LAST.with(|last| last.replace(Some(Reported { font: Arc::downgrade(font), format, losses: new })));
    }
    warnings
}

/// Whether the save loss reports of `before` and `after`, which differ only in glyphs and kerning, may
/// differ at all.
#[cfg(not(target_arch = "wasm32"))]
fn loss_reports_may_differ(before: &Font, after: &Font) -> bool {
    crate::io::SaveFormat::of_source(after.source.format).is_some_and(|format| crate::io::save_losses_may_differ(before, after, format))
}

/// Whether the glyph orders the reports of `before` and `after` say are lost may differ.
#[cfg(not(target_arch = "wasm32"))]
fn orders_may_differ(before: &Font, after: &Font) -> bool {
    crate::io::SaveFormat::of_source(after.source.format).is_some_and(|format| crate::io::order_losses_may_differ(before, after, format))
}

/// The browser has no loss report (it writes no files by path); the features are still named.
#[cfg(target_arch = "wasm32")]
fn losses_between(_: &Font, _: &Font, _: Option<&Arc<Font>>) -> Vec<String> {
    Vec::new()
}

#[cfg(target_arch = "wasm32")]
fn loss_reports_may_differ(_: &Font, _: &Font) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn orders_may_differ(_: &Font, _: &Font) -> bool {
    false
}
