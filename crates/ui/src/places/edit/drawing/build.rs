//! What a letter with nothing drawn can be put together from, and the buttons that do it.

use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use egui::text::{LayoutJob, TextFormat};
use egui::{Ui, pos2};
use glyphcraft_engine::Session;
use glyphcraft_engine::components::compose;
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::json;

use super::DrawWords;
use super::pane::{batch, step, wide};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::is_drawn;
use crate::places::tokens::{Look, font, gap, size};

/// How a letter can be built.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Recipe {
    /// From parts, as the glyph data has them.
    Parts {
        /// Those the font does not have.
        missing: Vec<String>,
        /// What the missing ones and those without a drawing are called.
        undrawn: Vec<String>,
        /// The glyphs of these, in the same order.
        to_draw: Vec<String>,
    },
    /// From the letter of the same shape in another script.
    Twin(String),
    #[default]
    Unknown,
}

/// The recipe of a letter, and what it was read from.
pub struct Kept {
    font: Arc<Font>,
    data: u64,
    glyph: Arc<str>,
    pub recipe: Recipe,
}

impl Kept {
    /// `kept` while it still holds, else the recipe of `glyph` read anew.
    pub fn renew(kept: Option<Kept>, session: &Session, doc: &Doc, glyph: &Arc<str>) -> Kept {
        let data = session.glyph_data_revision();
        match kept {
            Some(kept) if Arc::ptr_eq(&kept.font, &doc.font) && kept.data == data && kept.glyph == *glyph => kept,
            _ => Kept { font: Arc::clone(&doc.font), data, glyph: Arc::clone(glyph), recipe: read(session, doc, glyph) },
        }
    }
}

/// Whether to offer building `glyph`: it is no space, and no weight has paths, which would be replaced.
pub fn wanted(font: &Font, glyph: &Glyph) -> bool {
    let blank = glyph.unicodes.first().copied().and_then(char::from_u32).is_some_and(char::is_whitespace);
    let mut shapes = font.masters.iter().filter_map(|m| glyph.layer(&m.id)).flat_map(|l| &l.shapes);
    !blank && !shapes.any(|s| matches!(s, Shape::Path(_)))
}

fn read(session: &Session, doc: &Doc, name: &str) -> Recipe {
    let Ok(data) = session.glyph_data() else { return Recipe::Unknown };
    let font = &doc.font;
    match compose::composition_of(font, &data, name) {
        Ok(Some(mut parts)) => {
            parts.sort_unstable();
            parts.dedup();
            let to_draw: Vec<String> = parts.iter().filter(|p| !font.glyph(p).is_some_and(|g| is_drawn(g))).cloned().collect();
            let undrawn = to_draw.iter().map(|part| {
                let code = data.lookup(part, &[]).unicode.map(|u| u.value).filter(|_| data.split_suffix(part).1.is_none());
                let mark = code.is_some_and(|c| data.canonical_combining_class(c) != 0);
                called(doc, part, code, mark, code.and_then(|c| data.unicode_name(c)))
            });
            let undrawn = undrawn.collect();
            Recipe::Parts { missing: parts.into_iter().filter(|p| font.glyph(p).is_none()).collect(), undrawn, to_draw }
        }
        Ok(None) => compose::twin_of(font, &data, name).map_or(Recipe::Unknown, Recipe::Twin),
        Err(_) => Recipe::Unknown,
    }
}

/// What a part is called: a letter by itself, a mark by its Unicode name in small letters, anything else by its own name.
fn called(doc: &Doc, name: &str, code: Option<u32>, mark: bool, unicode: Option<String>) -> String {
    let sign = code.and_then(char::from_u32).filter(|c| !mark && !c.is_control() && !c.is_whitespace() && doc.writes(*c));
    let spoken = || unicode.map(|n| n.to_lowercase()).map(|n| n.trim_start_matches("combining ").to_string());
    sign.map(|c| c.to_string()).or_else(spoken).unwrap_or_else(|| name.to_string())
}

/// `text` in quiet letters on as many lines as it takes.
fn quiet(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(font(size::SMALL), look.quiet));
    job.wrap.max_width = ui.available_width();
    let galley = ui.painter().layout_job(kit::text::directed(job));
    let line = ui.available_rect_before_wrap();
    let rect = ui.allocate_space(galley.size()).1;
    // Several lines are as wide as the longest of them, which ends where the room does.
    let at = if kit::way::from_right() { line.right() - rect.width() } else { rect.left() };
    ui.painter().galley(pos2(at, rect.top()), galley, look.quiet);
    ui.add_space(gap::XS);
}

/// What the button says that builds a letter as `recipe` says; `None` when nothing is known.
fn label_of(recipe: &Recipe, doc: &Doc, words: &DrawWords, t: &Tongue) -> Option<String> {
    Some(match recipe {
        Recipe::Parts { missing, undrawn, .. } => match (missing.len(), undrawn.as_slice()) {
            (0, _) => words.build.as_str().to_string(),
            (1, [name]) => words.build_missing.fill(&[("name", name.as_str())]),
            (1, _) => words.build_one.as_str().to_string(),
            (count, _) => words.build_many.text(count as u64, &t.count(count)),
        },
        Recipe::Twin(twin) => words.build_from.fill(&[("name", doc.show(twin).as_str())]),
        Recipe::Unknown => return None,
    })
}

/// The button that builds the held letter as `recipe` says, or that nothing is known.
pub fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>, recipe: &Recipe, words: &DrawWords) {
    if let Recipe::Parts { missing, undrawn, .. } = recipe
        && !missing.is_empty()
        && (missing.len() > 1 || undrawn.len() != 1)
    {
        quiet(ui, &words.build_lacks.fill(&[("names", undrawn.join(", ").as_str())]));
    }
    let Some(label) = label_of(recipe, &cx.view.doc, words, &Tongue::of(ui)) else { return quiet(ui, words.build_unknown.as_str()) };
    if !wide(ui, &label) {
        return;
    }
    let mut steps = Vec::new();
    if let Recipe::Parts { missing, undrawn, to_draw } = recipe {
        if !missing.is_empty() {
            steps.push(step("glyph.addGlyphs", json!({ "text": missing.join(" ") })));
        }
        if !undrawn.is_empty() {
            cx.say_open(words.now_draw.fill(&[("names", undrawn.join(", ").as_str())]), to_draw.clone());
        }
    }
    steps.push(step("glyph.createCompositeAllMasters", json!({ "glyph": &*cx.focus.glyph })));
    let step_name = label_of(recipe, &cx.view.doc, &DrawWords::english(), &Tongue::default()).map(|name| craft::i18n::strip_isolates(&name));
    cx.edit(batch(step_name.as_deref().unwrap_or(&label), steps));
}
