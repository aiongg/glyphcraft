//! Helpers that commands of several areas share: hint node references, moving a layer
//! sideways, the kerning parameter readers, path parameter checks, finding an open document,
//! the composites of an imported font and the clock.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use glyphcraft_geom::Affine;
pub(crate) use glyphcraft_hinting::shape_refs::{hint_shapes, move_hint_origin, move_hint_shapes as remap_hint};
use glyphcraft_hinting::{Renumbered, metric_place};
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_data::{Link, MetricLine, line_links, links};
use glyphcraft_model::guide_follow::{self, BothGuides, Reference};
use glyphcraft_model::{
    Font, Guide, Hint, HoiCurve, Layer, LayerSide, MAX_COORDINATE, MAX_LAYER_HINTS, Master, Path, RawShape, Renamed, Shape, ShapeId, Transform,
    hint_place,
};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::metrics_source;

use super::common::in_range;
use super::selections::{Said, said};
use crate::params::Params;
use crate::{Result, Session};

// ── Hints ────────────────────────────────────────────────────────────────────────────────────

/// Most shapes one decomposed layer may hold (the compiler's limit on components per glyph).
/// Also the most components decomposing one layer may visit, nested ones included.
pub(crate) const MAX_LAYER_SHAPES: usize = 65_535;

/// Whether the node references of `hint`, which is on the layer side with `shapes`, count the paths alone, as those of PostScript hints
/// and TrueType instructions do.
fn counts_paths(hint: &Hint, shapes: &[Shape]) -> bool {
    !glyphcraft_model::corner::is_corner(hint) && !glyphcraft_model::attach::is_attachment(hint) && glyphcraft_hinting::follows_nodes(hint, shapes)
}

/// The shapes of `shapes` (a layer side) that the node references of `hint` point at. PostScript
/// hints and TrueType instructions count paths only, so their path indices are turned into shape
/// indices; a reference past the paths comes back as `usize::MAX`.
pub(crate) fn hint_shapes_on(hint: &Hint, shapes: &[Shape]) -> Vec<usize> {
    let refs = hint_shapes(hint);
    if !counts_paths(hint, shapes) {
        return refs;
    }
    let slots: Vec<usize> = shapes.iter().enumerate().filter(|(_, sh)| matches!(sh, Shape::Path(_))).map(|(i, _)| i).collect();
    refs.into_iter().map(|p| slots.get(p).copied().unwrap_or(usize::MAX)).collect()
}

/// A file an edit takes parts of.
pub(crate) struct Source<'f> {
    pub file: &'f Font,
    /// The ids its masters have there, by those they have in the document. Empty when they are the same in both.
    pub masters: HashMap<String, String>,
    /// Whether the edit takes the lists of the masters as well.
    pub with_masters: bool,
}

impl Source<'_> {
    /// The id in the file of the master or layer that has the id `id` in the document; `None` when the file has that id for another one.
    fn id<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        match self.masters.get(id) {
            Some(there) => Some(there.as_str()),
            None => (self.masters.is_empty() || !self.file.masters.iter().any(|master| master.id == id)).then_some(id),
        }
    }
}

/// Which shapes of two lists are the same at the same index, and which of their paths where only those are counted.
struct Alike {
    shapes: Vec<bool>,
    paths: Vec<bool>,
}

impl Alike {
    fn of(a: &[Shape], b: &[Shape]) -> Alike {
        fn paths(shapes: &[Shape]) -> impl Iterator<Item = &Path> {
            shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None })
        }
        Alike { shapes: a.iter().zip(b).map(|(a, b)| a == b).collect(), paths: paths(a).zip(paths(b)).map(|(a, b)| a == b).collect() }
    }

    /// Whether everything `hint`, which is on the side with `shapes`, names is the same.
    fn has_all_of(&self, hint: &Hint, shapes: &[Shape]) -> bool {
        let named = hint_shapes(hint);
        if named.is_empty() {
            // It names nothing, or in a form that is not read here.
            return self.shapes.len() == shapes.len() && self.shapes.iter().all(|same| *same);
        }
        let list = if counts_paths(hint, shapes) { &self.paths } else { &self.shapes };
        named.iter().all(|at| list.get(*at) == Some(&true))
    }
}

fn hints_of(layer: &Layer, side: LayerSide) -> &[Hint] {
    match side {
        LayerSide::Foreground => &layer.info.hints,
        LayerSide::Background => layer.info.background.as_ref().map(|b| b.hints.as_slice()).unwrap_or_default(),
    }
}

/// The hints and guides of a layer side, by index, that say in the document's drawing what they say in the file's: those that are the
/// same there and name shapes that are.
fn right_in_both(layer: &Layer, there: &Layer, side: LayerSide, alike: &Alike) -> (Vec<usize>, Vec<usize>) {
    let (parts, theirs) = (layer.parts(side), hints_of(there, side));
    let mut hints = Vec::new();
    if theirs.len() <= MAX_LAYER_HINTS {
        // Both lists mostly have one order: look for each from where the one before it was.
        let mut from = 0;
        for (k, hint) in hints_of(layer, side).iter().enumerate().take(MAX_LAYER_HINTS) {
            let found = theirs.iter().enumerate().cycle().skip(from).take(theirs.len()).find(|(_, other)| *other == hint);
            let Some((at, _)) = found else { continue };
            from = at + 1;
            if alike.has_all_of(hint, parts.shapes) {
                hints.push(k);
            }
        }
    }
    let linked: HashSet<Vec<Link>> = there.parts(side).guides.iter().map(links).filter(|links| !links.is_empty()).collect();
    let is_right = |guide: &Guide| {
        let links = links(guide);
        linked.contains(&links) && links.iter().all(|link| link.glyph.is_some() || alike.shapes.get(link.shape) == Some(&true))
    };
    let guides = parts.guides.iter().enumerate().filter(|(_, guide)| is_right(guide)).map(|(k, _)| k).collect();
    (hints, guides)
}

/// Gives the global guides a master has from a file the ids of those it `had`, so that their links follow the nodes. A program that
/// doesn't know the links leaves them as they are; where the file has others than the document they are right as they are, and all
/// guides are new.
fn recognize_guides(had: &[Guide], guides: &mut [Guide]) {
    if had == guides {
        guides.iter_mut().zip(had).for_each(|(guide, was)| guide.id = was.id);
        return;
    }
    let mut known: HashMap<Vec<Link>, VecDeque<ShapeId>> = HashMap::new();
    for guide in had {
        known.entry(links(guide)).or_default().push_back(guide.id);
    }
    known.remove(&Vec::new());
    let named: Vec<Vec<Link>> = guides.iter().map(links).collect();
    if named.iter().any(|links| !links.is_empty() && !known.contains_key(links)) {
        return;
    }
    for (guide, links) in guides.iter_mut().zip(&named) {
        if let Some(id) = known.get_mut(links).and_then(VecDeque::pop_front) {
            guide.id = id;
        }
    }
}

/// Says in `done` what of `next`, which takes parts of `source` into `old`, names nodes by the numbers of that file. One rule for each
/// hint, guide, link and stored selection by itself: a number is right where the file has it in the same thing, and the drawing has the
/// shape it names from there.
///
/// - The hints and the guides of a layer for which that holds are new, so that they stand as they are. The others follow their nodes.
/// - What lies outside of the layers follows its nodes too, since the program that wrote the file may not know it, and stands where
///   that holds and its node is gone ([`InFile`](glyphcraft_hinting::InFile)).
/// - The stored selections of a glyph and the links of a master's metric lines come from the file as a whole. Where they say something
///   else than in `old`, the program that wrote the file knows them, and they stand. So do the global guides ([`recognize_guides`]).
///
/// `renames` are the glyphs that `next` renames.
pub(crate) fn note_lists_of_file(old: &Font, next: &mut Font, source: &Source<'_>, renames: &[Renamed], done: &mut Renumbered) {
    const SIDES: [LayerSide; 2] = [LayerSide::Foreground, LayerSide::Background];
    fn master<'f>(font: &'f Font, id: &str) -> Option<&'f Master> {
        font.masters.iter().find(|master| master.id == id)
    }
    done.set_renames(renames);
    let of_masters = next.masters.iter().flat_map(|one| {
        let of_lines = line_links(one).into_iter().map(|(_, link)| link);
        one.guides.iter().flat_map(links).chain(of_lines).collect::<Vec<Link>>()
    });
    let linked: HashSet<String> = of_masters.filter_map(|link| link.glyph).collect();
    // By glyph and layer, both by index, the side and its hints and guides.
    let mut right: Vec<(usize, usize, LayerSide, (Vec<usize>, Vec<usize>))> = Vec::new();
    for (i, glyph) in next.glyphs.as_arcs().iter().enumerate() {
        let Some(was) = glyphcraft_hinting::changed_from(old, i, glyph, done) else { continue };
        let there = source.file.glyph(&glyph.name);
        let stored = said(glyph);
        if stored != said(was) {
            done.put_back(&glyph.name, "");
        } else if !stored.is_empty()
            && let Some(there) = there
        {
            let theirs = said(there);
            let by_name: HashMap<&str, &Said> = theirs.iter().rev().filter_map(|one| Some((one.name.as_deref()?, one))).collect();
            let same = stored.iter().filter_map(|one| one.name.as_ref().filter(|name| by_name.get(name.as_str()) == Some(&one)).cloned());
            done.in_file.selections.insert(glyph.name.clone(), same.collect());
        }
        let Some(there) = there else { continue };
        let outside = !stored.is_empty() || linked.contains(&glyph.name);
        for (nth, layer) in glyph.layers.iter().enumerate() {
            let inside = SIDES.into_iter().any(|side| !hints_of(layer, side).is_empty() || !layer.parts(side).guides.is_empty());
            if !inside && !outside {
                continue;
            }
            let of_file = source.id(&layer.id).and_then(|id| there.layers.iter().find(|layer| layer.id == id));
            let before = was.layers.iter().find(|was| was.id == layer.id);
            let Some((of_file, before)) = of_file.zip(before) else { continue };
            let alike = SIDES.map(|side| Alike::of(layer.parts(side).shapes, of_file.parts(side).shapes));
            for (side, alike) in SIDES.into_iter().zip(&alike) {
                // Where the drawing stays, everything stays on its node.
                if before.parts(side).shapes != layer.parts(side).shapes {
                    right.push((i, nth, side, right_in_both(layer, of_file, side, alike)));
                }
            }
            if outside {
                let of_glyph = done.in_file.drawn.entry(glyph.name.clone()).or_default();
                of_glyph.insert(layer.id.clone(), alike.map(|alike| alike.shapes));
            }
        }
    }
    for (i, nth, side, (hints, guides)) in right.into_iter().filter(|(_, _, _, (hints, guides))| !hints.is_empty() || !guides.is_empty()) {
        let Some(mut glyph) = next.glyphs.get_mut_at(i) else { continue };
        let Some(layer) = glyph.layers.get_mut(nth) else { continue };
        let info = &mut *layer.info;
        let (own_hints, own_guides) = match (side, &mut info.background) {
            (LayerSide::Foreground, _) => (&mut info.hints, &mut info.guides),
            (LayerSide::Background, Some(background)) => (&mut background.hints, &mut background.guides),
            (LayerSide::Background, None) => continue,
        };
        for at in hints {
            if let Some(hint) = own_hints.get_mut(at) {
                hint.id = ShapeId::default();
            }
        }
        for at in guides {
            if let Some(guide) = own_guides.get_mut(at) {
                guide.id = ShapeId::default();
            }
        }
    }

    for one in next.masters.iter() {
        let lines = line_links(one);
        if source.with_masters && master(old, &one.id).is_some_and(|was| line_links(was) != lines) {
            done.put_back_lines(&one.id);
        }
        let Some(there) = source.id(&one.id).and_then(|id| master(source.file, id)) else { continue };
        let theirs: HashSet<(MetricLine, Link)> = line_links(there).into_iter().collect();
        for (line, link) in lines {
            // Each font counts its own metrics.
            let place = |font: &Font| metric_place(old, font, line.metric).map(|metric| MetricLine { metric, zone: line.zone });
            if let Some((there, now)) = place(source.file).zip(place(next))
                && theirs.contains(&(there, link.clone()))
            {
                done.in_file.lines.insert((one.id.clone(), now, link));
            }
        }
        let theirs: HashSet<Vec<Link>> = there.guides.iter().map(links).collect();
        for (k, guide) in one.guides.iter().enumerate() {
            let links = links(guide);
            if !links.is_empty() && theirs.contains(&links) {
                done.in_file.guides.insert((one.id.clone(), k));
            }
        }
    }
    if !source.with_masters || Arc::ptr_eq(&old.masters, &next.masters) {
        return;
    }
    for one in Arc::make_mut(&mut next.masters) {
        if let Some(was) = master(old, &one.id) {
            recognize_guides(&was.guides, &mut one.guides);
        }
    }
}

// ── Moving a layer ───────────────────────────────────────────────────────────────────────────

/// Moves everything drawn in a layer sideways by `dx`, the background and the placed images too
/// ([`drawing`]). Fails when a coordinate would leave the model's range or a shape cannot be moved,
/// and then leaves the layer as it was. `both` says whether guides referenced to both sidebearings move too.
pub(crate) fn shift_layer(layer: &mut Layer, dx: f64, both: BothGuides) -> std::result::Result<(), String> {
    shift(layer, dx, |r| r == Reference::Both && both == BothGuides::Keep)
}

/// Moves a layer as [`shift_layer`] does for an edit that moves the right edge as well: a guide
/// referenced to the right sidebearing keeps its distance from that edge, so its stored x stays
/// (`guide_follow`).
pub(crate) fn shift_with_right_edge(layer: &mut Layer, dx: f64, both: BothGuides) -> std::result::Result<(), String> {
    shift(layer, dx, |r| r == Reference::Right || (r == Reference::Both && both == BothGuides::Keep))
}

/// `kept` names the references of the guides whose stored x stays.
fn shift(layer: &mut Layer, dx: f64, kept: impl Fn(Reference) -> bool) -> std::result::Result<(), String> {
    if dx == 0.0 {
        return Ok(());
    }
    let mut moved = layer.clone();
    drawing::change_layer(&mut moved, &mut Sideways { dx, kept })?;
    *layer = moved;
    Ok(())
}

/// Everything a layer holds, moved by `dx`, but for the guides whose reference `kept` names. The
/// advances are lengths, and stay.
struct Sideways<K> {
    dx: f64,
    kept: K,
}

type Moved = std::result::Result<(), String>;

impl<K: Fn(Reference) -> bool> Change for Sideways<K> {
    type Error = String;

    fn width(&mut self, _width: &mut f64) -> Moved {
        Ok(())
    }

    fn vert_width(&mut self, _height: &mut f64) -> Moved {
        Ok(())
    }

    fn vert_origin(&mut self, _origin: &mut f64) -> Moved {
        Ok(())
    }

    fn node(&mut self, _at: NodeAt, x: &mut f64, _y: &mut f64) -> Moved {
        shift_x(x, self.dx)
    }

    fn curve(&mut self, _at: NodeAt, curve: &mut HoiCurve) -> Moved {
        curve.position_mut().map_or(Ok(()), |(x, _)| shift_x(x, self.dx))
    }

    fn node_widths(&mut self, _at: NodeAt, _widths: &mut [f64; 2]) -> Moved {
        Ok(())
    }

    fn component(&mut self, _at: PartAt, _base: &str, placement: &mut Transform) -> Moved {
        shift_transform(placement, self.dx)
    }

    fn image(&mut self, _side: LayerSide, _shape: Option<usize>, placement: &mut Transform) -> Moved {
        shift_transform(placement, self.dx)
    }

    /// Its points are not in the model, so it cannot follow the rest.
    fn raw(&mut self, _at: PartAt, _shape: &mut RawShape) -> Moved {
        Err("the layer holds a shape of a kind that cannot be moved yet".into())
    }

    fn stroke(&mut self, _at: PartAt, _size: &mut f64) -> Moved {
        Ok(())
    }

    fn shadow(&mut self, _at: PartAt, _blur: &mut f64, _offset: &mut [f64; 2]) -> Moved {
        Ok(())
    }

    fn anchor(&mut self, _at: PartAt, x: &mut f64, _y: &mut f64) -> Moved {
        shift_x(x, self.dx)
    }

    fn guide(&mut self, _at: PartAt, guide: &mut Guide) -> Moved {
        if (self.kept)(guide_follow::reference(guide)) { Ok(()) } else { shift_x(&mut guide.x, self.dx) }
    }

    fn hint(&mut self, _at: PartAt, hint: &mut Hint) -> std::result::Result<bool, String> {
        hint_place::map(hint, Affine::translate((self.dx, 0.0)), |v| if in_range(v) { Ok(v) } else { Err(beyond(v)) })
    }

    fn annotation(&mut self, _at: PartAt, note: NoteMut<'_>) -> Moved {
        shift_x(note.x, self.dx)
    }
}

/// Why nothing goes to `x`.
fn beyond(x: f64) -> String {
    format!("the change puts a point at x = {x}, beyond ±{MAX_COORDINATE}")
}

fn shift_transform(t: &mut Transform, dx: f64) -> std::result::Result<(), String> {
    match t {
        Transform::Decomposed { pos, .. } => shift_x(&mut pos.0, dx),
        Transform::Matrix([.., x, _]) => shift_x(x, dx),
    }
}

fn shift_x(x: &mut f64, dx: f64) -> std::result::Result<(), String> {
    let v = *x + dx;
    if !in_range(v) {
        return Err(beyond(v));
    }
    *x = v;
    Ok(())
}

// ── Kerning parameters ───────────────────────────────────────────────────────────────────────

/// Largest kerning value a command stores, either sign: what a compiled pair value can hold.
pub(crate) const MAX_KERN_VALUE: f64 = 32_767.0;

/// `direction`, `ltr` when absent.
pub(crate) fn direction(p: &Params) -> Result<Direction> {
    match p.opt_str("direction")? {
        None => Ok(Direction::Ltr),
        Some(name) => {
            Direction::from_name(name).ok_or_else(|| p.bad(format!("`direction` must be \"ltr\", \"rtl\" or \"vertical\", got \"{name}\"")))
        }
    }
}

/// `master`, the first master when absent.
pub(crate) fn master(p: &Params, font: &Font) -> Result<String> {
    match p.opt_str("master")? {
        Some(id) => font.master(id).map(|m| m.id.clone()).map_err(|_| p.bad(format!("the font has no master `{id}`"))),
        None => Ok(font.default_master()?.id.clone()),
    }
}

/// [`master`], refused when the master takes its kerning from another one.
pub(crate) fn editable_master(p: &Params, font: &Font) -> Result<String> {
    let id = master(p, font)?;
    match metrics_source(font, &id) {
        Some(source) if source.id != id => Err(p.bad(format!(
            "master `{id}` takes its metrics and kerning from master `{}` ({}); edit that master instead",
            source.id,
            font.master_label(source)
        ))),
        _ => Ok(id),
    }
}

// ── Paths ────────────────────────────────────────────────────────────────────────────────────

/// Most bytes in a referenced file path.
const MAX_PATH_BYTES: usize = 4096;

/// Refuses a layer id of `layer` or `layers` that no glyph has: a search of it would find nothing
/// and not say why.
pub(crate) fn check_layer_ids(p: &Params, font: &Font, ids: &[&str]) -> Result<()> {
    let mut left: std::collections::HashSet<&str> = ids.iter().copied().collect();
    for layer in font.glyphs.iter().flat_map(|g| &g.layers) {
        if left.is_empty() {
            return Ok(());
        }
        left.remove(layer.id.as_str());
    }
    match ids.iter().find(|id| left.contains(*id)) {
        Some(id) => Err(p.bad(format!("no glyph has a layer with the id `{id}`"))),
        None => Ok(()),
    }
}

/// Refuses a file path parameter `key` that is too long or holds a control character.
pub(crate) fn check_path_text(p: &Params, key: &str, path: &str) -> Result<()> {
    if path.len() > MAX_PATH_BYTES {
        return Err(p.bad(format!("`{key}` is longer than {MAX_PATH_BYTES} bytes")));
    }
    if path.chars().any(char::is_control) {
        return Err(p.bad(format!("`{key}` holds a control character")));
    }
    Ok(())
}

/// The folder includes are read from: the source's folder, when automation may read it.
pub(crate) fn source_feature_dir(path: &std::path::Path) -> Option<std::path::PathBuf> {
    crate::io::feature_dir(path).filter(|d| crate::file_access::check_read(d).is_ok())
}

// ── Open documents ───────────────────────────────────────────────────────────────────────────

/// The position of the open document that `v`, the parameter `what`, names ([`crate::doc_ref`]).
pub(crate) fn document_index(s: &Session, p: &Params, what: &str, v: &serde_json::Value) -> Result<usize> {
    let id = crate::doc_ref::find(s, v).map_err(|e| p.bad(format!("`{what}`: {e}")))?;
    s.position_of(id).ok_or(crate::EngineError::NoDocument)
}

/// The open document that `text`, the parameter `what`, names. `None` when none has that title or path: it may be a file.
pub(crate) fn open_document<'a>(s: &'a Session, p: &Params, what: &str, text: &str) -> Result<Option<&'a crate::DocState>> {
    let id = crate::doc_ref::find_text(s, text).map_err(|e| p.bad(format!("`{what}`: {e}")))?;
    Ok(id.and_then(|id| s.documents().iter().find(|d| d.id == id)))
}

/// The fonts the list `key` names; one name that stands alone is a list of one.
pub(crate) fn font_list<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a [serde_json::Value]>> {
    match p.get(key) {
        Some(one @ serde_json::Value::String(_)) => Ok(Some(std::slice::from_ref(one))),
        _ => Ok(p.opt_array(key)?.map(Vec::as_slice)),
    }
}

/// [`font_list`] without positions: a number is refused, as in [`named_or_active`].
pub(crate) fn font_names<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a [serde_json::Value]>> {
    match font_list(p, key)? {
        Some(fonts) if !fonts.iter().all(serde_json::Value::is_string) => {
            Err(p.bad(format!("`{key}` holds titles, paths or references of open fonts")))
        }
        fonts => Ok(fonts),
    }
}

/// The document a query reads: the open one the parameter `what` names, else the active one. A number is refused: in
/// `document` other commands read it as an id, elsewhere it is a position.
pub(crate) fn named_or_active<'a>(s: &'a Session, p: &Params, what: &str) -> Result<&'a crate::DocState> {
    match p.opt_str(what)? {
        None => s.doc(),
        Some(text) => s.documents().get(document_index(s, p, what, &text.into())?).ok_or(crate::EngineError::NoDocument),
    }
}

/// The position of the open document that was opened from (or saved to) `path`, comparing the
/// paths as the file system resolves them.
pub(crate) fn find_open(s: &Session, path: &std::path::Path) -> Option<usize> {
    find_open_face(s, path, None)
}

/// The open document that was opened from `path`: from its collection member `face`, when one is
/// named and the document is one of a collection's. None for a path a confined request may not be told
/// ([`crate::file_access::may_tell`]): whether a font is open from there is not told.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn find_open_face(s: &Session, path: &std::path::Path, face: Option<u32>) -> Option<usize> {
    if !crate::file_access::may_tell(path) {
        return None;
    }
    let want = std::fs::canonicalize(path).ok();
    s.documents().iter().position(|d| {
        let same_path = d.path.as_deref().is_some_and(|p| match (&want, std::fs::canonicalize(p).ok()) {
            (Some(a), Some(b)) => *a == b,
            _ => p == path,
        });
        same_path && (face.is_none() || d.collection_face().is_none() || d.collection_face() == face)
    })
}

/// The user setting that keeps imported fonts out of automatic alignment.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) const DISABLE_ALIGNMENT_FOR_IMPORTED: &str = "user.disableAutomaticAlignmentForImportedFiles";

/// What opening an imported font does about its composites (`open.alignsCompositeMetrics`,
/// `components.importedFilesDisableAutoAlignSetting`): nothing moves, and alignment is limited or
/// turned off where it would move something ([`crate::stated_placement::keep`]). Returns the font and how many
/// glyphs that is. `data` is the glyph data the document has once it is open.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn keep_placement(s: &Session, data: &GlyphData, font: Font) -> (Font, usize) {
    crate::stated_placement::keep(s.settings().get_bool(DISABLE_ALIGNMENT_FOR_IMPORTED) == Some(true), data, font)
}

/// `font`, read from a file for a command that writes a file, with the alignment of an imported
/// source (UFO, designspace) or of a compiled font with anchors switched off, so that running
/// document commands on it leaves its components and widths where the file states them. The caller
/// puts the font's settings back before it writes.
pub(crate) fn with_stated_positions(mut font: Font) -> Font {
    let imported = match font.source.format {
        glyphcraft_model::SourceFormat::Binary => font.glyphs.iter().any(|g| g.layers.iter().any(|l| !l.anchors.is_empty())),
        format => glyphcraft_model::is_ufo_family(format),
    };
    if imported && font.info.settings.disables_automatic_alignment != Some(true) {
        std::sync::Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = Some(true);
    }
    font
}

/// The head-table time when the caller gives none: `SOURCE_DATE_EPOCH` for reproducible builds,
/// else the clock.
pub(crate) fn default_timestamp() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(t) = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|v| v.trim().parse::<i64>().ok()) {
            return t;
        }
    }
    clock()
}

/// Seconds since the Unix epoch (0 on the web, where the shell passes the time).
pub(crate) fn clock() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}
