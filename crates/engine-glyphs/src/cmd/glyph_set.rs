//! The glyph set: Add Glyphs, Duplicate Glyph, Add to Font from the glyph database, and whole
//! glyphs on the clipboard (Copy, Paste and Paste Special in Font View, and in Edit View for a glyph with nothing selected
//! in it).
//!
//! New glyphs take their code points from the glyph data and their place from the default sort
//! order, among the glyphs already there; the others keep their order (`glyphOrder.default`).

pub use glyphcraft_engine_base::cmd::glyph_set::*;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::recipe::{self, Recipe};
use glyphcraft_components::{compose, first_places};
use glyphcraft_features::auto;
use glyphcraft_fontinfo::ScaleError;
use glyphcraft_geom::variation::MAX_AXES;
use glyphcraft_geom::{Rect, Shape as _};
use glyphcraft_hinting::hints_on;
use glyphcraft_interp::places::Places;
use glyphcraft_io_svg::clipboard::{Fragment, FragmentHinting, check};
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::glyphdata::{Category, GlyphData, items, validate};
use glyphcraft_model::guide_follow::follow_width;
use glyphcraft_model::{
    Axis, Component, FileStore, Font, Glyph, GlyphTable, Layer, LayerAttrs, LayerSide, MAX_COMPONENT_DEPTH, MAX_GLYPHS, MAX_NAME_LEN,
    MAX_OUTLINE_ELEMENTS, Master, ScanPage, Shape, glyph_order, insert_by_sort_key, place_by_sort_key,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::clipboard_masters::{CopiedFrom, Most};
use super::common::{locked_entry, skip_locked};
use super::glyph_alternate::{Letter, write_feature, written};
use super::kerning_group_edits::{Along, keep_all_own_values};
use super::merged_layers::{set_aside, set_aside_crowded};
use super::new_parts::{add_missing_parts, ready_marks};
use super::paste_scale::{self, PasteScale};
use super::shared::shift_layer;
use super::widths::new_layer_width;
use super::*;
use crate::EngineError;
use crate::base_groups::{blank, join};
use crate::other_font::masters_in_common;
use crate::params::{Params, TargetKind, kind};

/// The `format` value of copied glyphs on the clipboard.
pub(crate) const GLYPHS_FORMAT: &str = "glyphcraft-glyphs";
/// The version of the copied-glyphs text this build writes, and the newest it reads.
const GLYPHS_VERSION: u32 = 1;
/// Largest copied-glyphs text, in bytes.
const MAX_CLIP_BYTES: usize = 64 << 20;
/// Most masters copied-glyphs text may describe.
const MAX_CLIP_MASTERS: usize = 4096;
/// The longest name of a master that a message repeats from copied-glyphs text, in bytes.
const MAX_SAID_NAME: usize = 200;
/// Most entries in one `parts` list.
const MAX_PARTS: usize = 16;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.addGlyphs",
            "Add Glyphs…",
            ["Glyph"],
            Some("Cmd+Shift+G"),
            "{text: string, onExisting?: \"ask\" | \"replace\" | \"keep\" | \"cancel\" (default keep), keepNames?: bool (default false), joins?: bool (default false), ligatures?: bool (default false)} adds a glyph for every item of the text, items separated by spaces, tabs or line breaks: a glyph name (a legacy or production name becomes the nice name, unless the font uses custom naming or `keepNames` is true: then a name, uniXXXX among them, stays as typed and still gets its code point), a single character, uniXXXX or uXXXXX, or a range first:last of two such items (code points Unicode does not assign are left out; at most 65,536 code points per range), or a letter typed with its combining marks, one glyph: the character the two make where there is one, else a composite named after its parts (`a_verticallineabovecomb`), or a recipe: component=glyph, base+mark=glyph or base+base=glyph builds the glyph after `=` from the components named before it, marks aligned to their base by anchors (at most 4,096 bytes and 64 components; the components may be glyphs the same text adds, and a mark the font lacks is added). A component is a glyph name, a typed character or a code point (`030D`, `uni030D`). Without a name (`a+acutecomb`, `=a+030D`, `f+b`) the glyph gets that of the character its parts make, else their names joined with underscores. A word with letters beyond ASCII is read as its letters. New glyphs get the code points the glyph data gives their names and their place in the default sort order; a new glyph the glyph data describes as a composite is built from its components, and one drawn like a letter of another script (Cyrillic А, Greek Α) from that letter. What the font lacks for an accented letter, such as the accent or the dotless i, is added too and named in `parts`; another glyph with a component the font lacks, or an accented letter with one the glyph data does not know, stays empty and is listed in `notComposed`. A new combining mark gets its default anchors in every master, as glyph.setAnchors gives them, and the width 0 where most marks of the font have it. Names already in the font: keep leaves them; replace makes each a fresh empty glyph in its place, in the kerning groups it was in or in none (a recipe's glyph is rebuilt from the recipe) and skips locked glyphs; ask and cancel change nothing when there are any. Invalid names and recipes that cannot be built are listed in `skipped`. A glyph built from components for the first time joins the kerning groups of its parts, but not on a side where an accent reaches past its letter, and also gets bitmaps referring to its parts' in every strike that has them all, as glyph.createComposite gives them. With `joins`, the features init, medi, med2, fina, fin2 and fin3 lead to the added joined forms of the font's letters (`beh-ar.init`), in the same undo step: a feature the font lacks or generates is generated, one written by hand gets a rule where it does not change the letter yet; a feature that refuses is named in `warnings`. With `ligatures`, the same holds for the added glyphs whose names join letters of the font (`t_t.liga`), in the feature the name says, and for an added slashed zero (`zero.zero`, `zero.slash`), in the feature zero; `offByDefault` names those of the ligatures that programs show only when somebody turns their feature on. Text at most 512 KB, 65,535 items → {added: [names], replaced: [names], existing: [names], skipped: [{item, glyph? (a locked one), reason}], composed: [names built from components], notComposed: [{glyph, reason}], parts: [names added for them], offByDefault?: [names] (with ligatures), warnings?: [string]}",
            has_doc,
            add_glyphs
        ),
        cmd!(
            "glyph.duplicateGlyph",
            "Duplicate Glyph",
            ["Glyph"],
            Some("Cmd+D"),
            "{glyphs: [names], suffix?: string} copies each glyph, with everything but its code points, right after the original in the glyph order. A copy is named with the first free counter suffix (A.001, A.002…); with `suffix` it is named A.<suffix>, or A.<suffix>.001 and on when that is taken → {glyphs: [copies], copies: [{glyph, copy}]}",
            has_doc,
            duplicate_glyph
        )
        .targets(&[TargetKind::Glyphs])
        .when("fontView"),
        cmd!(
            "glyphInfo.addToFont",
            "Add to Font",
            [],
            None,
            "{names: [names]} adds a glyph for each glyph-data name that the font does not have yet, with the code point the glyph data gives it, at its place in the default sort order; composites are built, the parts the font lacks added and marks given their anchors as glyph.addGlyphs does. Names already in the font are listed in `existing` and left as they are → {added: [names], existing: [names], composed: [names], notComposed: [{glyph, reason}], parts: [names], warnings?: [string]}",
            has_doc,
            add_to_font
        ),
        cmd!(
            "edit.pasteSpecial",
            "Paste Special",
            ["Edit"],
            Some("Cmd+Alt+V"),
            "{json | text: string (the copied glyphs edit.copy returns for `glyphs`), mode: \"sameName\" | \"selected\" | \"asComponents\", parts?: [\"all\" | \"activeLayer\" | \"kerningGroups\" | \"metricsKeys\" | \"lsb\" | \"rsb\" | \"width\" | \"background\" | \"properties\"] (default all), targets?: [names], master?: id (default the first master), allMasters?: bool, background?: bool (default true), scale?: bool (default true)} pastes copied glyphs over existing ones. Glyphs copied in a font of other units per em are scaled to this font's as edit.paste scales them, side bearings and widths included; `scale: false` pastes the numbers as they are. A locked glyph, and one whose pasted components would refer back to it, is left out and listed in `skipped`; a locked target still takes its place in the pairing of selected. sameName overwrites the glyph of the same name and adds copied glyphs the font lacks; selected overwrites `targets`, taken in glyph order and paired with the copied glyphs in copy order, keeping the targets' names (extra copied glyphs are dropped; a single copied glyph goes over every target); in either, an intermediate layer that would stand where another source of the glyph does, the target's own too, becomes a backup layer, with a warning; asComponents adds each copied glyph as a component to every target on `master`, or on every master with allMasters (at most 500,000 components in one call); a master the target has no layer for is listed in `skipped`, and a target without a layer for any of them is not in `glyphs`. Parts: all is the whole glyph but its name and code points; activeLayer the layer shown when copying, into the target's `master` layer; kerningGroups and metricsKeys those values; lsb, rsb and width the numbers per master (rsb wins over width); background the background of each master, where the copied glyph has one; properties the category, subcategory, script, case, direction, OpenType class, tags, color label, note and whether the glyph is exported. With background false the copied backgrounds are left out: sameName and selected keep the target's background on every layer they replace, and added glyphs have none. Masters are matched by id, then name, then position → {mode, glyphs: [changed targets], added: [names], baseGlyphs: [names] (those the font lacked, added with the glyphs drawn with them), skipped: [{glyph, reason}], scaled?: {from, to} (units per em), warnings?: [string] (masters without a partner, shapes kept at their old size, layers that became backup layers)}",
            has_doc,
            paste_special
        ),
    ]
}

/// `base.001`, `base.002`…: the first that is neither in `font` nor in `taken`. `counters` holds the
/// last number given for each base, where the next call goes on: names are only ever added to
/// `taken`, so many glyphs of one name need no search from the start each.
fn free_name(font: &Font, taken: &HashSet<String>, counters: &mut HashMap<String, usize>, base: &str) -> String {
    let last = counters.entry(base.to_string()).or_default();
    // Each candidate either is free or is one of the font's or taken's names, so this many
    // candidates always include a free one.
    let tries = last.saturating_add(font.glyphs.len()).saturating_add(taken.len()).saturating_add(1);
    let free = |n: &usize| {
        let name = format!("{base}.{n:03}");
        font.glyph(&name).is_none() && !taken.contains(&name)
    };
    *last = (last.saturating_add(1)..=tries).find(free).unwrap_or(tries);
    format!("{base}.{last:03}")
}

/// The font's Use Custom Naming setting: names are kept as typed.
fn custom_naming(font: &Font) -> bool {
    font.info.settings.disables_nice_names == Some(true)
}

// ── Add Glyphs ──────────────────────────────────────────────────────────────────────────────────

fn add_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.addGlyphs", v)?;
    let text = p.str("text")?;
    let on_existing = p.opt_str("onExisting")?.unwrap_or("keep");
    if !matches!(on_existing, "ask" | "replace" | "keep" | "cancel") {
        return Err(p.bad(format!("`onExisting` must be \"ask\", \"replace\", \"keep\" or \"cancel\", got \"{on_existing}\"")));
    }
    let list = items::parse(text).map_err(|e| p.bad(e.to_string()))?;
    if list.is_empty() {
        return Err(p.bad("`text` holds no items: give glyph names, characters, uniXXXX names, ranges or recipes, separated by spaces"));
    }
    let (recipe_items, plain): (Vec<items::Item>, Vec<items::Item>) =
        list.into_iter().partition(|i| matches!(i, items::Item::Recipe(t) if t.split_once('=').is_some_and(|(parts, _)| !parts.is_empty())));
    let data = s.glyph_data()?;
    let font = s.font()?;
    let custom = custom_naming(font);
    let keep = p.bool_or("keepNames", false)?;
    // Only names can be kept: a character and a range name none.
    let (named, plain): (Vec<items::Item>, Vec<items::Item>) =
        plain.into_iter().partition(|i| keep && matches!(i, items::Item::Name(_) | items::Item::CodePointName(..)));
    let mut resolved = items::resolve(&data, &plain, custom).map_err(|e| p.bad(e.to_string()))?;
    let kept = items::resolve(&data, &named, true).map_err(|e| p.bad(e.to_string()))?;
    let there: HashSet<String> = resolved.glyphs.iter().map(|w| w.name.clone()).collect();
    resolved.glyphs.extend(kept.glyphs.into_iter().filter(|w| !there.contains(&w.name)));
    resolved.skipped.extend(kept.skipped);
    let mut skipped: Vec<Value> = resolved.skipped.iter().map(|k| json!({"item": k.item, "reason": k.reason})).collect();
    // Each recipe target once; a name a recipe builds is not also added empty.
    let mut recipes: Vec<(String, Recipe)> = Vec::new();
    let mut targets: HashSet<String> = HashSet::new();
    for item in &recipe_items {
        let text = item.text();
        let read = items::sum(&data, &text).and_then(|sum| {
            let target = sum.target.unwrap_or_default();
            recipe::parse_recipe(&format!("{}={target}", sum.parts.join("+"))).map_err(|e| e.to_string())
        });
        match read {
            Ok(r) if targets.contains(&r.target) => {
                skipped.push(json!({"item": text, "reason": format!("an earlier recipe already builds `{}`", r.target)}));
            }
            Ok(r) => {
                targets.insert(r.target.clone());
                recipes.push((text, r));
            }
            Err(reason) => skipped.push(json!({"item": text, "reason": reason})),
        }
    }
    let wanted: Vec<items::Wanted> = resolved.glyphs.into_iter().filter(|w| !targets.contains(&w.name)).collect();
    let (existing, new): (Vec<items::Wanted>, Vec<items::Wanted>) = wanted.into_iter().partition(|w| font.glyph(&w.name).is_some());
    let mut existing_names: Vec<String> = existing.iter().map(|w| w.name.clone()).collect();
    existing_names.extend(recipes.iter().filter(|(_, r)| font.glyph(&r.target).is_some()).map(|(_, r)| r.target.clone()));
    if !existing_names.is_empty() && matches!(on_existing, "ask" | "cancel") {
        return Ok(
            json!({"added": [], "replaced": [], "existing": existing_names, "skipped": skipped, "composed": [], "notComposed": [], "parts": []}),
        );
    }
    let replace = on_existing == "replace";
    let mut replace_plain = if replace { existing } else { Vec::new() };
    // Recipes whose target the font has run only with replace; the others are listed as existing.
    recipes.retain(|(_, r)| replace || font.glyph(&r.target).is_none());
    // A locked glyph is not replaced.
    let mut replaceable = |item: &str, name: &str| {
        let locked = font.glyph(name).is_some_and(|g| g.info.locked);
        if locked {
            skipped.push(json!({"item": item, "glyph": name, "reason": super::common::LOCKED}));
        }
        !locked
    };
    replace_plain.retain(|w| replaceable(&w.name, &w.name));
    recipes.retain(|(text, r)| replaceable(text, &r.target));

    let mut next = Font::clone(font);
    for w in &replace_plain {
        let mut slot = next.glyph_mut(&w.name)?;
        let kern_groups = std::mem::take(&mut slot.kern_groups);
        *slot = Glyph { kern_groups, ..fresh_glyph(font, &data, &w.name, &w.code_points) };
    }
    // New recipe targets go in with the new glyphs, empty, so the table is rebuilt once and a
    // later recipe can use an earlier one's glyph; those that cannot be built are taken out.
    let used: HashSet<u32> = if custom { HashSet::new() } else { font.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect() };
    let mut new_glyphs: Vec<Glyph> = new.iter().map(|w| fresh_glyph(font, &data, &w.name, &w.code_points)).collect();
    for (_, r) in recipes.iter().filter(|(_, r)| font.glyph(&r.target).is_none()) {
        let code_points: Vec<u32> = if custom {
            Vec::new()
        } else {
            data.lookup(&r.target, &[]).unicode.map(|u| u.value).filter(|cp| !used.contains(cp)).into_iter().collect()
        };
        new_glyphs.push(fresh_glyph(font, &data, &r.target, &code_points));
    }
    let marks = missing_marks(font, &data, &new, &recipes);
    new_glyphs.extend(marks.iter().map(|(name, code)| {
        let code: Vec<u32> = Some(*code).filter(|code| !used.contains(code)).into_iter().collect();
        fresh_glyph(font, &data, name, &code)
    }));
    let marks: Vec<String> = marks.into_iter().map(|(name, _)| name).collect();
    insert_by_sort_key(&mut next, &data, new_glyphs)?;
    ready_marks(&mut next, &data, &marks)?;

    let mut composed = Vec::new();
    let (mut added_by_recipe, mut replaced_by_recipe, mut failed) = (Vec::new(), Vec::new(), HashSet::new());
    // Glyphs a recipe part may name: the font's own, the new ones, and earlier recipes' targets.
    let mut ready: HashSet<String> = new.iter().map(|w| w.name.clone()).chain(marks.iter().cloned()).collect();
    for (text, r) in &recipes {
        let original = font.glyph(&r.target);
        match build_recipe(&mut next, font, &data, r, &ready) {
            Ok(()) => {
                ready.insert(r.target.clone());
                composed.push(r.target.clone());
                if original.is_some() { replaced_by_recipe.push(r.target.clone()) } else { added_by_recipe.push(r.target.clone()) }
            }
            Err(reason) => {
                skipped.push(json!({"item": text, "reason": reason}));
                match original {
                    Some(g) => {
                        let mut slot = next.glyph_mut(&r.target)?;
                        *slot = Glyph::clone(g);
                    }
                    None => {
                        failed.insert(r.target.clone());
                    }
                }
            }
        }
    }
    if !failed.is_empty() {
        let kept: Vec<Arc<Glyph>> = next.glyphs.as_arcs().iter().filter(|g| !failed.contains(&g.name)).cloned().collect();
        next.glyphs = GlyphTable::from_glyphs(kept);
    }
    // A glyph whose name the data does not know is of the kind of its base only once it is built.
    place_by_sort_key(&mut next, &data, &added_by_recipe);
    let mut added: Vec<String> = new.iter().map(|w| w.name.clone()).collect();
    let emptied = replace_plain.iter().map(|w| w.name.clone());
    ready_marks(&mut next, &data, &added.iter().cloned().chain(emptied).collect::<Vec<_>>())?;
    let Built { composed: auto, not_composed, parts: others } = auto_compose(&mut next, &data, &added)?;
    let parts: Vec<String> = marks.into_iter().chain(others).collect();
    composed.extend(auto);
    added.extend(added_by_recipe);
    let mut replaced: Vec<String> = replace_plain.iter().map(|w| w.name.clone()).collect();
    replaced.extend(replaced_by_recipe);
    let first_built: Vec<String> = composed.iter().filter(|name| font.glyph(name).is_none_or(|g| blank(g))).cloned().collect();
    join(&mut next, &data, &first_built)?;
    let mut warnings = super::bitmap_region::reference_composites(&mut next, &composed);
    let joins = p.bool_or("joins", false)?;
    let ligatures = p.bool_or("ligatures", false)?;
    let (hidden, refused) = s.one_step("Add Glyphs", |s| {
        s.edit("Add Glyphs", |f| {
            *f = next;
            Ok(())
        })?;
        let mut refused = if joins { super::joined_forms::lead_to(s, &added) } else { Vec::new() };
        let mut hidden = Vec::new();
        if ligatures {
            let (off, more) = super::ligature::lead_to(s, &p, &added)?;
            hidden = off;
            refused.extend(more);
            refused.extend(lead_to_slashed_zeros(s, &added));
        }
        Ok((hidden, refused))
    })?;
    warnings.extend(refused);
    let mut out = json!({
        "added": added,
        "replaced": replaced,
        "existing": existing_names,
        "skipped": skipped,
        "composed": composed,
        "notComposed": not_composed,
        "parts": parts,
    });
    if let (true, Some(out)) = (ligatures, out.as_object_mut()) {
        out.insert("offByDefault".into(), json!(hidden));
    }
    warn(&mut out, warnings);
    Ok(out)
}

/// Has the feature zero lead to those of the glyphs `added` that are slashed zeros, as `glyph.makeAlternate` does for
/// an alternate. Returns why the feature took none: the glyphs are there all the same.
fn lead_to_slashed_zeros(s: &mut Session, added: &[String]) -> Option<String> {
    let refused = |why: String| Some(format!("Slashed Zero not updated: {why}"));
    let font = match s.font() {
        Ok(font) => font,
        Err(e) => return refused(e.to_string()),
    };
    let pair = |form: &String| {
        let base = auto::slashed_zero_of(form)?;
        font.glyph(base).is_some_and(|g| g.export).then(|| (base.to_string(), form.clone()))
    };
    let pairs: Vec<(String, String)> = added.iter().filter_map(pair).collect();
    if pairs.is_empty() {
        return None;
    }
    let mut entries = font.features.features.iter().filter(|e| e.name == "zero").peekable();
    if entries.peek().is_some() && entries.all(|e| e.disabled) {
        return refused("it is turned off in Features".into());
    }
    let before = Arc::clone(&font.features);
    let why = lead_zero(s, pairs).err()?;
    // A refusal half way leaves the features as they were.
    let restored = s.edit("Add Glyphs", |font| {
        font.features = before;
        Ok(())
    });
    refused(restored.err().unwrap_or(why).to_string())
}

/// Writes the rules of the feature zero for `pairs` of a zero and its slashed form.
fn lead_zero(s: &mut Session, mut pairs: Vec<(String, String)>) -> Result<()> {
    let now = written(s, "zero")?;
    // What the feature does with a zero already stays as it is, and a zero takes one form.
    let mut taken = now.changes;
    pairs.retain(|(base, _)| taken.insert(base.clone()));
    if pairs.is_empty() {
        return Ok(());
    }
    let letters: Vec<Letter> = pairs.iter().map(|(base, _)| Letter { from: base.clone(), base: base.clone() }).collect();
    let forms: Vec<String> = pairs.into_iter().map(|(_, form)| form).collect();
    write_feature(s, "zero", now.in_prefix, &letters, &forms).map(|_| ())
}

/// Adds `warnings` to a result when there are any.
pub(super) fn warn(out: &mut Value, warnings: Vec<String>) {
    if !warnings.is_empty()
        && let Some(o) = out.as_object_mut()
    {
        o.insert("warnings".into(), json!(warnings));
    }
}

/// The combining marks that `recipes` need and `font` lacks, each once with its code point. A recipe that another part keeps
/// from being built needs none.
fn missing_marks(font: &Font, data: &GlyphData, new: &[items::Wanted], recipes: &[(String, Recipe)]) -> Vec<(String, u32)> {
    let mut ready: HashSet<&str> = new.iter().map(|w| w.name.as_str()).collect();
    let mut out: Vec<(String, u32)> = Vec::new();
    for (_, r) in recipes {
        let missing = r.parts.iter().filter(|part| !ready.contains(part.as_str()) && compose::written_part_in(font, data, part, &r.target).is_none());
        let as_mark = |part: &String| {
            let info = data.record(part).map(|_| data.lookup(part, &[]))?;
            let is_mark = info.category.is_some_and(|c| c.value == Category::Mark);
            info.unicode.filter(|_| is_mark).map(|code| (part.clone(), code.value))
        };
        if let Some(marks) = missing.map(as_mark).collect::<Option<Vec<_>>>() {
            for mark in marks {
                if !out.contains(&mark) {
                    out.push(mark);
                }
            }
            ready.insert(&r.target);
        }
    }
    out
}

/// Fills the recipe's target in `next` with the recipe's parts as components, aligned
/// (`addGlyphs.recipe`). The target is already in `next`: a new, empty glyph, or the glyph of
/// `font` it replaces, which becomes a fresh glyph with the same code points and kerning groups. Every part must be
/// a glyph of `font`, by the name written or by what it stands for ([`compose::written_part_in`]), or
/// one of `ready`. On failure the reason is returned, and a replaced glyph
/// may be left fresh in `next` (the caller puts the original back).
fn build_recipe(next: &mut Font, font: &Font, data: &GlyphData, r: &Recipe, ready: &HashSet<String>) -> std::result::Result<(), String> {
    let mut missing: Vec<&str> = Vec::new();
    let mut parts: Vec<String> = Vec::with_capacity(r.parts.len());
    for part in &r.parts {
        let found = if ready.contains(part) { Some(part.clone()) } else { compose::written_part_in(font, data, part, &r.target) };
        match found {
            Some(name) => parts.push(name),
            None if !missing.contains(&part.as_str()) => missing.push(part),
            None => {}
        }
    }
    if !missing.is_empty() {
        return Err(format!("`{}` needs glyphs the font does not have: {}", r.target, missing.join(", ")));
    }
    if let Some(original) = font.glyph(&r.target) {
        let mut slot = next.glyph_mut(&r.target).map_err(|e| e.to_string())?;
        *slot = Glyph { kern_groups: original.kern_groups.clone(), ..fresh_glyph(font, data, &r.target, &original.unicodes) };
    }
    first_places::ready_parts(next, data, &r.target, &parts).map_err(|e| e.to_string())?;
    let glyph = compose::composite_glyph(next, data, &r.target, &parts).map_err(|e| e.to_string())?;
    let mut slot = next.glyph_mut(&r.target).map_err(|e| e.to_string())?;
    *slot = glyph;
    Ok(())
}

/// What [`auto_compose`] made.
pub(super) struct Built {
    composed: Vec<String>,
    /// The glyphs left empty that the glyph data decomposes, each with the reason.
    not_composed: Vec<Value>,
    /// The glyphs added because others are built of them.
    parts: Vec<String>,
}

/// Fills each of the new, empty glyphs `names` in `font` with the components the glyph data
/// names for it (`components.autoComposeOnAddGlyph`), or with the drawn letter of the same shape in another script. Parts of
/// accented letters that the font lacks are added; another glyph that lacks one stays empty.
pub(super) fn auto_compose(font: &mut Font, data: &GlyphData, names: &[String]) -> Result<Built> {
    let parts = add_missing_parts(font, data, names)?;
    let (mut composed, mut not_composed) = (Vec::new(), Vec::new());
    for name in parts.iter().chain(names) {
        let known =
            compose::components_for(font, data, name).map(|parts| parts.or_else(|| compose::twin_of(font, data, name).map(|twin| vec![twin])));
        let built = match known {
            Ok(None) => continue,
            Ok(Some(parts)) => first_places::ready_parts(font, data, name, &parts).and_then(|_| compose::composite_glyph(font, data, name, &parts)),
            Err(e) => Err(e),
        };
        let result = built.map_err(|e| e.to_string()).and_then(|g| {
            let mut slot = font.glyph_mut(name).map_err(|e| e.to_string())?;
            *slot = g;
            Ok(())
        });
        match result {
            Ok(()) => composed.push(name.clone()),
            Err(reason) => not_composed.push(json!({"glyph": name, "reason": reason})),
        }
    }
    Ok(Built { composed, not_composed, parts })
}

// ── Duplicate Glyph ─────────────────────────────────────────────────────────────────────────────

fn duplicate_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.duplicateGlyph", v)?;
    let font = s.font()?;
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let suffix = match p.opt_str("suffix")? {
        None => None,
        Some(raw) => {
            let sfx = raw.strip_prefix('.').unwrap_or(raw);
            if sfx.is_empty() || sfx.len() > MAX_NAME_LEN {
                return Err(p.bad(format!("`suffix` must be 1 to {MAX_NAME_LEN} bytes long")));
            }
            validate(&format!("a.{sfx}"), true).map_err(|e| p.bad(format!("`suffix` cannot be part of a glyph name: {e}")))?;
            Some(sfx)
        }
    };
    let mut taken = HashSet::new();
    let mut counters = HashMap::new();
    let mut made: Vec<(String, String)> = Vec::with_capacity(names.len());
    for name in names {
        let copy_name = match suffix {
            Some(sfx) => {
                let base = format!("{name}.{sfx}");
                if font.glyph(&base).is_none() && !taken.contains(&base) { base } else { free_name(font, &taken, &mut counters, &base) }
            }
            None => free_name(font, &taken, &mut counters, &name),
        };
        taken.insert(copy_name.clone());
        made.push((name, copy_name));
    }
    insert_copies(s, "Duplicate Glyph", &made)?;
    let copies: Vec<&str> = made.iter().map(|(_, copy)| copy.as_str()).collect();
    let pairs: Vec<Value> = made.iter().map(|(glyph, copy)| json!({"glyph": glyph, "copy": copy})).collect();
    Ok(json!({"glyphs": copies, "copies": pairs}))
}

// ── Add to Font (Glyph Info window) ─────────────────────────────────────────────────────────────

fn add_to_font(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphInfo.addToFont", v)?;
    if let Some(a) = p.opt_array("names")?
        && a.len() > MAX_GLYPHS
    {
        return Err(p.bad(format!("`names` holds {} names; at most {MAX_GLYPHS} are allowed", a.len())));
    }
    let names = p.strings("names")?;
    if names.is_empty() {
        return Err(p.bad("`names` is empty"));
    }
    for name in &names {
        if name.len() > MAX_NAME_LEN {
            return Err(p.bad(format!("a name in `names` is longer than {MAX_NAME_LEN} bytes")));
        }
        validate(name, true).map_err(|e| p.bad(format!("`{name}` is not a valid glyph name: {e}")))?;
    }
    let data = s.glyph_data()?;
    let font = s.font()?;
    let mut seen = HashSet::new();
    let (mut existing, mut glyphs) = (Vec::new(), Vec::new());
    for name in names {
        if !seen.insert(name) {
            continue;
        }
        if font.glyph(name).is_some() {
            existing.push(name.to_string());
            continue;
        }
        let code_points: Vec<u32> = data.lookup(name, &[]).unicode.map(|u| u.value).into_iter().collect();
        glyphs.push(fresh_glyph(font, &data, name, &code_points));
    }
    let mut out = store_new(s, "Add to Font", &data, glyphs)?;
    if let Some(o) = out.as_object_mut() {
        o.insert("existing".into(), json!(existing));
    }
    Ok(out)
}

/// Stores the new, empty `glyphs` at their places in the default sort order, as one undo step called `label`. Each that the
/// glyph data describes as a composite is built from its components, those of an accented letter added where the font lacks them, and joins
/// their kerning groups. A new combining mark gets the anchors it attaches by. The result says which: `added`, `composed`,
/// `notComposed`, `parts` and perhaps `warnings`.
pub(super) fn store_new(s: &mut Session, label: &str, data: &GlyphData, glyphs: Vec<Glyph>) -> Result<Value> {
    let mut next = Font::clone(s.font()?);
    let out = put_new(&mut next, data, glyphs)?;
    s.edit(label, |f| {
        *f = next;
        Ok(())
    })?;
    Ok(out)
}

/// [`store_new`] as a part of an edit.
pub(super) fn put_new(font: &mut Font, data: &GlyphData, glyphs: Vec<Glyph>) -> Result<Value> {
    let added: Vec<String> = glyphs.iter().map(|g| g.name.clone()).collect();
    insert_by_sort_key(font, data, glyphs)?;
    ready_marks(font, data, &added)?;
    let Built { composed, not_composed, parts } = auto_compose(font, data, &added)?;
    join(font, data, &composed)?;
    let warnings = super::bitmap_region::reference_composites(font, &composed);
    let mut out = json!({"added": added, "composed": composed, "notComposed": not_composed, "parts": parts});
    warn(&mut out, warnings);
    Ok(out)
}

// ── Whole glyphs on the clipboard ───────────────────────────────────────────────────────────────

/// Copied glyphs as clipboard text: the glyphs whole, the masters they were drawn for (so a
/// paste can match them to the target's), the master shown when copying, the units per em of the
/// font they come from, and each master layer's side bearings with components resolved in the
/// source font. It also says which document that is, where the masters stand and, of a glyph copied in
/// the edit view, which drawing was shown.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GlyphClip {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units_per_em: Option<u16>,
    /// The file format version its masks read as ([`paste_scale::mask_version`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyphs_version: Option<u32>,
    #[serde(default)]
    masters: Vec<ClipMaster>,
    /// The axis tags of the font, in its order. Text without them doesn't say where the masters stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    axes: Option<Vec<String>>,
    /// The number of the font's document in the session it was copied in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document: Option<u64>,
    /// Which session that was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    #[serde(default)]
    pub active_master: Option<String>,
    /// The layer shown of a single glyph, when it was named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_layer: Option<String>,
    /// Its background was shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    active_background: bool,
    /// What the TrueType instructions of the glyphs refer to in the font, for a paste of their drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hinting: Option<FragmentHinting>,
    pub glyphs: Vec<ClipGlyph>,
    /// The glyphs that the copied ones are built from and that were not copied themselves: a font that lacks one gets it with
    /// the glyph that needs it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<ClipGlyph>,
    /// The pages with adjustments that the images of all of them lie on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scans: Vec<ScanPage>,
    /// The whole paths of the files those images name, for a paste into a font in another folder, and the checksums of the scans that the
    /// font holds itself ([`Session::copied_paths`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, String>,
}

impl GlyphClip {
    /// The layer of `glyph` that was shown when copying.
    fn shown<'g>(&self, glyph: &'g Glyph) -> Option<&'g Layer> {
        match &self.active_layer {
            Some(id) => glyph.layers.iter().find(|l| l.id == *id),
            None => glyph.layer(self.active_master.as_deref()?),
        }
    }

    /// The copied glyphs and the parts that came with them.
    fn all_mut(&mut self) -> impl Iterator<Item = &mut ClipGlyph> {
        self.glyphs.iter_mut().chain(&mut self.parts)
    }

    /// What a paste says of the masters without a partner in `map` ([`master_map`]): those of the copied font whose drawings
    /// are left out, and with `added` those of `font` that the new glyphs `added` are empty on.
    fn unpaired(&self, map: &HashMap<String, String>, font: &Font, added: &[String]) -> Vec<String> {
        let named = |names: Vec<&str>| listed(names.into_iter().map(|n| format!("`{}`", said(n))).collect());
        let drawn: HashSet<&str> = self.glyphs.iter().flat_map(|c| &c.glyph.layers).map(|l| l.master.as_str()).collect();
        let dropped = self.masters.iter().filter(|m| drawn.contains(m.id.as_str()) && !map.contains_key(&m.id));
        let dropped: Vec<&str> = dropped.map(|m| m.label.as_ref().unwrap_or(&m.name).as_str()).collect();
        let filled: HashSet<&str> = map.values().map(String::as_str).collect();
        let empty: Vec<&str> = font.masters.iter().filter(|m| !filled.contains(m.id.as_str())).map(|m| font.master_label(m)).collect();
        let mut out = Vec::new();
        if !dropped.is_empty() {
            out.push(format!("this font has no master for {} of the copied font, so what is drawn there was left out", named(dropped)));
        }
        if !empty.is_empty() && !added.is_empty() {
            out.push(format!("the copied font has no master for {} of this font, so the new glyphs are empty there", named(empty)));
        }
        out
    }

    /// The document it was copied from.
    fn copied_from(&self) -> CopiedFrom {
        CopiedFrom { document: self.document, session: self.session.clone() }
    }

    /// A font with the masters of the one it was copied from, and their axes where the text names them.
    fn font(&self) -> Font {
        let axes = self.axes.as_deref().filter(|axes| axes.len() <= MAX_AXES).unwrap_or_default();
        // A master without a name goes by what it was called there; a font without metrics would call it otherwise.
        let called = |m: &ClipMaster| m.label.clone().filter(|_| m.name.is_empty()).unwrap_or_else(|| m.name.clone());
        let mut font = Font::new("");
        font.axes = axes.iter().map(|tag| Axis { tag: tag.clone(), ..Axis::default() }).collect();
        let place = |m: &ClipMaster| font.axes.at(m.location.iter().copied());
        let master = |m: &ClipMaster| Master { id: m.id.clone(), name: called(m), location: place(m), ..Master::default() };
        font.masters = Arc::new(self.masters.iter().map(master).collect());
        font
    }

    /// The masters that the active font of `s` has in common with the copied one, by the rule that all of the engine goes by
    /// ([`masters_in_common`]): the id there, the id in the copy.
    pub fn masters_in_common(&self, s: &Session) -> Result<Vec<(String, String)>> {
        let font = s.font()?;
        let mut copied = self.font();
        if !copied.axes.iter().map(|axis| &axis.tag).eq(font.axes.iter().map(|axis| &axis.tag)) {
            // A drawing goes to one master at most, so places on some of the axes alone would leave others without any.
            copied.axes = Default::default();
        }
        // The copy has its places in the numbers people see, and no map of its own.
        for (master, at) in Arc::make_mut(&mut copied.masters).iter_mut().zip(&self.masters) {
            if !at.seen.is_empty() {
                master.location = copied.axes.at(at.seen.iter().copied());
            }
        }
        Ok(masters_in_common(font, &copied, self.copied_from().is_active(s)))
    }
}

#[derive(Serialize, Deserialize)]
struct ClipMaster {
    id: String,
    #[serde(default)]
    name: String,
    /// What messages call it ([`Font::master_label`]), where that is not `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    /// In design coordinates, one for each axis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    location: Vec<f64>,
    /// The same in the numbers people see, where those are others.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    seen: Vec<f64>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct ClipGlyph {
    pub glyph: Glyph,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    metrics: Vec<ClipMetrics>,
}

#[derive(Serialize, Deserialize)]
struct ClipMetrics {
    layer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lsb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rsb: Option<f64>,
}

/// Whether clipboard text holds copied glyphs (and not a drawing fragment).
pub(crate) fn looks_like_glyphs(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains(GLYPHS_FORMAT)
}

/// The copied-glyphs text in `json` or `text`, if either holds some.
pub(crate) fn glyphs_text<'a>(p: &Params<'a>) -> Result<Option<&'a str>> {
    for key in ["json", "text"] {
        if let Some(t) = p.opt_str(key)?
            && looks_like_glyphs(t)
        {
            return Ok(Some(t));
        }
    }
    Ok(None)
}

/// The bounding box of a glyph's outline on a master, components resolved; `None` when empty.
fn outline_box(font: &Font, glyph: &Glyph, master: &str) -> Option<Rect> {
    font.outline_of(glyph, master).ok().filter(|b| !b.elements().is_empty()).map(|b| b.bounding_box())
}

/// The drawing that `shown` names of the one glyph in `names`; `None` without it.
fn shown_drawing<'f>(p: &Params, font: &'f Font, names: &[String]) -> Result<Option<(&'f Layer, LayerSide)>> {
    let Some(shown) = p.opt_object("shown")? else { return Ok(None) };
    let [name] = names else { return Err(p.bad("`shown` names the drawing shown of one glyph: give a single one in `glyphs`")) };
    let text = |key: &str| match shown.get(key).filter(|value| !value.is_null()) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(other) => Err(p.bad(format!("`shown.{key}` must be a string, got {}", kind(other)))),
    };
    let id = text("layer")?.ok_or_else(|| p.bad("`shown` must name a `layer`"))?;
    let layer = font.glyph(name).and_then(|g| g.layers.iter().find(|l| l.id == id));
    let layer = layer.ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{id}`")))?;
    let side = match text("side")? {
        Some(side) => {
            LayerSide::parse(side).ok_or_else(|| p.bad(format!("`shown.side` must be \"foreground\" or \"background\", got \"{side}\"")))?
        }
        None => LayerSide::Foreground,
    };
    Ok(Some((layer, side)))
}

/// `name` as a message repeats it from copied-glyphs text.
fn said(name: &str) -> String {
    if name.len() <= MAX_SAID_NAME { name.to_string() } else { name.chars().take(MAX_SAID_NAME / 4).chain(['…']).collect() }
}

/// The glyphs that `layer` draws, on either side: its components, corners, caps, segment components and brushes.
fn drawn_with(layer: &Layer) -> impl Iterator<Item = &str> {
    let behind = layer.info.background.as_ref();
    let shapes = layer.shapes.iter().chain(behind.into_iter().flat_map(|b| &b.shapes));
    let hints = layer.info.hints.iter().chain(behind.into_iter().flat_map(|b| &b.hints));
    let components = shapes.filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None });
    components.chain(hints.filter_map(|h| used_glyph(h).map(|(_, name)| name)))
}

/// The glyphs that `layers` are drawn with, and those these are drawn with in turn, as `get` finds them. One that it has no
/// glyph for ends its branch. Each is in the list once, in the order they are come upon.
fn parts_of<'g>(layers: impl Iterator<Item = &'g Layer>, get: impl Fn(&str) -> Option<&'g Glyph>) -> Vec<&'g Glyph> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out: Vec<&Glyph> = Vec::new();
    let mut next: Vec<&str> = layers.flat_map(drawn_with).collect();
    let mut at = 0;
    loop {
        for name in next.drain(..) {
            if seen.insert(name)
                && let Some(g) = get(name)
            {
                out.push(g);
            }
        }
        let Some(g) = out.get(at) else { return out };
        next.extend(g.layers.iter().flat_map(drawn_with));
        at += 1;
    }
}

/// `edit.copy` with `glyphs`: the glyphs whole, as clipboard text.
pub(crate) fn copy_glyphs(s: &Session, p: &Params) -> Result<Value> {
    let font = s.font()?;
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let shown = shown_drawing(p, font, &names)?;
    let active = match (p.opt_str("master")?, shown) {
        (Some(id), _) => font.master(id)?.id.clone(),
        (None, Some((layer, _))) => layer.master.clone(),
        (None, None) => font.default_master()?.id.clone(),
    };
    let from = CopiedFrom::active(s)?;
    let mut glyphs = Vec::with_capacity(names.len());
    for name in &names {
        let Some(g) = font.glyph(name) else { continue };
        let metrics = g
            .layers
            .iter()
            .filter(|l| l.is_master_layer())
            .map(|l| {
                let b = outline_box(font, g, &l.master);
                ClipMetrics { layer: l.id.clone(), lsb: b.map(|b| b.min_x()), rsb: b.map(|b| l.width - b.max_x()) }
            })
            .collect();
        let mut glyph = Glyph::clone(g);
        glyph.layers.iter_mut().for_each(|l| l.leave_axes(&font.axes));
        glyphs.push(ClipGlyph { glyph, metrics });
    }
    let copied: HashSet<&str> = names.iter().map(String::as_str).collect();
    let of = names.iter().filter_map(|n| font.glyph(n)).flat_map(|g| &g.layers);
    let parts = parts_of(of, |n| font.glyph(n).filter(|_| !copied.contains(n)).map(Arc::as_ref)).into_iter().map(|g| {
        let mut glyph = g.clone();
        glyph.layers.iter_mut().for_each(|l| l.leave_axes(&font.axes));
        ClipGlyph { glyph, metrics: Vec::new() }
    });
    let mut parts: Vec<ClipGlyph> = parts.collect();
    crate::links::note_held(font, glyphs.iter_mut().chain(&mut parts).flat_map(|copied| &mut copied.glyph.layers));
    let side_by_side = if shown.is_none() { svg_of_all(font, &glyphs, &active) } else { None };
    let maps: Vec<_> = (0..font.axes.len()).map(|i| glyphcraft_model::axes::mapping(font, i)).collect();
    let clip_master = |m: &Master| {
        let label = Some(font.master_label(m)).filter(|label| *label != m.name).map(str::to_string);
        let location = m.location.in_order(&font.axes).into_owned();
        let seen: Vec<f64> = maps.iter().enumerate().map(|(i, map)| map.to_user(m.location.design(&font.axes, i))).collect();
        let seen = if seen == location { Vec::new() } else { seen };
        ClipMaster { id: m.id.clone(), name: m.name.clone(), label, location, seen }
    };
    let layers = glyphs.iter().flat_map(|copied| &copied.glyph.layers);
    let hints = layers.flat_map(|layer| hints_on(layer, LayerSide::Foreground).iter().chain(hints_on(layer, LayerSide::Background)));
    let hinting = super::clipboard_hints::hinting_for(font, hints);
    let all = || glyphs.iter().chain(&parts).flat_map(|copied| &copied.glyph.layers);
    let images = all().flat_map(|layer| [LayerSide::Foreground, LayerSide::Background].into_iter().filter_map(|side| layer.image_on(side)));
    let on: HashSet<&str> = images.filter_map(|image| image.scan.as_deref()).collect();
    let scans = s.copied_scans(font, &on);
    let files = s.copied_paths(font, &scans, all());
    let clip = GlyphClip {
        format: GLYPHS_FORMAT.into(),
        version: GLYPHS_VERSION,
        units_per_em: Some(font.units_per_em),
        glyphs_version: Some(paste_scale::mask_version(font)),
        masters: font.masters.iter().map(clip_master).collect(),
        axes: Some(font.axes.iter().map(|axis| axis.tag.clone()).collect()),
        document: from.document,
        session: from.session,
        active_master: Some(active),
        active_layer: shown.map(|(layer, _)| layer.id.clone()),
        active_background: shown.is_some_and(|(_, side)| !side.of_image().is_outline()),
        hinting,
        glyphs,
        parts,
        scans,
        files,
    };
    let text = serde_json::to_string(&clip).map_err(|e| crate::EngineError::Internal(format!("copied glyphs could not be written: {e}")))?;
    let mut out = json!({"json": text, "glyphs": names});
    if let (Some(svg), Some(o)) = (side_by_side, out.as_object_mut()) {
        o.insert("svg".into(), json!(svg));
    }
    if let (Some((layer, side)), [name], Some(o)) = (shown, names.as_slice(), out.as_object_mut()) {
        let (_, fragment) = super::clipboard::whole_side(name, layer, side);
        // The glyph is copied also when it draws nothing, or nothing that other apps could read.
        if !fragment.is_empty()
            && let Ok((svg, glif)) = super::clipboard::for_others(font, name, layer, &fragment)
        {
            o.insert("svg".into(), json!(svg));
            if let Some(glif) = glif {
                o.insert("glif".into(), json!(glif));
            }
        }
    }
    Ok(out)
}

/// What other apps get of glyphs copied whole: the drawings on `master` next to each other, each a width further right. `None`
/// when nothing is drawn or it cannot be written.
fn svg_of_all(font: &Font, glyphs: &[ClipGlyph], master: &str) -> Option<String> {
    let mut all = Layer::new(master.to_string(), 0.0);
    for one in glyphs {
        let Some(own) = one.glyph.layer(master) else { continue };
        let mut own = own.clone();
        shift_layer(&mut own, all.width).ok()?;
        all.width += own.width;
        if all.shapes.len().saturating_add(own.shapes.len()) > MAX_OUTLINE_ELEMENTS {
            return None;
        }
        all.shapes.append(&mut own.shapes);
    }
    let name = glyphs.first()?.glyph.name.to_string();
    let (_, fragment) = super::clipboard::whole_side(&name, &all, LayerSide::Foreground);
    if fragment.is_empty() {
        return None;
    }
    super::clipboard::for_others(font, &name, &all, &fragment).ok().map(|(svg, _)| svg)
}

pub(super) fn decode(p: &Params, text: &str) -> Result<GlyphClip> {
    read(text).map_err(|why| p.bad(why))
}

fn read(text: &str) -> std::result::Result<GlyphClip, String> {
    if text.len() > MAX_CLIP_BYTES {
        return Err(format!("the copied glyphs are {} bytes; at most {MAX_CLIP_BYTES} are allowed", text.len()));
    }
    let clip: GlyphClip = serde_json::from_str(text).map_err(|e| format!("the copied glyphs cannot be read: {e}"))?;
    if clip.format != GLYPHS_FORMAT {
        return Err("the clipboard text does not hold copied glyphs".into());
    }
    if clip.version > GLYPHS_VERSION {
        return Err(format!("the copied glyphs are version {}; this build reads up to {GLYPHS_VERSION}", clip.version));
    }
    if clip.glyphs.is_empty() {
        return Err("the clipboard text holds no glyphs".into());
    }
    let held = clip.glyphs.len().saturating_add(clip.parts.len());
    if held > MAX_GLYPHS {
        return Err(format!("the clipboard text holds {held} glyphs; at most {MAX_GLYPHS} are allowed"));
    }
    if clip.masters.len() > MAX_CLIP_MASTERS {
        return Err(format!("the clipboard text describes {} masters; at most {MAX_CLIP_MASTERS} are allowed", clip.masters.len()));
    }
    Ok(clip)
}

/// The names of the glyphs that copied-glyphs `text` holds; none when it can't be read.
pub fn copied_names(text: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Named {
        name: String,
    }
    #[derive(Deserialize)]
    struct Held {
        glyph: Named,
    }
    #[derive(Deserialize)]
    struct Clip {
        glyphs: Vec<Held>,
    }
    let clip = serde_json::from_str::<Clip>(text).map(|clip| clip.glyphs).unwrap_or_default();
    clip.into_iter().map(|held| held.glyph.name).collect()
}

/// The drawing of the one glyph that copied-glyphs `text` holds, as a copy of it from all masters would be: what was shown when it
/// was copied, with the same parts as the other masters draw them ([`super::clipboard_masters`]). Of several glyphs it is their
/// drawings side by side ([`side_by_side`]). With it the name of the master that was shown, but not for a background or for a layer beside the masters.
pub(super) fn drawing(text: &str) -> std::result::Result<Option<(Fragment, Option<String>)>, String> {
    let clip = read(text)?;
    let joined;
    let glyph = match clip.glyphs.as_slice() {
        [] => return Ok(None),
        [ClipGlyph { glyph, .. }] => glyph,
        several => {
            joined = side_by_side(several)?;
            &joined
        }
    };
    let shown = clip.active_layer.as_ref().or(clip.active_master.as_ref()).filter(|_| !clip.active_background);
    let master = shown.and_then(|id| clip.masters.iter().find(|m| m.id == *id));
    let master = master.map(|m| m.label.as_ref().unwrap_or(&m.name).clone()).filter(|name| (1..=MAX_SAID_NAME).contains(&name.len()));
    let Some(layer) = clip.shown(glyph) else { return Ok(Some((Fragment::default(), master))) };
    let side = if clip.active_background { LayerSide::Background } else { LayerSide::Foreground };
    let (t, fragment) = super::clipboard::whole_side(&glyph.name, layer, side);
    let mut fragment = Fragment { units_per_em: clip.units_per_em, glyphs_version: clip.glyphs_version, hinting: clip.hinting.clone(), ..fragment };
    check(&fragment).map_err(|e| format!("the copied glyph cannot be pasted: {e}"))?;
    // What a copy asks of a font is where its masters stand.
    if clip.axes.as_ref().is_some_and(|axes| axes.len() <= MAX_AXES) {
        fragment.masters = super::clipboard_masters::others((&clip.font(), clip.copied_from()), glyph, layer, (&t, &fragment), Most::READ).masters;
    }
    Ok(Some((fragment, master)))
}

/// One glyph whose master layers hold the shapes of `glyphs` next to each other, each moved right by the widths before it.
/// Anchors, hints and guides belong to one glyph and stay behind. A master that one of them lacks is left out.
fn side_by_side(glyphs: &[ClipGlyph]) -> std::result::Result<Glyph, String> {
    let Some(first) = glyphs.first() else { return Err("the clipboard text holds no glyphs".into()) };
    let mut joined = first.glyph.clone();
    joined.layers.retain(|layer| layer.is_master_layer() && glyphs.iter().all(|one| one.glyph.layer(&layer.master).is_some()));
    let mut held = 0_usize;
    for layer in &mut joined.layers {
        let mut all = Layer::new(layer.id.clone(), 0.0);
        for one in glyphs {
            let Some(own) = one.glyph.layer(&all.master) else { continue };
            let mut own = own.clone();
            shift_layer(&mut own, all.width).map_err(|why| format!("the copied glyphs cannot stand side by side: {why}"))?;
            all.width += own.width;
            held = held.saturating_add(own.shapes.len());
            if held > MAX_OUTLINE_ELEMENTS {
                return Err(format!("the copied glyphs have more than {MAX_OUTLINE_ELEMENTS} shapes"));
            }
            all.shapes.append(&mut own.shapes);
        }
        *layer = all;
    }
    Ok(joined)
}

/// Makes the masks of the copied glyphs do in `font` what they do in the font they come from.
fn keep_clip_masks(clip: &mut GlyphClip, font: &Font) {
    let Some(from) = clip.glyphs_version else { return };
    for l in clip.all_mut().flat_map(|c| c.glyph.layers.iter_mut()) {
        glyphcraft_io_glyphs::keep_layer_mask_modes(l, from, paste_scale::mask_version(font));
    }
}

/// Puts the layers of the copied glyphs on the axes of `font`: those with the tags the text names, or in their order when it names
/// none.
fn join_axes(clip: &mut GlyphClip, font: &Font) {
    let axes = clip.axes.as_ref().filter(|tags| tags.len() <= MAX_AXES).map_or_else(|| font.axes.clone(), |tags| font.axes_by_tags(tags));
    clip.all_mut().flat_map(|c| &mut c.glyph.layers).for_each(|l| l.join_axes(&axes));
}

/// Scales the copied glyphs, and the side bearings measured on them, to the units per em of
/// `font`; `None` when the paste needs no scaling ([`PasteScale::new`]).
fn scale_clip(p: &Params, clip: &mut GlyphClip, font: &Font) -> Result<Option<PasteScale>> {
    let Some(scale) = PasteScale::new(p, clip.units_per_em, font)? else { return Ok(None) };
    let refused = |e: ScaleError| paste_scale::refused(p, &e);
    let copied: HashSet<String> = clip.all_mut().map(|c| c.glyph.name.to_string()).collect();
    for c in clip.all_mut() {
        crate::work::check()?;
        scale.scaler.glyph(&mut c.glyph).map_err(refused)?;
        scale.scaler.links(&mut c.glyph, &|name| copied.contains(name) || font.glyph(name).is_some()).map_err(refused)?;
        let what = format!("a side bearing of glyph `{}`", c.glyph.name);
        for m in &mut c.metrics {
            for v in [&mut m.lsb, &mut m.rsb].into_iter().flatten() {
                *v = scale.scaler.len(*v, &what).map_err(refused)?;
            }
        }
    }
    Ok(Some(scale))
}

/// Copied master id → target master id: those in common ([`GlyphClip::masters_in_common`]). Fonts that have none in common
/// give each other's masters by their order.
fn master_map(clip: &GlyphClip, s: &Session) -> Result<HashMap<String, String>> {
    let common = clip.masters_in_common(s)?;
    if common.is_empty() {
        let order = clip.masters.iter().zip(s.font()?.masters.iter());
        return Ok(order.map(|(copied, target)| (copied.id.clone(), target.id.clone())).collect());
    }
    Ok(common.into_iter().map(|(target, copied)| (copied, target)).collect())
}

/// The layers of a copied glyph moved to the target's masters. Layers of masters without a counterpart
/// are dropped; with `fill` (the glyph data), a target master the glyph has no layer for gets an
/// empty one as wide as the glyph's first layer, or as a new layer when it has none, and an
/// intermediate layer that stands where another source of the glyph does becomes a backup layer:
/// the target's masters can be at other places than the source's. → the layers, and whether any
/// became a backup layer.
fn map_layers(glyph: &Glyph, map: &HashMap<String, String>, font: &Font, fill: Option<&GlyphData>) -> (Vec<Layer>, bool) {
    let mut aside = false;
    let mut layers = Vec::with_capacity(glyph.layers.len());
    for l in &glyph.layers {
        // A background of all masters needs none in particular.
        let any = || glyph.layers.iter().filter(|_| l.is_for_all_masters()).find_map(|other| map.get(&other.master));
        let Some(t) = map.get(&l.master).or_else(any) else { continue };
        let mut l = l.clone();
        if l.is_master_layer() {
            l.id = t.clone();
        }
        l.master = t.clone();
        layers.push(l);
    }
    if let Some(data) = fill {
        let width = glyph.layers.first().map(|l| l.width);
        for m in font.masters.iter() {
            if !layers.iter().any(|l| l.id == m.id) {
                let width = width.unwrap_or_else(|| new_layer_width(font, Some(data), &glyph.name, &m.id));
                layers.push(Layer::new(m.id.as_str(), width));
            }
        }
        aside = has_intermediate(&layers) && set_aside_crowded(&Places::of(font), &mut layers) > 0;
    }
    (layers, aside)
}

fn has_intermediate(layers: &[Layer]) -> bool {
    layers.iter().any(|l| !l.is_master_layer() && !l.info.attrs.coordinates.is_empty())
}

/// The layers `target` has once it is overwritten with all of `source`: those of `source`, then its
/// own that `source` has none in the place of. An intermediate layer of its own that stands where
/// one of `source` does becomes a backup layer, as does one of either where a master stands. → the
/// layers, and whether any became a backup layer.
fn overwritten_layers(font: &Font, source: &Glyph, target: &Glyph) -> (Vec<Layer>, bool) {
    let mut layers = source.layers.clone();
    layers.extend(target.layers.iter().filter(|l| !source.layers.iter().any(|x| x.id == l.id)).cloned());
    let aside = has_intermediate(&layers) && set_aside_crowded(&Places::of(font), &mut layers) > 0;
    (layers, aside)
}

/// The parts of the copied glyphs that `font` lacks and that `layers`, the ones being pasted, are drawn with, as new glyphs.
/// `coming` are the names of the glyphs the paste adds anyway. A glyph of the font stays as it is, and a code point another glyph
/// has stays with it.
fn missing_parts<'c>(
    clip: &'c GlyphClip,
    layers: impl Iterator<Item = &'c Layer>,
    coming: &HashSet<String>,
    font: &Font,
    map: &HashMap<String, String>,
    data: &GlyphData,
) -> Vec<Glyph> {
    let held: HashMap<&str, &Glyph> = clip.parts.iter().chain(&clip.glyphs).map(|c| (c.glyph.name.as_str(), &c.glyph)).collect();
    let lacking = |name: &str| held.get(name).copied().filter(|_| font.glyph(name).is_none() && !coming.contains(name));
    let needed = parts_of(layers, lacking);
    needed
        .into_iter()
        .map(|g| {
            let mut new = g.clone();
            new.layers = map_layers(g, map, font, Some(data)).0;
            new.file_name = None;
            new
        })
        .collect()
}

/// Takes from `new` the code points that a glyph of `font`, or one before it in the list, has. → what to say of them.
fn leave_taken_codes(font: &Font, new: &mut [Glyph]) -> Option<String> {
    let mut taken: HashMap<u32, String> = font.glyphs.iter().flat_map(|g| g.unicodes.iter().map(|c| (*c, g.name.clone()))).collect();
    let mut left: Vec<String> = Vec::new();
    for g in new {
        for code in std::mem::take(&mut g.unicodes) {
            if let Some(owner) = taken.get(&code) {
                left.push(format!("U+{code:04X} (`{}`, which `{}` has)", said(&g.name), said(owner)));
            } else {
                taken.insert(code, g.name.clone());
                g.unicodes.push(code);
            }
        }
    }
    (!left.is_empty()).then(|| format!("code points that another glyph has already were left out: {}", listed(left)))
}

/// `items` as one message lists them: at most [`MAX_LISTED`], and how many more there are.
fn listed(mut items: Vec<String>) -> String {
    let more = items.len().saturating_sub(MAX_LISTED);
    items.truncate(MAX_LISTED);
    if more > 0 {
        items.push(format!("{more} more"));
    }
    items.join(", ")
}

/// `edit.paste` with copied glyphs: each becomes a new glyph. A name the font has already is
/// given the first free counter suffix, and the renamed glyph drops its code points.
pub(crate) fn paste_glyphs(s: &mut Session, p: &Params, text: &str) -> Result<Value> {
    let keep = match p.opt_str("onExisting")?.unwrap_or("copy") {
        "copy" => false,
        "keep" => true,
        other => return Err(p.bad(format!("`onExisting` must be \"copy\" or \"keep\", got \"{other}\""))),
    };
    let mut clip = decode(p, text)?;
    let mut images = s.bring_packed(clip.all_mut().flat_map(|c| &mut c.glyph.layers));
    let (mut scans, files) = (std::mem::take(&mut clip.scans), std::mem::take(&mut clip.files));
    s.bring_scans(&mut scans, &mut images, &files, clip.all_mut().flat_map(|c| &mut c.glyph.layers));
    clip.scans = scans;
    let font = s.font()?;
    let mut kept: Vec<String> = Vec::new();
    if keep {
        clip.glyphs.retain(|c| {
            let here = font.glyph(&c.glyph.name).is_some();
            if here {
                kept.push(c.glyph.name.clone());
            }
            !here
        });
    }
    keep_clip_masks(&mut clip, font);
    join_axes(&mut clip, font);
    let scale = scale_clip(p, &mut clip, font)?;
    let map = master_map(&clip, s)?;
    let coming = clip.glyphs.iter().map(|c| c.glyph.name.clone()).collect();
    let data = s.glyph_data()?;
    let parts = missing_parts(&clip, clip.glyphs.iter().flat_map(|c| &c.glyph.layers), &coming, font, &map, &data);
    let names: Vec<String> = clip.glyphs.iter().map(|c| c.glyph.name.clone()).collect();
    let unpaired = clip.unpaired(&map, font, &names);
    let glyphs = clip.glyphs.into_iter().map(|c| c.glyph).collect();
    let mut out = add_pasted_glyphs(s, glyphs, (parts, &images, &clip.scans), &map, "glyphs", unpaired)?;
    if let Some(scale) = scale {
        scale.report(&mut out);
    }
    if keep && let Some(map) = out.as_object_mut() {
        map.insert("kept".into(), json!(kept));
    }
    Ok(out)
}

/// Adds pasted glyphs as new glyphs, their layers moved to the target's masters by `map`
/// (pasted master id → target master id) and on its axes already, in one undo step. A name the font has already is
/// given the first free counter suffix, and the renamed glyph drops its code points. `parts` are the new glyphs that come with
/// them ([`missing_parts`]), with the image files of all of them ([`Session::bring_packed`]); `warnings` are said with those found here.
pub(crate) fn add_pasted_glyphs(
    s: &mut Session,
    pasted: Vec<Glyph>,
    (parts, images, scans): (Vec<Glyph>, &FileStore, &[ScanPage]),
    map: &HashMap<String, String>,
    flavour: &str,
    mut warnings: Vec<String>,
) -> Result<Value> {
    let data = s.glyph_data()?;
    let font = s.font()?;
    let mut taken: HashSet<String> = HashSet::new();
    let mut counters = HashMap::new();
    let mut glyphs = Vec::with_capacity(pasted.len());
    let mut renamed = Vec::new();
    let mut with_backups = Vec::new();
    for mut g in pasted {
        let (layers, aside) = map_layers(&g, map, font, Some(&data));
        g.layers = layers;
        g.file_name = None;
        if font.glyph(&g.name).is_some() || taken.contains(&g.name) {
            let name = free_name(font, &taken, &mut counters, &g.name);
            renamed.push(json!({"from": g.name, "to": name}));
            g.name = name;
            g.unicodes.clear();
        }
        taken.insert(g.name.clone());
        if aside {
            with_backups.push(g.name.clone());
        }
        glyphs.push(g);
    }
    let names: Vec<String> = glyphs.iter().map(|g| g.name.clone()).collect();
    let added: Vec<String> = parts.iter().map(|g| g.name.clone()).collect();
    glyphs.extend(parts);
    warnings.extend(leave_taken_codes(font, &mut glyphs));
    warnings.extend(undrawn(font, glyphs.iter().flat_map(|g| &g.layers), &glyphs));
    let mut after: HashMap<String, Vec<String>> = glyphs.iter().map(|g| (g.name.clone(), bases(g.layers.iter()))).collect();
    let order: Vec<String> = glyphs.iter().map(|g| g.name.clone()).collect();
    let refuse = |message: String| Err(EngineError::BadParams { command: "edit.paste".into(), message });
    match circular(font, &order, &mut after) {
        None => return refuse(TANGLED.into()),
        Some(names) => {
            if let Some(name) = names.first() {
                return refuse(format!("the components of the copied glyph `{name}` would refer back to it"));
            }
        }
    }
    let earlier = s.state_with_resting(scans);
    warnings.extend(s.edit("Paste", |font| {
        insert_by_sort_key(font, &data, glyphs)?;
        font.take_scans(scans);
        earlier.iter().for_each(|earlier| crate::kept_pages::bring_resting(font, earlier));
        Ok(crate::image_carry::settle(font, images))
    })?);
    let mut out = json!({"pasted": names.len(), "flavour": flavour, "glyphs": names, "renamed": renamed, "baseGlyphs": added});
    warnings.extend(set_aside(&with_backups));
    warn(&mut out, warnings);
    Ok(out)
}

/// Most names one message lists.
const MAX_LISTED: usize = 20;

/// What to say of the glyphs that the pasted `layers` are drawn with and that show nothing: neither `font` nor the glyphs `added` with
/// them have them, or they are empty.
pub(super) fn undrawn<'l>(font: &Font, layers: impl Iterator<Item = &'l Layer>, added: &[Glyph]) -> Option<String> {
    let new: HashMap<&str, &Glyph> = added.iter().map(|g| (g.name.as_str(), g)).collect();
    let empty = |g: &Glyph| g.layers.iter().all(|l| l.shapes.is_empty());
    let shows = |name: &str| new.get(name).copied().or_else(|| font.glyph(name).map(Arc::as_ref)).is_some_and(|g| !empty(g));
    let mut names: Vec<&str> = layers.flat_map(drawn_with).filter(|n| !shows(n)).collect();
    names.sort_unstable();
    names.dedup();
    let names: Vec<String> = names.into_iter().map(|n| format!("`{}`", said(n))).collect();
    (!names.is_empty()).then(|| format!("the pasted glyphs have components that show nothing, since this font has no drawing of {}", listed(names)))
}

// ── Paste Special ───────────────────────────────────────────────────────────────────────────────

/// The most nodes and other parts of one copied glyph in all the glyphs it goes over.
const MAX_SPREAD: usize = 20_000_000;

/// The nodes and other parts of `glyph`, in all its layers and their backgrounds.
fn size_of(glyph: &Glyph) -> usize {
    let shapes = |shapes: &[Shape]| -> usize { shapes.iter().map(|s| if let Shape::Path(path) = s { path.nodes.len().max(1) } else { 1 }).sum() };
    let layer = |l: &Layer| {
        let back = l.info.background.as_ref().map_or(0, |back| shapes(&back.shapes) + back.hints.len() + back.anchors.len());
        shapes(&l.shapes) + l.info.hints.len() + l.anchors.len() + back + 1
    };
    glyph.layers.iter().map(layer).sum()
}

/// What Paste Special transfers.
#[derive(Default)]
struct Parts {
    all: bool,
    active_layer: bool,
    kerning_groups: bool,
    metrics_keys: bool,
    lsb: bool,
    rsb: bool,
    width: bool,
    background: bool,
    properties: bool,
}

fn parts(p: &Params) -> Result<Parts> {
    let Some(list) = p.opt_array("parts")? else { return Ok(Parts { all: true, ..Parts::default() }) };
    if list.is_empty() {
        return Err(p.bad("`parts` is empty"));
    }
    if list.len() > MAX_PARTS {
        return Err(p.bad(format!("`parts` holds {} entries; at most {MAX_PARTS} are allowed", list.len())));
    }
    let mut out = Parts::default();
    for v in list {
        match v.as_str() {
            Some("all") => out.all = true,
            Some("activeLayer") => out.active_layer = true,
            Some("kerningGroups") => out.kerning_groups = true,
            Some("metricsKeys") => out.metrics_keys = true,
            Some("lsb") => out.lsb = true,
            Some("rsb") => out.rsb = true,
            Some("width") => out.width = true,
            Some("background") => out.background = true,
            Some("properties") => out.properties = true,
            Some(other) => {
                return Err(p.bad(format!(
                    "`parts` may hold \"all\", \"activeLayer\", \"kerningGroups\", \"metricsKeys\", \"lsb\", \"rsb\", \"width\", \"background\" and \"properties\", got \"{other}\""
                )));
            }
            None => return Err(p.bad(format!("`parts` must be a list of strings, found {}", kind(v)))),
        }
    }
    Ok(out)
}

/// One target overwritten by one copied glyph.
struct Overwrite {
    target: String,
    /// The copied glyph with its layers moved to the target's masters.
    source: Glyph,
    /// What the target's layers are when all of the copied glyph is pasted, and whether an intermediate
    /// layer among them became a backup layer.
    whole: (Vec<Layer>, bool),
    /// The layer shown when copying, as copied.
    active: Option<Layer>,
    /// Target master id → the copied glyph's side bearings on the matching master.
    metrics: HashMap<String, (Option<f64>, Option<f64>)>,
    /// Target master id → the target's outline box there, before the paste.
    boxes: HashMap<String, Option<Rect>>,
}

fn overwrite(font: &Font, clip: &GlyphClip, map: &HashMap<String, String>, c: &ClipGlyph, target: &Glyph) -> Overwrite {
    let mut source = c.glyph.clone();
    source.layers = map_layers(&c.glyph, map, font, None).0;
    let mut active = clip.shown(&c.glyph).cloned();
    // It goes into a master's layer, which has no place, range or color of its own.
    if let Some(layer) = active.as_mut().filter(|l| !l.is_master_layer()) {
        (layer.info.attrs, layer.info.name) = (LayerAttrs::default(), None);
    }
    let metrics = c
        .metrics
        .iter()
        .filter_map(|m| {
            let layer = c.glyph.layers.iter().find(|l| l.id == m.layer && l.is_master_layer())?;
            Some((map.get(&layer.master)?.clone(), (m.lsb, m.rsb)))
        })
        .collect();
    let boxes = target.layers.iter().filter(|l| l.is_master_layer()).map(|l| (l.id.clone(), outline_box(font, target, &l.master))).collect();
    let whole = overwritten_layers(font, &source, target);
    Overwrite { target: target.name.clone(), source, whole, active, metrics, boxes }
}

/// The copied layers of `writes` whose drawing `parts` asks for.
fn copied_layers<'o>(parts: &Parts, writes: &'o [Overwrite]) -> impl Iterator<Item = &'o Layer> {
    let (all, active) = (parts.all, parts.active_layer);
    writes.iter().flat_map(move |o| match (all, active) {
        (true, _) => o.source.layers.as_slice(),
        (false, true) => o.active.as_slice(),
        (false, false) => &[],
    })
}

/// The parts ([`missing_parts`]) of what Paste Special puts in: the drawings of `writes` that `parts` asks for, and `new`; without
/// `background` neither has the copied backgrounds.
fn brought_parts(
    clip: &GlyphClip,
    (parts, background): (&Parts, bool),
    writes: &[Overwrite],
    new: &[Glyph],
    font: &Font,
    map: &HashMap<String, String>,
    data: &GlyphData,
) -> Vec<Glyph> {
    let coming = new.iter().map(|g| g.name.clone()).collect();
    let mut layers: Vec<Layer> = copied_layers(parts, writes).chain(new.iter().flat_map(|g| &g.layers)).cloned().collect();
    if background {
        return missing_parts(clip, layers.iter(), &coming, font, map, data);
    }
    keep_backgrounds(&mut layers, &[]);
    let mut out = missing_parts(clip, layers.iter(), &coming, font, map, data);
    out.iter_mut().for_each(|g| keep_backgrounds(&mut g.layers, &[]));
    out
}

/// Gives each layer the background its namesake in `before` had, and none where it had no namesake.
fn keep_backgrounds(layers: &mut [Layer], before: &[Layer]) {
    for layer in layers {
        let kept = before.iter().find(|b| b.id == layer.id).and_then(|b| b.info.background.clone());
        if layer.info.background != kept {
            layer.info.background = kept;
        }
    }
}

/// Applies the chosen parts of `o` to `target`; returns why a part was left out on a master. Without
/// `background` the layers it replaces keep the target's backgrounds, which then move with a changed LSB.
fn apply(target: &mut Glyph, o: &Overwrite, parts: &Parts, background: bool, shown: &str) -> Vec<String> {
    let mut notes = Vec::new();
    let src = &o.source;
    if parts.all {
        let before = std::mem::replace(&mut target.layers, o.whole.0.clone());
        if !background {
            keep_backgrounds(&mut target.layers, &before);
        }
        target.kern_groups = src.kern_groups.clone();
        target.export = src.export;
        let locked = target.info.locked;
        target.info = src.info.clone();
        if target.info.locked != locked {
            target.info.locked = locked;
        }
        return notes;
    }
    if parts.active_layer {
        match (&o.active, target.layer_mut(shown)) {
            (Some(from), Some(to)) => {
                let own = to.info.background.clone();
                to.width = from.width;
                to.shapes = from.shapes.clone();
                to.anchors = from.anchors.clone();
                to.info = from.info.clone();
                if !background && to.info.background != own {
                    to.info.background = own;
                }
                to.extra = from.extra.clone();
            }
            _ => notes.push("the layer shown when copying has no counterpart".to_string()),
        }
    }
    if parts.kerning_groups {
        target.kern_groups = src.kern_groups.clone();
    }
    if parts.metrics_keys {
        if target.info.metrics_keys != src.info.metrics_keys {
            target.info.metrics_keys = src.info.metrics_keys.clone();
        }
        for from in &src.layers {
            if let Some(to) = target.layers.iter_mut().find(|l| l.id == from.id)
                && to.info.metrics_keys != from.info.metrics_keys
            {
                to.info.metrics_keys = from.info.metrics_keys.clone();
            }
        }
    }
    if parts.properties {
        target.export = src.export;
        let mut info = target.info.clone();
        info.category.clone_from(&src.info.category);
        info.sub_category.clone_from(&src.info.sub_category);
        info.script.clone_from(&src.info.script);
        info.case.clone_from(&src.info.case);
        info.direction.clone_from(&src.info.direction);
        info.opentype_category.clone_from(&src.info.opentype_category);
        info.color = src.info.color.clone();
        info.tags.clone_from(&src.info.tags);
        info.note.clone_from(&src.info.note);
        if info != target.info {
            target.info = info;
        }
    }
    if parts.lsb || parts.rsb || parts.width {
        for from in src.layers.iter().filter(|l| l.is_master_layer()) {
            let Some(to) = target.layers.iter_mut().find(|l| l.id == from.id) else { continue };
            let (lsb, rsb) = o.metrics.get(&from.id).copied().unwrap_or((None, None));
            let bounds = o.boxes.get(&from.id).copied().flatten();
            let before = to.width;
            let mut dx = 0.0;
            if parts.lsb {
                match (lsb, bounds) {
                    (Some(lsb), Some(b)) => match super::shared::shift_with_right_edge(to, lsb - b.min_x()) {
                        Ok(()) => {
                            dx = lsb - b.min_x();
                            to.width += dx;
                        }
                        Err(reason) => notes.push(format!("no left side bearing on master `{}`: {reason}", from.id)),
                    },
                    _ => notes.push(format!("no left side bearing on master `{}`: one of the outlines is empty", from.id)),
                }
            }
            let mut rsb_done = false;
            if parts.rsb {
                match (rsb, bounds) {
                    (Some(rsb), Some(b)) => {
                        to.width = b.max_x() + dx + rsb;
                        rsb_done = true;
                    }
                    _ => notes.push(format!("no right side bearing on master `{}`: one of the outlines is empty", from.id)),
                }
            }
            if parts.width && !rsb_done {
                to.width = from.width;
            }
            follow_width(to, before + dx);
        }
    }
    // After the sides, which move what is in the layer: it has the place it was copied from.
    if parts.background {
        let mut any = false;
        for from in src.layers.iter().filter(|l| l.is_master_layer() && l.info.background.is_some()) {
            let Some(to) = target.layers.iter_mut().find(|l| l.id == from.id) else { continue };
            any = true;
            if to.info.background != from.info.background {
                to.info.background = from.info.background.clone();
            }
        }
        if !any {
            notes.push("the copied glyph has no background".to_string());
        }
    }
    notes
}

/// Whether `from`, through components on any of its layers or the components `planned` adds,
/// reaches `to`.
fn reaches(font: &Font, planned: &HashMap<String, Vec<String>>, from: &str, to: &str) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut next = vec![(from, 0usize)];
    while let Some((name, depth)) = next.pop() {
        if name == to {
            return true;
        }
        if depth > MAX_COMPONENT_DEPTH || !seen.insert(name) {
            continue;
        }
        if let Some(g) = font.glyph(name) {
            for l in &g.layers {
                for shape in &l.shapes {
                    if let Shape::Component(c) = shape {
                        next.push((c.glyph.as_str(), depth + 1));
                    }
                }
            }
        }
        if let Some(bases) = planned.get(name) {
            next.extend(bases.iter().map(|b| (b.as_str(), depth + 1)));
        }
    }
    false
}

/// The glyphs the components of `layers` use.
fn bases<'l>(layers: impl Iterator<Item = &'l Layer>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for shape in layers.flat_map(|l| &l.shapes) {
        if let Shape::Component(c) = shape {
            out.push(c.glyph.as_str().to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Most rounds [`circular`] takes; each one leaves out at least one glyph.
const MAX_CIRCLE_ROUNDS: usize = 16;
/// Most component references [`circular`] follows: far more than real fonts have, and an end to the
/// search of a clipboard made to be slow.
const MAX_CIRCLE_STEPS: usize = 20_000_000;
/// What a paste says when [`circular`] gives up.
const TANGLED: &str = "the components of the copied glyphs refer to each other in too many circles";

/// The glyphs of `names` that would refer back to themselves once each has the component bases
/// `after` gives it. They are taken out of `after`, so what is left has no circle through a glyph of
/// `names`: those then keep what `font` has. `None` when the circles are too tangled to take apart.
fn circular(font: &Font, names: &[String], after: &mut HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut steps = MAX_CIRCLE_STEPS;
    for _ in 0..MAX_CIRCLE_ROUNDS {
        let mut found = false;
        for name in names {
            let Some(own) = after.get(name) else { continue };
            let back = reaches_after(font, after, own, name, &mut steps);
            if steps == 0 {
                return None;
            }
            if back {
                after.remove(name);
                out.push(name.clone());
                found = true;
            }
        }
        if !found {
            return Some(out);
        }
    }
    None
}

/// Whether one of `from` reaches `to` through components, where a glyph in `after` has the bases
/// listed there in place of those `font` gives it. Stops when `steps` runs out.
fn reaches_after(font: &Font, after: &HashMap<String, Vec<String>>, from: &[String], to: &str, steps: &mut usize) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut next: Vec<&str> = from.iter().map(String::as_str).collect();
    while let Some(name) = next.pop() {
        *steps = steps.saturating_sub(1);
        if *steps == 0 {
            return false;
        }
        if name == to {
            return true;
        }
        if !seen.insert(name) {
            continue;
        }
        if let Some(bases) = after.get(name) {
            next.extend(bases.iter().map(String::as_str));
        } else if let Some(g) = font.glyph(name) {
            let shapes = g.layers.iter().flat_map(|l| &l.shapes);
            next.extend(shapes.filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None }));
        }
    }
    false
}

fn paste_special(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.pasteSpecial", v)?;
    let mode = p.str("mode")?;
    if !matches!(mode, "sameName" | "selected" | "asComponents") {
        return Err(p.bad(format!("`mode` must be \"sameName\", \"selected\" or \"asComponents\", got \"{mode}\"")));
    }
    let parts = parts(&p)?;
    let all_masters = p.bool_or("allMasters", false)?;
    let background = p.bool_or("background", true)?;
    let text = glyphs_text(&p)?.ok_or_else(|| p.bad("give the copied glyphs (what edit.copy returns for `glyphs`) as `json` or `text`"))?;
    let mut clip = decode(&p, text)?;
    let mut images = s.bring_packed(clip.all_mut().flat_map(|c| &mut c.glyph.layers));
    let (mut scans, files) = (std::mem::take(&mut clip.scans), std::mem::take(&mut clip.files));
    s.bring_scans(&mut scans, &mut images, &files, clip.all_mut().flat_map(|c| &mut c.glyph.layers));
    clip.scans = scans;
    let data = s.glyph_data()?;
    let font = s.font()?;
    keep_clip_masks(&mut clip, font);
    join_axes(&mut clip, font);
    // A component takes nothing from the copied outline but its name.
    let scale = if mode == "asComponents" { None } else { scale_clip(&p, &mut clip, font)? };
    let shown = match p.opt_str("master")? {
        Some(id) => font.master(id)?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let targets = p.opt_glyphs("targets", font)?;
    let map = master_map(&clip, s)?;
    let mut skipped: Vec<Value> = Vec::new();

    if mode == "asComponents" {
        let mut targets = targets.filter(|t| !t.is_empty()).ok_or_else(|| p.bad("`targets` is required for asComponents"))?;
        skipped.extend(skip_locked(font, &mut targets));
        let masters: Vec<String> = if all_masters { font.masters.iter().map(|m| m.id.clone()).collect() } else { vec![shown] };
        // Every copied glyph goes into every target on every master.
        if targets.len().saturating_mul(clip.glyphs.len()).saturating_mul(masters.len()) > MAX_OUTLINE_ELEMENTS {
            return Err(p.bad(format!("this would add more than {MAX_OUTLINE_ELEMENTS} components: give fewer targets or copy fewer glyphs")));
        }
        let mut planned: HashMap<String, Vec<String>> = HashMap::new();
        for t in &targets {
            for c in &clip.glyphs {
                let base = &c.glyph.name;
                if base == t || reaches(font, &planned, base, t) {
                    skipped.push(json!({"glyph": t, "reason": format!("a component of `{base}` in `{t}` would refer back to `{t}`")}));
                } else {
                    planned.entry(t.clone()).or_default().push(base.clone());
                }
            }
        }
        let mut plan: Vec<(String, Vec<String>)> = targets.iter().filter_map(|t| planned.remove(t).map(|b| (t.clone(), b))).collect();
        plan.retain(|(t, _)| {
            let Some(target) = font.glyph(t) else { return false };
            let missing: Vec<&String> = masters.iter().filter(|m| target.layer(m).is_none()).collect();
            for m in &missing {
                let name = font.master(m).map_or(m.as_str(), |master| master.name.as_str());
                skipped.push(json!({"glyph": t, "reason": format!("`{t}` has no layer for the master `{name}`, so no component was added there")}));
            }
            missing.len() < masters.len()
        });
        for c in clip.glyphs.iter().filter(|c| font.glyph(&c.glyph.name).is_none()) {
            skipped.push(json!({"glyph": c.glyph.name, "reason": "the font has no glyph of this name, so its components show no outline"}));
        }
        let changed: Vec<String> = plan.iter().filter(|(_, b)| !b.is_empty()).map(|(t, _)| t.clone()).collect();
        s.edit("Paste Special", |font| {
            for (t, bases) in &plan {
                let mut g = font.glyph_mut(t)?;
                for m in &masters {
                    if let Some(layer) = g.layer_mut(m) {
                        layer.shapes.extend(bases.iter().map(|b| Shape::Component(Component::new(b.as_str(), 0.0, 0.0))));
                    }
                }
            }
            Ok(())
        })?;
        return Ok(json!({"mode": mode, "glyphs": changed, "added": [], "skipped": skipped}));
    }

    let mut writes: Vec<Overwrite> = Vec::new();
    let mut new_glyphs: Vec<Glyph> = Vec::new();
    let mut with_backups: Vec<String> = Vec::new();
    if mode == "sameName" {
        let mut seen: HashSet<&str> = HashSet::new();
        for c in &clip.glyphs {
            let name = c.glyph.name.as_str();
            if !seen.insert(name) {
                skipped.push(json!({"glyph": name, "reason": "copied twice; the first copy is pasted"}));
                continue;
            }
            match font.glyph(name) {
                Some(target) if target.info.locked => skipped.push(locked_entry(name)),
                Some(target) => writes.push(overwrite(font, &clip, &map, c, target)),
                None => {
                    let mut g = c.glyph.clone();
                    let (layers, aside) = map_layers(&c.glyph, &map, font, Some(&data));
                    g.layers = layers;
                    if aside {
                        with_backups.push(g.name.clone());
                    }
                    if !background {
                        keep_backgrounds(&mut g.layers, &[]);
                    }
                    g.file_name = None;
                    new_glyphs.push(g);
                }
            }
        }
    } else {
        let mut targets = targets.filter(|t| !t.is_empty()).ok_or_else(|| p.bad("`targets` is required for selected"))?;
        let rank: HashMap<&str, usize> =
            glyph_order(font).iter().enumerate().filter_map(|(r, &i)| font.glyphs.as_arcs().get(i).map(|g| (g.name.as_str(), r))).collect();
        targets.sort_by_key(|t| rank.get(t.as_str()).copied().unwrap_or(usize::MAX));
        // One copied glyph goes over every target.
        let alone = clip.glyphs.first().filter(|_| clip.glyphs.len() == 1);
        if let Some(copied) = alone
            && size_of(&copied.glyph).saturating_mul(targets.len()) > MAX_SPREAD
        {
            return Err(p.bad(format!("`{}` is too large to go over {} glyphs at once", copied.glyph.name, targets.len())));
        }
        for (at, t) in targets.iter().enumerate() {
            let Some(c) = alone.or_else(|| clip.glyphs.get(at)) else { break };
            let Some(target) = font.glyph(t) else { continue };
            // The copied glyph of a locked target is not pasted elsewhere: the others keep their partners.
            if target.info.locked {
                skipped.push(locked_entry(t));
                continue;
            }
            writes.push(overwrite(font, &clip, &map, c, target));
        }
        for c in clip.glyphs.iter().skip(targets.len()) {
            skipped.push(json!({"glyph": c.glyph.name, "reason": "more glyphs were copied than are selected"}));
        }
    }
    let mut brought: Vec<Glyph> = Vec::new();
    if parts.all || parts.active_layer || !new_glyphs.is_empty() {
        brought = brought_parts(&clip, (&parts, background), &writes, &new_glyphs, font, &map, &data);
        let mut after: HashMap<String, Vec<String>> = new_glyphs.iter().chain(&brought).map(|g| (g.name.clone(), bases(g.layers.iter()))).collect();
        for o in &writes {
            let Some(target) = font.glyph(&o.target) else { continue };
            // The layers `apply` puts in, and those of the target it leaves.
            let list = if parts.all {
                bases(o.source.layers.iter().chain(target.layers.iter().filter(|l| !o.source.layers.iter().any(|x| x.id == l.id))))
            } else if parts.active_layer && target.layers.iter().any(|l| l.id == shown) {
                bases(o.active.iter().chain(target.layers.iter().filter(|l| o.active.is_none() || l.id != shown)))
            } else {
                continue;
            };
            after.insert(o.target.clone(), list);
        }
        let new = new_glyphs.iter().chain(&brought).map(|g| g.name.clone());
        let names: Vec<String> = writes.iter().map(|o| o.target.clone()).chain(new).collect();
        let left = circular(font, &names, &mut after).ok_or_else(|| p.bad(TANGLED))?;
        let left: HashSet<String> = left.into_iter().collect();
        writes.retain(|o| !left.contains(&o.target));
        new_glyphs.retain(|g| !left.contains(&g.name));
        for name in names.iter().filter(|n| left.contains(*n)) {
            skipped.push(json!({"glyph": name, "reason": format!("the copied components would refer back to `{name}`")}));
        }
        if !left.is_empty() {
            brought = brought_parts(&clip, (&parts, background), &writes, &new_glyphs, font, &map, &data);
            brought.retain(|g| !left.contains(&g.name));
        }
    }
    let changed: Vec<String> = writes.iter().map(|o| o.target.clone()).collect();
    let added: Vec<String> = new_glyphs.iter().map(|g| g.name.clone()).collect();
    with_backups.retain(|n| added.contains(n));
    with_backups.extend(writes.iter().filter(|o| parts.all && o.whole.1).map(|o| o.target.clone()));
    let with: Vec<String> = brought.iter().map(|g| g.name.clone()).collect();
    let mut warnings = clip.unpaired(&map, font, &added);
    new_glyphs.extend(brought);
    warnings.extend(leave_taken_codes(font, &mut new_glyphs));
    warnings.extend(undrawn(font, copied_layers(&parts, &writes).chain(new_glyphs.iter().flat_map(|g| &g.layers)), &new_glyphs));
    // The hints and guides of a pasted layer come with its drawing, so they are on their nodes as they are.
    let earlier = s.state_with_resting(&clip.scans);
    let (notes, left) = s.edit_told("Paste Special", |font, told| {
        let before = font.clone();
        let mut notes = Vec::new();
        for o in &writes {
            let mut g = font.glyph_mut(&o.target)?;
            for reason in apply(&mut g, o, &parts, background, &shown) {
                notes.push(json!({"glyph": o.target, "reason": reason}));
            }
            for layer in g.layers.iter_mut().filter(|l| parts.all || (parts.active_layer && l.id == shown)) {
                // Its nodes have the numbers of the layer they were copied from.
                layer.forget_ids();
                told.done.put_back(&o.target, &layer.id);
            }
            if parts.all {
                // The stored selections came with the drawing they are of.
                told.done.put_back(&o.target, "");
            }
        }
        insert_by_sort_key(font, &data, new_glyphs)?;
        keep_all_own_values(p.command(), font, &before, &Along::Nothing)?;
        font.take_scans(&clip.scans);
        earlier.iter().for_each(|earlier| crate::kept_pages::bring_resting(font, earlier));
        Ok((notes, crate::image_carry::settle(font, &images)))
    })?;
    skipped.extend(notes);
    warnings.extend(left);
    let mut out = json!({"mode": mode, "glyphs": changed, "added": added, "baseGlyphs": with, "skipped": skipped});
    warnings.extend(set_aside(&with_backups));
    warn(&mut out, warnings);
    if let Some(scale) = scale {
        scale.report(&mut out);
    }
    Ok(out)
}
