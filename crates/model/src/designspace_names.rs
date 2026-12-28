//! The glyph names in what a font keeps of the designspace it was read from.
//!
//! The reader keeps the document as read ([`Family::Designspace`] entry [`DOCUMENT`] of the font's [`crate::Extra`]), and the
//! writer patches it. Three places of it name glyphs that the model holds nowhere else:
//!
//! - the substitutions of its `<rules>`, which exports read from the document. Rules that became alternate layers are written
//!   from those layers, so the names in the document count for nothing then;
//! - the `<glyph>` elements of a source (a muted glyph) and of an instance (its glyphs, and the glyph each of their masters
//!   names);
//! - `public.glyphOrder`, `public.skipExportGlyphs` and the maps by glyph name in its `<lib>` and those of its instances, which
//!   are the user data of the font and of the instances.
//!
//! A renamed glyph is renamed there too. A rule, a source or an instance that had the new name before a glyph did keeps it, and
//! means the renamed glyph from then on.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_plist::xml::{self, Element};
use glyphcraft_plist::{Str, Value};

use crate::rename::{free_names, named_before, shown_name};
use crate::ufo_kept::{names_in_lib, rename_in_lib};
use crate::{Extra, Family, Font, GlyphReference, UserData};

/// The key of the kept document.
const DOCUMENT: &str = "document";
/// The key of the mark that rules of the document became alternate layers.
const RAISED: &str = "rules";

/// The rules of the kept document that the reader made alternate layers, by its `rules` mark: `true` for all of them,
/// else the bracket glyphs it turned back into layers. Those rules are written and exported from the layers, and every
/// other rule from the document.
pub struct RaisedRules<'a> {
    all: bool,
    glyphs: HashSet<&'a str>,
}

impl<'a> RaisedRules<'a> {
    pub fn of(extra: &'a Extra) -> Self {
        let mark = extra.get(Family::Designspace, RAISED);
        let glyphs = mark.and_then(Value::as_array).into_iter().flat_map(|a| &a.items).filter_map(Value::as_str).collect();
        RaisedRules { all: mark.and_then(Value::as_bool) == Some(true), glyphs }
    }

    /// Whether the `<rule>` is one of them: it substitutes bracket glyphs that became layers, and no other.
    pub fn holds(&self, rule: &Element) -> bool {
        let mut subs = rule.elements().filter(|e| e.name() == "sub").peekable();
        self.all || subs.peek().is_some() && subs.all(|s| s.attr("with").is_some_and(|w| self.glyphs.contains(w)))
    }
}

/// Renames glyphs (old name → new name, all at once) in the kept document and in the lists of its libs, and adds the places to
/// `out`, each once per name. A document that names no old glyph keeps its text, as one that does not parse does.
pub(crate) fn rename_glyphs(font: &mut Font, map: &HashMap<&str, &str>, out: &mut Vec<GlyphReference>) {
    rename_document(font, map, false, out);
    rename_libs(font, map, out);
}

/// Renames glyphs (old name → new name, all at once) in the kept document alone, for an export. A substitution whose two
/// glyphs trade names with each other keeps its text: from the first of its names to the second it leads to the drawing that
/// a static instance, which swaps the two drawings before the names, has under the first.
pub fn rename_in_designspace(font: &mut Font, map: &HashMap<&str, &str>) {
    rename_document(font, map, true, &mut Vec::new());
}

/// With `keep_traded`, the substitutions between two glyphs that trade names stay as they are.
fn rename_document(font: &mut Font, map: &HashMap<&str, &str>, keep_traded: bool, out: &mut Vec<GlyphReference>) {
    let Some(text) = font.extra.get(Family::Designspace, DOCUMENT).and_then(Value::as_str) else { return };
    // Most documents name no glyph, and are not parsed.
    if !text.contains("<sub") && !text.contains("<glyph") {
        return;
    }
    let Ok(mut doc) = xml::parse(text) else { return };
    let raised = RaisedRules::of(&font.extra);
    let free = free_names(map);
    let mut found = Vec::new();
    let mut changed = false;
    for list in doc.root.elements_mut() {
        let item = match list.name() {
            "rules" => "rule",
            "sources" => "source",
            "instances" => "instance",
            _ => continue,
        };
        for (i, el) in list.elements_mut().filter(|e| e.name() == item).enumerate() {
            let place = match el.attr("name").or_else(|| el.attr("stylename")).filter(|name| !name.is_empty()) {
                Some(name) => format!("designspace {item} `{}`", shown_name(name)),
                None => format!("designspace {item} {}", i.saturating_add(1)),
            };
            let mut names = Names { map, free: &free, place, seen: HashSet::new(), found: &mut found, changed: false };
            match item {
                "rule" if raised.holds(el) => {}
                "rule" => named(el, "sub").filter(|sub| !(keep_traded && trades(sub, map))).for_each(|sub| names.rename(sub, &["name", "with"])),
                "source" => named(el, "glyph").for_each(|glyph| names.rename(glyph, &["name"])),
                _ => {
                    for glyph in named(el, "glyphs").flat_map(|glyphs| named(glyphs, "glyph")) {
                        names.rename(glyph, &["name"]);
                        named(glyph, "masters").flat_map(|masters| named(masters, "master")).for_each(|m| names.rename(m, &["glyphname"]));
                    }
                }
            }
            changed |= names.changed;
        }
    }
    out.append(&mut found);
    if !changed {
        return;
    }
    Arc::make_mut(&mut font.extra).insert(Family::Designspace, DOCUMENT, Value::String(Str::new(doc.write())));
}

/// The child elements of `parent` called `name`.
fn named<'e>(parent: &'e mut Element, name: &'static str) -> impl Iterator<Item = &'e mut Element> {
    parent.elements_mut().filter(move |e| e.name() == name)
}

/// Whether the two glyphs of the substitution `sub` get each other's names.
fn trades(sub: &Element, map: &HashMap<&str, &str>) -> bool {
    let (Some(name), Some(with)) = (sub.attr("name"), sub.attr("with")) else { return false };
    map.get(name).copied() == Some(with) && map.get(with).copied() == Some(name)
}

/// The renames of one element of the document, and the names found in it.
struct Names<'a, 'o> {
    map: &'a HashMap<&'a str, &'a str>,
    /// The new names no glyph had, each with its old one.
    free: &'a HashMap<&'a str, &'a str>,
    place: String,
    seen: HashSet<&'a str>,
    found: &'o mut Vec<GlyphReference>,
    changed: bool,
}

impl Names<'_, '_> {
    /// Renames the glyphs that `attributes` of `el` name.
    fn rename(&mut self, el: &mut Element, attributes: &[&str]) {
        for attribute in attributes {
            let Some(name) = el.attr(attribute) else { continue };
            if let Some((old, new)) = self.map.get_key_value(name) {
                el.set_attr(*attribute, *new);
                self.changed = true;
                if self.seen.insert(*old) {
                    self.found.push(GlyphReference { name: old.to_string(), place: self.place.clone() });
                }
            } else if let Some((new, old)) = self.free.get_key_value(name)
                && self.seen.insert(*new)
            {
                self.found.push(GlyphReference { name: old.to_string(), place: named_before(&self.place, new) });
            }
        }
    }
}

fn rename_libs(font: &mut Font, map: &HashMap<&str, &str>, out: &mut Vec<GlyphReference>) {
    // New names a list had without a glyph: the renamed glyph is none of those.
    let taken: HashSet<&str> = map.values().copied().filter(|new| !map.contains_key(*new)).collect();
    let concerned = |data: &UserData| names_in_lib(&data.0).iter().any(|(_, name)| map.contains_key(*name) || taken.contains(*name));
    let mut rename = |data: &mut UserData, whose: &str| {
        {
            let mut seen = HashSet::new();
            for (key, name) in names_in_lib(&data.0) {
                if map.contains_key(name) && seen.insert((key, name)) {
                    out.push(GlyphReference { name: name.to_string(), place: format!("`{key}` of {whose}") });
                }
            }
        }
        rename_in_lib(&mut data.0, map, &taken);
    };
    if concerned(&font.info.user_data) {
        rename(&mut Arc::make_mut(&mut font.info).user_data, "the font");
    }
    if font.instances.iter().any(|i| concerned(&i.user_data)) {
        for i in Arc::make_mut(&mut font.instances).iter_mut().filter(|i| concerned(&i.user_data)) {
            let whose = format!("instance `{}`", shown_name(&i.name));
            rename(&mut i.user_data, &whose);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_plist::Array;

    use super::*;

    /// A document in which the glyphs `a` and `b` have these names; `quote` stands around the attribute of `a.alt`.
    fn text(a: &str, b: &str, quote: char) -> String {
        format!(
            r#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="5.0">
  <!-- a stays here -->
  <rules processing="last">
    <rule name="heavy">
      <conditionset><condition name="a" minimum="600"/></conditionset>
      <sub name="{a}" with={quote}a.alt{quote}/>
      <sub name="{b}" with="gone"/>
      <sub name="{a}" with="{b}"/>
    </rule>
    <rule>
      <sub name="{b}" with="{a}"/>
    </rule>
  </rules>
  <sources>
    <source filename="a.ufo" name="a"><glyph name="{a}" mute="1"/></source>
  </sources>
  <instances>
    <instance stylename="Bold">
      <glyphs><glyph name="{b}"><masters><master glyphname="{a}" source="a"/></masters></glyph></glyphs>
    </instance>
  </instances>
</designspace>
"#
        )
    }

    fn font(text: &str) -> Font {
        let mut f = Font::new("T");
        for n in ["a", "a.alt", "b"] {
            if f.glyph(n).is_none() {
                f.add_glyph(n, Vec::new(), 500.0).unwrap();
            }
        }
        Arc::make_mut(&mut f.extra).insert(Family::Designspace, DOCUMENT, Value::String(Str::new(text)));
        f
    }

    fn document(f: &Font) -> &str {
        f.extra.get(Family::Designspace, DOCUMENT).and_then(Value::as_str).unwrap()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    /// Every place that names a glyph follows, two names can change places, and a name that a rule had without a glyph is
    /// the renamed glyph's; the axis, the source and the file called `a` stay, and so does the rest of the text.
    #[test]
    fn a_document_follows_renames_and_swaps() {
        let read = text("a", "b", '\'');
        let mut f = font(&read);
        let r = crate::rename_glyphs(&mut f, &pairs(&[("a", "b"), ("b", "a")])).unwrap();
        assert_eq!(document(&f), text("b", "a", '"'));
        let mut places: Vec<(&str, &str)> = r.updated.iter().map(|u| (u.place.as_str(), u.name.as_str())).collect();
        places.sort_unstable();
        assert_eq!(
            places,
            [
                ("designspace instance `Bold`", "a"),
                ("designspace instance `Bold`", "b"),
                ("designspace rule 2", "a"),
                ("designspace rule 2", "b"),
                ("designspace rule `heavy`", "a"),
                ("designspace rule `heavy`", "b"),
                ("designspace source `a`", "a"),
            ]
        );
        let mut f = font(&read);
        crate::rename_glyphs(&mut f, &pairs(&[("a.alt", "gone")])).unwrap();
        assert_eq!(document(&f), read.replace("with='a.alt'", "with=\"gone\""));
    }

    /// A rule that had the new name without a glyph works from then on: the report says so, whether or not the document names
    /// the old one.
    #[test]
    fn a_name_the_document_had_without_a_glyph_is_reported() {
        let read = text("a", "b", '"');
        let waiting = GlyphReference { name: "a.alt".into(), place: "designspace rule `heavy`, which already named `gone`".into() };
        let mut f = font(&read);
        let r = crate::rename_glyphs(&mut f, &pairs(&[("a.alt", "gone")])).unwrap();
        assert_eq!(r.updated, [GlyphReference { name: "a.alt".into(), place: "designspace rule `heavy`".into() }, waiting.clone()]);

        let read = read.replace("a.alt", "b");
        let mut f = font(&read);
        let r = crate::rename_glyphs(&mut f, &pairs(&[("a.alt", "gone")])).unwrap();
        assert_eq!((document(&f), r.updated), (read.as_str(), vec![waiting]));
    }

    /// The name of a rule can be of any length, and its place is told for each glyph it names.
    #[test]
    fn a_place_shows_the_start_of_a_long_name() {
        let subs: String = (0..50).map(|i| format!("<sub name=\"g{i}\" with=\"g{i}.alt\"/>")).collect();
        let name = "é".repeat(100_000);
        let mut f = font(&format!("<designspace><rules><rule name=\"{name}\">{subs}</rule></rules></designspace>"));
        let mut renames = Vec::new();
        for i in 0..50 {
            f.add_glyph(&format!("g{i}"), Vec::new(), 500.0).unwrap();
            renames.push((format!("g{i}"), format!("h{i}")));
        }
        let r = crate::rename_glyphs(&mut f, &renames).unwrap();
        assert_eq!(r.updated.len(), 50);
        let place = format!("designspace rule `{}`", "é".repeat(127));
        assert!(r.updated.iter().all(|u| u.place == place), "{}", r.updated[0].place.len());
    }

    /// Rules that became alternate layers, a document that names no renamed glyph and one that does not parse keep their text.
    #[test]
    fn a_document_without_the_name_keeps_its_text() {
        for text in ["<designspace><rules><rule><sub name=\"a\"", "<designspace ><rules><rule><sub name='b' with='c' /></rule></rules></designspace>"]
        {
            let mut f = font(text);
            let r = crate::rename_glyphs(&mut f, &pairs(&[("a", "a.new")])).unwrap();
            assert_eq!((document(&f), r.updated.len()), (text, 0));
        }
        let rules = "<designspace><rules><rule name=\"BRACKET.a\"><sub name=\"a\" with=\"a.alt\"/></rule></rules></designspace>";
        let mut f = font(rules);
        Arc::make_mut(&mut f.extra).insert(Family::Designspace, RAISED, Value::Bool(true));
        let r = crate::rename_glyphs(&mut f, &pairs(&[("a", "a.new")])).unwrap();
        assert_eq!((document(&f), r.updated.len()), (rules, 0));
    }

    /// The lists in the libs follow; a name one had without a glyph is not the renamed glyph's.
    #[test]
    fn the_lists_of_the_libs_follow() {
        let mut f = font("<designspace/>");
        let list = |names: &[&str]| Value::Array(Array { items: names.iter().map(|n| Value::String(Str::new(*n))).collect(), ..Default::default() });
        let data = &mut Arc::make_mut(&mut f.info).user_data.0;
        data.insert("public.skipExportGlyphs", list(&["a", "ghost", "b"]));
        data.insert("com.example.list", list(&["a"]));
        let r = crate::rename_glyphs(&mut f, &pairs(&[("a", "a.new"), ("a.alt", "ghost")])).unwrap();
        assert_eq!(f.info.user_data.get("public.skipExportGlyphs"), Some(&list(&["a.new", "b"])));
        assert_eq!(f.info.user_data.get("com.example.list"), Some(&list(&["a"])));
        assert_eq!(r.updated, [GlyphReference { name: "a".into(), place: "`public.skipExportGlyphs` of the font".into() }]);
    }
}
