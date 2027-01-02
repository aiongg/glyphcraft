//! 7.1.8: an export in which the forms of one language are the normal ones. It is written down as two entries: *Rename Glyphs*
//! lets the letters and their forms trade places, *Remove Glyphs* leaves out what stands in the place of the forms then.

use egui::Ui;
use glyphcraft_kit::controls::{button, icon_button, pick};
use glyphcraft_kit::engine::features::auto::split_locl;
use glyphcraft_kit::engine::fontinfo::value::lines;
use glyphcraft_kit::engine::model::{Font, Instance, Params};
use glyphcraft_kit::{Cx, Value, all_unsorted, json};
use glyphcraft_widgets::fields::SEVERAL;
use glyphcraft_widgets::form::{row, warn};

use crate::exports::{KEEP, REMOVE, add_step, places_of};
use crate::languages;
use crate::sheet::{Hand, aside, batch, row_step};

/// The entry of the search behind **+**.
pub const LANGUAGE: &str = "language";
pub const RENAME: &str = "Rename Glyphs";

/// The letters of the font that have a form for a language: the name of the letter, that of the form, and the language.
pub fn forms(font: &Font) -> impl Iterator<Item = (String, &str, &str)> {
    let marked = font.glyphs.iter().filter(|glyph| glyph.name.contains(".locl"));
    marked
        .filter_map(|glyph| split_locl(&glyph.name).map(|(letter, tag)| (letter, glyph.name.as_str(), tag)))
        .filter(|(letter, ..)| font.glyph(letter).is_some())
}

/// Whether the font has forms for a language.
pub fn any(font: &Font) -> bool {
    forms(font).next().is_some()
}

/// The names of the glyphs that an export for `tag` leaves out.
fn patterns(tag: &str) -> [String; 2] {
    [format!("*.locl{tag}"), format!("*.locl{tag}.*")]
}

/// Whether a line of *Remove Glyphs* is one of [`patterns`].
pub fn is_left_out(line: &str) -> bool {
    let own = line.strip_prefix("*.locl").map(|rest| rest.strip_suffix(".*").unwrap_or(rest));
    own.is_some_and(|tag| !tag.is_empty() && tag.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
}

fn list<'a>(params: &'a Params, name: &str) -> Vec<&'a str> {
    params.get(name).and_then(lines).unwrap_or_default()
}

/// The form and the letter of a line that lets the two trade places, and the language of the form.
fn traded(line: &str) -> Option<(&str, &str, &str)> {
    let (form, letter) = line.split_once('=')?;
    let (form, letter) = (form.trim(), letter.trim());
    split_locl(form).filter(|(base, _)| base == letter).map(|(_, tag)| (form, letter, tag))
}

/// The language an export is for.
fn language(params: &Params) -> Option<&str> {
    list(params, RENAME).into_iter().find_map(|line| traded(line).map(|(.., tag)| tag))
}

/// Whether all these exports are for one language.
pub fn speaks(exports: &[&Instance]) -> bool {
    let mut all = exports.iter().map(|export| language(&export.params));
    all.next().flatten().is_some_and(|first| all.all(|other| other == Some(first)))
}

/// What the language of an export adds to *Remove Glyphs*.
pub fn left_out(params: &Params) -> Vec<String> {
    language(params).map(|tag| patterns(tag).to_vec()).unwrap_or_default()
}

#[derive(Default)]
pub struct Regional {
    /// The exports a language is being chosen for.
    asked: Option<Value>,
    /// The languages of the font, and the number of forms the language on show has, for one state of the font.
    known: Option<(u64, u64, Vec<(String, usize)>)>,
}

impl Regional {
    /// Shows the row for exports without a language.
    pub fn ask(&mut self, of: &Value) {
        self.asked = Some(of.clone());
    }

    /// The row of the chosen exports, where one has a language or gets one. `true` when it stands there.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, font: &Font, chosen: &[&Instance]) -> bool {
        let mut seen = chosen.iter().map(|export| language(&export.params));
        let first = seen.next().flatten();
        let same = seen.all(|other| other == first);
        self.asked.take_if(|asked| *asked != *of || first.is_some());
        if same && first.is_none() && self.asked.is_none() {
            return false;
        }
        let known = self.known(cx, font).to_vec();
        let mut tags: Vec<&str> = known.iter().map(|(tag, _)| tag.as_str()).collect();
        // The forms may be gone from the font.
        tags.extend(first.filter(|first| !known.iter().any(|(tag, _)| tag == first)));
        let mut names: Vec<String> = tags.iter().map(|tag| languages::name(tag).to_owned()).collect();
        let now = tags.iter().position(|tag| same && Some(*tag) == first).unwrap_or_else(|| {
            names.push(if same { "Choose a Language" } else { SEVERAL }.to_owned());
            tags.len()
        });
        let mut to = None;
        row(ui, "Language", |ui| {
            if let Some(tag) = pick(ui, "Language", now, &all_unsorted(&names), 220.0).filter(|which| *which != now).and_then(|which| tags.get(which))
            {
                to = Some(Some((*tag).to_owned()));
            }
            if icon_button(ui, "minus", "Remove", true) {
                to = Some(None);
            }
        });
        if let Some(tag) = first.filter(|_| same) {
            let count = known.iter().find(|(of, _)| of == tag).map_or(0, |(_, count)| *count);
            let has =
                chosen.iter().map(|export| list(&export.params, RENAME).into_iter().filter(|line| traded(line).is_some()).count()).min().unwrap_or(0);
            let forms = |count: usize| if count == 1 { "1 form".to_owned() } else { format!("{count} forms") };
            if has == count {
                aside(ui, &format!("{} in the place of the normal ones.", forms(count)));
            } else {
                warn(ui, &format!("The font has {} for this language, the export {has}.", forms(count)));
                row(ui, "", |ui| {
                    if button(ui, "Take Them All") {
                        to = Some(Some(tag.to_owned()));
                    }
                });
            }
        }
        if let Some(tag) = to {
            self.asked = None;
            set(cx, hand, of, tag);
        }
        true
    }

    fn known(&mut self, cx: &Cx<'_>, font: &Font) -> &[(String, usize)] {
        let now = cx.doc().map(|doc| (doc.id, doc.revision)).unwrap_or_default();
        if self.known.as_ref().is_none_or(|(id, revision, _)| (*id, *revision) != now) {
            let mut all: Vec<(String, usize)> = Vec::new();
            for (.., tag) in forms(font) {
                match all.iter_mut().find(|(known, _)| known == tag) {
                    Some((_, count)) => *count = count.saturating_add(1),
                    None => all.push((tag.to_owned(), 1)),
                }
            }
            all.sort_by(|a, b| languages::name(&a.0).cmp(languages::name(&b.0)));
            self.known = Some((now.0, now.1, all));
        }
        self.known.as_ref().map(|(.., all)| all.as_slice()).unwrap_or_default()
    }
}

/// Gives exports a language, another one, or none.
fn set(cx: &Cx<'_>, hand: &Hand, of: &Value, tag: Option<String>) {
    let of = places_of(of);
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let new: Vec<String> = match &tag {
            Some(tag) => forms(font).filter(|(.., of)| of == tag).map(|(letter, form, _)| format!("{form}={letter}")).collect(),
            None => Vec::new(),
        };
        let mut steps = Vec::new();
        for (at, export) in of.iter().filter_map(|at| Some((json!(at), font.instances.get(*at)?))) {
            let rest = |name: &str, own: &dyn Fn(&str) -> bool| -> Vec<String> {
                list(&export.params, name).into_iter().filter(|line| !own(line)).map(str::to_owned).collect()
            };
            let mut renamed = rest(RENAME, &|line| traded(line).is_some());
            renamed.extend(new.iter().cloned());
            let mut removed = rest(REMOVE, &is_left_out);
            // With only some glyphs in the export, the forms are not among them anyway.
            if let Some(tag) = tag.as_ref().filter(|_| !new.is_empty() && export.params.get(KEEP).is_none()) {
                removed.extend(patterns(tag));
            }
            for (key, value) in [(RENAME, renamed), (REMOVE, removed)] {
                if list(&export.params, key).iter().copied().eq(value.iter().map(String::as_str)) {
                    continue;
                }
                if export.params.get(key).is_some() {
                    steps.push(row_step("instance", &at, key, json!({"kind": "remove"})));
                }
                if !value.is_empty() {
                    steps.push(add_step(&at, key, json!(value)));
                }
            }
        }
        batch(session, "Language of the Export", steps)
    });
}
