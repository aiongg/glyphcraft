//! 23.2.5 Rename Glyphs: replaces a part of many names, and shows every new name before.

use std::collections::{HashMap, HashSet};

use glyphcraft_glyphquery::Replacement;
use glyphcraft_kit::controls::check;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::dialog::{groups_apart, rows_apart};
use glyphcraft_kit::engine::model::{Font, MAX_NAME_LEN};
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, gap, json};
use glyphcraft_widgets::acting::{left_behind, targets};
use glyphcraft_widgets::blocks::{Change, Changes, grouped};
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;

use super::wrong_name;

/// What is typed and ticked.
#[derive(Clone, PartialEq)]
struct Wish {
    find: String,
    replace: String,
    case: bool,
    regex: bool,
}

pub struct Rename {
    wish: Wish,
    cursor: Cursor,
    /// What the names were worked out for: the font, its state and the wish.
    of: Option<(u64, u64, Wish)>,
    preview: Preview,
}

impl Default for Rename {
    fn default() -> Rename {
        let wish = Wish { find: String::new(), replace: String::new(), case: true, regex: false };
        Rename { wish, cursor: Cursor::default(), of: None, preview: Preview::default() }
    }
}

#[derive(Default)]
struct Preview {
    /// The glyphs that get another name, those that can't have it first; without any, all it is about. Where nothing can be
    /// replaced, one row says why.
    rows: Vec<Change>,
    /// How many get another name, and how many of them can't.
    changed: usize,
    wrong: usize,
}

/// The last words of a complaint about a regular expression. Before them it repeats the expression and points into it.
fn short(complaint: &str) -> String {
    let words = complaint.rsplit("error: ").next().unwrap_or(complaint).trim();
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The names as `edit.findAndReplace` changes them. It refuses all of them when one can't be had, and says so only for the
/// first few.
fn preview(font: &Font, names: &[String], wish: &Wish) -> Result<Preview, String> {
    let Wish { find, replace, case, regex } = wish;
    if find.len().max(replace.len()) > MAX_NAME_LEN {
        return Err(format!("A name has at most {MAX_NAME_LEN} letters"));
    }
    let pattern = match (find.is_empty(), *regex) {
        (true, _) => None,
        (false, true) => Some(Replacement::new(find, replace, !case).map_err(|e| short(&e.to_string()))?),
        (false, false) => Some(Replacement::literal(find, replace, !case).map_err(|e| e.to_string())?),
    };
    let new = |old: &str| pattern.as_ref().map_or_else(|| format!("{old}{replace}"), |pattern| pattern.apply(old));
    let named: Vec<(&String, String)> = names.iter().map(|old| (old, new(old))).filter(|(old, new)| *old != new).collect();
    let changed = named.len();
    if named.is_empty() {
        let rows = names.iter().map(|old| Change { from: old.clone(), ..Change::default() }).collect();
        return Ok(Preview { rows, ..Preview::default() });
    }
    // A name can be taken over from a glyph that gives it up.
    let leaving: HashSet<&str> = named.iter().map(|(old, _)| old.as_str()).collect();
    let staying: HashSet<&str> = font.glyphs.iter().map(|glyph| glyph.name.as_str()).filter(|name| !leaving.contains(name)).collect();
    let mut wanted: HashMap<&str, usize> = HashMap::new();
    for (_, new) in &named {
        *wanted.entry(new).or_default() += 1;
    }
    let wrong = |old: &str, new: &str| {
        let exports = font.glyph(old).is_none_or(|glyph| glyph.export);
        if let Some(wrong) = wrong_name(new, exports) {
            Some(wrong)
        } else if staying.contains(new) {
            Some("in the font".to_owned())
        } else {
            wanted.get(new).is_some_and(|count| *count > 1).then(|| "twice".to_owned())
        }
    };
    let change = |(old, new): &(&String, String)| Change { from: (*old).clone(), to: Some(new.clone()), wrong: wrong(old, new) };
    let mut rows: Vec<Change> = named.iter().map(change).collect();
    rows.sort_by_key(|row| row.wrong.is_none());
    let wrong = rows.iter().filter(|row| row.wrong.is_some()).count();
    Ok(Preview { rows, changed, wrong })
}

impl Rename {
    /// Works the names out again when the font or what is typed is another.
    fn look(&mut self, cx: &Cx<'_>) -> bool {
        let Some((doc, font)) = cx.doc().zip(cx.font()) else { return false };
        if self.of.as_ref().is_some_and(|(id, revision, wish)| (*id, *revision) == (doc.id, doc.revision) && *wish == self.wish) {
            return false;
        }
        let mut names = targets(cx);
        if names.is_empty() {
            names = font.glyphs.iter().map(|glyph| glyph.name.clone()).collect();
        }
        self.preview = preview(font, &names, &self.wish).unwrap_or_else(|problem| {
            let rows = vec![Change { wrong: Some(problem), ..Change::default() }];
            Preview { rows, ..Preview::default() }
        });
        self.of = Some((doc.id, doc.revision, self.wish.clone()));
        true
    }

    fn can_rename(&self) -> bool {
        self.preview.changed > 0 && self.preview.wrong == 0
    }
}

impl Part for Rename {
    fn room(&self) -> Room {
        Room::Size([424.0, 300.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Wish { find, replace, case, regex } = &mut self.wish;
        form::row(ui, "Find", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Find", find, "Add to end", MAX_NAME_LEN, Some(&self.cursor), width);
        });
        form::row(ui, "Replace", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Replace", replace, "", MAX_NAME_LEN, None, width);
        });
        form::row(ui, "", |ui| {
            ui.spacing_mut().item_spacing.x = gap::m();
            for (label, on) in [("Case sensitive", case), ("Regex", regex)] {
                if let Some(now) = check(ui, label, *on) {
                    *on = now;
                }
            }
        });
        if self.look(cx) {
            // The buttons were drawn for the names before.
            ui.ctx().request_repaint();
        }
        ui.add_space(groups_apart() - rows_apart());
        Changes::new(&self.preview.rows).show(ui);
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Rename" || self.can_rename()
    }

    /// The button says how many names change.
    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let changed = self.preview.changed;
        (button == "Rename" && changed > 0).then(|| glyphcraft_kit::fill!("Rename {changed}", changed = grouped(changed as u64)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Rename" {
            return true;
        }
        self.look(cx);
        if !self.can_rename() {
            return false;
        }
        let glyphs: Vec<&str> = self.preview.rows.iter().map(|row| row.from.as_str()).collect();
        let Wish { find, replace, case, regex } = &self.wish;
        let params = json!({ "glyphs": glyphs, "find": find, "replace": replace, "matchCase": case, "regex": regex, "updateFeatureCode": true });
        cx.work(move |session, _, _| match session.execute("edit.findAndReplace", &params) {
            Ok(answer) => left_behind(&answer),
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
