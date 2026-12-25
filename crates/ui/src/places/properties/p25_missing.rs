//! A glyph the font lacks (card P25, [`Thing::Missing`]): the button that adds it, what it is made of, the languages that
//! need it and similar glyphs. One that is made of components has the same form (card P26): [`Lacking`].

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui};
use glyphcraft_model::{Font, Glyph};
use serde_json::json;

use super::p02_glyph::Way;
use super::p28_groups::picture;
use super::{Of, Thing};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::lacks;
use crate::places::glyphs::data::{Known, Wish};
use crate::places::glyphs::menu::{Like, like};
use crate::places::glyphs::{self, Glyphs};
use crate::places::kit::Icon;
use crate::places::kit::panel::{Button, Kind, Row, RowTurn, Section, Strip, StripPick, chips, list, one, what};
use crate::places::shared::cell;
use crate::places::tokens::{Look, part, size};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of the form of a glyph the font lacks.
    pub(crate) struct MissingGlyphWords {
        add: "glyphcraftMissingGlyph.add" = "Add Glyph";
        components: "glyphcraftMissingGlyph.components" = "Components";
        /// The languages that need the glyph.
        languages: "glyphcraftMissingGlyph.languages" = "Languages";
        similar: "glyphcraftMissingGlyph.similar" = "Similar glyphs";
    }
}

/// The size of the sign in the head, in points per em.
const SIGN: f32 = 22.0;
/// So many languages show before the number of the others is pressed.
const LANGUAGES: usize = 12;
/// How many passes a press waits at most for the rules of the font to say which joined forms there are.
const PASSES: u32 = 60;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    lacking: Lacking,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let thing = of.thing;
        if let Thing::Missing(name) = thing {
            self.lacking.show(ui, name, of, cx);
        }
    }
}

/// The button of a form that adds glyphs the font lacks, with what is known of them.
#[derive(Default)]
pub(super) struct Adder {
    known: Known,
    /// The glyphs that were pressed, and how many passes they have waited.
    waits: Option<(Vec<Arc<str>>, u32)>,
}

impl Adder {
    /// Brings what is known in line with the font. Call it first in every pass.
    pub fn refresh(&mut self, cx: &mut PlaceCx<'_>) {
        self.known.refresh(cx, Some(&[]), None);
    }

    /// The glyph the font lacks that is called `name`.
    pub fn named(&mut self, cx: &PlaceCx<'_>, name: &str) -> Option<Rc<Wish>> {
        self.known.wish_named(cx, name)
    }

    /// The button called `words`, which adds `wishes` in one step once the joined forms the font has are known. `tag` says
    /// what happens then; without one a glyph that comes in empty opens to be drawn.
    pub fn button(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, (words, key): (&str, &str), wishes: &[Rc<Wish>], tag: Option<&'static str>) {
        let pressed = Section::bare(ui, "missing.add", |ui| {
            let rect = one(ui);
            Button::new(words).icon(Icon::Plus).main().key(key).off(wishes.is_empty()).show(ui, rect).clicked()
        });
        let is = |names: &[Arc<str>]| names.iter().eq(wishes.iter().map(|wish| &wish.name));
        if pressed && self.waits.is_none() {
            self.waits = Some((wishes.iter().map(|wish| Arc::clone(&wish.name)).collect(), 0));
        }
        let Some((_, passes)) = self.waits.as_mut().filter(|(names, _)| is(names)) else {
            self.waits = None;
            return;
        };
        *passes += 1;
        if self.known.is_asking() && *passes < PASSES {
            ui.ctx().request_repaint();
            return;
        }
        self.waits = None;
        if let Some(tag) = tag {
            let plan = self.known.plan_of(cx, wishes.to_vec());
            Glyphs::add_wishes(&plan, tag, cx);
        } else {
            Glyphs::add_absent(&mut self.known, wishes.to_vec(), cx);
        }
    }
}

/// What stands around a glyph the font lacks.
#[derive(Default)]
struct Around {
    /// The languages that need it, by their keys and names, those most people use first.
    languages: Vec<(String, String)>,
    similar: Vec<Arc<str>>,
}

/// What it was read from: the font, the state of what is known, and the glyph.
type AroundFor = (Arc<Font>, u64, Arc<str>, Rc<Around>);

/// The glyph of the letter that Unicode names the character `code` by, such as B for B WITH HOOK, and those that have a side
/// of the same shape. Nothing else says what a glyph without a drawing looks like.
fn similar(cx: &mut PlaceCx<'_>, code: u32) -> Vec<Arc<str>> {
    let Some(data) = cx.old_window().session.glyph_data().ok() else { return Vec::new() };
    let Some(name) = data.unicode_name(code) else { return Vec::new() };
    let Some((letter, _)) = name.split_once(" WITH ") else { return Vec::new() };
    let is_letter = |glyph: &&Arc<Glyph>| glyph.unicodes.iter().any(|code| data.unicode_name(*code).as_deref() == Some(letter));
    let found: Option<Arc<str>> = cx.view.doc.font.glyphs.iter().find(is_letter).map(|glyph| Arc::from(glyph.name.as_str()));
    found.map(|glyph| like(cx, &glyph, Like::Shape)).unwrap_or_default()
}

/// The form of one glyph the font lacks, with components or without.
#[derive(Default)]
pub(super) struct Lacking {
    adder: Adder,
    around: Option<AroundFor>,
    /// All languages and all similar glyphs of this one show.
    whole: [Option<Arc<str>>; 2],
}

impl Lacking {
    /// `name` is that of the glyph, or on the canvas the character of the text.
    pub fn show(&mut self, ui: &mut Ui, name: &Arc<str>, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let on_canvas = of.canvas.is_some();
        self.adder.refresh(cx);
        let mut chars = name.chars();
        let wish = match (chars.next(), chars.next()) {
            (Some(one), None) if on_canvas => self.adder.known.wish(cx, u32::from(one)),
            _ => self.adder.named(cx, name),
        };
        let code = wish.as_ref().and_then(|wish| wish.code);
        head(ui, cx, wish.as_ref().map_or(name, |wish| &wish.name), code);
        let Some(wish) = wish else { return };

        let words = Env::of(ui).words::<MissingGlyphWords>();
        let key = if on_canvas { "" } else { "Enter" };
        self.adder.button(ui, cx, (words.add.as_str(), key), std::slice::from_ref(&wish), on_canvas.then_some(lacks::TAG));
        let mut way = None;
        if !wish.parts.is_empty() {
            way = components(ui, cx, &wish, words.components.as_str());
        }
        let around = self.around(cx, &wish);
        let mut language = None;
        if !around.languages.is_empty() {
            Section::new("missing.languages", words.languages.as_str()).show(ui, cx, |ui, _| language = self.languages(ui, &wish, &around.languages));
        }
        if !around.similar.is_empty() {
            Section::new("missing.similar", words.similar.as_str()).show(ui, cx, |ui, cx| {
                let [_, whole] = &mut self.whole;
                let strip = Strip::new("missing.similar", &around.similar);
                let strip = if whole.as_ref() == Some(&wish.name) { strip.wrap() } else { strip };
                match strip.show(ui, &cx.view, cx.ink) {
                    Some(StripPick::Glyph(glyph)) => way = Some(Way::To(glyph)),
                    Some(StripPick::More) => *whole = Some(Arc::clone(&wish.name)),
                    None => {}
                }
            });
        }
        if let Some(way) = way {
            if let Way::To(name) = &way {
                of.to = Some(Arc::clone(name));
            }
            way.go(of.canvas.as_deref_mut(), cx);
        } else if let Some(key) = language {
            cx.go(glyphs::DEF.id, json!({ "language": key }));
        }
    }

    fn around(&mut self, cx: &mut PlaceCx<'_>, wish: &Wish) -> Rc<Around> {
        let epoch = self.adder.known.epoch;
        if let Some((font, at, name, around)) = &self.around
            && *name == wish.name
            && *at == epoch
            && (Arc::ptr_eq(font, &cx.view.doc.font) || cx.changing())
        {
            return Rc::clone(around);
        }
        let mut around = Around::default();
        if let Some(code) = wish.code {
            let every = self.adder.known.languages(cx);
            let mut need: Vec<_> = every.iter().filter(|language| language.all.contains(&code)).collect();
            need.sort_by_key(|language| std::cmp::Reverse(language.speakers));
            around.languages = need.into_iter().map(|language| (language.key.clone(), language.name.clone())).collect();
            if wish.parts.is_empty() {
                around.similar = similar(cx, code);
            }
        }
        let around = Rc::new(around);
        self.around = Some((Arc::clone(&cx.view.doc.font), epoch, Arc::clone(&wish.name), Rc::clone(&around)));
        around
    }

    /// The names of `languages`, with the number of those that don't show at the end. Gives the key of the one that was
    /// pressed.
    fn languages(&mut self, ui: &mut Ui, wish: &Wish, languages: &[(String, String)]) -> Option<String> {
        let [whole, _] = &mut self.whole;
        let most = if whole.as_ref() == Some(&wish.name) { languages.len() } else { LANGUAGES };
        let rest = format!("+{}", languages.len().saturating_sub(most));
        let t = Tongue::of(ui);
        let names: Vec<_> = languages.iter().take(most).map(|(_, name)| t.name(name)).collect();
        let mut all: Vec<(&str, bool)> = names.iter().map(|name| (&**name, false)).collect();
        if languages.len() > most {
            all.push((rest.as_str(), false));
        }
        let nth = chips(ui, &all)?;
        if nth == most {
            *whole = Some(Arc::clone(&wish.name));
            return None;
        }
        languages.get(nth).map(|(key, _)| key.clone())
    }
}

/// The sign, the name and the number of the glyph.
fn head(ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &str, code: Option<u32>) {
    let data = cx.old_window().session.glyph_data().ok();
    let sign = code.and_then(char::from_u32).and_then(|c| cell::sign_of(&cx.view.doc, data.as_deref(), c));
    // The number stands at the end of the head.
    let sign = sign.filter(|sign| !cell::is_number(sign));
    let paint = |ui: &Ui, rect: Rect| {
        if let Some(sign) = &sign {
            cell::put_middle(ui.painter(), sign, rect, SIGN, Look::of(ui).between);
        }
    };
    let code = code.map(|code| format!("U+{code:04X}")).unwrap_or_default();
    what(ui, Kind::Paint(&paint), name, &code, Vec::new());
}

/// What `wish` is made of, in a section called `title`. A press goes to a glyph the font has.
fn components(ui: &mut Ui, cx: &mut PlaceCx<'_>, wish: &Wish, title: &str) -> Option<Way> {
    let mut way = None;
    Section::new("missing.components", title).count(wish.parts.len()).show(ui, cx, |ui, cx| {
        let (view, ink) = (cx.view.clone(), cx.ink);
        list(ui, |ui| {
            for (nth, name) in wish.parts.iter().enumerate() {
                let paint = |ui: &Ui, rect: Rect| picture(ui, &view, ink, name, (rect, part::STRIP_GLYPH));
                let row = Row::new(("missing", nth), name).paint(size::icon(), &paint).off(wish.away.contains(name));
                if matches!(row.show(ui).1, Some(RowTurn::Press(_) | RowTurn::Open)) {
                    way = Some(Way::To(Arc::clone(name)));
                }
            }
        });
    });
    way
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

    use std::cmp::Reverse;

    use egui::Event;
    use serde_json::{Value, json};

    use crate::places::testing::{characters, go, reveal, started, steps};
    use crate::testing::TestApp;

    /// Glyphs with the character `sign` typed over the grid, which the font lacks: it is the one that is chosen.
    fn missing(sign: char) -> TestApp {
        let mut t = started();
        go(&mut t, json!({ "place": "glyphs", "glyph": "n" }));
        t.frame_with(vec![Event::Text(sign.into())]);
        t.frames(4);
        t
    }

    /// The controls called exactly `name`, the one furthest to the right last.
    fn called(t: &mut TestApp, name: &str) -> Vec<Value> {
        let all = t.ok("ui.elements", json!({ "limit": 2000 }));
        let mut named: Vec<Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).cloned().collect();
        named.sort_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap()));
        named
    }

    fn press(t: &mut TestApp, name: &str) {
        let id = called(t, name).pop().unwrap_or_else(|| panic!("no `{name}`"))["id"].clone();
        reveal(t, &id);
        t.ok("ui.click", json!({ "element": id }));
        t.frames(6);
    }

    #[test]
    fn a_glyph_is_added_with_the_mark_it_is_made_of() {
        let mut t = missing('\u{f3}');
        let before = steps(&t);
        let part = called(&mut t, "acutecomb").pop().unwrap();
        assert_eq!(part["enabled"], json!(false), "the font lacks it too");
        press(&mut t, "Add Glyph");
        let font = t.app.session.font().unwrap();
        assert!(font.glyph("acutecomb").is_some());
        assert_eq!((font.glyph("oacute").unwrap().layers[0].shapes.len(), steps(&t)), (2, before + 1));
        assert!(called(&mut t, "Add Glyph").is_empty(), "it has the form of a glyph now");
    }

    #[test]
    fn one_without_components_shows_similar_glyphs_and_its_languages() {
        let hook = '\u{272}';
        let mut t = missing(hook);
        press(&mut t, "n");
        assert_eq!(t.app.view.font_view.selected, ["n"], "Unicode calls it n with left hook");

        let every = t.app.session.languages().unwrap();
        let most = every.iter().filter(|l| l.characters.contains(&u32::from(hook))).min_by_key(|l| Reverse(l.speakers)).unwrap();
        let letters = characters(&format!("{}/{}", most.script, most.id));
        let other = ('a'..='z').find(|c| !letters.contains(&u32::from(*c))).unwrap().to_string();
        let mut t = missing(hook);
        let side = |e: &Value| e["rect"][0].as_f64().unwrap();
        let edge = side(&called(&mut t, "Add Glyph")[0]) - 20.0;
        press(&mut t, &most.name);
        let mut in_grid = |name: &str| called(&mut t, name).iter().any(|e| side(e) < edge);
        assert!(in_grid("n"), "{} shows in the grid", most.name);
        assert!(!in_grid(&other), "{other} is no letter of {}", most.name);
    }
}
