//! Letters that keep their dot under a mark above: i, j and the others Unicode calls soft-dotted (rows `font.features.softDotted`,
//! `font.features.takeDotsOff` in `spec/inventory/19-places-marks.toml`).
//!
//! The generated `ccmp` puts the form without a dot before every mark above the font has. Code written by hand may do so
//! for the marks it names and leave out one that was added later. The repair leaves that code as it is and has the
//! generated entry stand after it, so that it finds what the other left.

use glyphcraft_features::auto::{self, AutoContext, LacksForm, SoftDottedLetter};
use glyphcraft_features::{EntryKind, EntryRef, FeatureError, MAX_ENTRIES};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet};
use serde_json::{Value, json};

use super::features::{auto_context, entry_count, feature_error};
use super::features_rules_edit::{accept, store};
use super::glyph_alternate::follow;
use super::*;
use crate::params::Params;
use crate::{Result, Session};

pub use glyphcraft_features::auto::is_soft_dotted;

const QUERY: &str = "font.features.softDotted";
const ID: &str = "font.features.takeDotsOff";
const LABEL: &str = "Take the Dots Off";
const TAG: &str = "ccmp";
/// The canonical combining class of the marks above.
const ABOVE: u8 = 230;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.features.softDotted",
            "Letters That Lose Their Dot",
            [],
            None,
            "{} the letters of the font whose dot goes under a mark above (i, j and the others Unicode calls soft-dotted), with what the generated ccmp feature puts for each, or what the font lacks for that; `undrawn` is a glyph of the form that is empty. `repair` says whether font.features.takeDotsOff would change the features → {letters: [{glyph, form: [glyphs]|null, lacks: {name, unicode?}|null, undrawn: glyph|null}], repair: bool}",
            has_doc,
            soft_dotted
        ),
        cmd!(
            "font.features.takeDotsOff",
            "Take the Dots Off",
            [],
            None,
            "{} has i, j and the other soft-dotted letters lose their dot before every mark above of the font: the generated ccmp entry is brought up to date and turned on, or added, after one written by hand if there is one. Code written by hand stays as it is, and generated aalt and Languagesystems follow. Refused: no letter has a form without its dot, the font has no mark above, a form that is needed is not drawn, and code that would not compile any more → {changed: bool, added: bool (the entry is new), index: position of the entry among the features|null}",
            has_doc,
            take_dots_off
        ),
    ]
}

/// Whether a drawing of `glyph` is empty, or it has none.
pub fn is_undrawn(font: &Font, glyph: &str) -> bool {
    let Some(glyph) = font.glyph(glyph) else { return true };
    let mut drawings = font.masters.iter().filter_map(|m| glyph.layer(&m.id)).peekable();
    drawings.peek().is_none() || drawings.any(|layer| layer.shapes.is_empty())
}

/// The first glyph that would stand empty in place of `letter`, which is drawn.
fn undrawn<'l>(font: &Font, letter: &'l SoftDottedLetter) -> Option<&'l String> {
    let form = letter.without_dot.as_ref().ok()?;
    form.iter().find(|name| is_undrawn(font, name)).filter(|_| !is_undrawn(font, &letter.glyph))
}

/// The entries with the generated ccmp up to date.
struct Plan {
    next: Features,
    index: usize,
    added: bool,
}

/// `None` when the generated entry is there, turned on and up to date, or would hold nothing.
fn plan(features: &Features, cx: &AutoContext) -> std::result::Result<Option<Plan>, FeatureError> {
    let entries = &features.features;
    let there = entries.iter().position(|e| e.name == TAG && e.automatic);
    let index = there.unwrap_or_else(|| {
        let by_hand = entries.iter().rposition(|e| e.name == TAG);
        by_hand.map_or_else(|| auto::place_of(entries, EntryKind::Feature, TAG), |at| at.saturating_add(1))
    });
    let mut next = features.clone();
    if there.is_none() {
        next.features.insert(index.min(entries.len()), Snippet { name: TAG.into(), automatic: true, ..Snippet::default() });
    }
    let mut next = auto::update_entry(&next, EntryRef { kind: EntryKind::Feature, index }, cx)?;
    let Some(entry) = next.features.get_mut(index) else { return Ok(None) };
    if entry.code.trim().is_empty() {
        return Ok(None);
    }
    entry.disabled = false;
    Ok((next != *features).then_some(Plan { next, index, added: there.is_none() }))
}

/// Why nothing can take the dots off, if nothing can.
fn in_the_way(font: &Font, cx: &AutoContext, data: &GlyphData, letters: &[SoftDottedLetter]) -> Option<String> {
    let above = |g: &auto::AutoGlyph| g.codepoints.first().is_some_and(|c| data.canonical_combining_class(*c) == ABOVE);
    if letters.iter().all(|l| l.without_dot.is_err()) {
        return Some("no letter of the font has a form without its dot".into());
    }
    if !cx.glyphs().iter().any(above) {
        return Some("the font has no mark above".into());
    }
    let empty = letters.iter().find_map(|l| Some((l, undrawn(font, l)?)));
    empty.map(|(letter, form)| format!("`{form}` is not drawn, and it would stand in place of `{}`", letter.glyph))
}

fn soft_dotted(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new(QUERY, raw)?;
    let cx = auto_context(s, &p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let letters = auto::soft_dotted_letters(&cx);
    let repair = in_the_way(font, &cx, &data, &letters).is_none() && plan(&font.features, &cx).map_err(|e| feature_error(&p, e))?.is_some();
    let list: Vec<Value> = letters
        .iter()
        .map(|letter| {
            let lacks = letter.without_dot.as_ref().err().map(|lacks| match lacks {
                LacksForm::Character(c) => json!({"name": data.nice_name(*c), "unicode": format!("{c:04X}")}),
                LacksForm::Glyph(name) => json!({ "name": name }),
            });
            json!({"glyph": letter.glyph, "form": letter.without_dot.as_ref().ok(), "lacks": lacks, "undrawn": undrawn(font, letter)})
        })
        .collect();
    Ok(json!({ "letters": list, "repair": repair }))
}

fn take_dots_off(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new(ID, raw)?;
    let cx = auto_context(s, &p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    if let Some(why) = in_the_way(font, &cx, &data, &auto::soft_dotted_letters(&cx)) {
        return Err(p.bad(why));
    }
    let Some(Plan { next, index, added }) = plan(&font.features, &cx).map_err(|e| feature_error(&p, e))? else {
        let at = font.features.features.iter().position(|e| e.name == TAG && e.automatic);
        return Ok(json!({"changed": false, "added": false, "index": at}));
    };
    if entry_count(&next) > MAX_ENTRIES {
        return Err(p.bad(format!("the font already has {MAX_ENTRIES} prefixes, classes and features")));
    }
    accept(s, &p, &next, &[], "the code that takes the dots off does not compile")?;
    s.one_step(LABEL, |s| {
        store(s, LABEL, next)?;
        follow(s, TAG).map_err(|e| super::info_edit_row::step_error(&p, e))
    })?;
    Ok(json!({"changed": true, "added": added, "index": index}))
}
