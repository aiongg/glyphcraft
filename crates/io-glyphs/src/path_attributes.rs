//! What a path holds that no `.glyphs` version has a key for, kept in its layer's user data: the
//! forced axis of an axis-aligned cap, the nib of a stroke, the mode of a version 3 intersecting mask and a contour
//! name.
//!
//! `com.glyphcraft.pathAttributes` is a list with one dictionary per path of the layer, in shape
//! order, and `com.glyphcraft.backgroundPathAttributes` the same for the background; a path
//! with nothing to keep has an empty dictionary. The keys are `contourName` (every version),
//! `lineCapAxis`, `nibAngle` and `nibTip` (versions 3 and 4) and `maskMode` = `intersect` (version 3, where `mask` 2 reads
//! as subtract). Version 2 has no path attributes, so it keeps only the names.
//!
//! Reading takes a list out of the user data when it has one dictionary per path and every
//! entry is known; otherwise it stays in the user data and a warning names the layer.

use std::borrow::Cow;

use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::{Family, Font, Layer, Path, Shape, UserData, nib};
use glyphcraft_plist::{Array, Dict, Str, Value};

use crate::shape::{CAP_AXIS, MASK_MODE};
use crate::string;

pub(crate) const KEY: &str = "com.glyphcraft.pathAttributes";
pub(crate) const BACKGROUND_KEY: &str = "com.glyphcraft.backgroundPathAttributes";
const NAME: &str = "contourName";
const INTERSECT: &str = "intersect";
/// Most layers one read warns about.
const MAX_WARNINGS: usize = 20;

/// One path's dictionary; empty when it has nothing the version would lose.
fn path_entry(p: &Path, version: u32) -> Dict {
    let a = &p.info.attrs;
    let mut d = Dict::new();
    if let Some(name) = p.extra.get(Family::Native, CONTOUR_NAME).and_then(Value::as_str) {
        d.insert(NAME, string(name));
    }
    if version >= 3
        && let Some(axis) = a.extra.get(Family::Native, CAP_AXIS).and_then(Value::as_str)
    {
        d.insert(CAP_AXIS, string(axis));
    }
    if version >= 3 {
        for (key, value) in nib::entries(&a.extra) {
            d.insert(key, value.clone());
        }
    }
    if version == 3 && a.mask.is_some_and(|m| m != 0) && a.extra.get(Family::Native, MASK_MODE).and_then(Value::as_str) == Some(INTERSECT) {
        d.insert(MASK_MODE, string(INTERSECT));
    }
    d
}

fn paths(shapes: &[Shape]) -> impl Iterator<Item = &Path> {
    shapes.iter().filter_map(|s| match s {
        Shape::Path(p) => Some(p),
        _ => None,
    })
}

/// The list for `shapes`; `None` when no path has anything to keep.
fn list_of(shapes: &[Shape], version: u32) -> Option<Value> {
    let items: Vec<Dict> = paths(shapes).map(|p| path_entry(p, version)).collect();
    items.iter().any(|d| !d.is_empty()).then(|| Value::Array(Array { items: items.into_iter().map(Value::Dict).collect(), ..Default::default() }))
}

fn lists(l: &Layer, version: u32) -> [(&'static str, Option<Value>); 2] {
    [(KEY, list_of(&l.shapes, version)), (BACKGROUND_KEY, l.info.background.as_ref().and_then(|b| list_of(&b.shapes, version)))]
}

/// Puts `value` under `key`, a new key where a sorted dictionary has it.
pub(crate) fn put(u: &mut UserData, key: &str, value: Value) {
    if u.0.get(key).is_some() {
        u.0.insert(key, value);
        return;
    }
    let at = u.0.entries.iter().position(|(k, _)| k.as_str().as_bytes() > key.as_bytes()).unwrap_or(u.0.entries.len());
    u.0.insert_at(at, Str::new(key), value);
}

/// The document as `version` writes it: every layer with such data has it in its user data.
pub(crate) fn with_keys(font: &Font, version: u32) -> Cow<'_, Font> {
    let mut out = Cow::Borrowed(font);
    for (i, g) in font.glyphs.iter().enumerate() {
        if !g.layers.iter().any(|l| lists(l, version).iter().any(|(_, v)| v.is_some())) {
            continue;
        }
        let Some(mut g) = out.to_mut().glyphs.get_mut_at(i) else { continue };
        for l in &mut g.layers {
            for (key, value) in lists(l, version) {
                if let Some(value) = value {
                    put(&mut l.info.user_data, key, value);
                }
            }
        }
    }
    out
}

/// What one path's dictionary says.
#[derive(Default)]
struct Kept<'a> {
    name: Option<&'a str>,
    axis: Option<&'a str>,
    nib: Vec<(&'a str, &'a Value)>,
    intersect: bool,
}

fn read_entry(v: &Value) -> Option<Kept<'_>> {
    let mut kept = Kept::default();
    for (k, v) in &v.as_dict()?.entries {
        match k.as_str() {
            NAME => kept.name = Some(v.as_str()?),
            CAP_AXIS => kept.axis = Some(v.as_str()?),
            key if nib::is_value(key, v) => kept.nib.push((key, v)),
            MASK_MODE if v.as_str() == Some(INTERSECT) => kept.intersect = true,
            _ => return None,
        }
    }
    Some(kept)
}

/// Gives the paths of `shapes` what the list `v` says, all or none; `false` when it does not fit.
fn apply(shapes: &mut [Shape], v: &Value, version: u32) -> bool {
    let Some(items) = v.as_array() else { return false };
    if items.items.len() != paths(shapes).count() {
        return false;
    }
    let Some(read) = items.items.iter().map(read_entry).collect::<Option<Vec<_>>>() else { return false };
    let paths = shapes.iter_mut().filter_map(|s| match s {
        Shape::Path(p) => Some(p),
        _ => None,
    });
    for (p, kept) in paths.zip(read) {
        if let Some(name) = kept.name {
            p.extra.insert(Family::Native, CONTOUR_NAME, string(name));
        }
        if version >= 3
            && let Some(axis) = kept.axis
        {
            p.info.attrs.extra.insert(Family::Native, CAP_AXIS, string(axis));
        }
        if version >= 3 {
            for (key, value) in kept.nib {
                p.info.attrs.extra.insert(Family::Native, key, value.clone());
            }
        }
        // A mode without its mask says nothing: another program removed the mask.
        if kept.intersect && version == 3 && p.info.attrs.mask.is_some_and(|m| m != 0) {
            p.info.attrs.extra.insert(Family::Native, MASK_MODE, string(INTERSECT));
        }
        p.info.tidy();
    }
    true
}

/// Takes the lists out of the layers' user data and gives the paths what they say.
pub(crate) fn take(font: &mut Font, warnings: &mut Vec<String>) {
    let version = font.source.glyphs_version.unwrap_or(3);
    let mut unfit = 0usize;
    for i in 0..font.glyphs.len() {
        let has = |l: &Layer| [KEY, BACKGROUND_KEY].iter().any(|k| l.info.user_data.get(k).is_some());
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(has)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let glyph = g.name.clone();
        for l in &mut g.layers {
            for key in [KEY, BACKGROUND_KEY] {
                let Some(value) = l.info.user_data.get(key).cloned() else { continue };
                let fits = if key == KEY {
                    apply(&mut l.shapes, &value, version)
                } else {
                    l.info.background.as_mut().is_some_and(|b| apply(&mut b.shapes, &value, version))
                };
                if fits {
                    l.info.user_data.0.entries.retain(|(k, _)| k.as_str() != key);
                    continue;
                }
                unfit += 1;
                if unfit <= MAX_WARNINGS {
                    warnings.push(format!("the glyph `{glyph}`: `{key}` of a layer does not fit its paths and was ignored"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
