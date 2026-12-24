//! `updateFeatureCode`: a rename followed into the font's feature code
//! ([`glyphcraft_features::rename`]), for the commands that rename glyphs, feature entries and
//! number values.

use std::collections::{HashMap, HashSet};

use glyphcraft_features::rename::{CodeUses, Scope, Subject, rename_in_code};
use glyphcraft_model::{Font, GlyphReference, RenameReport};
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
/// the code as plain text. `font` may be left half changed when this fails.
pub(super) fn glyphs(
    command: &str,
    font: &mut Font,
    pairs: &[(String, String)],
    scope: Scope,
    rename: impl FnOnce(&mut Font) -> Result<RenameReport>,
) -> Result<RenameReport> {
    let map: HashMap<&str, &str> = pairs.iter().filter(|(a, b)| a != b).map(|(a, b)| (a.as_str(), b.as_str())).collect();
    if scope == Scope::Nothing || map.is_empty() {
        return rename(font);
    }
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let known: HashSet<&str> = names.iter().map(String::as_str).collect();
    // Out of the model's sight, which would report the names in the code as still used.
    let features = std::mem::take(&mut font.features);
    let mut report = rename(font)?;
    font.features = features;
    let uses = follow(command, font, &Subject::Glyphs { known: &known, map: &map }, scope)?;
    report.updated.extend(uses.updated);
    let mut still_used = uses.still_used;
    still_used.append(&mut report.still_used);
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

/// `[{name, place}]`.
pub(super) fn references(list: &[GlyphReference]) -> Value {
    Value::Array(list.iter().map(|x| json!({"name": x.name, "place": x.place})).collect())
}
