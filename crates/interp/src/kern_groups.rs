//! The kerning groups a UFO master reads its own pairs with.
//!
//! Rows: `compile.kernGroupReconciliation`.
//!
//! The glyphs' kerning groups are those of the document's default source. Another source's `groups.plist` can put a
//! glyph in another group, or name a group the default does not have.

use std::borrow::Cow;
use std::collections::HashMap;

use glyphcraft_model::{Family, Font, Glyph, Master, ufo_kept};

use crate::instance::file_groups;

/// The kept file that every master read from a UFO has.
const METAINFO: &str = "metainfo.plist";

/// A master's groups: glyph → group name, on the first side of a pair and on the second.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KernGroups {
    pub first: HashMap<String, String>,
    pub second: HashMap<String, String>,
}

/// The source whose `groups.plist` gave the glyphs it has their groups. A font without a record of it
/// has the document's default source, else the first master.
fn default_of(font: &Font) -> Option<Cow<'_, Master>> {
    ufo_kept::default_source(font).or_else(|| {
        let id = font.extra.get(Family::Designspace, "defaultSource").and_then(|v| v.as_str());
        id.and_then(|id| font.masters.iter().find(|m| m.id == id)).or_else(|| font.masters.first()).map(Cow::Borrowed)
    })
}

/// The groups of `master`, read from a UFO that has a `groups.plist`: that file's, and for a glyph
/// whose group was edited since, the glyph's, as when the UFOs are written. What a glyph's group was
/// read as, its source says ([`ufo_kept::glyph_source`]); without a record that is the first UFO that has the
/// glyph, the default source's before the others'. `None` without the file.
pub(crate) fn current(font: &Font, master: &Master) -> Option<KernGroups> {
    let mut own = file_groups(master)?;
    let default = default_of(font)?;
    each_read(font, master, &default, |g, read| {
        let now = &g.kern_groups;
        let sides = [(&mut own.first, read.map(|r| &r.first), &now.right), (&mut own.second, read.map(|r| &r.second), &now.left)];
        for (own, read, now) in sides {
            if read.is_some_and(|read| read.get(&g.name) == now.as_ref()) {
                continue;
            }
            match now {
                Some(group) => own.insert(g.name.clone(), group.clone()),
                None => own.remove(&g.name),
            };
        }
    });
    Some(own)
}

/// Calls `each` with every glyph and the groups of the source it has its groups from, which are `None` where that is
/// `master` itself.
fn each_read(font: &Font, master: &Master, default: &Master, mut each: impl FnMut(&Glyph, Option<&KernGroups>)) {
    let recorded = ufo_kept::default_source(font).is_some();
    let has = |g: &Glyph, m: &Master| g.layers.iter().any(|l| l.master == m.id && l.is_master_layer());
    let first = |g: &Glyph| {
        let from_ufo = |m: &&Master| m.extra.get(Family::Ufo, METAINFO).is_some() && m.extra.get(Family::Designspace, "layer").is_none();
        font.masters.iter().filter(from_ufo).find(|m| has(g, m)).map(|m| m.id.as_str())
    };
    let mut read: HashMap<&str, KernGroups> = HashMap::new();
    for g in font.glyphs.iter() {
        let from = if recorded {
            ufo_kept::glyph_source(g, &default.id)
        } else if has(g, default) {
            default.id.as_str()
        } else {
            first(g).unwrap_or(&default.id)
        };
        let of_source = || file_groups(ufo_kept::source(font, from).as_deref().unwrap_or(default)).unwrap_or_default();
        let read = read.entry(from).or_insert_with(of_source);
        each(g, (from != master.id).then_some(&*read));
    }
}

/// The UFO master `master` and the default source, when the master can read other groups than those of the glyphs.
fn with_own_file<'f>(font: &'f Font, master: &str) -> Option<(&'f Master, Cow<'f, Master>)> {
    let default = default_of(font)?;
    let master = font.masters.iter().find(|m| m.id == master)?;
    // The groups of a glyph the default source lacks are another source's.
    let others = || font.glyphs.iter().any(|g| ufo_kept::glyph_source(g, &default.id) != default.id);
    if matches!(&default, Cow::Borrowed(d) if d.id == master.id) || file_groups(master)? == file_groups(&default).unwrap_or_default() && !others() {
        return None;
    }
    Some((master, default))
}

/// The groups of the UFO master `master` ([`current`]) where they are not the glyphs' groups.
/// `None` for every other master, which reads the glyphs' groups.
pub fn own_kern_groups(font: &Font, master: &str) -> Option<KernGroups> {
    let (master, _) = with_own_file(font, master)?;
    let own = current(font, master)?;
    let differs = |g: &Glyph| own.first.get(&g.name) != g.kern_groups.right.as_ref() || own.second.get(&g.name) != g.kern_groups.left.as_ref();
    font.glyphs.iter().any(|g| differs(g)).then_some(own)
}

/// How a UFO master reads the group of a single glyph while the glyphs change theirs.
pub struct GroupReading {
    file: KernGroups,
    /// The groups each glyph was read with, on the first and on the second side of a pair, where another source gave them.
    read: HashMap<String, (Option<String>, Option<String>)>,
}

impl GroupReading {
    /// `None` for a master that reads the glyphs' groups.
    pub fn of(font: &Font, master: &str) -> Option<Self> {
        let (master, default) = with_own_file(font, master)?;
        let file = file_groups(master)?;
        let mut read = HashMap::new();
        each_read(font, master, &default, |g, groups| {
            if let Some(groups) = groups {
                read.insert(g.name.clone(), (groups.first.get(&g.name).cloned(), groups.second.get(&g.name).cloned()));
            }
        });
        Some(GroupReading { file, read })
    }

    /// The group the master has `glyph` in on the first (`first`) or second side of a pair when the glyph itself has `now`:
    /// the one of the master's file while the glyph has what it was read with.
    pub fn group<'s>(&'s self, glyph: &str, first: bool, now: Option<&'s str>) -> Option<&'s str> {
        let read = self.read.get(glyph).map(|(right, left)| if first { right } else { left });
        if read.is_some_and(|read| read.as_deref() == now) {
            let file = if first { &self.file.first } else { &self.file.second };
            return file.get(glyph).map(String::as_str);
        }
        now
    }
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
