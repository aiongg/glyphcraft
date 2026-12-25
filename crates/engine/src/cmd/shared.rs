//! Helpers that commands of several areas share: hint node references, moving a layer
//! sideways, the kerning parameter readers, path parameter checks, finding an open document,
//! the composites of an imported font and the clock.

use glyphcraft_geom::Affine;
pub(crate) use glyphcraft_hinting::shape_refs::{hint_shapes, move_hint_origin, move_hint_shapes as remap_hint};
use glyphcraft_hinting::{Renumbered, Source, Upkeep};
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{self, BothGuides, Reference};
use glyphcraft_model::{Font, Guide, Hint, HoiCurve, Layer, LayerSide, MAX_COORDINATE, RawShape, Renamed, Shape, Transform, hint_place};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::metrics_source;

use super::common::in_range;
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

/// Brings what `next`, which takes parts of `source` into `old`, has from there to the numbers of its drawing, so that it stands. All
/// else follows its nodes when the edit ends (`glyphcraft_hinting::remap::from_file` has the rule). `renames` are the glyphs that `next`
/// renames.
pub(crate) fn settle_taken(old: &Font, next: &mut Font, source: &Source<'_>, renames: &[Renamed], done: &mut Renumbered, upkeep: &mut Upkeep) {
    done.set_renames(renames);
    glyphcraft_hinting::settle_layers(old, next, source, done, upkeep);
    glyphcraft_hinting::settle_masters(old, next, source, done, upkeep);
    super::selections::settle(old, next, source, done);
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
