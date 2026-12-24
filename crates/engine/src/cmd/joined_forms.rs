//! Rules for new joined forms: `glyph.addGlyphs` with `joins`. A form such as `beh-ar.init` is reached only when the feature
//! of its suffix changes the letter into it. The feature part is that of `glyph.makeAlternate`: a feature the font lacks, or
//! one it generates, is generated; one written by hand gets a rule, which is compiled first.

use glyphcraft_features::rules::edit;
use serde_json::json;

use super::glyph_alternate::{Letter, write_feature, written};
use crate::joined_letters::{POSITIONAL_SUFFIXES, forms};
use crate::{Result, Session};

/// The generated prefix that names the scripts of the font. All joining scripts but Arabic need it.
const SCRIPTS: &str = "Languagesystems";

/// Has the features lead to those of the glyphs `added` that are joined forms of a letter of the font. Returns a message for
/// each feature where that was refused: the glyphs are there all the same.
pub(super) fn lead_to(s: &mut Session, added: &[String]) -> Vec<String> {
    let mut refused = Vec::new();
    for tag in POSITIONAL_SUFFIXES {
        if let Err(e) = lead(s, tag, added) {
            refused.push(format!("the feature `{tag}` does not lead to the new forms: {e}"));
        }
    }
    refused
}

fn lead(s: &mut Session, tag: &str, added: &[String]) -> Result<()> {
    let font = s.font()?;
    let base_of = |form: &String| {
        let base = form.strip_suffix(tag)?.strip_suffix('.')?;
        let joins = |g: &glyphcraft_model::Glyph| g.export && g.unicodes.first().is_some_and(|c| !forms(*c).is_empty());
        (font.glyph(base).is_some_and(|g| joins(g)) && edit::letter(base).is_some()).then(|| base.to_string())
    };
    let mut pairs: Vec<(String, String)> = added.iter().filter_map(|form| Some((base_of(form)?, form.clone()))).collect();
    if pairs.is_empty() {
        return Ok(());
    }
    let now = written(s, tag)?;
    // What the feature does with a letter already stays as it is.
    pairs.retain(|(base, _)| !now.changes.contains(base));
    if pairs.is_empty() {
        return Ok(());
    }
    let letters: Vec<Letter> = pairs.iter().map(|(base, _)| Letter { from: base.clone(), base: base.clone() }).collect();
    let made: Vec<String> = pairs.into_iter().map(|(_, form)| form).collect();
    let new = write_feature(s, tag, now.in_prefix, &letters, &made)?;
    let named = s.font()?.features.prefixes.iter().any(|e| e.name == SCRIPTS || e.code.contains("languagesystem"));
    if new && !named {
        // Refused where the letters of the font call for no script of their own.
        let _ = s.execute("font.features.addPrefix", &json!({"name": SCRIPTS, "automatic": true}));
    }
    Ok(())
}
