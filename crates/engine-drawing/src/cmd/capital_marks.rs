//! The form of a mark for capitals, `acutecomb.case` (`glyph.addFormForCapitals`).
//!
//! A mark that is typed after a capital, and a capital that is built anew, take that form by its name. A capital that was
//! built before refers to the plain mark, so adding the form hands it over in the same undo step. The form begins as a
//! copy of the mark, with its anchors: until it is drawn otherwise no capital looks different. A form that was added empty is
//! handed over by whatever command draws it first (`glyphcraft_components::forms`).

use std::collections::HashMap;

use glyphcraft_components::compose::{is_mark, stands_as_capital};
use glyphcraft_components::forms::stands_in;
use glyphcraft_model::{Font, Glyph, MAX_NAME_LEN, Shape};
use serde_json::{Value, json};

use super::common::skip_locked;
use super::glyph_set::put_copies;
use super::*;
use crate::params::{Params, TargetKind as K};
use crate::{Result, Session};

const ID: &str = "glyph.addFormForCapitals";
const LABEL: &str = "Add Uppercase Form";
const SUFFIX: &str = ".case";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.addFormForCapitals",
            "Add Uppercase Form",
            [],
            None,
            "{glyphs: [names]} copies each mark, with everything but its code points, to NAME.case right after it, and has every capital that is built with the mark refer to the form instead: in every master and every intermediate, alternate or color layer, with its placement and settings kept. A mark without a drawing gets a form without one, and the capitals take that when it is drawn. Backup layers stay as they are, and so do locked capitals. Refused: a glyph that is no mark, an uppercase form itself, and a mark whose form is there → {glyphs: [forms], capitals: [names], skipped: [{glyph, reason}]}",
            has_doc,
            add_form_for_capitals
        )
        .targets(&[K::Glyphs]),
    ]
}

/// Whether a drawing of `glyph` that is no backup is built with one of the marks `forms` has a form for.
fn built_with(glyph: &Glyph, forms: &HashMap<String, String>) -> bool {
    let mut shapes = glyph.layers.iter().filter(|l| !l.is_backup_layer()).flat_map(|l| &l.shapes);
    shapes.any(|shape| matches!(shape, Shape::Component(c) if forms.contains_key(&c.glyph)))
}

fn hand_over(font: &mut Font, capitals: &[String], forms: &HashMap<String, String>) -> Result<()> {
    for name in capitals {
        let mut glyph = font.glyph_mut(name)?;
        for layer in glyph.layers.iter_mut().filter(|l| !l.is_backup_layer()) {
            for shape in &mut layer.shapes {
                if let Shape::Component(c) = shape
                    && let Some(form) = forms.get(&c.glyph)
                {
                    c.glyph.clone_from(form);
                }
            }
        }
    }
    Ok(())
}

fn add_form_for_capitals(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let font = s.doc()?.font.clone();
    let data = s.glyph_data()?;
    let marks = p.opt_glyphs("glyphs", &font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if marks.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let mut made: Vec<(String, String)> = Vec::with_capacity(marks.len());
    for mark in marks {
        if !is_mark(&font, &data, &mark) {
            return Err(p.bad(format!("`{mark}` is no mark")));
        }
        if mark.ends_with(SUFFIX) {
            return Err(p.bad(format!("`{mark}` is an uppercase form itself")));
        }
        let form = format!("{mark}{SUFFIX}");
        if form.len() > MAX_NAME_LEN {
            return Err(p.bad(format!("the name `{form}` is longer than {MAX_NAME_LEN} bytes")));
        }
        if font.glyph(&form).is_some() {
            return Err(p.bad(format!("the font has `{form}` already")));
        }
        made.push((mark, form));
    }
    // The copy of a mark without a drawing is no use yet: capitals take it once it is drawn (`glyphcraft_components::forms`).
    let forms: HashMap<String, String> = made.iter().filter(|(mark, _)| stands_in(&font, mark, mark)).cloned().collect();
    let built = font.glyphs.iter().filter(|g| built_with(g, &forms) && stands_as_capital(&font, &data, g));
    let mut capitals: Vec<String> = built.map(|g| g.name.clone()).collect();
    let skipped = skip_locked(&font, &mut capitals);
    s.edit(LABEL, |f| {
        put_copies(f, &data, &made)?;
        hand_over(f, &capitals, &forms)
    })?;
    let forms: Vec<&str> = made.iter().map(|(_, form)| form.as_str()).collect();
    Ok(json!({ "glyphs": forms, "capitals": capitals, "skipped": skipped }))
}
