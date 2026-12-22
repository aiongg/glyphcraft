//! What a command changed in a document, for the event log (`docs/control-protocol.md` § Events): the parts of
//! the font that differ between two states, and the glyphs among them. A host reads it to re-read only what
//! changed instead of the whole document.
//!
//! Fonts share their parts behind [`Arc`]s, so the comparison is mostly pointer checks: a part an edit did not
//! touch is the very same allocation before and after it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph};
use serde_json::{Map, Value, json};

use crate::DocState;

/// Most glyph names one summary lists; the rest are left out and `glyphsTruncated` says so.
pub const MAX_EVENT_GLYPHS: usize = 1_000;

/// The parts of a font that differ between two states, in a fixed order, and the glyphs that differ.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Area names: `glyphs`, `axes`, `metrics`, `stems`, `numbers`, `masters`, `instances`, `info`, `kerning`,
    /// `features`, `groups`, `displayStrings`, `files`, `bitmapStrikes`, `extra`, `names`.
    pub areas: Vec<&'static str>,
    /// Glyphs changed, added or removed, in the new font's order, then the removed ones in the old font's order;
    /// at most [`MAX_EVENT_GLYPHS`].
    pub glyphs: Vec<String>,
    /// More glyphs changed than `glyphs` lists.
    pub glyphs_truncated: bool,
    /// The glyphs both states have are in a different order.
    pub glyph_order: bool,
}

impl Changes {
    /// Nothing differs.
    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }

    /// Whether the area `name` changed.
    pub fn has(&self, name: &str) -> bool {
        self.areas.contains(&name)
    }

    /// `{areas, glyphs, glyphsTruncated?, glyphOrder?}`: the two flags appear only when true.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("areas".into(), json!(self.areas));
        map.insert("glyphs".into(), json!(self.glyphs));
        if self.glyphs_truncated {
            map.insert("glyphsTruncated".into(), json!(true));
        }
        if self.glyph_order {
            map.insert("glyphOrder".into(), json!(true));
        }
        Value::Object(map)
    }
}

/// The same part: the same allocation, or equal contents (an edit that rebuilt a part without changing it).
fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

/// What differs between `old` and `new`.
pub fn between(old: &Font, new: &Font) -> Changes {
    // Every field is named, so a field added to `Font` fails to compile here until it has an area.
    let Font {
        source,
        family_name,
        units_per_em,
        version_major,
        version_minor,
        axes,
        metrics,
        stems,
        numbers,
        masters,
        instances,
        info,
        glyphs: _,
        kerning,
        features,
        groups,
        display_strings,
        note,
        files,
        bitmap_strikes,
        extra,
    } = new;
    let mut out = Changes::default();
    glyph_changes(old.glyphs.as_arcs(), new.glyphs.as_arcs(), &mut out);
    if !out.glyphs.is_empty() || out.glyph_order {
        out.areas.push("glyphs");
    }
    let parts = [
        ("axes", same(&old.axes, axes)),
        ("metrics", same(&old.metrics, metrics)),
        ("stems", same(&old.stems, stems)),
        ("numbers", same(&old.numbers, numbers)),
        ("masters", same(&old.masters, masters)),
        ("instances", same(&old.instances, instances)),
        ("info", same(&old.info, info)),
        ("kerning", same(&old.kerning, kerning)),
        ("features", same(&old.features, features)),
        ("groups", same(&old.groups, groups)),
        ("displayStrings", same(&old.display_strings, display_strings)),
        ("files", same(&old.files, files)),
        ("bitmapStrikes", same(&old.bitmap_strikes, bitmap_strikes)),
        ("extra", same(&old.extra, extra)),
    ];
    out.areas.extend(parts.iter().filter(|(_, same)| !same).map(|(name, _)| *name));
    let names_same = old.source == *source
        && old.family_name == *family_name
        && old.units_per_em == *units_per_em
        && old.version_major == *version_major
        && old.version_minor == *version_minor
        && old.note == *note;
    if !names_same {
        out.areas.push("names");
    }
    out
}

/// The glyphs that differ, and whether the shared ones moved. A glyph is compared by contents only when its
/// pointer differs.
fn glyph_changes(old: &[Arc<Glyph>], new: &[Arc<Glyph>], out: &mut Changes) {
    if std::ptr::eq(old, new) {
        return;
    }
    let named = |name: &str, out: &mut Changes| {
        if out.glyphs.len() < MAX_EVENT_GLYPHS {
            out.glyphs.push(name.to_string());
        } else {
            out.glyphs_truncated = true;
        }
    };
    // The same names in the same places, as after most edits and every step of a drag: compare in place.
    if old.len() == new.len() && old.iter().zip(new).all(|(o, n)| Arc::ptr_eq(o, n) || o.name == n.name) {
        for (o, n) in old.iter().zip(new).filter(|(o, n)| !Arc::ptr_eq(o, n)) {
            if o != n {
                named(&n.name, out);
            }
        }
        return;
    }
    // Most edits keep the names and the order: then nothing needs looking up by name.
    if old.len() == new.len() && old.iter().zip(new).all(|(o, n)| Arc::ptr_eq(o, n) || o.name == n.name) {
        for (o, n) in old.iter().zip(new).filter(|(o, n)| !Arc::ptr_eq(o, n) && o != n) {
            named(&n.name, out);
        }
        return;
    }
    let old_by_name: HashMap<&str, &Arc<Glyph>> = old.iter().map(|g| (g.name.as_str(), g)).collect();
    let new_names: HashSet<&str> = new.iter().map(|g| g.name.as_str()).collect();
    for g in new {
        match old_by_name.get(g.name.as_str()) {
            Some(o) if Arc::ptr_eq(o, g) || **o == *g => {}
            _ => named(&g.name, out),
        }
    }
    for o in old.iter().filter(|o| !new_names.contains(o.name.as_str())) {
        named(&o.name, out);
    }
    // The order of the glyphs both tables hold; additions and removals alone do not reorder.
    let kept_old = old.iter().map(|g| g.name.as_str()).filter(|n| new_names.contains(n));
    let kept_new = new.iter().map(|g| g.name.as_str()).filter(|n| old_by_name.contains_key(n));
    out.glyph_order = !kept_old.eq(kept_new);
}

/// The fields a `command` event carries about what the command changed: `document` (the one it changed, else the
/// active one, `active`), and for a command that succeeded `changes`, or `documents: [{document, changes}]` when
/// it changed several. `before` holds each document's id and font from before the command; documents it opened
/// or closed are left out (the `document` events say so).
pub(crate) fn command_fields(before: &[(u64, Arc<Font>)], docs: &[DocState], active: Option<u64>, ok: bool) -> Map<String, Value> {
    let mut fields = Map::new();
    if !ok {
        fields.insert("document".into(), json!(active));
        return fields;
    }
    let changed: Vec<(u64, Changes)> = before
        .iter()
        .filter_map(|(id, font)| {
            let doc = docs.iter().find(|d| d.id == *id)?;
            if Arc::ptr_eq(&doc.font, font) {
                return None;
            }
            let changes = between(font, &doc.font);
            (!changes.is_empty()).then_some((*id, changes))
        })
        .collect();
    match changed.as_slice() {
        [] => {
            fields.insert("document".into(), json!(active));
            fields.insert("changes".into(), Changes::default().to_json());
        }
        [(id, changes)] => {
            fields.insert("document".into(), json!(id));
            fields.insert("changes".into(), changes.to_json());
        }
        several => {
            fields.insert("document".into(), json!(active));
            let list: Vec<Value> = several.iter().map(|(id, c)| json!({"document": id, "changes": c.to_json()})).collect();
            fields.insert("documents".into(), Value::Array(list));
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_fonts_have_no_changes_and_edits_name_their_areas() {
        let old = Font::new("C");
        assert!(between(&old, &old.clone()).is_empty());

        let mut new = old.clone();
        new.family_name = "D".into();
        Arc::make_mut(&mut new.kerning);
        assert_eq!(between(&old, &new).areas, ["names"], "an untouched copy of a part is the same part");

        let mut edited = old.clone();
        for name in ["B", "A"] {
            edited.glyph_mut(name).unwrap().info.locked = true;
        }
        let c = between(&old, &edited);
        assert_eq!((c.glyphs.as_slice(), c.glyph_order), (["A".to_string(), "B".to_string()].as_slice(), false), "in glyph order");

        let mut moved = old.clone();
        let first = moved.glyphs.remove(".notdef");
        assert!(first.is_some());
        moved.glyphs.push(Glyph::new(".notdef"));
        let c = between(&old, &moved);
        assert_eq!(c.areas, ["glyphs"]);
        assert!(c.glyph_order, "the first glyph went to the end");
        assert_eq!(c.glyphs, [".notdef"], "rebuilt as a new glyph without layers");
    }
}
