//! The menu of a right click on a letter, and the letters that are like one.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::overlay::Anchor;
use craft::ui::contract::{Bind, Entry as Choice, Props as _, ShowContainer as _};
use craft::ui::menu::{Menu, entry_rows};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Response, Ui};
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use serde_json::json;

use super::data::{Set, Shown, width_of};
use super::{Glyphs, GlyphsWords};
use crate::app::appearance::in_window;
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::space::alike::alike;
use crate::places::edit::space::links::Links;
use crate::places::kit::KitWords;
use crate::places::shared::letters::{LetterWords, mark_of};
use crate::places::shared::line::Side;

/// In what a letter is like another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Like {
    Family,
    Part,
    Shape,
    Alternates,
    Width,
}

impl Like {
    pub const ALL: [Like; 5] = [Like::Family, Like::Part, Like::Shape, Like::Alternates, Like::Width];

    pub fn words(self, words: &GlyphsWords) -> &str {
        match self {
            Like::Family => words.like_family.as_str(),
            Like::Part => words.like_part.as_str(),
            Like::Shape => words.like_shape.as_str(),
            Like::Alternates => words.like_alternates.as_str(),
            Like::Width => words.like_width.as_str(),
        }
    }
}

/// The names of the parts of `glyph`, each once.
pub fn parts_of(glyph: &Glyph) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
        if let Shape::Component(c) = shape
            && !out.contains(&c.glyph.as_str())
        {
            out.push(c.glyph.as_str());
        }
    }
    out
}

/// The letters built from one of `parts`, as a component or as a corner, cap, segment or brush.
pub fn users_of(font: &Font, parts: &[&str]) -> Vec<Arc<str>> {
    let has = |l: &Layer| {
        l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if parts.contains(&c.glyph.as_str())))
            || l.info.hints.iter().filter_map(used_glyph).any(|(_, name)| parts.contains(&name))
    };
    let uses = |g: &Glyph| g.layers.iter().any(has);
    font.glyphs.iter().filter(|g| uses(g)).map(|g| Arc::from(g.name.as_str())).collect()
}

/// The letters like `name`, itself first.
pub fn like(cx: &PlaceCx<'_>, name: &Arc<str>, how: Like) -> Vec<Arc<str>> {
    let doc = &cx.view.doc;
    let font = &doc.font;
    let entry = doc.order.entry(name);
    let mut out = vec![Arc::clone(name)];
    match how {
        Like::Family => {
            let base = entry.map_or_else(|| Arc::clone(name), |e| Arc::clone(&e.base));
            out.extend(doc.order.family.get(&base).into_iter().flatten().cloned());
            out.insert(0, base);
        }
        Like::Part => {
            let base = entry.map_or("", |e| &*e.base);
            let parts: Vec<&str> = font.glyph(name).map(|g| parts_of(g)).unwrap_or_default();
            // An accented letter is asked for its accent: its base is what Family shows.
            let accents: Vec<&str> = parts.iter().copied().filter(|p| *p != base).collect();
            let wanted = match (parts.is_empty(), accents.is_empty()) {
                (true, _) => vec![&**name],
                (false, true) => parts,
                (false, false) => accents,
            };
            out.extend(users_of(font, &wanted));
        }
        Like::Shape => {
            // In a weight that is drawn: between two of them the outlines come a pass later.
            let view = cx.view.at(doc.start);
            out.extend([Side::Left, Side::Right].into_iter().flat_map(|side| alike(&view, &Links::default(), name, side)));
        }
        Like::Alternates => {
            let stem = |n: &str| n.split('.').next().unwrap_or_default().to_string();
            let own = stem(name);
            if !own.is_empty() {
                out.extend(doc.order.entries.iter().filter(|e| stem(&e.name) == own).map(|e| Arc::clone(&e.name)));
            }
        }
        Like::Width => {
            let master = cx.view.weight().and_then(|w| w.nearest());
            let own = width_of(font, name, master);
            let same = doc.order.entries.iter().filter(|e| (width_of(font, &e.name, master) - own).abs() < 0.5);
            out.extend(same.map(|e| Arc::clone(&e.name)));
        }
    }
    let mut seen = HashSet::new();
    out.retain(|n| seen.insert(Arc::clone(n)));
    out
}

/// What the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Open,
    Space,
    Kern,
    Mark(Option<usize>),
    Export(bool),
    Rename,
    Set,
    Change,
    Like(Like),
    Duplicate,
    Alternate,
    TakeOut,
    Add,
    SetRight,
    Copy,
    /// By its place in [`COPIED`].
    CopyNames(usize),
    Paste,
    PasteSpecial,
}

/// The ways names are copied, as the engine calls them.
const COPIED: [&str; 6] = ["spaceSeparated", "onePerLine", "commaSeparated", "slashed", "pythonList", "unicodes"];

fn copied(words: &GlyphsWords) -> [&str; 6] {
    [
        words.with_spaces.as_str(),
        words.in_lines.as_str(),
        words.with_commas.as_str(),
        words.with_slashes.as_str(),
        words.as_list.as_str(),
        words.as_codes.as_str(),
    ]
}

fn rows(ui: &mut Ui, list: &[Choice<Do>]) -> Option<Do> {
    entry_rows(ui, list).and_then(|i| list.get(i)).and_then(Choice::value).copied()
}

impl Glyphs {
    /// Shows the letters like `name` in the grid, or says that there are none.
    pub(super) fn show_like(&mut self, name: &Arc<str>, how: Like, ui: &Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let names = like(cx, name, how);
        let letter = cx.view.doc.show(name);
        if names.len() < 2 {
            cx.say(words.like_none.as_str());
            return;
        }
        let title = {
            let english = GlyphsWords::english();
            let like = craft::i18n::fmt_plain(english.like_title.as_str(), &[("letter", &letter)]);
            craft::i18n::fmt_plain(KitWords::english().named.as_str(), &[("name", &like), ("value", how.words(&english))])
        };
        self.show_set(Set::Shown(Rc::new(Shown { title, names })), ui);
    }

    pub(super) fn letter_menu(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let Some(at) = self.menu else { return };
        let marks = Env::of(ui).words::<LetterWords>();
        let names = self.real(cx);
        let font = Arc::clone(&cx.view.doc.font);
        let glyphs: Vec<&Arc<Glyph>> = names.iter().filter_map(|n| font.glyph(n)).collect();
        let entry = |what: Do, words: &str| Choice::new(what, words.to_string());
        let one = names.len() == 1;
        let mark = glyphs.first().map(|g| mark_of(g.info.color.as_ref()));
        let mark = mark.filter(|m| glyphs.iter().all(|g| mark_of(g.info.color.as_ref()) == *m));
        let exports = glyphs.iter().all(|g| g.export);
        let stale = names.iter().filter(|n| self.known.stale.contains(*n)).count();
        let mut open = true;
        let menu =
            Menu::context(words.menu.as_str().to_string(), canvas).id_salt("glyphs.menu").anchor(Anchor::Point(at)).open(Bind::bound(&mut open));
        let shown = in_window(ui, canvas.id.with("glyphs.menu"), |ui| {
            menu.show(ui, |ui, _| {
                if names.is_empty() {
                    return rows(ui, &[entry(Do::Add, words.add_it.as_str())]);
                }
                let mut first = vec![entry(Do::Open, if one { words.open.as_str() } else { words.open_line.as_str() })];
                if one {
                    first.push(entry(Do::Space, words.space.as_str()));
                    first.push(entry(Do::Kern, words.kern.as_str()));
                }
                if stale > 0 {
                    first.push(entry(Do::SetRight, &counted(&Tongue::of(ui), &words.set_right, stale)));
                }
                first.push(Choice::separator());
                let mut picked = rows(ui, &first);
                let _ = Menu::submenu_row(ui, words.mark.as_str().to_string(), |ui, _| {
                    let mut list = vec![entry(Do::Mark(None), marks.no_mark.as_str()).checked(mark == Some(None))];
                    list.extend((0..3).map(|m| entry(Do::Mark(Some(m)), marks.mark(m)).checked(mark == Some(Some(m)))));
                    picked = picked.or(rows(ui, &list));
                });
                let mut middle = vec![entry(Do::Export(!exports), words.in_files.as_str()).checked(exports), Choice::separator()];
                middle.push(entry(Do::Rename, words.rename.as_str()));
                middle.push(entry(Do::Change, words.change_them.as_str()));
                middle.push(entry(Do::Set, words.make_set.as_str()));
                picked = picked.or(rows(ui, &middle));
                if one {
                    let _ = Menu::submenu_row(ui, words.like.as_str().to_string(), |ui, _| {
                        let list: Vec<Choice<Do>> = Like::ALL.into_iter().map(|l| entry(Do::Like(l), l.words(words))).collect();
                        picked = picked.or(rows(ui, &list));
                    });
                }
                picked = picked.or(rows(ui, &[Choice::separator(), entry(Do::Copy, words.copy.as_str())]));
                let _ = Menu::submenu_row(ui, words.copy_names.as_str().to_string(), |ui, _| {
                    let list: Vec<Choice<Do>> = copied(words).into_iter().enumerate().map(|(i, name)| entry(Do::CopyNames(i), name)).collect();
                    picked = picked.or(rows(ui, &list));
                });
                let last = [
                    entry(Do::Paste, words.paste.as_str()),
                    entry(Do::PasteSpecial, words.paste_special.as_str()),
                    Choice::separator(),
                    entry(Do::Duplicate, words.duplicate.as_str()),
                    entry(Do::Alternate, words.alternate.as_str()),
                    entry(Do::TakeOut, words.take_out.as_str()),
                ];
                picked.or(rows(ui, &last))
            })
        });
        let picked = shown.inner.flatten();
        if picked.is_some() || !open || shown.output.closed.is_some() {
            self.menu = None;
        }
        if let Some(what) = picked {
            self.carry_out(what, ui, cx, words);
        }
    }

    fn carry_out(&mut self, what: Do, ui: &Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let names = self.real(cx);
        let first = names.first().cloned();
        let with = |tool: &str| match &first {
            Some(name) => json!({ "glyph": &**name, "tool": tool }),
            None => json!({ "tool": tool }),
        };
        match what {
            Do::Open | Do::Add => self.open_chosen(cx),
            Do::Space => cx.go(crate::places::edit::DEF.id, with("space")),
            Do::Kern => cx.go(crate::places::edit::DEF.id, with("kern")),
            Do::Mark(mark) => self.set_mark(mark, cx),
            Do::Export(on) => self.set_export(on, cx),
            Do::Rename => self.rename(names, cx),
            Do::Set => self.make_set(GlyphsWords::english().make_set.as_str(), cx),
            Do::Change => self.change(cx),
            Do::Like(how) => {
                if let Some(name) = first {
                    self.show_like(&name, how, ui, cx, words);
                }
            }
            Do::Duplicate => cx.run("glyph.duplicateGlyph", json!({ "glyphs": super::strings(&names) })),
            Do::Alternate => cx.run("glyph.makeAlternate", json!({ "glyphs": super::strings(&names) })),
            Do::TakeOut => cx.fire(CommandRef::new("glyph.removeGlyph")),
            Do::SetRight => {
                let stale: Vec<Arc<str>> = names.into_iter().filter(|n| self.known.stale.contains(n)).collect();
                self.set_right(&stale, cx);
            }
            Do::Copy => {
                let mut params = json!({ "glyphs": super::strings(&names) });
                let master = crate::app::clipboard::font_view_master(cx.old_window());
                if let (Some(master), Some(map)) = (master, params.as_object_mut()) {
                    map.insert("master".into(), json!(master));
                }
                cx.fire(CommandRef::with_params("edit.copy", params));
            }
            Do::CopyNames(how) => {
                if let Some(format) = COPIED.get(how) {
                    cx.run("glyph.copyGlyphNames", json!({ "glyphs": super::strings(&names), "format": format }));
                }
            }
            Do::Paste => cx.fire(CommandRef::with_params("edit.paste", json!({ "glyphs": super::strings(&names) }))),
            Do::PasteSpecial => cx.fire(CommandRef::with_params("edit.pasteSpecial", json!({ "glyphs": super::strings(&names) }))),
        }
    }
}
