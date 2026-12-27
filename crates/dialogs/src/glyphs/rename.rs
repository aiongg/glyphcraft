//! 23.2.5 Rename Glyphs: replaces a part of many names, and shows every new name before.

use std::collections::{HashMap, HashSet};

use egui::{Align2, FontId, Sense, vec2};
use glyphcraft_glyphquery::Replacement;
use glyphcraft_kit::controls::{check, words_in};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::model::glyphdata::{NameProblem, validate};
use glyphcraft_kit::engine::model::{Font, MAX_NAME_LEN};
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, json, size};
use glyphcraft_widgets::acting::targets;
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;

use super::picture;

/// The height of one glyph of the list.
const ROW: f32 = 30.0;
/// The room of the arrow between two names.
const ARROW: f32 = 20.0;

/// A reason with more letters than this can be cut in its row, and is shown under the pointer.
const SHORT: usize = 14;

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
    /// The glyphs that get another name, those that can't have it first; without any, all it is about.
    rows: Vec<Row>,
    /// How many get another name, and how many of them can't.
    changed: usize,
    wrong: usize,
    /// Why nothing can be replaced.
    problem: Option<String>,
}

struct Row {
    old: String,
    character: Option<char>,
    /// The new name, where it is another.
    new: Option<String>,
    wrong: Option<String>,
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
    let character = |name: &str| font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32);
    if named.is_empty() {
        let rows = names.iter().map(|old| Row { old: old.clone(), character: character(old), new: None, wrong: None }).collect();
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
        if new.is_empty() {
            Some("no name left".to_owned())
        } else if new.len() > MAX_NAME_LEN {
            Some("too long".to_owned())
        } else if let Err(e) = validate(new, exports) {
            Some(match e.character {
                Some(first) if e.problem == NameProblem::FirstCharacter => format!("begins with {first}"),
                Some(character) => format!("{character} not allowed"),
                None => e.to_string(),
            })
        } else if staying.contains(new) {
            Some("in the font".to_owned())
        } else {
            wanted.get(new).is_some_and(|count| *count > 1).then(|| "twice".to_owned())
        }
    };
    let mut rows: Vec<Row> = named
        .iter()
        .map(|(old, new)| Row { old: (*old).clone(), character: character(old), new: Some(new.clone()), wrong: wrong(old, new) })
        .collect();
    rows.sort_by_key(|row| row.wrong.is_none());
    let wrong = rows.iter().filter(|row| row.wrong.is_some()).count();
    Ok(Preview { rows, changed, wrong, problem: None })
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
        self.preview = preview(font, &names, &self.wish).unwrap_or_else(|problem| Preview { problem: Some(problem), ..Preview::default() });
        self.of = Some((doc.id, doc.revision, self.wish.clone()));
        true
    }

    fn can_rename(&self) -> bool {
        self.preview.changed > 0 && self.preview.wrong == 0
    }

    /// What the list shows, in a few words.
    fn count(&self) -> String {
        let Preview { rows, changed, wrong, .. } = &self.preview;
        let plural = |count: usize, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
        match (*changed, *wrong) {
            (0, _) => plural(rows.len(), "glyph"),
            (changed, 0) => plural(changed, "new name"),
            (changed, wrong) => format!("{}, {wrong} not possible", plural(changed, "new name")),
        }
    }
}

impl Part for Rename {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let look = Look::of(ui);
        let Wish { find, replace, case, regex } = &mut self.wish;
        form::row(ui, "Find", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Find", find, "empty: adds to the end", MAX_NAME_LEN, Some(&self.cursor), width);
        });
        form::row(ui, "Replace", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Replace", replace, "", MAX_NAME_LEN, None, width);
        });
        form::row(ui, "", |ui| {
            ui.spacing_mut().item_spacing.x = gap::M;
            for (label, on) in [("Case Sensitive", case), ("Regex", regex)] {
                if let Some(now) = check(ui, label, *on) {
                    *on = now;
                }
            }
        });
        if self.look(cx) {
            // The buttons were drawn for the names before.
            ui.ctx().request_repaint();
        }
        if let Some(problem) = &self.preview.problem {
            form::warn(ui, problem);
            return;
        }
        ui.add_space(gap::S);
        let color = if self.preview.wrong > 0 { look.warn } else { look.quiet };
        ui.label(egui::RichText::new(self.count()).size(size::SMALL).color(color));
        let drawn = cx.doc().zip(cx.master());
        let (list, height) = form::listing(ui, ROW, self.preview.rows.len());
        list.show_rows(ui, height, self.preview.rows.len(), |ui, shown| {
            for row in self.preview.rows.get(shown).unwrap_or_default() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (place, rest) = rect.split_left_right_at_x(rect.left() + ROW);
                if let Some((doc, master)) = drawn {
                    picture(ui, place, cx.letters, doc, &row.old, master, row.character);
                }
                let rest = rest.with_min_x(rest.left() + gap::S);
                let words = FontId::proportional(size::WORDS);
                let Some(new) = &row.new else {
                    words_in(ui, rest, &row.old, words, look.text, Align2::LEFT_CENTER);
                    continue;
                };
                let (small, half) = (FontId::proportional(size::SMALL), (rest.width() - ARROW) / 2.0);
                let (old, rest) = rest.split_left_right_at_x(rest.left() + half);
                let (arrow, rest) = rest.split_left_right_at_x(rest.left() + ARROW);
                words_in(ui, old.with_max_x(old.right() - gap::S), &row.old, words.clone(), look.quiet, Align2::LEFT_CENTER);
                words_in(ui, arrow, "→", words.clone(), look.quiet, Align2::LEFT_CENTER);
                let Some(wrong) = &row.wrong else {
                    words_in(ui, rest, new, words, look.text, Align2::LEFT_CENTER);
                    continue;
                };
                let (name, why) = rest.split_left_right_at_x(rest.left() + rest.width() * 0.52);
                words_in(ui, name.with_max_x(name.right() - gap::S), new, words, look.warn, Align2::LEFT_CENTER);
                words_in(ui, why.with_max_x(why.right() - gap::S), wrong, small, look.warn, Align2::LEFT_CENTER);
                if wrong.chars().count() > SHORT {
                    response.on_hover_text(wrong);
                }
            }
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Rename" || self.can_rename()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Rename" {
            return true;
        }
        self.look(cx);
        if !self.can_rename() {
            return false;
        }
        let glyphs: Vec<&str> = self.preview.rows.iter().map(|row| row.old.as_str()).collect();
        let Wish { find, replace, case, regex } = &self.wish;
        let params = json!({ "glyphs": glyphs, "find": find, "replace": replace, "matchCase": case, "regex": regex });
        cx.work(move |session, _, _| session.execute("edit.findAndReplace", &params).err().map(|e| plain(&e)));
        true
    }
}
