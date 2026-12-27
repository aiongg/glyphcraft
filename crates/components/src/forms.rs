//! The forms of a mark that letters prefer to the plain one: `acutecomb.case` for capitals, `acutecomb.sc` for small
//! capitals, `acutecomb.narrow` on i.
//!
//! - A form without a drawing is not used: [`stands_in`]. A letter that is built keeps the plain mark until then
//!   ([`crate::compose`]).
//! - [`first_drawn`] finds the forms that a change made usable, by drawing them or by adding them with a drawing. Letters
//!   that have the plain mark take them in the same step ([`take`]), with its placement and settings. This happens once: the
//!   form is marked ([`FORM_TAKEN`]), and one that a letter had already is not new either. So a mark that is chosen by hand
//!   afterwards stays, also when the form is emptied and drawn again.

use std::collections::{HashMap, HashSet};

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::fc_keys::FORM_TAKEN;
use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use crate::compose::{components_for, is_mark, path_to, stands_as_capital};

/// The suffix of the forms for capitals.
const CAPITALS: &str = "case";

/// How much of a glyph is drawn in one master.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Drawing {
    Nothing,
    /// Open outlines only, as while the first outline is drawn.
    Begun,
    Whole,
}

/// What `glyph` draws in `master`, its components followed.
fn drawing(font: &Font, glyph: &str, master: &str) -> Drawing {
    let mut most = Drawing::Nothing;
    let mut seen: HashSet<&str> = HashSet::new();
    let mut open = vec![glyph];
    while let Some(name) = open.pop() {
        let Some(glyph) = font.glyph(name).filter(|g| seen.insert(g.name.as_str())) else { continue };
        for shape in glyph.layer(master).into_iter().flat_map(|l| &l.shapes) {
            match shape {
                Shape::Component(c) => open.push(&c.glyph),
                Shape::Path(p) if !p.closed => most = most.max(Drawing::Begun),
                _ => return Drawing::Whole,
            }
        }
    }
    most
}

/// Whether `form` can stand for `plain`: something is drawn in it, and in no master less than in `plain`.
pub fn stands_in(font: &Font, form: &str, plain: &str) -> bool {
    let mut some = false;
    font.masters.iter().all(|m| {
        let of_form = drawing(font, form, &m.id);
        some |= of_form > Drawing::Nothing;
        of_form >= drawing(font, plain, &m.id)
    }) && some
}

/// The one of `found`, names of glyphs from the most wanted form to the plain mark, that a letter is built with.
pub(crate) fn usable(font: &Font, found: Vec<String>) -> Option<String> {
    let plain = found.last()?.clone();
    found.into_iter().find(|form| *form == plain || stands_in(font, form, &plain))
}

/// The forms among `names`, glyphs that `new` draws more of than `old`, that can stand for their plain mark in `new` and could
/// not in `old`: by the name of the plain mark. Not those that letters could take before.
pub(crate) fn first_drawn<'n>(old: &Font, new: &Font, data: &GlyphData, names: impl Iterator<Item = &'n str>) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for form in names.filter(|name| seen.insert(name)) {
        let (plain, Some(_)) = data.split_suffix(form) else { continue };
        let there = new.glyph(plain).is_some() && is_mark(new, data, form) && is_mark(new, data, plain);
        let offered = |g: &Glyph| g.info.user_data.get(FORM_TAKEN).is_some();
        let used = || old.glyphs.iter().any(|g| kept_up(g).flat_map(parts).any(|part| part == form));
        let known = new.glyph(form).is_some_and(|g| offered(g)) || old.glyph(form).is_some_and(|_| stands_in(old, form, plain));
        if there && !known && stands_in(new, form, plain) && !used() {
            out.entry(plain.to_string()).or_default().push(form.to_string());
        }
    }
    out
}

fn parts(layer: &Layer) -> impl Iterator<Item = &str> {
    layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None })
}

/// The layers whose marks change: a backup keeps what it was.
fn kept_up(glyph: &Glyph) -> impl Iterator<Item = &Layer> {
    glyph.layers.iter().filter(|l| !l.is_backup_layer())
}

/// Whether `glyph`, which has the plain mark, is a letter that `form` is for.
fn is_for(font: &Font, data: &GlyphData, glyph: &Glyph, form: &str) -> bool {
    let suffix = data.split_suffix(form).1;
    let by_name = match suffix {
        Some(CAPITALS) => stands_as_capital(font, data, glyph),
        _ => suffix.is_some() && data.split_suffix(&glyph.name).1 == suffix,
    };
    by_name || components_for(font, data, &glyph.name).ok().flatten().is_some_and(|parts| parts.iter().any(|p| p == form))
}

/// Gives the letters that have a plain mark of `forms` ([`first_drawn`]) the form of it that is for them. Locked letters stay
/// as they are. Marks the forms, so that they are not given again.
pub(crate) fn take(font: &mut Font, data: &GlyphData, forms: &HashMap<String, Vec<String>>) {
    let mut plans: Vec<(String, HashMap<String, String>)> = Vec::new();
    for glyph in font.glyphs.iter().filter(|g| !g.info.locked) {
        let plain: HashSet<&str> = kept_up(glyph).flat_map(parts).filter(|part| forms.contains_key(*part)).collect();
        if plain.is_empty() || is_mark(font, data, &glyph.name) {
            continue;
        }
        let of_glyph = plain.into_iter().filter_map(|plain| {
            let mut for_it = forms.get(plain)?.iter();
            let form = for_it.find(|form| is_for(font, data, glyph, form) && path_to(font, form, &glyph.name).is_none())?;
            Some((plain.to_string(), form.clone()))
        });
        let of_glyph: HashMap<String, String> = of_glyph.collect();
        if !of_glyph.is_empty() {
            plans.push((glyph.name.clone(), of_glyph));
        }
    }
    for form in forms.values().flatten() {
        if let Ok(mut glyph) = font.glyph_mut(form) {
            glyph.info.user_data.0.insert(FORM_TAKEN, Value::Number(Number::int(1)));
        }
    }
    for (name, forms) in plans {
        let Ok(mut glyph) = font.glyph_mut(&name) else { continue };
        for shape in glyph.layers.iter_mut().filter(|l| !l.is_backup_layer()).flat_map(|l| &mut l.shapes) {
            if let Shape::Component(c) = shape
                && let Some(form) = forms.get(&c.glyph)
            {
                c.glyph.clone_from(form);
            }
        }
    }
}
