//! Part of `cmd::glyph`: what more than one area uses of it.

use std::collections::HashSet;

use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::corner::{self};
use glyphcraft_model::{Font, Shape};

use super::*;
use crate::params::kind;

/// A component, in a glyph that stays, pointing at a glyph being removed.
pub struct ComponentUse {
    pub glyph: String,
    pub layer: String,
    pub component: String,
}

/// A corner, cap, segment component or brush, in a glyph that stays, of a glyph being removed.
pub struct AttachmentUse {
    pub glyph: String,
    pub layer: String,
    /// `corner`, `cap`, `segment` or `brush`.
    pub kind: &'static str,
    pub name: String,
}

/// What points at glyphs being removed, in the glyphs that stay.
#[derive(Default)]
pub struct References {
    pub components: Vec<ComponentUse>,
    pub attachments: Vec<AttachmentUse>,
    pub keys: Vec<KeyUse>,
}

/// A metrics key, in a glyph that stays, pointing at a glyph being removed.
pub struct KeyUse {
    pub glyph: String,
    /// `None` for the glyph's own keys, else the layer's.
    pub layer: Option<String>,
    pub key: &'static str,
    pub value: String,
}

/// The glyph a metrics key takes its value from: `=H`, `=|H`, `H`, `=O-4` and `=a-cy+10` name
/// `H`, `O` and `a-cy`. A name may contain `-`, so the longest leading run of name characters
/// that is a glyph of `font` wins.
fn key_glyph<'v>(value: &'v str, font: &Font) -> Option<&'v str> {
    let v = value.trim();
    let v = v.strip_prefix('=').unwrap_or(v).trim_start();
    let v = v.strip_prefix('|').unwrap_or(v).trim_start();
    let end = v.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(v.len());
    let mut candidate = v.get(..end)?;
    loop {
        if candidate.is_empty() {
            return None;
        }
        if font.glyph(candidate).is_some() {
            return Some(candidate);
        }
        let cut = candidate.rfind('-')?;
        candidate = candidate.get(..cut)?;
    }
}

/// The components, attachments and metrics keys of the glyphs that stay that point at `doomed`
/// glyphs. A layer, its background included, lists each component's glyph once and each attached
/// glyph once per kind.
pub fn references(font: &Font, doomed: &HashSet<&str>) -> References {
    let References { components: mut uses, mut attachments, mut keys } = References::default();
    let points_at_doomed = |v: &Option<String>| v.as_deref().and_then(|v| key_glyph(v, font)).is_some_and(|t| doomed.contains(t));
    for g in font.glyphs.iter().filter(|g| !doomed.contains(g.name.as_str())) {
        for (key, v) in g.info.metrics_keys.all() {
            if points_at_doomed(v) {
                keys.push(KeyUse { glyph: g.name.clone(), layer: None, key, value: v.clone().unwrap_or_default() });
            }
        }
        for l in &g.layers {
            for (key, v) in l.info.metrics_keys.all() {
                if points_at_doomed(v) {
                    keys.push(KeyUse { glyph: g.name.clone(), layer: Some(l.id.clone()), key, value: v.clone().unwrap_or_default() });
                }
            }
            let background = l.info.background.as_ref().map(|b| b.shapes.as_slice()).unwrap_or_default();
            let mut seen: HashSet<&str> = HashSet::new();
            for shape in l.shapes.iter().chain(background) {
                if let Shape::Component(c) = shape
                    && doomed.contains(c.glyph.as_str())
                    && seen.insert(c.glyph.as_str())
                {
                    uses.push(ComponentUse { glyph: g.name.clone(), layer: l.id.clone(), component: c.glyph.clone() });
                }
            }
            let background = l.info.background.as_ref().map(|b| b.hints.as_slice()).unwrap_or_default();
            let mut seen: HashSet<(&str, &str)> = HashSet::new();
            for (kind, name) in l.info.hints.iter().chain(background).filter_map(used_glyph) {
                if doomed.contains(name) && seen.insert((kind, name)) {
                    attachments.push(AttachmentUse { glyph: g.name.clone(), layer: l.id.clone(), kind, name: name.to_string() });
                }
            }
        }
    }
    References { components: uses, attachments, keys }
}

/// The glyphs that stay and are written anew when `doomed` ones go with `components: "decompose"` and `metricsKeys:
/// "dissolve"`.
pub fn rewritten_without(font: &Font, doomed: &HashSet<&str>) -> HashSet<String> {
    let References { components, attachments, keys } = references(font, doomed);
    let users = components.into_iter().map(|u| u.glyph).chain(attachments.into_iter().map(|u| u.glyph));
    users.chain(keys.into_iter().map(|k| k.glyph)).collect()
}
