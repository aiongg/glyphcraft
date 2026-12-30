//! Glyph sets for the sidebar: every language, country, script and character set, what the font has of them, and adding
//! them to the section Glyph Sets of the sidebar together with the glyphs the font lacks.

use std::collections::HashSet;

use glyphcraft_glyphquery::{self as gq, Env, Expected, OfferedKind};
use glyphcraft_model::{Font, MAX_GLYPHS};
use serde_json::{Value, json};

use super::font_view::{Listing, Sources, checked_entries, expected_glyph, visible_scripts};
use super::new_parts::{Forecast, forecast};
use super::*;
use crate::language_list::folded;
use crate::params::Params;
use crate::settings::Reserved;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "fontView.listGlyphSets",
            "List Glyph Sets for the Sidebar",
            [],
            None,
            "{newFont?: bool (default false)} everything fontView.addGlyphSets can add to the sidebar: the languages by name, the countries by continent, the scripts by name and the character sets by script. `id` is what fontView.addGlyphSets and fontView.setVisibleScripts take (latin/de, countries/TW, latin, latin/latin-core). `group` is the continent of a country and the script of a character set, else empty. `find` holds what a search looks through, one item a line, in small letters without accents: the names, and for a country its other names, its code and the names of its languages; fold the text typed the same way. `listed`: it is in the sidebar already; a language that shows only because its script lists all its languages is not. `needs` and `has` count the characters it needs and those the font has (the glyphs of a character set). A script needs what all its languages need. `newFont`: for a font that is yet to be made, also while none is open: nothing is listed and nothing is there, and `last` names what the last new font was made of (file.newFromGlyphSets) → {last?: [id], entries: [{id, kind: \"language\"|\"country\"|\"script\"|\"set\", name, ownName, group, languages?: [names] (country), languageCount?: number (script), find, listed: bool, needs, has}]}",
            always,
            list
        ),
        cmd!(
            query "fontView.describeGlyphSets",
            "Describe Glyph Sets",
            [],
            None,
            "{entries: [id] (as fontView.listGlyphSets gives them, at most 256), characters?: bool (default true), newFont?: bool (default false)} what these entries need together, each glyph once: the characters in the order of the entries (`character` is empty for a glyph that stands for none), and how many the font has. Of the missing ones, `composed` are built from components when they are added and `empty` come in empty, to be drawn. `parts` counts the further glyphs that are added because others are built of them, such as accents. `room`: how many more glyphs the font can take; the sets fit when `missing` and `parts` together are at most that. characters: false leaves the list out. `newFont`: for a font that is yet to be made, also while none is open; its glyphs all come in empty, and those for the marks, figures and punctuation of the languages come on top (file.newFontGlyphs counts all) → {needs, has, missing, composed, empty, parts, room, characters?: [{character, name, there: bool}]}",
            always,
            describe
        ),
        cmd!(
            "fontView.addGlyphSets",
            "Add Glyph Sets",
            [],
            None,
            "{entries: [id] (as fontView.listGlyphSets gives them, at most 256), missing?: bool (default false)} add languages, countries, scripts and character sets to the sidebar. With `missing`, the glyphs they need and the font lacks are added too, each once, as fontView.generateMissingGlyphs does it; a glyph with the right character under another name counts as there. All of it is one step of Undo, but scripts are listed for every font and stay when it is undone. When the font would get more than 65,535 glyphs, nothing changes → {listed: [ids that were not chosen before], scripts: [ids] (as fontView.setVisibleScripts), added: [names], composed: [names], notComposed: [{glyph, reason}], parts: [names], warnings?: [string]}",
            has_doc,
            add
        ),
    ]
}

/// A font without glyphs, for what a new one lacks.
fn new_font() -> Font {
    let mut font = Font::new("");
    font.glyphs.retain(|_| false);
    font
}

/// Runs `with` on the catalog of the sidebar, for `newFont` on that of a font without glyphs.
fn with_catalog<T>(s: &mut Session, p: &Params, with: impl FnOnce(&gq::Catalog) -> Result<T>) -> Result<T> {
    let sources = Sources::read(s, false)?;
    if p.bool_or("newFont", false)? {
        let (font, data) = (new_font(), s.glyph_data()?);
        return with(&sources.catalog(Env::new(&font, &data, None).map_err(|e| p.bad(e.to_string()))?)?);
    }
    let props = s.effective_props()?;
    let data = s.glyph_data()?;
    let env = Env::new(s.font()?, &data, None).map_err(|e| p.bad(e.to_string()))?.with_props(&props);
    with(&sources.catalog(env)?)
}

/// The ids of `entries`, each once.
fn entries(s: &mut Session, p: &Params) -> Result<Vec<String>> {
    let given = p.strings("entries")?;
    if given.len() > gq::MAX_ENTRIES {
        return Err(p.bad(format!("`entries` names {} entries; at most {} are allowed", given.len(), gq::MAX_ENTRIES)));
    }
    let mut seen = HashSet::new();
    checked_entries(s, p, "entries", given.into_iter().filter(|id| seen.insert(*id)).collect())
}

/// What `ids` need together, and whether the font has it.
fn needed(s: &mut Session, p: &Params, ids: &[String]) -> Result<Vec<(Expected, bool)>> {
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    with_catalog(s, p, |catalog| catalog.needed(&ids).map_err(|e| p.bad(format!("`entries`: {e}"))))
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.listGlyphSets", v)?;
    let languages = s.languages()?;
    let data = s.glyph_data()?;
    let by_id: std::collections::HashMap<&str, &crate::language_list::Entry> = languages.iter().map(|l| (l.id.as_str(), l)).collect();
    let new_font = p.bool_or("newFont", false)?;
    let find = |words: &[&str]| folded(&words.iter().copied().filter(|word| !word.is_empty()).collect::<Vec<_>>().join("\n"));
    // The place of its kind, what it is sorted by within that, and the row.
    let mut rows: Vec<((u8, String), Value)> = with_catalog(s, &p, |catalog| {
        let row = |entry: gq::Offered| {
            let (id, listed, needs, has) = (entry.id(), entry.listed && !new_font, entry.needs, entry.has);
            let mut row = json!({"id": id, "ownName": "", "group": "", "listed": listed, "needs": needs, "has": has});
            let (at, more) = match &entry.kind {
                OfferedKind::Language(language) => {
                    let own = by_id.get(language.id.as_str()).map(|l| l.own_name.as_str()).unwrap_or_default();
                    let find = find(&[&language.name, own, &language.id]);
                    ((0, folded(&language.name)), json!({"kind": "language", "name": language.name, "ownName": own, "find": find}))
                }
                OfferedKind::Country(country) => {
                    let used: Vec<_> = country.languages.iter().filter_map(|id| by_id.get(id.as_str())).collect();
                    let names: Vec<&str> = used.iter().map(|l| l.name.as_str()).collect();
                    let mut words = vec![country.name, country.code];
                    words.extend(country.other_names.iter().chain(&country.own_names));
                    words.extend(used.iter().flat_map(|l| [l.name.as_str(), l.own_name.as_str()]));
                    let own = country.own_names.first().copied().unwrap_or_default();
                    let more = json!({
                        "kind": "country", "name": country.name, "ownName": own, "group": country.continent, "languages": names, "find": find(&words)
                    });
                    ((1, String::new()), more)
                }
                OfferedKind::Script(script, count) => {
                    let name = data.script_display_name(script);
                    let more = json!({"kind": "script", "name": name, "languageCount": count, "find": find(&[&name, script])});
                    ((2, folded(&name)), more)
                }
                OfferedKind::Set(set) => {
                    let group = data.script_display_name(&set.script);
                    ((3, String::new()), json!({"kind": "set", "name": set.name, "group": group, "find": find(&[&set.name, &group])}))
                }
            };
            if let (Some(row), Value::Object(more)) = (row.as_object_mut(), more) {
                row.extend(more);
            }
            (at, row)
        };
        Ok(catalog.offered().into_iter().map(row).collect())
    })?;
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = json!({ "entries": rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>() });
    if new_font && let Some(out) = out.as_object_mut() {
        out.insert("last".into(), json!(last_entries(s, &p)));
    }
    Ok(out)
}

/// What the last new font was made of, without what there is no longer.
fn last_entries(s: &mut Session, p: &Params) -> Vec<String> {
    // A stored choice that cannot be read counts as none.
    let stored = s.settings().reserved::<Value>(Reserved::NewFont).ok().flatten().unwrap_or_default();
    let ids: Vec<&str> = stored.get("entries").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    ids.into_iter().take(gq::MAX_ENTRIES).filter_map(|id| checked_entries(s, p, "last", vec![id]).ok()).flatten().collect()
}

fn describe(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.describeGlyphSets", v)?;
    let ids = entries(s, &p)?;
    let needed = needed(s, &p, &ids)?;
    let drawn = with_catalog(s, &p, |catalog| Ok(needed.iter().filter(|(expected, _)| catalog.has_drawn(expected)).count()))?;
    let data = s.glyph_data()?;
    let missing: Vec<&str> = needed.iter().filter(|(_, there)| !there).map(|(expected, _)| expected.name.as_str()).collect();
    // New from Glyph Sets composes nothing.
    let (Forecast { built, parts }, glyphs) = match p.bool_or("newFont", false)? {
        true => (Forecast { built: Vec::new(), parts: Vec::new() }, 0),
        false => (forecast(s.font()?, &data, &missing), s.font()?.glyphs.len()),
    };
    let mut out = json!({
        "needs": needed.len(),
        "has": drawn,
        "missing": missing.len(),
        "composed": built.len(),
        "empty": missing.len().saturating_sub(built.len()),
        "parts": parts.len(),
        "room": MAX_GLYPHS.saturating_sub(glyphs),
    });
    if p.bool_or("characters", true)?
        && let Some(out) = out.as_object_mut()
    {
        let row = |(expected, there): &(Expected, bool)| {
            let character = expected.code_point.and_then(char::from_u32).map(String::from).unwrap_or_default();
            json!({"character": character, "name": expected.name, "there": there})
        };
        out.insert("characters".into(), needed.iter().map(row).collect());
    }
    Ok(out)
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.addGlyphSets", v)?;
    let ids = entries(s, &p)?;
    if ids.is_empty() {
        return Err(p.bad("`entries` is empty"));
    }
    let mut missing: Vec<Expected> = Vec::new();
    if p.bool_or("missing", false)? {
        missing.extend(needed(s, &p, &ids)?.into_iter().filter(|(_, there)| !there).map(|(expected, _)| expected));
    }
    let data = s.glyph_data()?;
    let font = s.font()?;
    let names: Vec<&str> = missing.iter().map(|expected| expected.name.as_str()).collect();
    let (has, more) = (font.glyphs.len(), names.len().saturating_add(forecast(font, &data, &names).parts.len()));
    if has.saturating_add(more) > MAX_GLYPHS {
        return Err(p.bad(format!("the font has {has} glyphs and {more} would be added; a font holds at most {MAX_GLYPHS}")));
    }
    let mut listing = Listing::read(s)?;
    let listed = listing.show(&p, ids)?;
    let mut out = json!({"added": [], "composed": [], "notComposed": [], "parts": []});
    // Everything that can fail comes before the font changes.
    if !missing.is_empty() || listing.changes_font(s) {
        let mut next = Font::clone(font);
        if !missing.is_empty() {
            let glyphs = missing.iter().map(|expected| expected_glyph(font, &data, expected)).collect();
            out = super::glyph_set::put_new(&mut next, &data, glyphs)?;
        }
        listing.put_in(&p, &mut next)?;
        s.edit("Add Glyph Sets", |font| {
            *font = next;
            Ok(())
        })?;
    }
    listing.store_scripts(s)?;
    if let Some(out) = out.as_object_mut() {
        out.insert("listed".into(), json!(listed));
        out.insert("scripts".into(), json!(visible_scripts(s)?));
    }
    Ok(out)
}
