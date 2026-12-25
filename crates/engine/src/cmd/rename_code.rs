//! `updateFeatureCode`: a rename followed into the font's feature code
//! ([`glyphcraft_features::rename`]), for the commands that rename glyphs, feature entries and
//! number values.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::rename::{CodeUses, Scope, Subject, glyphs_in_files, rename_in_code};
use glyphcraft_features::{EntryKind, EntryRef};
use glyphcraft_model::{Features, Font, GlyphReference, RenameReport};
use serde_json::{Value, json};

use crate::params::Params;
use crate::{EngineError, Result};

/// The option of every command that renames something feature code can name.
pub(super) const PARAM: &str = "updateFeatureCode";

/// The code the option asks to rewrite: the hand-written code, or none.
pub(super) fn scope(p: &Params) -> Result<Scope> {
    Ok(if p.bool_or(PARAM, false)? { Scope::HandWritten } else { Scope::Nothing })
}

/// [`rename_in_code`], with a refusal as a parameter error of `command`.
pub(super) fn follow(command: &str, font: &mut Font, subject: &Subject, scope: Scope) -> Result<CodeUses> {
    rename_in_code(font, subject, scope).map_err(|message| EngineError::BadParams { command: command.into(), message })
}

/// Runs `rename`, which renames the glyphs `pairs` of `font`, and follows it into the feature code
/// `scope` asks for. With [`Scope::Nothing`] the report is the model's, which finds old names in
/// the code as plain text. `files` are the texts of the included files ([`crate::include_files::texts`]), which are not
/// rewritten: the report lists those that name an old glyph as still using it. `font` may be left half changed when this fails.
pub(super) fn glyphs(
    command: &str,
    font: &mut Font,
    pairs: &[(String, String)],
    scope: Scope,
    files: &[(String, Arc<str>)],
    rename: impl FnOnce(&mut Font) -> Result<RenameReport>,
) -> Result<RenameReport> {
    let map: HashMap<&str, &str> = pairs.iter().filter(|(a, b)| a != b).map(|(a, b)| (a.as_str(), b.as_str())).collect();
    if map.is_empty() {
        return rename(font);
    }
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let known: HashSet<&str> = names.iter().map(String::as_str).collect();
    let in_files = glyphs_in_files(files.iter().map(|(name, text)| (name.as_str(), &**text)), &known, &map);
    if scope == Scope::Nothing {
        let mut report = rename(font)?;
        report.still_used.extend(in_files);
        return Ok(report);
    }
    // Out of the model's sight, which would report the names in the code as still used.
    let features = std::mem::take(&mut font.features);
    let mut report = rename(font)?;
    font.features = features;
    let uses = follow(command, font, &Subject::Glyphs { known: &known, map: &map }, scope)?;
    report.updated.extend(uses.updated);
    let mut still_used = uses.still_used;
    still_used.append(&mut report.still_used);
    still_used.extend(in_files);
    report.still_used = still_used;
    Ok(report)
}

/// Where the feature code written by hand names one of `glyphs`, as [`rename_in_code`] says it. Update writes the
/// automatic entries again without them.
pub(super) fn named_by_hand(font: &Font, glyphs: &HashSet<&str>) -> Vec<GlyphReference> {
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
pub(super) fn lost_classes_by_hand(font: &Font, new: &Features) -> Vec<GlyphReference> {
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

/// `[{name, place}]`.
pub(super) fn references(list: &[GlyphReference]) -> Value {
    Value::Array(list.iter().map(|x| json!({"name": x.name, "place": x.place})).collect())
}
