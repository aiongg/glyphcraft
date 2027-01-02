//! What a search that finds nothing in the font shows instead: the glyphs that Unicode and the glyph data know by what was
//! typed, each with a button that adds it, or that shows it where the list leaves it out.

use egui::{Align, FontId, Layout, Rect, Sense, UiBuilder, pos2, vec2};
use glyphcraft_glyphquery::closeness;
use glyphcraft_kit::controls::{button, name_in, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::{Cx, Look, Ui, Value, Way, gap, json, plain, size, way};

use crate::Asked;
use crate::name_field::picture;

/// The dialog Add Glyphs.
pub const ADD_GLYPHS: &str = "23.2.1";
/// The most glyphs shown; the dialog has the rest.
const MOST: usize = 5;
/// The longest text the search for glyphs takes, in bytes.
const LONGEST: usize = 256;
const ROW: f32 = 40.0;
/// The room at the end of a row for its button.
const BUTTON: f32 = 56.0;

/// What was clicked.
pub enum Taken {
    /// Add this glyph to the font.
    Add(String),
    /// Show this glyph, which the font has.
    Show(String),
    /// Show everything the search finds in the font, not only in this list.
    All,
}

#[derive(Default)]
pub struct Offer {
    found: Asked,
    /// What the search finds in the whole font, and what the first of it are.
    in_font: Asked,
    described: Asked,
}

impl Offer {
    /// The rows for what was `typed`, in `room` from its top on; `nothing` stands there when no glyph is known by it. `search` is
    /// what the list searches, for `fontView.queryGlyphs`: what the font has and the list leaves out comes before what it lacks.
    pub fn show<'l>(&mut self, ui: &mut Ui, cx: &Cx<'_>, room: Rect, typed: &str, search: &Value, nothing: impl Into<Label<'l>>) -> Option<Taken> {
        let look = Look::of(ui);
        let typed = typed.trim();
        let line = |top: f32| Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), size::control()));
        let answer = match typed.is_empty() || typed.len() > LONGEST {
            true => None,
            false => self.found.get(ui, cx, "glyph.find", &json!({ "query": typed, "limit": MOST })),
        };
        let list = |key: &str| answer.as_ref().and_then(|answer| answer.get(key)).and_then(Value::as_array).filter(|list| !list.is_empty());
        let mut there: Vec<String> = Vec::new();
        if answer.is_some() {
            let question = json!({ "entries": [], "master": cx.master(), "knownCompatibility": true, "search": search });
            let here = self.in_font.get(ui, cx, "fontView.queryGlyphs", &question)?;
            let names = here.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            there = names.map(str::to_owned).collect();
            // The names in the order of the list.
            there.sort_by_key(|name| closeness(name, typed));
        }
        let mut found: Vec<Value> = list("typed").cloned().unwrap_or_default();
        if !there.is_empty() {
            let first: Vec<&String> = there.iter().take(MOST).collect();
            let described = self.described.get(ui, cx, "glyph.describe", &json!({ "glyphs": first }))?;
            let known: Vec<Value> = described.get("glyphs").and_then(Value::as_array).cloned().unwrap_or_default();
            let new = |glyph: &Value| found.iter().all(|had| had.get("name") != glyph.get("name"));
            let known: Vec<Value> = known.into_iter().filter(new).collect();
            found.extend(known);
        } else if found.is_empty() {
            found = list("results").cloned().unwrap_or_default();
        }
        let (false, Some((doc, master))) = (found.is_empty(), cx.doc().zip(cx.master())) else {
            words_in(ui, line(room.top()), nothing, FontId::proportional(size::WORDS), look.quiet, egui::Align2::CENTER_CENTER);
            return None;
        };
        let in_font = |glyph: &Value| glyph.get("inFont").and_then(Value::as_bool) == Some(true);
        let heading = if found.iter().any(in_font) { "Not in this list" } else { "Not in the font" };
        words_in(ui, line(room.top()), heading, FontId::proportional(size::SMALL), look.quiet, egui::Align2::CENTER_CENTER);
        let mut top = room.top() + size::control() + gap::xs();
        let mut taken = None;
        for (at, glyph) in found.iter().take(MOST).enumerate() {
            let said = |key: &str| glyph.get(key).and_then(Value::as_str).unwrap_or_default();
            let name = said("name");
            let row = Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), size::row(ROW)));
            top = row.bottom();
            let response = ui.interact(row, ui.scope_id().with(("offer", at)), Sense::hover());
            if at > 0 {
                ui.painter().hline(row.x_range(), row.top(), look.rule());
            }
            let character = u32::from_str_radix(said("unicode"), 16).ok().and_then(char::from_u32);
            let character = character.filter(|c| !c.is_control() && !c.is_whitespace());
            let way = Way::of(row);
            let square = Rect::from_min_size(row.min, vec2(size::row(ROW), size::row(ROW))).shrink(3.0);
            picture(ui, way.rect(square), cx.letters, doc, name, master, character);
            let words =
                Rect::from_min_max(pos2(square.right() + gap::s(), row.top() + 4.0), pos2(row.right() - BUTTON - gap::xs(), row.bottom() - 4.0));
            let (upper, lower) = way.rect(words).split_top_bottom_at_y(words.center().y);
            name_in(ui, upper, name, FontId::proportional(size::WORDS), look.text, egui::Align2::LEFT_CENTER);
            words_in(ui, lower, own(said("what")), FontId::proportional(size::SMALL), look.quiet, egui::Align2::LEFT_CENTER);
            response.on_hover_text([name, said("what")].join("\n"));
            let end = Rect::from_min_max(pos2(row.right() - BUTTON, row.top()), row.max);
            let mut end = ui.new_child(UiBuilder::new().max_rect(way.rect(end)).layout(way::from_end(Align::Center)).id_salt(("offer.button", at)));
            if button(&mut end, if in_font(glyph) { "Show" } else { "Add" }) {
                let name = name.to_owned();
                taken = Some(if in_font(glyph) { Taken::Show(name) } else { Taken::Add(name) });
            }
        }
        if there.len() > found.iter().take(MOST).filter(|glyph| in_font(glyph)).count() {
            let foot = line(top + gap::s());
            let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::top_down(Align::Center)).id_salt("offer.all"));
            return if button(&mut foot, glyphcraft_kit::fill!("Show All {there}", there = there.len())) { Some(Taken::All) } else { taken };
        }
        let total = answer.as_ref().and_then(|answer| answer.get("total")).and_then(Value::as_u64).unwrap_or(0);
        if found.len() > MOST || (list("typed").is_none() && total > MOST as u64) {
            let foot = line(top + gap::s());
            let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::top_down(Align::Center)).id_salt("offer.more"));
            if button(&mut foot, "Add Glyphs\u{2026}") {
                let text = typed.to_owned();
                cx.desk(move |_, stand| stand.add_text = Some(text));
                cx.open(ADD_GLYPHS);
            }
        }
        taken
    }
}

/// Adds the glyph `name` to the font. The names of what was added.
pub fn add(session: &mut Session, name: &str) -> Result<Vec<String>, String> {
    let answer = session.execute("glyph.addGlyphs", &json!({ "text": name, "onExisting": "keep" })).map_err(|e| plain(&e))?;
    let names = answer.get("added").and_then(Value::as_array).into_iter().flatten();
    Ok(names.filter_map(Value::as_str).map(str::to_owned).collect())
}
