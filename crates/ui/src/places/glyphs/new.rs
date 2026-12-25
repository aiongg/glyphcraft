//! New Glyph: a window over any place with one field, which takes a name, a character or a code.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Rect, Ui, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
use serde_json::{Value, json};

use super::dialog;
use crate::app::about::About;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::frame::Places;
use crate::places::kit::panel::{self, Button, DialogPress, Text};
use crate::places::kit::{Way, say};
use crate::places::properties::p02_glyph::shown_code;
use crate::places::shared::cell::{self, Cell};
use crate::places::tokens::{Look, font, part};

const WIDE: f32 = 360.0;
/// The character of the glyph to be, and the line it stands in.
const SHOWN: f32 = 48.0;
const LINE: f32 = 64.0;
/// The longest name a glyph can have, in bytes.
const MAX_NAME: usize = 255;

craft::ui::words! {
    pub struct NewWords {
        title: "glyphcraftNewGlyph.title" = "New Glyph";
        field: "glyphcraftNewGlyph.field" = "Name, character or Unicode";
        add: "glyphcraftNewGlyph.add" = "Add Glyph";
        edit: "glyphcraftNewGlyph.edit" = "Edit Glyph";
        cancel: "glyphcraftNewGlyph.cancel" = "Cancel";
        digit: "glyphcraftNewGlyph.digit" = "Name can’t begin with a digit";
        sign: template "glyphcraftNewGlyph.sign" = "Name can’t contain “{sign}”";
        long: "glyphcraftNewGlyph.long" = "Name too long";
        no_code: "glyphcraftNewGlyph.noCode" = "Unknown Unicode value";
        none: "glyphcraftNewGlyph.none" = "No Unicode value";
    }
}

/// The window's state while it is open.
#[derive(Default)]
pub struct NewGlyph {
    text: String,
    begun: bool,
    refused: Option<String>,
    /// The font in front when it opened, which gets the glyph also with another one in front.
    about: Option<About>,
}

impl NewGlyph {
    /// The window for the font in front.
    pub(crate) fn open(session: &Session) -> NewGlyph {
        NewGlyph { about: About::active(session), ..NewGlyph::default() }
    }
}

/// What the typed text stands for.
#[derive(Debug, PartialEq)]
enum What {
    /// Nothing is typed: the engine names the glyph.
    Unnamed,
    /// The font has it, under this name.
    There {
        name: String,
        code: Option<u32>,
    },
    New {
        name: String,
        code: Option<u32>,
    },
}

#[derive(Debug, PartialEq)]
enum Unfit {
    Digit,
    Sign(char),
    Long,
    NoCode,
}

fn read(text: &str, font: &Font, data: &GlyphData) -> Result<What, Unfit> {
    let text = text.trim();
    let mut signs = text.chars();
    let code = match (signs.next(), signs.next()) {
        (None, _) => return Ok(What::Unnamed),
        (Some(c), None) => Some(u32::from(c)),
        _ => match text.strip_prefix("U+").or_else(|| text.strip_prefix("u+")) {
            Some(hex) => Some(u32::from_str_radix(hex, 16).ok().filter(|c| char::from_u32(*c).is_some()).ok_or(Unfit::NoCode)?),
            None => None,
        },
    };
    if let Some(code) = code {
        let name = data.nice_name(code);
        let there =
            font.glyphs.iter().find(|g| g.unicodes.contains(&code)).map(|g| g.name.clone()).or_else(|| font.glyph(&name).map(|g| g.name.clone()));
        return Ok(match there {
            Some(name) => What::There { name, code: Some(code) },
            None => What::New { name, code: Some(code) },
        });
    }
    if let Some(glyph) = font.glyph(text) {
        return Ok(What::There { name: glyph.name.clone(), code: shown_code(&glyph.unicodes) });
    }
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(Unfit::Digit);
    }
    if let Some(sign) = text.chars().find(|c| !c.is_alphanumeric() && !matches!(c, '.' | '_' | '-')) {
        return Err(Unfit::Sign(sign));
    }
    if text.len() > MAX_NAME {
        return Err(Unfit::Long);
    }
    Ok(What::New { name: text.to_string(), code: data.lookup(text, &[]).unicode.map(|u| u.value) })
}

/// Shows the window while it is open, and does what is asked of it.
pub(crate) fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    let Some(mut window) = places.new_glyph.take() else { return };
    let words = Env::of(ui).words::<NewWords>();
    let Some(about) = window.about.clone() else { return };
    let own = about.font();
    let Some(doc) = app.session.documents().iter().find(|doc| Some(doc.id) == own) else {
        app.status = about.closed();
        return;
    };
    let Ok(data) = app.session.glyph_data_of(doc) else { return };
    let open = Arc::clone(&doc.font);
    let what = read(&window.text, &open, &data);
    let reason = match &what {
        Err(Unfit::Digit) => Some(words.digit.as_str().to_string()),
        Err(Unfit::Sign(sign)) => Some(words.sign.fill(&[("sign", sign.to_string().as_str())])),
        Err(Unfit::Long) => Some(words.long.as_str().to_string()),
        Err(Unfit::NoCode) => Some(words.no_code.as_str().to_string()),
        Ok(_) => window.refused.clone(),
    };
    let main = if matches!(what, Ok(What::There { .. })) { words.edit.as_str() } else { words.add.as_str() };
    let off = what.is_err();
    // The window has the drawings of the font in front only.
    let view = places.view_of(&app.view.state, places.active_side()).filter(|view| Some(view.doc.id) == own);
    let ink = &places.ink;
    let (done, closed) = dialog::show(ui, "glyphs.new", words.title.as_str(), WIDE, |ui| {
        // The field takes Enter for itself, so it is read before.
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let mut typed_enter = false;
        let before = window.text.clone();
        panel::dialog(ui, "new glyph", |ui| {
            let rect = panel::one(ui);
            let name = words.field.as_str();
            let typed = Text::new(name, None).placeholder(name).bad(reason.is_some()).take(!window.begun).live(ui, rect, &mut window.text);
            window.begun |= typed.has_focus;
            typed_enter = enter && typed.has_focus;
            let line = ui.allocate_space(vec2(ui.available_width(), LINE)).1;
            let (look, way) = (Look::of(ui), Way::of(line));
            if let Ok(What::New { name, code } | What::There { name, code }) = &what {
                // Pale while the font does not have it.
                let color = if matches!(what, Ok(What::There { .. })) { look.text } else { look.quiet.gamma_multiply(0.5) };
                if let (Ok(What::There { name, .. }), Some(view)) = (&what, &view) {
                    // The font's own drawing.
                    let room = way.rect(Rect::from_min_size(line.min, vec2(LINE, LINE)));
                    let at = Cell { room, base: room.center().y + SHOWN * 0.35, scale: SHOWN / (view.em() as f32).max(1.0) };
                    cell::letter(ui.painter(), look, view, ink, name, at, color);
                } else if let Some(c) = code.and_then(char::from_u32) {
                    let at = way.pos(line.left_center() + vec2(LINE / 2.0, 0.0));
                    say(ui, at, Align2::CENTER_CENTER, &c.to_string(), font(SHOWN), color);
                }
                let code = code.map_or_else(|| words.none.as_str().to_string(), |c| format!("U+{c:04X}"));
                let at = way.pos(line.left_center() + vec2(LINE + part::M, 0.0));
                say(ui, at, way.anchor(Align2::LEFT_CENTER), &format!("{name}  {code}"), font(part::TEXT), look.quiet);
            }
            if let Some(why) = &reason {
                dialog::refusal(ui, why);
            }
        });
        if window.text != before {
            window.refused = None;
            ui.ctx().request_repaint();
        }
        let press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(main).off(off));
        (press, typed_enter)
    });
    let (press, enter) = done.unwrap_or((None, false));
    if closed || press == Some(DialogPress::Cancel) {
        return;
    }
    // What was typed in this pass is what is added.
    let Ok(what) = read(&window.text, &open, &data) else {
        places.new_glyph = Some(window);
        return;
    };
    if !(enter || press == Some(DialogPress::Main)) {
        places.new_glyph = Some(window);
        return;
    }
    if let Err(why) = about.show(app) {
        window.refused = Some(why);
        places.new_glyph = Some(window);
        return;
    }
    let name = match what {
        What::There { name, .. } => Ok(name),
        What::Unnamed => add(app, json!({})),
        What::New { name, code: Some(code) } => add(app, json!({ "name": name, "unicodes": [code] })),
        What::New { name, code: None } => add(app, json!({ "name": name })),
    };
    match name {
        Ok(name) => places.show_new(app, &Arc::from(name)),
        Err(why) => {
            window.refused = Some(why);
            places.new_glyph = Some(window);
        }
    }
    ui.ctx().request_repaint();
}

/// Adds an empty glyph in one step and gives its name.
fn add(app: &mut GlyphCraftApp, params: Value) -> Result<String, String> {
    let reply = app.run_now(Msg::run("glyph.newGlyph", params), false)?;
    Ok(reply.get("name").and_then(Value::as_str).unwrap_or_default().to_string())
}
