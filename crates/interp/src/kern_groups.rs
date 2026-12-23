//! The kerning groups a UFO master reads its own pairs with.
//!
//! Rows: `compile.kernGroupReconciliation`.
//!
//! The glyphs' kerning groups are the default source's. Another source's `groups.plist` can put a
//! glyph in another group, or name a group the default does not have.

use std::collections::HashMap;

use glyphcraft_model::{Family, Font, Glyph, Master};

use crate::instance::file_groups;

/// The kept file that every master read from a UFO has.
const METAINFO: &str = "metainfo.plist";

/// A master's groups: glyph → group name, on the first side of a pair and on the second.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KernGroups {
    pub first: HashMap<String, String>,
    pub second: HashMap<String, String>,
}

/// The master whose `groups.plist` gave the glyphs their groups.
fn default_of(font: &Font) -> Option<&Master> {
    let id = font.extra.get(Family::Designspace, "defaultSource").and_then(|v| v.as_str());
    id.and_then(|id| font.masters.iter().find(|m| m.id == id)).or_else(|| font.masters.first())
}

/// The groups of `master`, read from a UFO that has a `groups.plist`: that file's, and for a glyph
/// whose group was edited since, the glyph's, as when the UFOs are written. A glyph's group was
/// read from the first UFO that has the glyph, the default source's before the others'. `None`
/// without the file.
pub(crate) fn current(font: &Font, master: &Master) -> Option<KernGroups> {
    let mut own = file_groups(master)?;
    let default = default_of(font)?;
    let has = |g: &Glyph, m: &Master| g.layers.iter().any(|l| l.master == m.id && l.is_master_layer());
    let mut read: HashMap<&str, KernGroups> = HashMap::new();
    for g in font.glyphs.iter() {
        let from = if has(g, default) {
            default
        } else {
            let from_ufo = |m: &&Master| m.extra.get(Family::Ufo, METAINFO).is_some() && m.extra.get(Family::Designspace, "layer").is_none();
            font.masters.iter().filter(from_ufo).find(|m| has(g, m)).unwrap_or(default)
        };
        let read = read.entry(from.id.as_str()).or_insert_with(|| file_groups(from).unwrap_or_default());
        let sides = [(&mut own.first, &read.first, &g.kern_groups.right), (&mut own.second, &read.second, &g.kern_groups.left)];
        for (own, read, now) in sides {
            if from.id != master.id && read.get(&g.name) == now.as_ref() {
                continue;
            }
            match now {
                Some(group) => own.insert(g.name.clone(), group.clone()),
                None => own.remove(&g.name),
            };
        }
    }
    Some(own)
}

/// The groups of the UFO master `master` ([`current`]) where they are not the glyphs' groups.
/// `None` for every other master, which reads the glyphs' groups.
pub fn own_kern_groups(font: &Font, master: &str) -> Option<KernGroups> {
    let default = default_of(font)?;
    let master = font.masters.iter().find(|m| m.id == master)?;
    if master.id == default.id || file_groups(master)? == file_groups(default).unwrap_or_default() {
        return None;
    }
    let own = current(font, master)?;
    let differs = |g: &Glyph| own.first.get(&g.name) != g.kern_groups.right.as_ref() || own.second.get(&g.name) != g.kern_groups.left.as_ref();
    font.glyphs.iter().any(|g| differs(g)).then_some(own)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use glyphcraft_model::plist::{Array, Dict, Value};
    use glyphcraft_model::{GlyphTable, Layer};

    use super::*;
    use crate::instance::UFO_GROUPS;

    fn master(id: &str, group: Option<&str>) -> Master {
        let mut m = Master { id: id.into(), name: id.into(), ..Master::default() };
        if let Some(group) = group {
            let mut dict = Dict::new();
            let items = vec![Value::String("A".into())];
            dict.insert(format!("public.kern1.{group}"), Value::Array(Array { items, ..Default::default() }));
            m.extra.push(Family::Ufo, UFO_GROUPS, Value::Dict(dict));
        }
        m
    }

    #[test]
    fn a_master_has_its_own_groups_only_while_the_glyphs_hold_the_defaults() {
        let mut f = Font::new("Groups");
        f.masters = Arc::new(vec![master("regular", Some("x")), master("bold", Some("y")), master("same", Some("x")), master("none", None)]);
        let mut a = Glyph::new("A");
        let mut layer = Layer::new("regular", 500.0);
        layer.id = "regular".into();
        a.layers = vec![layer];
        a.kern_groups.right = Some("x".into());
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a.clone())]);
        let own = own_kern_groups(&f, "bold").unwrap();
        assert_eq!(own.first.get("A").map(String::as_str), Some("y"));
        for id in ["regular", "same", "none", "missing"] {
            assert_eq!(own_kern_groups(&f, id), None, "{id}");
        }
        a.kern_groups.right = Some("z".into());
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a.clone())]);
        assert_eq!(own_kern_groups(&f, "bold"), None);
        // Another glyph's group leaves the master's own for `A`.
        a.kern_groups.right = Some("x".into());
        let mut b = Glyph::new("B");
        b.layers = a.layers.clone();
        b.kern_groups.right = Some("z".into());
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a), Arc::new(b)]);
        let own = own_kern_groups(&f, "bold").unwrap();
        let group = |g: &str| own.first.get(g).map(String::as_str);
        assert_eq!((group("A"), group("B")), (Some("y"), Some("z")));
    }
}
