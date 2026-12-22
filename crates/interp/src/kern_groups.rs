//! The kerning groups a UFO master reads its own pairs with.
//!
//! Rows: `compile.kernGroupReconciliation`.
//!
//! The glyphs' kerning groups are the default source's. Another source's `groups.plist` can put a
//! glyph in another group, or name a group the default does not have.

use std::collections::HashMap;

use glyphcraft_model::{Family, Font, Master};

use crate::instance::{UFO_GROUPS, groups_of};

/// A master's groups: glyph → group name, on the first side of a pair and on the second.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KernGroups {
    pub first: HashMap<String, String>,
    pub second: HashMap<String, String>,
}

/// The groups `master`'s `groups.plist` gave as read, when it has one.
fn kept(font: &Font, master: &Master) -> Option<KernGroups> {
    master.extra.get(Family::Ufo, UFO_GROUPS)?;
    Some(groups_of(font, Some(master)))
}

/// The groups of the UFO master `master` where they are not the glyphs' groups: its file differs
/// from the default source's, and the glyphs still hold the groups the default source gave them.
/// `None` for every other master, which reads the glyphs' groups; an edit of the glyphs' groups
/// thus reaches every master, as when the UFOs are written.
pub fn own_kern_groups(font: &Font, master: &str) -> Option<KernGroups> {
    let default_id = font.extra.get(Family::Designspace, "defaultSource").and_then(|v| v.as_str());
    let default = default_id.and_then(|id| font.masters.iter().find(|m| m.id == id)).or_else(|| font.masters.first())?;
    let master = font.masters.iter().find(|m| m.id == master)?;
    if master.id == default.id {
        return None;
    }
    let own = kept(font, master)?;
    let read = kept(font, default).unwrap_or_default();
    if own == read {
        return None;
    }
    let edited = font
        .glyphs
        .iter()
        .filter(|g| g.layers.iter().any(|l| l.master == default.id && l.is_master_layer()))
        .any(|g| read.first.get(&g.name) != g.kern_groups.right.as_ref() || read.second.get(&g.name) != g.kern_groups.left.as_ref());
    (!edited).then_some(own)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use glyphcraft_model::plist::{Array, Dict, Value};
    use glyphcraft_model::{Glyph, GlyphTable, Layer};

    use super::*;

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
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a)]);
        assert_eq!(own_kern_groups(&f, "bold"), None);
    }
}
