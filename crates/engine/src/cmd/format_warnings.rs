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

use std::collections::HashSet;
use std::sync::Arc;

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
const MAX_SCOPED: usize = 256;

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
        warnings.extend(edit_warnings(&old.font, &doc.font));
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
fn edit_warnings(before: &Font, after: &Font) -> Vec<String> {
    let Some((old, new)) = scoped(before, after) else {
        let mut out = new_features(before, after);
        out.extend(new_losses(before, after));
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
        out.extend(new_losses(before, after));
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
fn scoped(before: &Font, after: &Font) -> Option<(Font, Font)> {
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
    fn of(font: &Font) -> Self {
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

    fn named(&self) -> [(usize, &'static str); 5] {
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
pub(super) fn private_features(font: &Font) -> Vec<Value> {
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
pub(super) fn smart_components(font: &Font) -> usize {
    Features::of(font).smart
}

fn new_features(before: &Font, after: &Font) -> Vec<String> {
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

/// What the save loss report of `after` names that the one of `before` did not: an entry with
/// more `entries`, or items it did not list.
#[cfg(not(target_arch = "wasm32"))]
fn new_losses(before: &Font, after: &Font) -> Vec<String> {
    let Some(format) = crate::io::SaveFormat::of_source(after.source.format) else { return Vec::new() };
    let (old, new) = (crate::io::save_losses(before, format), crate::io::save_losses(after, format));
    let name = format.name();
    super::loss_report::fresh(&old, &new, false)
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
        .collect()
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
fn new_losses(_: &Font, _: &Font) -> Vec<String> {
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use glyphcraft_model::Family;
    use glyphcraft_model::PerAxis;
    use glyphcraft_model::plist::{Str, Value as Plist};

    /// Puts the key `key` of another format on an anchor of `glyph`, where a UFO has no place for it.
    fn add_key(font: &mut Font, glyph: &str, key: &str) {
        let mut g = font.glyph_mut(glyph).unwrap();
        let l = g.layer_mut("m01").unwrap();
        if l.anchors.is_empty() {
            l.anchors.push(glyphcraft_model::Anchor::new("top", 250.0, 700.0));
        }
        l.anchors[0].extra.push(Family::Glyphs, key, Plist::String(Str::new("=H")));
    }

    /// A key read from another format that a UFO has no place for is named once: when the edit
    /// adds it, not again after.
    #[test]
    fn a_new_loss_is_named_once() {
        let mut before = Font::new("Losses");
        before.source.format = SourceFormat::Ufo;
        let mut after = before.clone();
        add_key(&mut after, "A", "one");
        let w = new_losses(&before, &after);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("the next save as ufo leaves out keys read from that format"), "{w:?}");
        assert!(new_losses(&after, &after).is_empty());
    }

    /// A UFO font with 2,000 glyphs more than the default ones, each with a key a UFO has no
    /// place for; `I` uses `A` as a component.
    fn large() -> Font {
        let mut font = Font::new("Large");
        font.source.format = SourceFormat::Ufo;
        for i in 0..2000 {
            let name = format!("g{i:04}");
            font.add_glyph(&name, Vec::new(), 500.0).unwrap();
            add_key(&mut font, &name, "one");
        }
        font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(glyphcraft_model::Component::new("A", 0.0, 0.0)));
        font
    }

    fn names(font: &Font) -> Vec<String> {
        font.glyphs.iter().map(|g| g.name.clone()).collect()
    }

    /// In a 2,000-glyph UFO, an edit of one glyph is compared on that glyph alone, plus the
    /// glyphs a component ties to it; a new loss is worded as the whole-font comparison words it.
    #[test]
    fn an_edit_in_a_large_ufo_compares_only_the_glyphs_it_touches() {
        let before = large();
        let mut moved = before.clone();
        moved.glyph_mut("g0500").unwrap().layer_mut("m01").unwrap().width = 520.0;
        let (old, new) = scoped(&before, &moved).unwrap();
        assert_eq!((names(&old), names(&new)), (vec!["g0500".to_string()], vec!["g0500".to_string()]));
        assert!(edit_warnings(&before, &moved).is_empty());

        let mut base = before.clone();
        base.glyph_mut("A").unwrap().layer_mut("m01").unwrap().width = 620.0;
        let (_, new) = scoped(&before, &base).unwrap();
        assert_eq!(names(&new), ["A", "I"], "the glyph using the edited one is compared too");

        let mut lossy = before.clone();
        add_key(&mut lossy, "g0500", "two");
        let w = edit_warnings(&before, &lossy);
        let mut whole = new_features(&before, &lossy);
        whole.extend(new_losses(&before, &lossy));
        assert_eq!(w, whole);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].ends_with("(1 more)"), "{w:?}");
    }

    /// [`large`] as a designspace of two masters, the second a layer of the first one's UFO, whose
    /// vertical kerning no file holds. `g0001` and `g0002` have notes XML has no place for.
    fn designspace() -> Font {
        let mut font = large();
        font.source.format = SourceFormat::Designspace;
        let mut second = glyphcraft_model::Master { id: "m02".into(), name: "Middle".into(), ..Default::default() };
        second.extra.insert(Family::Designspace, "layer", Plist::String(Str::new("middle")));
        Arc::make_mut(&mut font.masters).push(second);
        for name in ["g0001", "g0002"] {
            font.glyph_mut(name).unwrap().info.note = "a\u{1}b".into();
        }
        font
    }

    /// Runs `id` in `s` and returns the warnings of the reply, the ones comparing the whole fonts
    /// gives, and how many whole loss reports the command built.
    fn run(s: &mut crate::Session, id: &str, params: &Value) -> (Vec<String>, Vec<String>, usize) {
        let before = s.active().unwrap().font.clone();
        let built = || crate::io::WHOLE_REPORTS.with(std::cell::Cell::get);
        let start = built();
        let reply = s.execute(id, params).unwrap_or_else(|e| panic!("{id} {params}: {e}"));
        let count = built() - start;
        let after = s.active().unwrap().font.clone();
        let mut whole = new_features(&before, &after);
        whole.extend(new_losses(&before, &after));
        let got = reply.get("warnings").and_then(Value::as_array).cloned().unwrap_or_default();
        (got.iter().filter_map(Value::as_str).map(str::to_string).collect(), whole, count)
    }

    /// Every edit warns as comparing the whole fonts does, and one that changes nothing the reports
    /// read builds no whole report.
    #[test]
    fn edits_warn_as_the_whole_comparison_does_and_build_it_only_for_a_difference() {
        use serde_json::json;
        let note = |glyph: &str, note: &str| ("glyph.setNote", json!({"glyphs": [glyph], "note": note}));
        let kern = |master: &str, direction: &str| {
            ("kerning.setPair", json!({"left": "A", "right": "I", "value": -30, "master": master, "direction": direction}))
        };
        let step = |(id, params): (&str, Value)| json!({"command": id, "params": params});
        let batch = |steps: Vec<Value>| ("command.batch", json!({"label": "Several", "steps": steps}));
        let many: Vec<String> = (600..600 + MAX_SCOPED + 1).map(|i| format!("g{i:04}")).collect();
        // The edit, a part of its warning (`None`: no warning), and whether the reports differ.
        let edits = [
            (("spacing.setWidth", json!({"glyphs": ["g0500"], "value": 520})), None, false),
            (("spacing.setWidth", json!({"glyphs": ["A"], "value": 610})), None, false),
            (kern("m01", "ltr"), None, false),
            (kern("m01", "vertical"), None, false),
            (kern("m02", "vertical"), Some("masters that are layers of another UFO (1)"), true),
            (note("g0500", "plain"), None, false),
            (note("g0500", "a\u{1}b"), Some("control characters in notes, which XML has no place for (3)"), true),
            // One of three is repaired: the line with the new count is new.
            (note("g0500", ""), Some("control characters in notes, which XML has no place for (2)"), true),
            (("spacing.setWidth", json!({"glyphs": many, "value": 530})), None, false),
            (batch(vec![step(note("g0001", "")), step(note("g0002", ""))]), None, true),
            (batch(vec![step(note("g0003", "plain")), step(kern("m01", "rtl"))]), None, false),
            (batch(vec![step(note("g0003", "\u{1}")), step(kern("m02", "rtl"))]), Some("control characters in notes"), true),
        ];
        let mut s = crate::Session::new();
        s.add_document(designspace(), None).unwrap();
        for ((id, params), part, differs) in &edits {
            let (got, whole, built) = run(&mut s, id, params);
            assert_eq!(got, whole, "{id} {params}");
            assert_eq!(part.is_some(), !got.is_empty(), "{id} {params}: {got:?}");
            assert!(part.is_none_or(|part| got.iter().any(|w| w.contains(part))), "{id} {params}: {got:?}");
            assert_eq!(built, if *differs { 2 } else { 0 }, "whole reports built for {id} {params}");
        }
        for id in ["edit.undo", "edit.undo", "edit.redo", "edit.redo"] {
            let (got, _, built) = run(&mut s, id, &json!({}));
            assert_eq!((got, built), (Vec::new(), 0), "{id} puts back what was there");
        }
        // A batch that fails changes nothing, and the edit it held warns when it is made after all.
        let font = s.active().unwrap().font.clone();
        let (id, params) = batch(vec![step(note("g0700", "\u{1}")), step(note("missing", ""))]);
        assert!(s.execute(id, &params).is_err());
        assert!(Arc::ptr_eq(&font, &s.active().unwrap().font));
        let (id, params) = note("g0700", "\u{1}");
        let (got, whole, _) = run(&mut s, id, &params);
        assert_eq!(got, whole);
        assert_eq!(got.len(), 1, "{got:?}");
    }

    /// Checks that the edit from `before` to `after` warns as comparing the whole fonts does, of `part`.
    fn warns_of(before: &Font, after: &Font, part: &str) {
        let mut whole = new_features(before, after);
        whole.extend(new_losses(before, after));
        assert!(whole.iter().any(|w| w.contains(part)), "{whole:?}");
        assert_eq!(edit_warnings(before, after), whole);
    }

    /// A glyph order of its own that a source loses is one of all glyphs: a glyph that only moves while
    /// another one goes is no changed glyph.
    #[test]
    fn a_glyph_order_lost_while_the_glyph_count_changes_is_named() {
        let mut before = large();
        before.source.format = SourceFormat::Designspace;
        Arc::make_mut(&mut before.masters).push(glyphcraft_model::Master { id: "m02".into(), name: "Bold".into(), ..Default::default() });
        let mut order = names(&before);
        for m in Arc::make_mut(&mut before.masters) {
            let items = order.iter().map(|n| Plist::String(Str::new(n))).collect();
            let mut lib = glyphcraft_model::plist::Dict::new();
            lib.insert("public.glyphOrder", Plist::Array(glyphcraft_model::plist::Array { items, ..Default::default() }));
            m.extra.insert(Family::Ufo, "metainfo.plist", Plist::Dict(Default::default()));
            m.extra.insert(Family::Ufo, "lib.plist", Plist::Dict(lib));
            // The second source has an order of its own.
            order.swap(700, 701);
        }
        let mut after = before.clone();
        let mut glyphs = before.glyphs.as_arcs().to_vec();
        let moved = glyphs.remove(500);
        glyphs.insert(0, moved);
        glyphs.remove(100);
        after.glyphs = GlyphTable::from_glyphs(glyphs);
        warns_of(&before, &after, "glyph order of a master");
    }

    /// A glyph with the name a bracket glyph needs undoes the alternate layers of the whole font, so their
    /// losses come back when it goes.
    #[test]
    fn alternate_layers_lost_when_a_bracket_glyphs_name_becomes_free_are_named() {
        let mut after = large();
        after.source.format = SourceFormat::Designspace;
        let range = glyphcraft_model::AxisRange { minimum: 400.0, default: 400.0, maximum: 700.0 };
        after.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), range: Some(range), ..Default::default() }].into();
        Arc::make_mut(&mut after.masters)[0].location = PerAxis::as_read(vec![400.0]);
        let bold = glyphcraft_model::Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() };
        Arc::make_mut(&mut after.masters).push(bold);
        let mut alternate = glyphcraft_model::Layer::new("m01", 500.0);
        alternate.id = "alternate".into();
        alternate.info.name = Some("Regular [500]".into());
        alternate.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(500.0), max: None }]);
        let mut g = after.glyph_mut("g0500").unwrap();
        g.export = false;
        g.layers.push(alternate);
        drop(g);
        let mut before = after.clone();
        before.add_glyph("g0500.BRACKET.varAlt01", Vec::new(), 500.0).unwrap();
        warns_of(&before, &after, "alternate layers of glyphs that are not exported");
    }

    /// An edit is compared on what uses the edited glyph, at any depth, and what those use, not on the
    /// other glyphs that use the same parts.
    #[test]
    fn glyphs_that_only_share_a_part_with_the_edited_one_are_left_out() {
        let mut before = large();
        for (glyph, parts) in [("g0001", ["A", "g0009"]), ("g0002", ["g0001", "g0008"]), ("g0003", ["g0009", "g0007"])] {
            let shapes = parts.map(|part| Shape::Component(glyphcraft_model::Component::new(part, 0.0, 0.0)));
            before.glyph_mut(glyph).unwrap().layer_mut("m01").unwrap().shapes.extend(shapes);
        }
        let mut after = before.clone();
        after.glyph_mut("A").unwrap().layer_mut("m01").unwrap().width = 620.0;
        let (old, new) = scoped(&before, &after).unwrap();
        assert_eq!(names(&new), ["A", "I", "g0001", "g0002", "g0008", "g0009"]);
        assert_eq!(names(&old), names(&new));
    }

    /// An edit of font-level data is compared on the whole fonts.
    #[test]
    fn a_font_level_edit_compares_the_whole_fonts() {
        let before = large();
        let mut after = before.clone();
        Arc::make_mut(&mut after.masters).push(glyphcraft_model::Master { id: "m02".into(), name: "Bold".into(), ..Default::default() });
        assert!(scoped(&before, &after).is_none());
    }
}
