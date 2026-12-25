//! What a glyph is, for one glyph or for several: the sections Glyph, Advanced and Note.
//!
//! A Unicode value that another glyph has is not taken: the field turns red, the other glyph shows under it, and a button
//! exchanges the values of both.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, Label, WordSet as _};
use egui::{Align2, Rect, Ui, Vec2, pos2};
use glyphcraft_engine::cmd::status;
use glyphcraft_model::{ColorLabel, Font, Glyph, GlyphInfo};
use serde_json::{Value, json};

use super::super::p28_groups::{down_from, picture};
use super::{GlyphFormWords, hex, shown_codes};
use crate::app::tongue::Tongue;
use crate::places::glyphs::GlyphsWords;
use crate::places::glyphs::fields::{self, Common, same};
use crate::places::glyphs::pane::{KindOf, codes_of};
use crate::places::kit::icon::{self, Icon};
use crate::places::kit::panel::{Choice, IconButton, List, Section, Tag, Text, labels, one, row, switch, tags};
use crate::places::kit::{Way, say};
use crate::places::tokens::{Look, font, part, size};
use crate::places::{Ask, PlaceCx};

/// The section Glyph, as the window keeps whether it is folded.
const FACTS: &str = "glyph.facts";

/// The categories, as the list names them. The last one returns to what the glyph data says.
fn categories(words: &GlyphFormWords) -> [(KindOf, &Label); 10] {
    [
        (KindOf::Capital, &words.uppercase),
        (KindOf::Small, &words.lowercase),
        (KindOf::Letter, &words.letter),
        (KindOf::Figure, &words.figure),
        (KindOf::Punctuation, &words.punctuation),
        (KindOf::Symbol, &words.symbol),
        (KindOf::Mark, &words.mark),
        (KindOf::Space, &words.space),
        (KindOf::Other, &words.other),
        (KindOf::ByName, &words.default),
    ]
}

/// The scripts the list has in every font, after them those of the glyphs of this one.
fn usual_scripts(words: &GlyphFormWords) -> [(&'static str, &Label); 8] {
    [
        ("latin", &words.latin),
        ("cyrillic", &words.cyrillic),
        ("greek", &words.greek),
        ("arabic", &words.arabic),
        ("hebrew", &words.hebrew),
        ("devanagari", &words.devanagari),
        ("han", &words.han),
        ("", &words.common),
    ]
}

/// What `glyph.setColorLabel` calls the color labels.
const LABELS: [Option<&str>; 6] = [None, Some("orange"), Some("red"), Some("darkGreen"), Some("blue"), Some("purple")];

/// Which way a glyph is read, as the font keeps it.
fn directions(words: &GlyphFormWords) -> [(&'static str, &Label); 6] {
    [
        ("", &words.default),
        ("LTR", &words.to_right),
        ("RTL", &words.to_left),
        ("BIDI", &words.both_ways),
        ("VTL", &words.down),
        ("VTR", &words.down_to_right),
    ]
}

/// Unicode values that were typed for a glyph while another one has them.
#[derive(Debug)]
pub(crate) struct Taken {
    pub glyph: Arc<str>,
    pub codes: Vec<u32>,
    pub by: Arc<str>,
}

impl Taken {
    /// `codes`, typed for `glyph`, when another glyph has one of them.
    pub fn find(font: &Font, glyph: &Arc<str>, codes: &[u32]) -> Option<Taken> {
        owner(font, glyph, codes).map(|by| Taken { glyph: Arc::clone(glyph), codes: codes.to_vec(), by })
    }

    /// That glyph still has the value.
    pub fn stands(&self, font: &Font) -> bool {
        owner(font, &self.glyph, &self.codes).as_ref() == Some(&self.by)
    }
}

/// What several glyphs have in common, with the font and the glyphs it was read from.
type CommonFor = (Arc<Font>, Vec<Arc<str>>, Rc<Common>);

/// The scripts of the glyphs beside the usual ones, with the font they were read from.
type ScriptsFor = (Arc<Font>, Rc<Vec<String>>);

/// What the sections keep from pass to pass.
#[derive(Default)]
pub(crate) struct Facts {
    taken: Option<Taken>,
    common: Option<CommonFor>,
    scripts: Option<ScriptsFor>,
    /// The field of the name is to take the keyboard.
    naming: bool,
}

fn strings(names: &[Arc<str>]) -> Vec<&str> {
    names.iter().map(|name| &**name).collect()
}

/// The place of a color label in [`LABELS`]; `None` for a color that is not among them.
fn label_place(label: Option<&ColorLabel>) -> Option<u8> {
    match label {
        None => Some(0),
        Some(ColorLabel::Index(1..=3)) => Some(1),
        Some(ColorLabel::Index(0)) => Some(2),
        Some(ColorLabel::Index(4 | 5)) => Some(3),
        Some(ColorLabel::Index(6 | 7)) => Some(4),
        Some(ColorLabel::Index(8 | 9)) => Some(5),
        Some(_) => None,
    }
}

/// The first glyph beside `name` that has one of `codes`, when `name` does not have that one already.
fn owner(font: &Font, name: &str, codes: &[u32]) -> Option<Arc<str>> {
    let own = font.glyph(name).map(|glyph| glyph.unicodes.as_slice()).unwrap_or_default();
    let new: Vec<u32> = codes.iter().copied().filter(|code| !own.contains(code)).collect();
    let other = font.glyphs.iter().find(|glyph| *glyph.name != *name && glyph.unicodes.iter().any(|code| new.contains(code)))?;
    Some(Arc::from(other.name.as_str()))
}

/// The scripts of the glyphs of the font that are not among the usual ones.
fn further_scripts(cx: &mut PlaceCx<'_>) -> Vec<String> {
    let font = Arc::clone(&cx.view.doc.font);
    let words = GlyphFormWords::english();
    let usual = usual_scripts(&words);
    let mut more: Vec<String> = Vec::new();
    if let Ok(props) = cx.old_window().session.effective_props() {
        for script in font.glyphs.iter().filter_map(|glyph| props.get(glyph)?.script.value.as_ref()) {
            if !more.contains(script) && !usual.iter().any(|(id, _)| *id == script.as_str()) {
                more.push(script.clone());
            }
        }
    }
    more.sort();
    more
}

/// The scripts to choose from: the usual ones and `more`.
fn scripts(more: &[String], t: &Tongue, words: &GlyphFormWords) -> Vec<Choice<String>> {
    let [usual @ .., common] = usual_scripts(words);
    let mut all: Vec<Choice<String>> = usual.iter().map(|(id, name)| Choice::new((*id).to_string(), name.as_str())).collect();
    all.extend(more.iter().map(|id| Choice::new(id.clone(), t.name(&titled(id)))));
    all.push(Choice::new(common.0.to_string(), common.1.as_str()));
    all
}

/// The id of a script as words: `old_italic` as `Old Italic`.
fn titled(id: &str) -> String {
    let word = |word: &str| {
        let mut chars = word.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
    };
    id.split(['_', '-', ' ']).map(word).collect::<Vec<String>>().join(" ")
}

impl Facts {
    fn common(&mut self, cx: &mut PlaceCx<'_>, names: &[Arc<str>]) -> Rc<Common> {
        let font = Arc::clone(&cx.view.doc.font);
        if let Some((seen, of, common)) = &self.common
            && of.as_slice() == names
            && (Arc::ptr_eq(seen, &font) || cx.changing())
        {
            return Rc::clone(common);
        }
        let common = Rc::new(Common::of(names, cx));
        self.common = Some((font, names.to_vec(), Rc::clone(&common)));
        common
    }

    fn further_scripts(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Vec<String>> {
        let font = Arc::clone(&cx.view.doc.font);
        if let Some((seen, scripts)) = &self.scripts
            && (Arc::ptr_eq(seen, &font) || cx.changing())
        {
            return Rc::clone(scripts);
        }
        let all = Rc::new(further_scripts(cx));
        self.scripts = Some((font, Rc::clone(&all)));
        all
    }

    /// The field of the name takes the keyboard when it shows next.
    pub fn name_next(&mut self) {
        self.naming = true;
    }

    /// The section Glyph of `names`; a name and Unicode values only where it is one glyph. What is typed goes to `to`.
    pub fn section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], to: &[Arc<str>], on_canvas: bool) {
        if self.naming && (cx.folded)(FACTS) {
            cx.asks.push(Ask::Fold { section: FACTS, folded: false });
        }
        let words = Env::of(ui).words::<GlyphFormWords>();
        Section::new(FACTS, words.glyph.as_str()).show(ui, cx, |ui, cx| {
            if let ([name], [to]) = (names, to) {
                let rect = row(ui, words.name.as_str());
                // The key is that of Glyphs.
                let key = if on_canvas { "" } else { "F2" };
                if let Some(text) = Text::new(words.name.as_str(), Some(name)).key(key).take(self.naming).show(ui, rect) {
                    if text.trim().is_empty() {
                        cx.say(Env::of(ui).words::<GlyphsWords>().no_name.as_str());
                    } else {
                        rename(cx, to, text.trim(), on_canvas);
                    }
                }
                self.naming &= !ui.ctx().text_edit_focused();
                self.unicode(ui, cx, name, to, &words);
            }
            self.kinds(ui, cx, names, to);
        });
    }

    /// The Unicode values of `name`, and under them the glyph that has the ones that were typed.
    fn unicode(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, to: &Arc<str>, words: &GlyphFormWords) {
        let doc = Rc::clone(&cx.view.doc);
        let Some(glyph) = doc.font.glyph(name) else { return };
        // The font may have changed since, by an undo or in another place.
        self.taken.take_if(|taken| taken.glyph != *name || !taken.stands(&doc.font));
        let codes = hex(&self.taken.as_ref().map_or_else(|| shown_codes(&glyph.unicodes), |taken| taken.codes.clone()));
        let rect = row(ui, words.unicode.as_str());
        if let Some(text) =
            Text::new(words.unicode.as_str(), Some(&codes)).placeholder(words.no_unicode.as_str()).bad(self.taken.is_some()).show(ui, rect)
        {
            match codes_of(&text) {
                None => cx.say(Env::of(ui).words::<GlyphsWords>().bad_code.as_str()),
                Some(codes) => {
                    self.taken = Taken::find(&doc.font, to, &codes);
                    if self.taken.is_none()
                        && doc.font.glyph(to).is_some_and(|glyph| glyph.unicodes != codes && shown_codes(&glyph.unicodes) != codes)
                    {
                        cx.run("glyph.setUnicodes", json!({ "glyphs": [&**to], "unicodes": codes }));
                    }
                }
            }
            return;
        }
        let Some(taken) = &self.taken else { return };
        let look = Look::of(ui);
        let rect = row(ui, "");
        let (way, middle) = (Way::of(rect), rect.center().y);
        let sign = Rect::from_center_size(pos2(rect.left() + size::icon() / 2.0, middle), Vec2::splat(size::icon()));
        icon::paint(ui.painter(), way.rect(sign), Icon::Warning, size::icon(), look.bad);
        let at = Rect::from_min_size(pos2(sign.right() + part::XS, rect.top()), Vec2::new(part::STRIP_LEAST, rect.height()));
        picture(ui, &cx.view, cx.ink, &taken.by, (way.rect(at), part::STRIP_GLYPH));
        let has: Vec<u32> = doc.font.glyph(&taken.by).map(|other| other.unicodes.clone()).unwrap_or_default();
        let after = way.pos(pos2(at.right() + part::S, middle));
        say(ui, after, way.anchor(Align2::LEFT_CENTER), &hex(&has), font(part::TEXT), look.quiet);
        let button = Rect::from_center_size(pos2(rect.right() + part::OUT - part::slot() / 2.0, middle), Vec2::splat(part::slot()));
        if IconButton::new(Icon::SwapCode, words.swap.as_str()).show(ui, way.rect(button)).clicked() {
            cx.run("glyph.swapUnicodes", json!({ "glyph": &**name, "unicodes": taken.codes }));
            self.taken = None;
        }
    }

    /// Category, script, label, status, tags and the switch Export of `names`. A tag that is typed goes to `to`.
    pub fn kinds(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], to: &[Arc<str>]) {
        let doc = Rc::clone(&cx.view.doc);
        let common = self.common(cx, names);
        let glyphs = strings(names);
        let words = Env::of(ui).words::<GlyphFormWords>();
        let categories = categories(&words).map(|(kind, name)| Choice::new(kind, name.as_str()));
        let rect = row(ui, words.category.as_str());
        if let Some(kind) = List::new(words.category.as_str(), common.kind.as_ref(), &categories).show(ui, rect) {
            fields::set_kind(names, kind, cx);
        }
        let scripts = scripts(&self.further_scripts(cx), &Tongue::of(ui), &words);
        let rect = row(ui, words.script.as_str());
        if let Some(script) = List::new(words.script.as_str(), common.script.as_ref(), &scripts).show(ui, rect) {
            fields::set_script(names, &script, cx);
        }
        let rect = row(ui, words.label.as_str());
        let label = same(names.iter().map(|name| label_place(doc.font.glyph(name).and_then(|glyph| glyph.info.color.as_ref())))).flatten();
        let colors = [&words.no_label, &words.orange, &words.red, &words.green, &words.blue, &words.purple].map(|name| name.as_str());
        if let Some(nth) = down_from(ui, rect, |ui| labels(ui, &colors, label)) {
            let color = LABELS.get(usize::from(nth)).copied().flatten();
            cx.run("glyph.setColorLabel", json!({ "glyphs": glyphs, "color": color }));
        }
        let defs = status::definitions(&doc.font);
        if !defs.is_empty() {
            let rect = row(ui, words.status.as_str());
            let now = same(names.iter().map(|name| doc.font.glyph(name).and_then(|glyph| status::status_of(&defs, glyph)).map(|def| def.code)));
            // Without a default one a glyph can be in none.
            let none = (!defs.iter().any(|def| def.is_default)).then(|| Choice::new(None, words.no_status.as_str()));
            let choices: Vec<Choice<Option<i64>>> =
                none.into_iter().chain(defs.iter().map(|def| Choice::new(Some(def.code), def.name.as_str()))).collect();
            if let Some(to) = List::new(words.status.as_str(), now.as_ref(), &choices).show(ui, rect) {
                cx.run("glyph.setStatus", json!({ "glyphs": glyphs, "status": to }));
            }
        }
        let rect = row(ui, words.tags.as_str());
        // Of several glyphs the tags that all of them have.
        let all: Vec<String> = common.tags.iter().filter(|(_, count)| *count == names.len()).map(|(tag, _)| tag.clone()).collect();
        match down_from(ui, rect, |ui| tags(ui, &all, words.add_tag.as_str(), words.remove_tag.as_str())) {
            Some(Tag::Remove(nth)) => {
                if let Some(tag) = all.get(nth) {
                    cx.run("glyph.removeTag", json!({ "glyphs": glyphs, "tag": tag }));
                }
            }
            Some(Tag::Add(text)) => fields::add_tags(to, &text, cx),
            None => {}
        }
        if let Some(export) = switch(ui, words.export.as_str(), common.export, false) {
            cx.run("glyph.setExport", json!({ "glyphs": glyphs, "export": export }));
        }
    }

    /// The section Advanced, which is folded at first: the names a file and a list use, and the direction.
    pub fn advanced(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], to: &[Arc<str>]) {
        let words = Env::of(ui).words::<GlyphFormWords>();
        Section::new("glyph.advanced", words.advanced.as_str()).shut().show(ui, cx, |ui, cx| {
            let doc = Rc::clone(&cx.view.doc);
            let glyphs: Vec<&Arc<Glyph>> = names.iter().filter_map(|name| doc.font.glyph(name)).collect();
            let set = |of: fn(&GlyphInfo) -> &Option<String>| same(glyphs.iter().map(|glyph| of(&glyph.info).clone().unwrap_or_default()));
            let texts = [
                (words.export_name.as_str(), "productionName", set(|info| &info.production)),
                (words.sort_name.as_str(), "sortName", set(|info| &info.sort_name)),
            ];
            for (name, column, text) in texts {
                let rect = row(ui, name);
                if let Some(text) = Text::new(name, text.as_deref()).placeholder(words.default.as_str()).show(ui, rect) {
                    fields::set_cell(to, column, text.trim(), cx);
                }
            }
            let choices = directions(&words).map(|(id, name)| Choice::new(id.to_string(), name.as_str()));
            let now = set(|info| &info.direction);
            let rect = row(ui, words.direction.as_str());
            if let Some(direction) = List::new(words.direction.as_str(), now.as_ref(), &choices).show(ui, rect) {
                fields::set_cell(names, "direction", &direction, cx);
            }
        });
    }

    /// The section Note, which is folded at first.
    pub fn note(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], to: &[Arc<str>]) {
        let words = Env::of(ui).words::<GlyphFormWords>();
        Section::new("glyph.note", words.note.as_str()).shut().show(ui, cx, |ui, cx| {
            let doc = Rc::clone(&cx.view.doc);
            let note = same(names.iter().filter_map(|name| doc.font.glyph(name)).map(|glyph| glyph.info.note.replace(['\n', '\r'], " ")));
            let rect = one(ui);
            if let Some(text) = Text::new(words.note.as_str(), note.as_deref()).placeholder(words.add_note.as_str()).show(ui, rect) {
                cx.run("glyph.setNote", json!({ "glyphs": strings(to), "note": text.trim() }));
            }
        });
    }
}

/// Renames `glyph` and what refers to it. In Glyphs the reply says which name it got, and the choice goes along.
fn rename(cx: &mut PlaceCx<'_>, glyph: &Arc<str>, name: &str, on_canvas: bool) {
    if *name == **glyph {
        return;
    }
    let params: Value = json!({ "glyph": &**glyph, "newName": name });
    if on_canvas {
        cx.run("glyph.rename", params);
    } else {
        cx.ask("renamed", "glyph.rename", params);
    }
}
