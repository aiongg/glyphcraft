//! Rename Glyphs: a dialog that replaces a text in the names of the chosen glyphs, and shows every new name before.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Rect, Ui, vec2};
use glyphcraft_glyphquery::Replacement;
use glyphcraft_model::glyphdata::validate;
use glyphcraft_model::{Font, MAX_NAME_LEN};
use serde_json::{Value, json};

use super::{Glyphs, dialog, strings};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, DialogPress};
use crate::places::kit::{self, Icon, Way, icon};
use crate::places::tokens::{Look, font, part, size};

craft::ui::words! {
    /// The words of Rename Glyphs.
    pub struct RenameWords {
        title: "glyphcraftRenameGlyphs.title" = "Rename Glyphs";
        find: "glyphcraftRenameGlyphs.find" = "Find";
        replace: "glyphcraftRenameGlyphs.replace" = "Replace with";
        regex: "glyphcraftRenameGlyphs.regex" = "Regular expression";
        bad_regex: "glyphcraftRenameGlyphs.badRegex" = "Invalid regular expression";
        taken: "glyphcraftRenameGlyphs.taken" = "Name taken";
        bad_name: "glyphcraftRenameGlyphs.badName" = "Invalid name";
        cancel: "glyphcraftRenameGlyphs.cancel" = "Cancel";
        rename: count "glyphcraftRenameGlyphs.rename" = "Rename {n} Glyphs" | "Rename {n} Glyphs";
    }
}

/// The width of the dialog, and how many names show at once.
const WIDE: f32 = 400.0;
const ROWS: usize = 8;

/// Why a glyph cannot have its new name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrong {
    Taken,
    Name,
}

/// A glyph and the name it gets, which may be the one it has.
struct New {
    from: Arc<str>,
    to: String,
    wrong: Option<Wrong>,
}

/// What the names were worked out for.
struct Asked {
    font: Arc<Font>,
    find: String,
    replace: String,
    regex: bool,
}

/// The state of the dialog.
#[derive(Default)]
pub struct Renaming {
    names: Vec<Arc<str>>,
    find: String,
    replace: String,
    regex: bool,
    /// The field has had the keyboard.
    begun: bool,
    asked: Option<Asked>,
    /// The new names; `None` while what is searched is no regular expression.
    new: Option<Vec<New>>,
    /// Why the engine did not rename them.
    refused: Option<String>,
    /// The engine was asked and has not answered.
    waits: bool,
}

/// The names of `names` with `find` replaced, as `edit.findAndReplace` gives them: without a text to find `replace` comes
/// after each name.
fn renamed(font: &Font, names: &[Arc<str>], find: &str, replace: &str, regex: bool) -> Option<Vec<New>> {
    let pattern = if regex && !find.is_empty() { Some(Replacement::new(find, replace, false).ok()?) } else { None };
    let to = |name: &str| match &pattern {
        _ if find.is_empty() => format!("{name}{replace}"),
        Some(pattern) => pattern.apply(name),
        None => name.replace(find, replace),
    };
    let mut new: Vec<New> = names.iter().map(|name| New { from: Arc::clone(name), to: to(name), wrong: None }).collect();
    let leave: HashSet<Arc<str>> = new.iter().filter(|one| *one.from != *one.to).map(|one| Arc::clone(&one.from)).collect();
    let mut taken: HashSet<String> = font.glyphs.iter().filter(|g| !leave.contains(g.name.as_str())).map(|g| g.name.clone()).collect();
    for one in new.iter_mut().filter(|one| *one.from != *one.to) {
        let exports = font.glyph(&one.from).is_none_or(|g| g.export);
        if one.to.len() > MAX_NAME_LEN || validate(&one.to, exports).is_err() {
            one.wrong = Some(Wrong::Name);
        } else if !taken.insert(one.to.clone()) {
            one.wrong = Some(Wrong::Taken);
        }
    }
    Some(new)
}

impl Renaming {
    pub(super) fn waits(&self) -> bool {
        self.waits
    }

    pub(super) fn refused(&mut self, why: &str) {
        (self.refused, self.waits) = (Some(why.to_string()), false);
    }

    /// Works out the new names, once per change of what is typed or of the font.
    fn look_up(&mut self, font: &Arc<Font>) {
        let same = |a: &Asked| Arc::ptr_eq(&a.font, font) && a.find == self.find && a.replace == self.replace && a.regex == self.regex;
        if self.asked.as_ref().is_some_and(same) {
            return;
        }
        self.new = renamed(font, &self.names, &self.find, &self.replace, self.regex);
        self.refused = None;
        self.asked = Some(Asked { font: Arc::clone(font), find: self.find.clone(), replace: self.replace.clone(), regex: self.regex });
    }
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    regex: Option<bool>,
    enter: bool,
    press: Option<DialogPress>,
}

impl Glyphs {
    /// Renames `names`: one where its name stands in Properties, several in the dialog.
    pub(super) fn rename(&mut self, names: Vec<Arc<str>>, cx: &PlaceCx<'_>) {
        if names.len() > 1 {
            self.open = Some(dialog::Open::Rename(Box::new(Renaming { names, ..Renaming::default() })));
        } else if let Some(glyph) = names.first().and_then(|name| cx.view.doc.font.glyph(name)) {
            self.properties.rename(glyph);
        }
    }

    pub(super) fn rename_dialog(ui: &mut Ui, mut renaming: Box<Renaming>, cx: &mut PlaceCx<'_>) -> Option<Box<Renaming>> {
        let words = Env::of(ui).words::<RenameWords>();
        renaming.look_up(&cx.view.doc.font);
        let new = renaming.new.as_deref();
        let count = new.unwrap_or_default().iter().filter(|one| *one.from != *one.to).count();
        let wrong = new.is_none_or(|new| new.iter().any(|one| one.wrong.is_some()));
        let off = count == 0 || wrong || renaming.waits;
        let main = counted(&Tongue::of(ui), &words.rename, count);
        let Renaming { find, replace, regex, begun, new, refused, .. } = &mut *renaming;
        let (done, closed) = dialog::show(ui, "glyphs.rename", words.title.as_str(), WIDE, |ui| {
            let mut done = Done::default();
            // The fields take Enter for themselves, so it is read before.
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            panel::dialog(ui, "rename", |ui| {
                let field = panel::row(ui, words.find.as_str());
                let first = dialog::live(ui, field, words.find.as_str(), find, !*begun);
                *begun |= first.has_focus;
                let field = panel::row(ui, words.replace.as_str());
                let second = dialog::live(ui, field, words.replace.as_str(), replace, false);
                done.enter = enter && (first.has_focus || second.has_focus);
                done.regex = panel::check(ui, words.regex.as_str(), Some(*regex), false);
                dialog::paper(ui, 1, |ui| match new.as_deref() {
                    None => {
                        let room = ui.allocate_space(vec2(ui.available_width(), part::row())).1;
                        let at = Way::of(room).rect(room.with_min_x(room.left() + part::SIDE)).left_center();
                        kit::lay_line(ui, at, words.bad_regex.as_str(), font(part::TEXT), Look::of(ui).bad, room.width() - part::SIDE);
                    }
                    Some(new) => {
                        let high = new.len().min(ROWS) as f32 * part::row();
                        // What gets another name shows alone; without any, everything that is chosen.
                        let changed: Vec<&New> = new.iter().filter(|one| *one.from != *one.to).collect();
                        let rows = if changed.is_empty() { new.iter().collect() } else { changed };
                        panel::long_list(ui, "rename", high, rows.len(), |ui, nth| {
                            if let Some(one) = rows.get(nth) {
                                row(ui, nth, one, &words);
                            }
                        });
                    }
                });
                if let Some(why) = refused.as_deref() {
                    dialog::refusal(ui, why);
                }
            });
            done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(&main).off(off));
            done
        });
        let done = done.unwrap_or_default();
        if let Some(on) = done.regex {
            renaming.regex = on;
        }
        if closed || done.press == Some(DialogPress::Cancel) {
            return None;
        }
        if !off && (done.enter || done.press == Some(DialogPress::Main)) {
            let how = json!({
                "glyphs": strings(&renaming.names),
                "find": renaming.find,
                "replace": renaming.replace,
                "regex": renaming.regex,
            });
            cx.ask("dialog", "edit.findAndReplace", how);
            renaming.waits = true;
        }
        Some(renaming)
    }

    /// The glyphs have their new names: those that were chosen stay chosen.
    pub(super) fn names_changed(&mut self, reply: &Value, cx: &mut PlaceCx<'_>) {
        let text = |one: &Value, key: &str| one.get(key).and_then(Value::as_str).map(Arc::<str>::from);
        let new: std::collections::HashMap<Arc<str>, Arc<str>> = reply
            .get("renamed")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|one| Some((text(one, "from")?, text(one, "to")?)))
            .collect();
        let now = |name: &Arc<str>| new.get(name).map_or_else(|| Arc::clone(name), Arc::clone);
        let picked: Vec<Arc<str>> = self.picked.iter().map(now).collect();
        let lead = now(&self.lead);
        self.anchor = now(&self.anchor);
        self.choose(picked, &lead, cx);
        self.grid.reveal = Some(lead);
    }
}

/// A glyph with its name now and the one it gets, red with the reason where it cannot have that.
fn row(ui: &mut Ui, nth: usize, one: &New, words: &RenameWords) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::row())).1;
    let inner = rect.shrink2(vec2(part::SIDE, 0.0));
    let half = (inner.width() - size::icon()) / 2.0;
    // Each name begins at the same end of its half, on this side of the arrow and on the other.
    let way = Way::of(inner);
    let begins = |x: f32| way.rect(Rect::from_x_y_ranges(x..=x + half - part::S, inner.y_range())).left_center();
    let changes = *one.from != *one.to;
    let ink = if one.wrong.is_some() {
        look.bad
    } else if changes {
        look.text
    } else {
        look.quiet
    };
    kit::lay_line(ui, begins(inner.left()), &one.from, font(part::TEXT), if changes { look.text } else { look.quiet }, half - part::S);
    let arrow = Rect::from_center_size(inner.center(), vec2(size::icon(), size::icon()));
    icon::paint(ui.painter(), arrow, Icon::Becomes, size::icon(), look.quiet);
    kit::lay_line(ui, begins(arrow.right() + part::S), &one.to, font(part::TEXT), ink, half - part::S);
    if let Some(wrong) = one.wrong {
        let why = if wrong == Wrong::Taken { &words.taken } else { &words.bad_name };
        kit::tip(ui, ("rename", nth), rect, why.as_str());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Wrong, renamed};

    /// The preview says what the command does: a name may be taken over from a glyph that leaves it.
    #[test]
    fn new_names_are_shown_with_what_is_wrong_with_them() {
        let mut s = crate::places::testing::font();
        s.execute("glyph.addGlyphs", &serde_json::json!({"text": "n.alt o.alt o.ss01", "onExisting": "keep"})).unwrap();
        let font = s.font().unwrap();
        let ask = |names: &[&str], find: &str, replace: &str, regex: bool| {
            let names: Vec<Arc<str>> = names.iter().map(|n| Arc::from(*n)).collect();
            let new = renamed(font, &names, find, replace, regex)?;
            Some(new.into_iter().map(|one| (one.to, one.wrong)).collect::<Vec<_>>())
        };
        let ok = |name: &str| (name.to_string(), None);
        assert_eq!(ask(&["n.alt", "h"], ".alt", ".ss01", false), Some(vec![ok("n.ss01"), ok("h")]));
        assert_eq!(ask(&["o.alt"], ".alt", ".ss01", false), Some(vec![("o.ss01".to_string(), Some(Wrong::Taken))]));
        assert_eq!(ask(&["o.alt", "o.ss01"], "(.*)\\.(alt|ss01)", "\\2.\\1", true), Some(vec![ok("alt.o"), ok("ss01.o")]));
        assert_eq!(ask(&["n"], "", ".sc", false), Some(vec![ok("n.sc")]));
        assert_eq!(ask(&["n"], "n", "ä", false), Some(vec![("ä".to_string(), Some(Wrong::Name))]));
        assert_eq!(ask(&["n"], "(", "", true), None);
    }
}
