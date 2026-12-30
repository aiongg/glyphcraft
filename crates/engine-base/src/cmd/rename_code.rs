//! `updateFeatureCode`: a rename followed into the font's feature code
//! ([`glyphcraft_features::rename`]), for the commands that rename glyphs, feature entries and
//! number values.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::include_files::Included;
use glyphcraft_features::per_master::{MasterCode, master_code};
use glyphcraft_features::rename::{CodeUses, Scope, Subject, glyphs_in_file, rename_in_code};
use glyphcraft_features::{EntryKind, EntryRef};
use glyphcraft_model::{Features, Font, GlyphReference, RenameReport};
use glyphcraft_spacing::kerning::GroupSide;
use serde_json::{Map, Value, json};

use crate::params::Params;
use crate::{EngineError, Result};

/// The option of every command that renames something feature code can name.
pub(super) const PARAM: &str = "updateFeatureCode";

/// The code a rename of glyphs rewrites: the code written by hand, unless the option says no. Without the option it is
/// `usual`: whether the other references follow.
pub fn glyph_scope(p: &Params, usual: bool) -> Result<Scope> {
    Ok(if p.bool_or(PARAM, usual)? { Scope::HandWritten } else { Scope::Nothing })
}

/// The code the option asks to rewrite when an entry or a number is renamed: the code written by hand, or none.
pub fn scope(p: &Params) -> Result<Scope> {
    Ok(if p.bool_or(PARAM, false)? { Scope::HandWritten } else { Scope::Nothing })
}

/// [`rename_in_code`], with a refusal as a parameter error of `command`.
pub fn follow(command: &str, font: &mut Font, subject: &Subject, scope: Scope) -> Result<CodeUses> {
    rename_in_code(font, subject, scope).map_err(|message| EngineError::BadParams { command: command.into(), message })
}

/// Runs `rename`, which renames the glyphs `pairs` of `font`, and follows it into the feature code
/// `scope` asks for. With [`Scope::Nothing`] the report is the model's, which finds old names in
/// the code as plain text. `files` are the included files ([`crate::include_files::for_rename`]): each that can be written
/// gets its new text in [`Included::renamed`] unless the scope is [`Scope::Nothing`], and the report lists what the others
/// name as still used. `font` may be left half changed when this fails.
pub fn glyphs(
    command: &str,
    font: &mut Font,
    pairs: &[(String, String)],
    scope: Scope,
    files: &mut [Included],
    rename: impl FnOnce(&mut Font) -> Result<RenameReport>,
) -> Result<RenameReport> {
    let map: HashMap<&str, &str> = pairs.iter().filter(|(a, b)| a != b).map(|(a, b)| (a.as_str(), b.as_str())).collect();
    if map.is_empty() {
        return rename(font);
    }
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let known: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut in_files = CodeUses::default();
    for file in files {
        let write = file.writable && scope != Scope::Nothing;
        file.renamed = glyphs_in_file(&file.name, &file.text, &known, &map, write, &mut in_files).map(Arc::from);
    }
    if scope == Scope::Nothing {
        let mut report = rename(font)?;
        report.still_used.extend(in_files.still_used);
        return Ok(report);
    }
    // Out of the model's sight, which would report the names in the code as still used.
    let features = std::mem::take(&mut font.features);
    let mut report = rename(font)?;
    font.features = features;
    let uses = follow(command, font, &Subject::Glyphs { known: &known, map: &map }, scope)?;
    report.updated.extend(uses.updated);
    report.updated.extend(in_files.updated);
    let mut still_used = uses.still_used;
    still_used.append(&mut report.still_used);
    still_used.extend(in_files.still_used);
    report.still_used = still_used;
    Ok(report)
}

/// Where the feature code written by hand names one of `glyphs`, as [`rename_in_code`] says it. Update writes the
/// automatic entries again without them.
pub fn named_by_hand(font: &Font, glyphs: &HashSet<&str>) -> Vec<GlyphReference> {
    let known: HashSet<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
    // Found by a rename in a copy, to names that no glyph has.
    let mut end = String::from(".gone");
    while known.iter().any(|name| name.ends_with(&end)) {
        end.push('_');
    }
    let gone: Vec<(&str, String)> = glyphs.iter().map(|name| (*name, format!("{name}{end}"))).collect();
    let map: HashMap<&str, &str> = gone.iter().map(|(name, to)| (*name, to.as_str())).collect();
    let subject = Subject::Glyphs { known: &known, map: &map };
    match rename_in_code(&mut font.clone(), &subject, Scope::HandWritten) {
        Ok(uses) => uses.updated,
        // Code too long to rewrite is still read.
        Err(_) => rename_in_code(&mut font.clone(), &subject, Scope::Nothing).map(|uses| uses.still_used).unwrap_or_default(),
    }
}

/// Where the hand-written code of `font` names a generated class that `new`, the code written anew, no longer has; the
/// name is the class with its `@`.
pub fn lost_classes_by_hand(font: &Font, new: &Features) -> Vec<GlyphReference> {
    let mut out = Vec::new();
    let lost = font.features.classes.iter().filter(|c| c.automatic && !new.classes.iter().any(|n| n.name == c.name));
    for class in lost {
        // The hand-written entries and this class, which is renamed in a copy to find its uses.
        let mut probe = font.clone();
        let features = Arc::make_mut(&mut probe.features);
        features.classes.retain(|c| !c.automatic || c.name == class.name);
        features.prefixes.retain(|e| !e.automatic);
        features.features.retain(|e| !e.automatic);
        let Some(index) = features.classes.iter().position(|c| c.name == class.name) else { continue };
        let bare = class.name.strip_prefix('@').unwrap_or(&class.name);
        let to = format!("{bare}.gone");
        let subject = Subject::Entry { entry: EntryRef { kind: EntryKind::Class, index }, to: &to };
        let Ok(uses) = rename_in_code(&mut probe, &subject, Scope::HandWritten) else { continue };
        let found = uses.updated.into_iter().chain(uses.still_used);
        out.extend(found.map(|u| GlyphReference { name: format!("@{bare}"), place: u.place }));
    }
    out
}

/// Follows a change of the kerning groups of `side` since `before` into the code written by hand, which names a group as
/// `@MMK_L_A` (the right groups) or `@MMK_R_A` (the left ones). `renamed` is a group whose name the command changed or that
/// it joined to another. Of the other groups that lost their last glyph, one whose glyphs are together in a group with a
/// new name counts as renamed; for the rest the code is only reported, as still using them.
pub fn kerning_groups(command: &str, font: &mut Font, before: &Font, side: GroupSide, renamed: Option<(&str, &str)>) -> Result<CodeUses> {
    let prefix = match side {
        GroupSide::Right => "MMK_L_",
        GroupSide::Left => "MMK_R_",
        // Feature code has no classes of these.
        GroupSide::Top | GroupSide::Bottom => return Ok(CodeUses::default()),
    };
    let mut uses = CodeUses::default();
    if !may_name_a_kerning_group(font) {
        return Ok(uses);
    }
    let there: HashSet<&str> = font.glyphs.iter().filter_map(|g| side.of(&g.kern_groups)).collect();
    let existed: HashSet<&str> = before.glyphs.iter().filter_map(|g| side.of(&g.kern_groups)).collect();
    // Each group that went, and the groups its glyphs are in now.
    let mut gone: BTreeMap<String, HashSet<Option<String>>> = BTreeMap::new();
    for glyph in before.glyphs.iter() {
        let Some(group) = side.of(&glyph.kern_groups).filter(|group| !there.contains(group)) else { continue };
        let Some(now) = font.glyph(&glyph.name) else { continue };
        gone.entry(group.to_string()).or_default().insert(side.of(&now.kern_groups).map(str::to_string));
    }
    let mut changes: Vec<(String, Option<String>)> = renamed.iter().map(|(from, to)| (from.to_string(), Some(to.to_string()))).collect();
    for (group, now) in gone {
        if renamed.is_some_and(|(from, _)| from == group) {
            continue;
        }
        let one = now.iter().next().cloned().flatten().filter(|to| now.len() == 1 && !existed.contains(to.as_str()));
        changes.push((group, one));
    }
    for (from, to) in changes {
        let (from, scope) = (format!("{prefix}{from}"), if to.is_some() { Scope::HandWritten } else { Scope::Nothing });
        let to = format!("{prefix}{}", to.as_deref().unwrap_or(".gone"));
        let found = follow(command, font, &Subject::Class { from: &from, to: &to }, scope)?;
        let named = |list: Vec<GlyphReference>| list.into_iter().map(|u| GlyphReference { name: format!("@{}", u.name), place: u.place });
        uses.updated.extend(named(found.updated));
        uses.still_used.extend(named(found.still_used));
    }
    Ok(uses)
}

/// False when no code of `font` can name a kerning group, so that none needs to be read for it.
fn may_name_a_kerning_group(font: &Font) -> bool {
    let features = &font.features;
    let entries = features.prefixes.iter().chain(&features.classes).chain(&features.features);
    entries.into_iter().any(|e| e.code.contains("MMK_"))
        || font.instances.iter().any(|i| !i.params.0.is_empty())
        || font.masters.iter().any(|m| matches!(master_code(font, m), MasterCode::Own(_)))
}

/// Adds `updated` and `stillUsed` to the answer of a command that changed kerning groups, each where there is something to say, after what it
/// holds already.
pub fn tell(out: &mut Map<String, Value>, uses: &CodeUses) {
    for (key, list) in [("updated", &uses.updated), ("stillUsed", &uses.still_used)] {
        if list.is_empty() {
            continue;
        }
        match (references(list), out.get_mut(key)) {
            (Value::Array(more), Some(Value::Array(told))) => told.extend(more),
            (more, _) => {
                out.insert(key.into(), more);
            }
        }
    }
}

/// `[{name, place}]`.
pub fn references(list: &[GlyphReference]) -> Value {
    Value::Array(list.iter().map(|x| json!({"name": x.name, "place": x.place})).collect())
}
