//! 3.2.5 The section Character Square of the page Masters: the size of the square behind a character, its face box and its
//! grid, beside a picture of a character with them.

use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::words;
use glyphcraft_kit::engine::model::plist::Value as PValue;
use glyphcraft_kit::engine::model::{Font, Glyph, Master, metric};
use glyphcraft_kit::{Cx, Look, Value, Way, gap, json, own, size, way};
use glyphcraft_widgets::character_square::{self, Body, COLUMNS, Colors, HEIGHT, INSET, KEYS, ROWS, SQUARES, Square, WIDTH};
use glyphcraft_widgets::fields::Num;

use crate::master_parts::part;
use crate::masters::ONE_COLUMN;
use crate::page::field_row;
use crate::sheet::Hand;

const FIELD: f32 = 76.0;
/// The side of the picture.
const PICTURE: f32 = 150.0;
/// The character of the picture, where the font has a drawing of it.
const SHOWN: char = '永';

/// Han, kana, Hangul and Bopomofo characters.
fn in_a_square(code: u32) -> bool {
    matches!(code, 0x2E80..=0x2FDF | 0x3040..=0x312F | 0x31A0..=0x31BF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF66..=0xFF9F | 0x20000..=0x3FFFF)
}

fn stated(font: &Font, master: &Master, key: &str) -> usize {
    master.params.all(key).count().max(font.info.params.all(key).count())
}

/// Whether the font has characters that stand in a square, or has something set for one.
pub fn shown(font: &Font, master: &Master) -> bool {
    KEYS.iter().any(|key| stated(font, master, key) > 0) || font.glyphs.iter().any(|glyph| glyph.unicodes.iter().any(|&code| in_a_square(code)))
}

/// Whether the entry `key` of the master is edited in the section, and so has no row among the parameters. One that is there
/// once for each of several scripts stays with the parameters.
pub fn takes(font: &Font, master: &Master, key: &str) -> bool {
    KEYS.contains(&key) && stated(font, master, key) <= 1
}

fn example<'a>(cx: &Cx<'_>, font: &'a Font, master: &str) -> Option<&'a Glyph> {
    let doc = cx.doc()?;
    let drawn = |glyph: &Glyph| cx.letters.outline(doc, &glyph.name, master).is_some_and(|path| !path.elements().is_empty());
    let first = font.encoded_glyph(u32::from(SHOWN)).filter(|glyph| drawn(glyph));
    let any = || font.glyphs.iter().find(|glyph| glyph.unicodes.iter().any(|&code| in_a_square(code)) && drawn(glyph));
    first.or_else(any).map(|glyph| &**glyph)
}

pub fn square(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, first: &Master) {
    let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else { return };
    let glyph = example(cx, font, &first.id);
    let script = glyph.and_then(character_square::script).unwrap_or_else(|| "han".to_owned());
    let square = Square::read(font, first, Some(&script));
    let em = f64::from(font.units_per_em);
    let (ascender, descender) = (font.metric_pos(first, metric::ASCENDER, 800.0), font.metric_pos(first, metric::DESCENDER, -200.0));

    // Writes a number of the section; an emptied field takes the entry away. One for a script stays for that script.
    let set = |key: &str, value: Option<Value>| {
        let of_script = first.params.all(key).find_map(|value| {
            let PValue::String(text) = value else { return None };
            Some(text.as_str().split_once(':')?.0.trim().to_owned())
        });
        let edit = match value {
            Some(value) => {
                let value = match &of_script {
                    Some(of) => {
                        let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                        json!(format!("{of}: {text}"))
                    }
                    None => value,
                };
                json!({"kind": "value", "value": value})
            }
            None if first.params.all(key).next().is_some() => json!({"kind": "remove"}),
            None => return,
        };
        hand.run(cx, "font.info.editRow", json!({"scope": "master", "targets": of, "row": {"kind": "param", "key": key}, "edit": edit}));
    };
    let free = |key: &str| stated(font, first, key) <= 1;
    let field = |ui: &mut Ui, name: &'static str, key: &str, value: f64, unit: Option<&str>| {
        let field = Num::shared(name, Some(value)).enabled(free(key));
        let field = match unit {
            Some(unit) => field.unit(unit),
            None => field,
        };
        field.entered(ui, FIELD)
    };
    let times = |ui: &mut Ui| {
        let (place, _) = ui.allocate_exact_size(vec2(gap::m(), size::control()), Sense::hover());
        words(ui, place, own("×"), Look::of(ui).quiet);
    };

    part(ui, "Character Square", |_| {});
    let width = ui.available_width();
    let beside = width >= ONE_COLUMN;
    let from = ui.cursor().min;
    let rows = ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
        ui.spacing_mut().item_spacing.y = gap::s();
        field_row(ui, "Size", size::control(), |ui| {
            if let Some(number) = field(ui, "Square Width", WIDTH, square.width.unwrap_or(em), None) {
                set(WIDTH, number.map(|n| json!(n.round())));
            }
            times(ui);
            if let Some(number) = field(ui, "Square Height", HEIGHT, square.height.unwrap_or(ascender - descender), None) {
                set(HEIGHT, number.map(|n| json!(n.round())));
            }
        });
        field_row(ui, "Face", size::control(), |ui| {
            // The number is written back where it came from.
            let key = if square.face_is_a_side() { SQUARES } else { INSET };
            if let Some(number) = field(ui, "Face", key, square.face(), Some("%")) {
                let number = number.map(|n| n.clamp(1.0, 100.0));
                if square.face_is_a_side() {
                    let others = square.sides.iter().skip(1).copied();
                    let sides: Vec<String> = number.into_iter().chain(others).map(|side| side.to_string()).collect();
                    set(SQUARES, (!sides.is_empty()).then(|| json!(sides.join(", "))));
                } else {
                    set(INSET, number.map(|face| json!(((100.0 - face) / 2.0).min(49.5).to_string())));
                }
            }
        });
        field_row(ui, "Grid", size::control(), |ui| {
            if let Some(number) = field(ui, "Grid Columns", COLUMNS, f64::from(square.columns), None) {
                set(COLUMNS, number.map(|n| json!(n.round().clamp(0.0, 100.0) as u32)));
            }
            times(ui);
            if let Some(number) = field(ui, "Grid Rows", ROWS, f64::from(square.rows), None) {
                set(ROWS, number.map(|n| json!(n.round().clamp(0.0, 100.0) as u32)));
            }
        });
    });

    let tall = rows.response.rect.height();
    let place = if beside {
        Rect::from_min_size(pos2(from.x + width - PICTURE, from.y), vec2(PICTURE, PICTURE))
    } else {
        Rect::from_min_size(pos2(from.x, from.y + tall + gap::s()), vec2(PICTURE, PICTURE))
    };
    let place = Way::of(Rect::from_min_size(from, vec2(width, tall))).rect(place);
    let mut side = ui.new_child(UiBuilder::new().id_salt("square").max_rect(place).layout(Layout::top_down(Align::Min)));
    picture(&mut side, cx, doc, first, glyph, &square, (ascender, descender, em), place);
    ui.allocate_rect(Rect::from_min_max(from, pos2(from.x + width, place.bottom().max(from.y + tall))), Sense::hover());
}

#[allow(clippy::too_many_arguments)]
fn picture(
    ui: &mut Ui,
    cx: &Cx<'_>,
    doc: &glyphcraft_kit::engine::DocState,
    master: &Master,
    glyph: Option<&Glyph>,
    square: &Square,
    (ascender, descender, em): (f64, f64, f64),
    place: Rect,
) {
    let advance = glyph.and_then(|glyph| glyph.layer(&master.id)).map_or(em, |layer| layer.width);
    let wide = square.width.unwrap_or(advance);
    let high = square.height.unwrap_or(ascender - descender);
    // Room for the center lines past the square.
    let scale = f64::from(place.width() - 12.0) / wide.max(high).max(1.0);
    let middle = (ascender + descender) / 2.0;
    let origin = pos2(place.center().x - (advance / 2.0 * scale) as f32, place.center().y + (middle * scale) as f32);
    let at = |x: f64, y: f64| pos2(origin.x + (x * scale) as f32, origin.y - (y * scale) as f32);
    let look = Look::of(ui);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
    painter.rect_filled(place, 0.0, look.paper);
    let body = Body { advance, ascender, descender, em };
    let colors = Colors { grid: look.drawn.grid, line: look.drawn.square };
    character_square::paint(&painter, square, &body, &at, &colors, &[], &[], 4.0);
    if let Some(glyph) = glyph {
        cx.letters.paint(&painter, doc, &glyph.name, &master.id, origin, scale as f32, look.ink.gamma_multiply(0.8));
    }
}
