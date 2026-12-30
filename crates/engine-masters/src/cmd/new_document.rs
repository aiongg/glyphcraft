//! A new document from the built-in glyph sets: the headless side of the Start Window's script
//! chooser (`docs/spec/03a-edit-view-drawing.md` § 2).
//!
//! The picks are a list of scripts, each with the ids of its chosen glyph sets (none named: the
//! script's default sets). They are kept in the user settings under
//! [`Reserved::ChooserPicks`], in the same shape, so the chooser can show them again and a call
//! without picks repeats the last one.

use std::collections::HashSet;

use glyphcraft_engine_base::cmd::font_view::keep_languages;
use glyphcraft_glyphquery as gq;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::glyphdata::countries::country;
use glyphcraft_model::glyphdata::sets::{self, GlyphSet, Language};
use glyphcraft_model::{Font, Glyph, GlyphTable, MAX_GLYPHS, insert_by_sort_key};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::language_list::Entry;
use crate::params::Params;
use crate::ready_letters::{self, Letter};
use crate::settings::Reserved;

/// Most scripts one call may pick.
const MAX_SCRIPTS: usize = 256;
/// Most glyph sets one script may name.
const MAX_SETS_PER_SCRIPT: usize = 1024;
/// Most languages one call may pick.
const MAX_LANGUAGES: usize = 1024;
/// Most skipped glyphs listed in the result.
const MAX_LISTED: usize = 100;

/// One script of the chooser and the glyph sets picked under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pick {
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyph_sets: Option<Vec<String>>,
}

/// All that was chosen for a new font.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Choice {
    #[serde(default)]
    scripts: Vec<Pick>,
    /// Each as `script/id`.
    #[serde(default)]
    languages: Vec<String>,
    /// All of it as entries of the sidebar ([`entry_choice`]), which fontView.listGlyphSets gives as `last`.
    #[serde(default)]
    entries: Vec<String>,
}

/// The sets and languages that entries of the sidebar's section Glyph Sets stand for.
#[derive(Default)]
struct EntryChoice {
    sets: Vec<&'static GlyphSet>,
    languages: Vec<Language>,
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.newFromGlyphSets",
            "New from Glyph Sets…",
            ["File"],
            None,
            "{scripts?: [{script, glyphSets?: [ids]}], languages?: [ids], entries?: [ids], text?: string, familyName?: string} a new untitled font with one Regular master, its .notdef, and an empty glyph for every glyph of the chosen glyph sets, for the letters, marks, figures and punctuation of the languages (settings.listLanguages names them) and for every item of text, which takes names, characters, uniXXXX and ranges as glyph.addGlyphs does; each glyph once, named and encoded through the glyph data and placed in the default sort order. Scripts are glyph data script ids (latin, cyrillic, greek, arabic); glyph set ids look like latin-core, language ids like latin/de, script and id. A script without glyphSets takes its default sets. `entries` chooses languages, countries, scripts and character sets by the ids of fontView.listGlyphSets (latin/de, countries/TW, greek, latin/latin-core), at most 256; a script there stands for all its languages. A call without scripts, languages, entries and text repeats the last picks, which are kept in the user settings, leaving out scripts and sets that no longer exist. An unknown script or set is refused with the valid ids → {title, glyphs, sets: [ids], skipped: [{glyph, reason}]}",
            always,
            new_from_glyph_sets
        ),
        cmd!(
            query "file.newFontGlyphs",
            "Count New Font Glyphs",
            [],
            None,
            "{scripts?: [{script, glyphSets?: [ids]}], languages?: [ids], entries?: [ids], text?: string} how many glyphs file.newFromGlyphSets makes of the same choice, .notdef included; 0 for no choice → {glyphs}",
            always,
            new_font_glyphs
        ),
        cmd!(
            query "glyphData.glyphSets",
            "List Glyph Sets",
            [],
            None,
            "{script?: string} the built-in glyph sets file.newFromGlyphSets takes, by script in the built-in order: each script's id, its readable name, and its sets with their id, name, whether a script picked without naming sets takes it (default) and their number of glyphs. With script, only that script; an unknown one is refused with the valid ids. picks, whatever script names, is what the chooser opens with: the last picks that still exist, each with its sets, else Latin with its default sets → {scripts: [{script, name, sets: [{id, name, default, glyphs}]}], picks: [{script, glyphSets: [ids]}]}",
            always,
            glyph_sets
        ),
    ]
}

/// The Start Window's chooser lists what this returns.
fn glyph_sets(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphData.glyphSets", v)?;
    let builtin = sets::builtin().map_err(|e| EngineError::Internal(e.to_string()))?;
    let scripts = builtin.glyph_set_scripts();
    let wanted = p.opt_str("script")?;
    if let Some(w) = wanted
        && !scripts.contains(&w)
    {
        return Err(p.bad(format!("`script`: no glyph sets for `{}`; scripts with glyph sets: {}", clip(w), scripts.join(", "))));
    }
    let picks = opening_picks(s, builtin);
    let data = s.glyph_data_without_document()?;
    let out: Vec<Value> = scripts
        .into_iter()
        .filter(|script| wanted.is_none_or(|w| w == *script))
        .map(|script| {
            let sets: Vec<Value> = builtin
                .glyph_sets
                .iter()
                .filter(|g| g.script == script)
                .map(|g| json!({ "id": g.id, "name": g.name, "default": g.default, "glyphs": g.glyphs.len() }))
                .collect();
            json!({ "script": script, "name": data.script_display_name(script), "sets": sets })
        })
        .collect();
    // A stored choice that cannot be read counts as none.
    let last =
        s.settings().reserved::<Choice>(Reserved::NewFont).ok().flatten().map(|last| Choice { scripts: known_picks(builtin, last.scripts), ..last });
    Ok(json!({ "scripts": out, "picks": picks, "last": last }))
}

/// The script the chooser starts with when nothing was picked before.
const FIRST_SCRIPT: &str = "latin";

/// The sets a script takes when none are named: its default sets, else its first.
fn default_sets<'d>(of_script: &[&'d GlyphSet]) -> Vec<&'d GlyphSet> {
    let defaults: Vec<&GlyphSet> = of_script.iter().copied().filter(|g| g.default).collect();
    if defaults.is_empty() { of_script.iter().copied().take(1).collect() } else { defaults }
}

/// Stored picks without the scripts and sets the built-in data no longer has; a script whose named
/// sets are all gone goes too.
fn known_picks(data: &sets::Sets, picks: Vec<Pick>) -> Vec<Pick> {
    picks
        .into_iter()
        .filter_map(|mut pick| {
            if !data.glyph_sets.iter().any(|g| g.script == pick.script) {
                return None;
            }
            if let Some(ids) = &mut pick.glyph_sets {
                let named = !ids.is_empty();
                ids.retain(|id| data.glyph_sets.iter().any(|g| g.script == pick.script && &g.id == id));
                if named && ids.is_empty() {
                    return None;
                }
            }
            Some(pick)
        })
        .collect()
}

/// What the chooser opens with, every pick naming its sets, in the built-in order.
fn opening_picks(s: &Session, data: &sets::Sets) -> Vec<Pick> {
    // Stored picks that cannot be read count as none.
    let stored: Vec<Pick> =
        s.settings().reserved::<Value>(Reserved::ChooserPicks).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut picks = known_picks(data, stored);
    if picks.is_empty() {
        picks.push(Pick { script: FIRST_SCRIPT.into(), glyph_sets: None });
    }
    data.glyph_set_scripts()
        .into_iter()
        .filter_map(|script| {
            // A script may be picked more than once: each pick adds its sets.
            let of_picks: Vec<&Pick> = picks.iter().filter(|p| p.script == script).collect();
            if of_picks.is_empty() {
                return None;
            }
            let of_script: Vec<&GlyphSet> = data.glyph_sets.iter().filter(|g| g.script == script).collect();
            let defaults: Vec<&GlyphSet> = if of_picks.iter().any(|p| p.glyph_sets.is_none()) { default_sets(&of_script) } else { Vec::new() };
            let named = |id: &String| of_picks.iter().any(|p| p.glyph_sets.as_ref().is_some_and(|ids| ids.contains(id)));
            let chosen = of_script.iter().filter(|g| named(&g.id) || defaults.iter().any(|d| d.id == g.id));
            Some(Pick { script: script.to_string(), glyph_sets: Some(chosen.map(|g| g.id.clone()).collect()) })
        })
        .collect()
}

/// At most 64 characters of untrusted text, for a message.
fn clip(s: &str) -> String {
    let mut out: String = s.chars().take(64).collect();
    if out.len() < s.len() {
        out.push('…');
    }
    out
}

fn parse_picks(p: &Params, v: &Value) -> Result<Vec<Pick>> {
    if v.as_array().is_some_and(|a| a.len() > MAX_SCRIPTS) {
        return Err(p.bad(format!("`scripts`: at most {MAX_SCRIPTS} scripts can be picked")));
    }
    let picks: Vec<Pick> =
        serde_json::from_value(v.clone()).map_err(|e| p.bad(format!("`scripts` is a list of {{script, glyphSets?: [ids]}}: {e}")))?;
    if let Some(pick) = picks.iter().find(|pick| pick.glyph_sets.as_ref().is_some_and(|g| g.len() > MAX_SETS_PER_SCRIPT)) {
        return Err(p.bad(format!("`glyphSets` of `{}`: at most {MAX_SETS_PER_SCRIPT} sets", clip(&pick.script))));
    }
    Ok(picks)
}

/// The glyph sets the picks name, each once, in pick order.
fn chosen<'d>(p: &Params, data: &'d sets::Sets, picks: &[Pick]) -> Result<Vec<&'d GlyphSet>> {
    let mut out: Vec<&GlyphSet> = Vec::new();
    for pick in picks {
        let of_script: Vec<&GlyphSet> = data.glyph_sets.iter().filter(|g| g.script == pick.script).collect();
        if of_script.is_empty() {
            return Err(p.bad(format!(
                "`scripts`: there are no glyph sets for `{}`; the scripts with glyph sets are {}",
                clip(&pick.script),
                data.glyph_set_scripts().join(", ")
            )));
        }
        let wanted: Vec<&GlyphSet> = match &pick.glyph_sets {
            Some(ids) => ids
                .iter()
                .map(|id| {
                    of_script.iter().copied().find(|g| &g.id == id).ok_or_else(|| {
                        let valid: Vec<&str> = of_script.iter().map(|g| g.id.as_str()).collect();
                        p.bad(format!("`glyphSets`: `{}` is not a glyph set of {}; its sets are {}", clip(id), pick.script, valid.join(", ")))
                    })
                })
                .collect::<Result<_>>()?,
            None => default_sets(&of_script),
        };
        for g in wanted {
            if !out.iter().any(|o| o.id == g.id) {
                out.push(g);
            }
        }
    }
    if out.is_empty() {
        return Err(p.bad("`scripts`: no glyph set is picked"));
    }
    Ok(out)
}

/// The languages `keys` name (`latin/de`), each once.
fn chosen_languages(s: &Session, p: &Params, keys: &[&str]) -> Result<Vec<Language>> {
    if keys.len() > MAX_LANGUAGES {
        return Err(p.bad(format!("`languages`: at most {MAX_LANGUAGES} languages can be picked")));
    }
    let known = s.languages()?;
    let mut out: Vec<Language> = Vec::new();
    for key in keys {
        let of = |l: &Entry| key.split_once('/').is_some_and(|(script, id)| l.script == script && l.id == id);
        let language = known.iter().find(|l| of(l)).ok_or_else(|| {
            p.bad(format!("`languages`: there is no language `{}`; write script/id, such as latin/de (settings.listLanguages names them)", clip(key)))
        })?;
        if !out.iter().any(|o| (&o.script, &o.id) == (&language.script, &language.id)) {
            out.push(language.language.clone());
        }
    }
    Ok(out)
}

/// What the parameter `entries` chooses.
fn entry_choice(s: &Session, p: &Params, data: &'static sets::Sets) -> Result<EntryChoice> {
    let ids = p.opt_strings("entries")?.unwrap_or_default();
    if ids.len() > gq::MAX_ENTRIES {
        return Err(p.bad(format!("`entries` names {} entries; at most {} are allowed", ids.len(), gq::MAX_ENTRIES)));
    }
    let known = s.languages()?;
    let mut out = EntryChoice::default();
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    for id in ids {
        let unknown = || p.bad(format!("`entries`: there is no `{}`; fontView.listGlyphSets names what there is", clip(id)));
        let found: Vec<&Entry> = match id.split_once('/') {
            None => known.iter().filter(|l| l.script == id).collect(),
            Some((gq::COUNTRIES, code)) => {
                let ids = &country(code).ok_or_else(unknown)?.languages;
                ids.iter().filter_map(|id| known.iter().find(|l| &l.id == id)).collect()
            }
            Some((script, own)) => match known.iter().find(|l| l.script == script && l.id == own) {
                Some(language) => vec![language],
                None => {
                    let set = data.glyph_set(own).filter(|set| set.script == script).ok_or_else(unknown)?;
                    if !out.sets.iter().any(|own| own.id == set.id) {
                        out.sets.push(set);
                    }
                    continue;
                }
            },
        };
        if found.is_empty() {
            return Err(unknown());
        }
        out.languages.extend(found.into_iter().filter(|l| seen.insert((&l.script, &l.id))).map(|l| l.language.clone()));
    }
    Ok(out)
}

/// The letters of all that was chosen; one that two of them need stands there twice.
fn wanted_letters(p: &Params, data: &GlyphData, sets: &[&GlyphSet], languages: &[Language], text: Option<&str>) -> Result<Vec<Letter>> {
    let mut wanted: Vec<Letter> = sets.iter().flat_map(|set| ready_letters::of_set(data, set)).collect();
    wanted.extend(languages.iter().flat_map(|l| ready_letters::of_language(data, l)));
    if let Some(text) = text {
        wanted.extend(ready_letters::of_text(data, text).map_err(|e| p.bad(format!("`text`: {e}")))?);
    }
    Ok(wanted)
}

fn new_font_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.newFontGlyphs", v)?;
    let builtin = sets::builtin().map_err(|e| EngineError::Internal(e.to_string()))?;
    let picks = p.get("scripts").map(|v| parse_picks(&p, v)).transpose()?.unwrap_or_default();
    let mut chosen = if picks.is_empty() { Vec::new() } else { chosen(&p, builtin, &picks)? };
    let mut languages = chosen_languages(s, &p, &p.opt_strings("languages")?.unwrap_or_default())?;
    let by_entry = entry_choice(s, &p, builtin)?;
    chosen.extend(by_entry.sets);
    languages.extend(by_entry.languages);
    let data = s.glyph_data_without_document()?;
    let letters = ready_letters::once(wanted_letters(&p, &data, &chosen, &languages, p.opt_str("text")?)?);
    let drawn = letters.iter().filter(|letter| letter.name != ".notdef").count();
    Ok(json!({ "glyphs": if drawn == 0 { 0 } else { drawn.saturating_add(1) } }))
}

fn new_from_glyph_sets(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.newFromGlyphSets", v)?;
    let family = p.opt_str("familyName")?.unwrap_or("Untitled");
    if family.trim().is_empty() {
        return Err(p.bad("`familyName` must not be empty"));
    }
    let builtin = sets::builtin().map_err(|e| EngineError::Internal(e.to_string()))?;
    let keys = p.opt_strings("languages")?.unwrap_or_default();
    let mut languages = chosen_languages(s, &p, &keys)?;
    let by_entry = entry_choice(s, &p, builtin)?;
    let text = p.opt_str("text")?.filter(|t| !t.trim().is_empty());
    let more = !languages.is_empty() || !by_entry.sets.is_empty() || !by_entry.languages.is_empty() || text.is_some();
    let picks = match p.get("scripts") {
        Some(v) => parse_picks(&p, v)?,
        None if more => Vec::new(),
        None => match s.settings().reserved::<Value>(Reserved::ChooserPicks)? {
            Some(stored) => known_picks(builtin, parse_picks(&p, &stored)?),
            None => return Err(p.bad("`scripts` is required: no glyph sets were picked before")),
        },
    };
    let mut chosen = if more && picks.is_empty() { Vec::new() } else { chosen(&p, builtin, &picks)? };
    // Kept for the next time as it was chosen: a country as the country, not as its languages.
    let named: Vec<String> = languages.iter().map(|l| format!("{}/{}", l.script, l.id)).collect();
    let mut entries: Vec<String> = p.opt_strings("entries")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    entries.extend(named.iter().cloned().chain(chosen.iter().map(|set| format!("{}/{}", set.script, set.id))));
    let mut seen = HashSet::new();
    entries.retain(|id| seen.insert(id.clone()));
    let sets: HashSet<&str> = chosen.iter().map(|set| set.id.as_str()).collect();
    let more_sets: Vec<&GlyphSet> = by_entry.sets.into_iter().filter(|set| !sets.contains(set.id.as_str())).collect();
    chosen.extend(more_sets);
    languages.extend(by_entry.languages);
    // A new document reads the built-in data and the user's files: it has no source folder yet.
    let data = s.glyph_data_without_document()?;

    let mut font = Font::new(family);
    let scripts = picks.iter().map(|pick| pick.script.as_str()).chain(languages.iter().map(|l| l.script.as_str()));
    super::metric_defs::script_defaults(&mut font, scripts);
    // New's starting glyph set gives way to the sets', but its drawn .notdef stays, first, and the space keeps its width.
    let notdef = font.glyph(".notdef").cloned();
    let space = font.glyph("space").map(|g| g.layers.clone());
    font.glyphs.retain(|_| false);
    let mut names: HashSet<String> = notdef.iter().map(|g| g.name.clone()).collect();
    let mut codes: HashSet<u32> = HashSet::new();
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut skip = |glyph: &str, reason: String| {
        if skipped.len() < MAX_LISTED {
            skipped.push(json!({"glyph": glyph, "reason": reason}));
        }
    };
    for Letter { name, code } in wanted_letters(&p, &data, &chosen, &languages, text)? {
        if names.contains(&name) {
            continue;
        }
        if let Some(cp) = code.filter(|cp| codes.contains(cp)) {
            skip(&name, format!("U+{cp:04X} already belongs to another glyph"));
            continue;
        }
        let mut g = Glyph::new(name.as_str());
        g.unicodes = code.into_iter().collect();
        g.layers = match &space {
            Some(space) if code == Some(0x20) => space.clone(),
            _ => super::widths::new_glyph_layers(&font, Some(&data), &name, &g.unicodes),
        };
        if let Err(e) = font.check_glyph(&g) {
            skip(&name, e.to_string());
            continue;
        }
        if glyphs.len() >= MAX_GLYPHS {
            return Err(p.bad(format!("what was chosen holds more than {MAX_GLYPHS} glyphs")));
        }
        codes.extend(g.unicodes.iter().copied());
        names.insert(name);
        glyphs.push(g);
    }
    insert_by_sort_key(&mut font, &data, glyphs)?;
    if let Some(notdef) = notdef {
        let mut all = vec![notdef];
        all.extend(font.glyphs.as_arcs().iter().cloned());
        font.glyphs = GlyphTable::from_glyphs(all);
    }
    super::file::both_spaces(&mut font)?;
    let count = font.glyphs.len();
    super::font_fields::created_now(s, &mut font);
    // The font keeps what was chosen by name, as fontView.addGlyphSets has it; a script alone is no entry of the font.
    let known = s.languages()?;
    let listed = |id: &str| {
        id.split_once('/').is_some_and(|(script, own)| {
            script == gq::COUNTRIES || known.iter().any(|l| l.script == script && l.id == own) || gq::character_set(script, own).is_some()
        })
    };
    let mut kept: Vec<String> = p.opt_strings("entries")?.unwrap_or_default().into_iter().map(str::to_string).chain(named.iter().cloned()).collect();
    let mut once = HashSet::new();
    kept.retain(|id| listed(id) && once.insert(id.clone()));
    kept.truncate(gq::MAX_VISIBLE_SCRIPTS);
    keep_languages(&mut font, &kept).map_err(|e| p.bad(e))?;
    s.add_document(font, None)?;
    if !picks.is_empty() {
        s.settings_mut().set_reserved(Reserved::ChooserPicks, &picks)?;
    }
    s.settings_mut().set_reserved(Reserved::NewFont, &Choice { scripts: picks, languages: named, entries })?;
    let title = s.doc()?.title.clone();
    let ids: Vec<&str> = chosen.iter().map(|g| g.id.as_str()).collect();
    Ok(json!({ "title": title, "glyphs": count, "sets": ids, "skipped": skipped }))
}
