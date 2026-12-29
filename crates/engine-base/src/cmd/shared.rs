//! Helpers that commands of several areas share: hint node references, moving a layer
//! sideways, the kerning parameter readers, path parameter checks, finding an open document,
//! the composites of an imported font and the clock.

pub use glyphcraft_hinting::shape_refs::{hint_shapes, move_hint_shapes as remap_hint};

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::Affine;
use glyphcraft_hinting::{Renumbered, Source, Upkeep};
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{self, BothGuides, Reference};
use glyphcraft_model::plist::{Str as PlistStr, Value as PlistValue};
use glyphcraft_model::{
    Family, Font, Glyph, Guide, Hint, HoiCurve, Layer, LayerSide, MAX_COORDINATE, MAX_NAME_LEN, RawShape, Renamed, Shape, Transform, hint_place,
};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::metrics_source;

use super::common::in_range;
use crate::params::Params;
use crate::{Result, Session};

// ── Names of paths ──────────────────────────────────────────────────────────────────────────────

/// Names paths that come to those of `there`: one with the name of a path that is there, or that comes before it, is called
/// `mark copy`, the next one `mark copy 2`. A path without a name has none; its row says its place.
pub fn name_copies(there: &[Shape], new: &mut [Shape]) {
    fn name(shape: &Shape) -> Option<&str> {
        let Shape::Path(path) = shape else { return None };
        path.extra.get(Family::Native, CONTOUR_NAME).and_then(PlistValue::as_str).filter(|name| !name.trim().is_empty())
    }
    let named = |shape: &Shape| name(shape).is_some();
    if !new.iter().any(named) {
        return;
    }
    let mut used: HashSet<String> = there.iter().filter_map(name).map(str::to_owned).collect();
    // The number the next copy of each name starts from.
    let mut next: HashMap<String, usize> = HashMap::new();
    for shape in new {
        let Some(own) = name(shape).map(str::to_owned) else { continue };
        let mut fresh = own.clone();
        if used.contains(&own) {
            // The copy of `mark copy 2` is one more copy of `mark`.
            let plain = own.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
            let base = plain.strip_suffix(" copy").or_else(|| own.strip_suffix(" copy")).unwrap_or(&own);
            let at = next.entry(base.to_owned()).or_insert(1);
            loop {
                fresh = if *at == 1 { format!("{base} copy") } else { format!("{base} copy {at}") };
                *at = at.saturating_add(1);
                if !used.contains(&fresh) || *at == usize::MAX {
                    break;
                }
            }
            if fresh.len() > MAX_NAME_LEN {
                fresh = own;
            }
            if let Shape::Path(path) = shape {
                path.extra.insert(Family::Native, CONTOUR_NAME, PlistValue::String(PlistStr::from(fresh.as_str())));
            }
        }
        used.insert(fresh);
    }
}

// ── Hints ────────────────────────────────────────────────────────────────────────────────────

/// Most shapes one decomposed layer may hold (the compiler's limit on components per glyph).
/// Also the most components decomposing one layer may visit, nested ones included.
pub const MAX_LAYER_SHAPES: usize = 65_535;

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

/// Brings what `next`, which takes parts of `source` into `old`, has from there to the numbers of its drawing, so that it stands. All
/// else follows its nodes when the edit ends (`glyphcraft_hinting::remap::from_file` has the rule). `renames` are the glyphs that `next`
/// renames.
pub fn settle_taken(old: &Font, next: &mut Font, source: &Source<'_>, renames: &[Renamed], done: &mut Renumbered, upkeep: &mut Upkeep) {
    done.set_renames(renames);
    glyphcraft_hinting::settle_layers(old, next, source, done, upkeep);
    glyphcraft_hinting::settle_masters(old, next, source, done, upkeep);
    super::selections::settle(old, next, source, done);
}

// ── Moving a layer ───────────────────────────────────────────────────────────────────────────

/// Moves everything drawn in a layer sideways by `dx`, the background and the placed images too
/// ([`drawing`]). Fails when a coordinate would leave the model's range or a shape cannot be moved,
/// and then leaves the layer as it was. `both` says whether guides referenced to both sidebearings move too.
pub fn shift_layer(layer: &mut Layer, dx: f64, both: BothGuides) -> std::result::Result<(), String> {
    shift(layer, dx, |r| r == Reference::Both && both == BothGuides::Keep)
}

/// The master whose spacing a color layer of `glyph` shows and changes: a letter has one spacing in each master. `None` for
/// every other layer, intermediate color layers included, which keep their own.
pub fn color_layer_master<'g>(glyph: &'g Glyph, layer: &str) -> Option<&'g str> {
    let l = glyph.layers.iter().find(|l| l.id == layer)?;
    let color = glyphcraft_color::layers::kind(l).is_some() && !glyphcraft_color::layers::is_intermediate(l);
    (color && glyph.layer(&l.master).is_some()).then_some(l.master.as_str())
}

/// Moves the drawings of the color layers of the master layer `master`, and the further backgrounds that lie behind it alone, by
/// the `dx` its drawing was moved, so that they stay on top of each other. `right_edge`: the width changed by as much, as for a left sidebearing
/// ([`shift_with_right_edge`]); else the drawing moved inside the width. All of them move, or none.
pub fn move_color_layers(glyph: &mut Glyph, master: &str, dx: f64, right_edge: bool, both: BothGuides) -> std::result::Result<(), String> {
    if dx == 0.0 {
        return Ok(());
    }
    let mut moved = Vec::new();
    for (at, layer) in glyph.layers.iter().enumerate() {
        let color = color_layer_master(glyph, &layer.id).is_some();
        let behind = layer.is_background_layer() && !layer.is_for_all_masters();
        if layer.master != master || layer.id == master || !(color || behind) {
            continue;
        }
        let mut layer = layer.clone();
        if right_edge {
            shift_with_right_edge(&mut layer, dx, both)?;
            // The master's own width follows from here (`color_layers_follow_master`).
            if color {
                layer.width += dx;
            }
        } else {
            shift_layer(&mut layer, dx, both)?;
        }
        moved.push((at, layer));
    }
    for (at, layer) in moved {
        if let Some(own) = glyph.layers.get_mut(at) {
            *own = layer;
        }
    }
    Ok(())
}

/// Moves a layer as [`shift_layer`] does for an edit that moves the right edge as well: a guide
/// referenced to the right sidebearing keeps its distance from that edge, so its stored x stays
/// (`guide_follow`).
pub fn shift_with_right_edge(layer: &mut Layer, dx: f64, both: BothGuides) -> std::result::Result<(), String> {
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
pub const MAX_KERN_VALUE: f64 = 32_767.0;

/// `direction`, `ltr` when absent.
pub fn direction(p: &Params) -> Result<Direction> {
    match p.opt_str("direction")? {
        None => Ok(Direction::Ltr),
        Some(name) => {
            Direction::from_name(name).ok_or_else(|| p.bad(format!("`direction` must be \"ltr\", \"rtl\" or \"vertical\", got \"{name}\"")))
        }
    }
}

/// `master`, the first master when absent.
pub fn master(p: &Params, font: &Font) -> Result<String> {
    match p.opt_str("master")? {
        Some(id) => font.master(id).map(|m| m.id.clone()).map_err(|_| p.bad(format!("the font has no master `{id}`"))),
        None => Ok(font.default_master()?.id.clone()),
    }
}

/// [`master`], refused when the master takes its kerning from another one.
pub fn editable_master(p: &Params, font: &Font) -> Result<String> {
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
pub fn check_layer_ids(p: &Params, font: &Font, ids: &[&str]) -> Result<()> {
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
pub fn check_path_text(p: &Params, key: &str, path: &str) -> Result<()> {
    if path.len() > MAX_PATH_BYTES {
        return Err(p.bad(format!("`{key}` is longer than {MAX_PATH_BYTES} bytes")));
    }
    if path.chars().any(char::is_control) {
        return Err(p.bad(format!("`{key}` holds a control character")));
    }
    Ok(())
}

/// The folder includes are read from: the source's folder, when automation may read it.
pub fn source_feature_dir(path: &std::path::Path) -> Option<std::path::PathBuf> {
    crate::io::feature_dir(path).filter(|d| crate::file_access::check_read(d).is_ok())
}

// ── Open documents ───────────────────────────────────────────────────────────────────────────

/// The position of the open document that `v`, the parameter `what`, names ([`crate::doc_ref`]).
pub fn document_index(s: &Session, p: &Params, what: &str, v: &serde_json::Value) -> Result<usize> {
    let id = crate::doc_ref::find(s, v).map_err(|e| p.bad(format!("`{what}`: {e}")))?;
    s.position_of(id).ok_or(crate::EngineError::NoDocument)
}

/// The open document that `text`, the parameter `what`, names. `None` when none has that title or path: it may be a file.
pub fn open_document<'a>(s: &'a Session, p: &Params, what: &str, text: &str) -> Result<Option<&'a crate::DocState>> {
    let id = crate::doc_ref::find_text(s, text).map_err(|e| p.bad(format!("`{what}`: {e}")))?;
    Ok(id.and_then(|id| s.documents().iter().find(|d| d.id == id)))
}

/// The fonts the list `key` names; one name that stands alone is a list of one.
pub fn font_list<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a [serde_json::Value]>> {
    match p.get(key) {
        Some(one @ serde_json::Value::String(_)) => Ok(Some(std::slice::from_ref(one))),
        _ => Ok(p.opt_array(key)?.map(Vec::as_slice)),
    }
}

/// [`font_list`] without positions: a number is refused, as in [`named_or_active`].
pub fn font_names<'a>(p: &Params<'a>, key: &str) -> Result<Option<&'a [serde_json::Value]>> {
    match font_list(p, key)? {
        Some(fonts) if !fonts.iter().all(serde_json::Value::is_string) => {
            Err(p.bad(format!("`{key}` holds titles, paths or references of open fonts")))
        }
        fonts => Ok(fonts),
    }
}

/// The document a query reads: the open one the parameter `what` names, else the active one. A number is refused: in
/// `document` other commands read it as an id, elsewhere it is a position.
pub fn named_or_active<'a>(s: &'a Session, p: &Params, what: &str) -> Result<&'a crate::DocState> {
    match p.opt_str(what)? {
        None => s.doc(),
        Some(text) => s.documents().get(document_index(s, p, what, &text.into())?).ok_or(crate::EngineError::NoDocument),
    }
}

/// The position of the open document that was opened from (or saved to) `path`, comparing the
/// paths as the file system resolves them.
pub fn find_open(s: &Session, path: &std::path::Path) -> Option<usize> {
    find_open_face(s, path, None)
}

/// The open document that was opened from `path`: from its collection member `face`, when one is
/// named and the document is one of a collection's. None for a path a confined request may not be told
/// ([`crate::file_access::may_tell`]): whether a font is open from there is not told.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn find_open_face(s: &Session, path: &std::path::Path, face: Option<u32>) -> Option<usize> {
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
pub const DISABLE_ALIGNMENT_FOR_IMPORTED: &str = "user.disableAutomaticAlignmentForImportedFiles";

/// What opening an imported font does about its composites (`open.alignsCompositeMetrics`,
/// `components.importedFilesDisableAutoAlignSetting`): nothing moves, and alignment is limited or
/// turned off where it would move something ([`crate::stated_placement::keep`]). Returns the font and how many
/// glyphs that is. `data` is the glyph data the document has once it is open.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn keep_placement(s: &Session, data: &GlyphData, font: Font) -> (Font, usize) {
    crate::stated_placement::keep(s.settings().get_bool(DISABLE_ALIGNMENT_FOR_IMPORTED) == Some(true), data, font)
}

/// `font`, read from a file for a command that writes a file, with the alignment of an imported
/// source (UFO, designspace) or of a compiled font with anchors switched off, so that running
/// document commands on it leaves its components and widths where the file states them. The caller
/// puts the font's settings back before it writes.
pub fn with_stated_positions(mut font: Font) -> Font {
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
pub fn default_timestamp() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(t) = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|v| v.trim().parse::<i64>().ok()) {
            return t;
        }
    }
    clock()
}

/// Seconds since the Unix epoch (0 on the web, where the shell passes the time).
pub fn clock() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}
