//! Helpers that commands of several areas share: hint node references, moving a layer
//! sideways, the kerning parameter readers, path parameter checks, finding an open document,
//! the composites of an imported font and the clock.

pub(crate) use glyphcraft_hinting::shape_refs::{hint_shapes, move_hint_origin, move_hint_shapes as remap_hint};
use glyphcraft_model::guide_follow::{self, BothGuides, Reference};
use glyphcraft_model::{Font, Guide, Hint, Layer, LayerSide, MAX_COORDINATE, Shape, Transform};
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_spacing::metrics_source;

use super::common::in_range;
use crate::params::Params;
use crate::{Result, Session};

// ── Hints ────────────────────────────────────────────────────────────────────────────────────

/// Most shapes one decomposed layer may hold (the compiler's limit on components per glyph).
/// Also the most components decomposing one layer may visit, nested ones included.
pub(crate) const MAX_LAYER_SHAPES: usize = 65_535;

/// The shapes of `shapes` (a layer side) that the node references of `hint` point at. PostScript
/// hints and TrueType instructions count paths only, so their path indices are turned into shape
/// indices; a reference past the paths comes back as `usize::MAX`.
pub(crate) fn hint_shapes_on(hint: &Hint, shapes: &[Shape]) -> Vec<usize> {
    let refs = hint_shapes(hint);
    if glyphcraft_model::corner::is_corner(hint) || glyphcraft_model::attach::is_attachment(hint) || !glyphcraft_hinting::follows_nodes(hint, shapes)
    {
        return refs;
    }
    let slots: Vec<usize> = shapes.iter().enumerate().filter(|(_, sh)| matches!(sh, Shape::Path(_))).map(|(i, _)| i).collect();
    refs.into_iter().map(|p| slots.get(p).copied().unwrap_or(usize::MAX)).collect()
}

/// Keeps the hints of `side` of `layer` (glyph `glyph`) on their nodes after an edit that replaced
/// some shapes of that side by others and kept the rest as they were. `before` is the layer before
/// the edit; `layer` still holds the side's hints as they were. `map` gives the new index of each
/// old shape, `None` for a replaced one. Hints that `glyphcraft_hinting` follows go through
/// [`glyphcraft_hinting::renumber_side`]: on a replaced path a PostScript end becomes a number, and
/// a TrueType instruction or corner component is removed and reported in `report`. Other hints
/// get their shape indices renumbered, and are dropped when their shape was replaced.
pub(crate) fn renumber_hints(
    before: &Layer,
    layer: &mut Layer,
    side: LayerSide,
    glyph: &str,
    map: &impl Fn(usize) -> Option<usize>,
    report: &mut glyphcraft_hinting::RemapReport,
) {
    let was = before.parts(side).shapes;
    let hints = match side {
        LayerSide::Foreground => &before.info.hints,
        LayerSide::Background => match before.info.background.as_ref() {
            Some(b) => &b.hints,
            None => return,
        },
    };
    if hints.is_empty() {
        return;
    }
    let kept: Vec<Hint> =
        hints.iter().filter_map(|h| if glyphcraft_hinting::follows_nodes(h, was) { Some(h.clone()) } else { remap_hint(h, map) }).collect();
    // The new path index of each new shape, then of each old path.
    let mut count = 0usize;
    let new_paths: Vec<Option<usize>> = layer
        .parts(side)
        .shapes
        .iter()
        .map(|sh| {
            matches!(sh, Shape::Path(_)).then(|| {
                count += 1;
                count - 1
            })
        })
        .collect();
    let paths: Vec<Option<usize>> = was
        .iter()
        .enumerate()
        .filter(|(_, sh)| matches!(sh, Shape::Path(_)))
        .map(|(i, _)| map(i).and_then(|j| new_paths.get(j).copied().flatten()))
        .collect();
    let set = |l: &mut Layer, hints: Vec<Hint>| match side {
        LayerSide::Foreground => l.info.hints = hints,
        LayerSide::Background => {
            if let Some(b) = l.info.background.as_mut() {
                b.hints = hints;
            }
        }
    };
    // `renumber_side` reads the hints as both layers hold them.
    let adjusted;
    let before = if kept == *hints {
        before
    } else {
        let mut b = before.clone();
        set(layer, kept.clone());
        set(&mut b, kept);
        adjusted = b;
        &adjusted
    };
    if let Some(out) = glyphcraft_hinting::renumber_side(before, layer, side, glyph, &paths, report) {
        *layer = out;
    }
}

// ── Moving a layer ───────────────────────────────────────────────────────────────────────────

/// Moves everything drawn in a layer sideways by `dx`: outlines, components, images, anchors,
/// guides, annotations, the placed image and the background. Hints stay as they are. Fails when a
/// coordinate would leave the model's range or a shape cannot be moved, and then leaves the
/// layer as it was. `both` says whether guides referenced to both sidebearings move too.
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
    shift_in_place(&mut moved, dx, &kept)?;
    *layer = moved;
    Ok(())
}

fn shift_guides(guides: &mut [Guide], dx: f64, kept: &impl Fn(Reference) -> bool) -> std::result::Result<(), String> {
    for g in guides.iter_mut().filter(|g| !kept(guide_follow::reference(g))) {
        shift_x(&mut g.x, dx)?;
    }
    Ok(())
}

fn shift_in_place(layer: &mut Layer, dx: f64, kept: &impl Fn(Reference) -> bool) -> std::result::Result<(), String> {
    shift_shapes(&mut layer.shapes, dx)?;
    for a in &mut layer.anchors {
        shift_x(&mut a.x, dx)?;
    }
    if layer.info.is_default() {
        return Ok(());
    }
    let info = &mut *layer.info;
    shift_guides(&mut info.guides, dx, kept)?;
    for a in &mut info.annotations {
        shift_x(&mut a.x, dx)?;
    }
    if let Some(img) = &mut info.image {
        shift_transform(&mut img.transform, dx)?;
    }
    if let Some(b) = &mut info.background {
        shift_shapes(&mut b.shapes, dx)?;
        for a in &mut b.anchors {
            shift_x(&mut a.x, dx)?;
        }
        shift_guides(&mut b.guides, dx, kept)?;
        for a in &mut b.annotations {
            shift_x(&mut a.x, dx)?;
        }
        if let Some(img) = &mut b.image {
            shift_transform(&mut img.transform, dx)?;
        }
    }
    Ok(())
}

fn shift_shapes(shapes: &mut [Shape], dx: f64) -> std::result::Result<(), String> {
    for shape in shapes {
        match shape {
            Shape::Path(path) => {
                for n in &mut path.nodes {
                    shift_x(&mut n.x, dx)?;
                }
            }
            Shape::Component(c) => shift_transform(&mut c.transform, dx)?,
            Shape::Image(img) => shift_transform(&mut img.transform, dx)?,
            // Its points are not in the model, so it cannot follow the rest.
            Shape::Raw(_) => return Err("the layer holds a shape of a kind that cannot be moved yet".into()),
        }
    }
    Ok(())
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
        return Err(format!("the change puts a point at x = {v}, beyond ±{MAX_COORDINATE}"));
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

/// The position of the open document that was opened from (or saved to) `path`, comparing the
/// paths as the file system resolves them.
pub(crate) fn find_open(s: &Session, path: &std::path::Path) -> Option<usize> {
    find_open_face(s, path, None)
}

/// The open document that was opened from `path`: from its collection member `face`, when one is
/// named and the document is one of a collection's.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn find_open_face(s: &Session, path: &std::path::Path, face: Option<u32>) -> Option<usize> {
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
/// glyphs that is.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn keep_placement(s: &Session, font: Font) -> (Font, usize) {
    crate::stated_placement::keep(s.settings().get_bool(DISABLE_ALIGNMENT_FOR_IMPORTED) == Some(true), font)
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
