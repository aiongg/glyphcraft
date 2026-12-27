//! 23.2.4 Missing Glyphs: what the font lacks for the entry that is selected in the sidebar, to pick from.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{Align2, FontId, Key, Modifiers, Rect, Response, Sense, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words, words_in};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::model::glyphdata::sets::is_mark;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::message::{self, Tone};
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, size};
use glyphcraft_widgets::form;

use super::{bring_in, names, path, sidebar_languages};

/// The least width of a cell, the least height of its picture, and the height of the name under it.
const CELL: f32 = 72.0;
const PICTURE: f32 = 52.0;
const LINE: f32 = 16.0;
/// What an accent stands on in place of its letter.
const RING: char = '\u{25CC}';

#[derive(Default)]
pub struct Missing {
    /// What a list was last asked for.
    asked: Option<Of>,
    found: Rc<RefCell<Found>>,
}

/// The font, its state and the entry of the sidebar.
type Of = (u64, u64, String);

#[derive(Default)]
struct Found {
    /// What it was worked out for; `None` until the first answer.
    of: Option<Of>,
    /// The name of the entry.
    label: String,
    glyphs: Vec<Glyph>,
    /// The places of the glyphs that are selected.
    chosen: BTreeSet<usize>,
    /// Where a click with ⇧ selects from.
    from: usize,
    problem: Option<String>,
}

struct Glyph {
    name: String,
    code: Option<u32>,
    /// The character as it is shown, an accent on its circle. Empty for one that shows nothing.
    sign: String,
}

/// The language, script, block or character set that is selected in the sidebar.
fn language<'a>(cx: &Cx<'a>) -> Option<&'a String> {
    cx.stand.overview.entries.first().filter(|entry| entry.starts_with("languages/"))
}

/// The name of the entry `wanted` among `entries` and what lies under them.
fn label(entries: &[Value], wanted: &str) -> Option<String> {
    entries.iter().find_map(|entry| {
        let own = path(entry);
        if own == wanted {
            return entry.get("label").and_then(Value::as_str).map(str::to_owned);
        }
        let under = wanted.strip_prefix(&own).is_some_and(|rest| rest.starts_with('/'));
        entry.get("children").and_then(Value::as_array).filter(|_| under).and_then(|children| label(children, wanted))
    })
}

impl Found {
    fn read(session: &mut Session, entry: &str) -> Result<Found, EngineError> {
        let answer = session.query("fontView.listMissingGlyphs", &json!({ "entry": entry }))?;
        let label = label(&sidebar_languages(session)?, entry).unwrap_or_default();
        let data = session.glyph_data()?;
        let glyph = |name: String| {
            let code = data.lookup(&name, &[]).unicode.map(|unicode| unicode.value);
            let shown = code.and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace());
            let sign = shown.map_or_else(String::new, |c| if is_mark(&data, c.into()) { format!("{RING}{c}") } else { c.to_string() });
            Glyph { name, code, sign }
        };
        let glyphs: Vec<Glyph> = names(&answer, "missing").into_iter().map(glyph).collect();
        Ok(Found { label, chosen: (0..glyphs.len()).collect(), glyphs, ..Found::default() })
    }

    /// A click takes one glyph alone, with ⌘ one more or one less, with ⇧ all from the last one.
    fn click(&mut self, at: usize, keys: Modifiers) {
        if keys.shift {
            let range = self.from.min(at)..=self.from.max(at);
            if !keys.command {
                self.chosen.clear();
            }
            self.chosen.extend(range);
            return;
        }
        self.from = at;
        if !keys.command {
            self.chosen = BTreeSet::from([at]);
        } else if !self.chosen.remove(&at) {
            self.chosen.insert(at);
        }
    }

    /// The name of the entry, and how much of it is selected.
    fn head(&self, ui: &mut Ui) {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        let all = self.glyphs.len();
        let count = match self.chosen.len() {
            chosen if chosen == all => format!("{all} missing"),
            chosen => format!("{chosen} of {all} selected"),
        };
        let (name, end) = rect.split_left_right_at_x(rect.right() - 140.0);
        words(ui, name, &self.label, look.text);
        words_in(ui, end, &count, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
    }

    fn cell(&self, ui: &Ui, at: usize, glyph: &Glyph, rect: Rect) -> Response {
        let look = Look::of(ui);
        let chosen = self.chosen.contains(&at);
        let response = ui.interact(rect, ui.scope_id().with(at), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &glyph.name));
        let inner = rect.shrink(2.0);
        if chosen {
            ui.painter().rect_filled(inner, size::RADIUS, look.soft);
        } else if response.hovered() {
            ui.painter().rect_filled(inner, size::RADIUS, look.hover);
        }
        let (picture, name) = inner.split_top_bottom_at_y(inner.bottom() - LINE);
        let font = FontId::proportional(PICTURE * 0.6);
        // A computer can have no font for a script; the name stands alone then.
        if ui.fonts_mut(|fonts| glyph.sign.chars().all(|c| fonts.has_glyph(&font, c))) {
            ui.painter().text(picture.center(), Align2::CENTER_CENTER, &glyph.sign, font, look.pale);
        }
        let color = if chosen { look.hold } else { look.quiet };
        words_in(ui, name.shrink2(vec2(3.0, 0.0)), &glyph.name, FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
        response.on_hover_ui(|ui| {
            let code = glyph.code.map(|code| format!("  {code:04X}")).unwrap_or_default();
            ui.label(format!("{}{code}", glyph.name));
        })
    }
}

impl Missing {
    /// Has the list worked out again when the font or the entry is another.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some((doc, entry)) = cx.doc().zip(language(cx)) else { return };
        let of = (doc.id, doc.revision, entry.clone());
        if self.asked.as_ref() == Some(&of) {
            return;
        }
        self.asked = Some(of.clone());
        let found = Rc::clone(&self.found);
        cx.work(move |session, _, _| {
            let next = Found::read(session, &of.2).unwrap_or_else(|e| Found { problem: Some(plain(&e)), ..Found::default() });
            *found.borrow_mut() = Found { of: Some(of), ..next };
            None
        });
        ui.ctx().request_repaint();
    }
}

impl Part for Missing {
    fn room(&self) -> Room {
        Room::Size([560.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if language(cx).is_none() {
            let words = "Select a language in the sidebar of the Glyphs view.";
            if message::strip(ui, Tone::Plain, words, Some("Add Languages…")) && fresh(ui) {
                cx.close("23.2.4");
                cx.open("23.2.3");
            }
            return;
        }
        self.look(ui, cx);
        let look = Look::of(ui);
        let mut found = self.found.borrow_mut();
        if let Some(problem) = &found.problem {
            form::warn(ui, problem);
            return;
        }
        if found.of.is_none() {
            return;
        }
        if found.glyphs.is_empty() {
            let words = format!("{}: no glyph is missing", found.label);
            ui.add(egui::Label::new(egui::RichText::new(words).color(look.text)).wrap());
            return;
        }
        if fresh(ui) && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A)) {
            found.chosen = (0..found.glyphs.len()).collect();
        }
        found.head(ui);
        ui.add_space(gap::XS);
        ui.spacing_mut().item_spacing.y = 0.0;
        let columns = ((ui.available_width() / CELL).floor() as usize).max(1);
        let rows = found.glyphs.len().div_ceil(columns);
        let mut clicked = None;
        let (list, height) = form::listing(ui, PICTURE + LINE + 4.0, rows);
        list.show_rows(ui, height, rows, |ui, shown| {
            for row in shown {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let wide = line.width() / columns as f32;
                let first = row.saturating_mul(columns);
                for (column, glyph) in found.glyphs.iter().skip(first).take(columns).enumerate() {
                    let at = first.saturating_add(column);
                    let rect = Rect::from_min_size(pos2(line.left() + column as f32 * wide, line.top()), vec2(wide, height));
                    if found.cell(ui, at, glyph, rect).clicked() {
                        clicked = Some(at);
                    }
                }
            }
        });
        if let Some(at) = clicked.filter(|_| fresh(ui)) {
            found.click(at, ui.input(|input| input.modifiers));
            // The count and the buttons were drawn before.
            ui.ctx().request_repaint();
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Generate" || language(cx).is_some() && !self.found.borrow().chosen.is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Generate" {
            return true;
        }
        let found = self.found.borrow();
        let Some((.., entry)) = found.of.as_ref().filter(|_| !found.chosen.is_empty()) else { return false };
        let glyphs: Vec<&str> = found.chosen.iter().filter_map(|at| found.glyphs.get(*at)).map(|glyph| glyph.name.as_str()).collect();
        bring_in(cx, "fontView.generateMissingGlyphs", json!({ "entry": entry, "glyphs": glyphs }));
        true
    }
}
