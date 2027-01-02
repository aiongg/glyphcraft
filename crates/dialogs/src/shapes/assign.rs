//! Background from File: the menu row, and 23.1.5, which asks for the glyph of a font that lacks the letter's name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Pos2, Rect, ScrollArea, Sense, Shape, Stroke, pos2, vec2};
use glyphcraft_glyphquery::{closeness, hex_code_point};
use glyphcraft_kit::controls::search;
use glyphcraft_kit::letters::{BezPath, fill, flatten};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, RowDef, RowState, Ui, Value, Way, gap, json, plain, size, t};
use glyphcraft_widgets::files_in;
use kurbo::{Affine, Shape as _};
use unicode_normalization::UnicodeNormalization as _;

use super::letters;

const WIDE: f32 = 560.0;
/// The height of the two halves, and the width of the one with the letter.
const HIGH: f32 = 360.0;
const LETTER: f32 = 200.0;
/// The side of one glyph in the grid.
const CELL: f32 = 56.0;
/// What follows the letter in the name of one with a mark, such as `Dcroat`.
const MARKS: [&str; 19] = [
    "croat",
    "slash",
    "bar",
    "stroke",
    "grave",
    "acute",
    "circumflex",
    "tilde",
    "dieresis",
    "macron",
    "breve",
    "dotaccent",
    "ring",
    "hungarumlaut",
    "caron",
    "cedilla",
    "ogonek",
    "dotbelow",
    "horn",
];

pub const ROWS: [RowDef; 1] = [RowDef::new("path.background-from-file", choose_files).when(state).needs("Open a font first")];

/// Pictures find their glyphs by name, so none has to be selected.
fn state(cx: &Cx<'_>) -> RowState {
    if cx.font().is_none() { RowState::OFF } else { RowState::ON }
}

fn choose_files(cx: &Cx<'_>) {
    // A font gives its outlines to letters that are chosen first.
    let kinds = if letters(cx).is_empty() {
        vec![(t("Pictures").to_owned(), files_in::PICTURES.to_vec())]
    } else {
        vec![(t("Fonts and pictures").to_owned(), files_in::FONTS.into_iter().chain(files_in::PICTURES).collect())]
    };
    cx.pick_files(FilePick { title: t("Background from File").to_owned(), kinds, ..FilePick::default() }, |cx, files| {
        // Several pictures alone go to the glyphs they are named after.
        let by_name = files.len() > 1 && !files.iter().any(|file| files_in::is_font(file));
        let glyphs = Some(letters(cx)).filter(|glyphs| !by_name && !glyphs.is_empty());
        files_in::backgrounds(cx, files, glyphs, None, false);
    });
}

/// The glyphs of the font file, and their outlines in its units.
#[derive(Default)]
struct Source {
    names: Vec<String>,
    outlines: Vec<String>,
    unicodes: Vec<Option<u32>>,
    upm: f32,
}

#[derive(Default)]
pub struct Choose {
    /// The glyphs of the font were asked for.
    asked: bool,
    source: Rc<RefCell<Source>>,
    /// The outlines that were shown, by their place in the file.
    paths: HashMap<usize, BezPath>,
    typed: String,
    chosen: Option<String>,
    /// The glyph the grid scrolls to on its own, and for how many frames it has done so.
    shown: (Option<usize>, u8),
}

impl Source {
    /// Whether `typed` is the character of the glyph at `at`.
    fn is_sign(&self, at: usize, typed: &str) -> bool {
        let code = self.unicodes.get(at).copied().flatten().and_then(char::from_u32);
        let mut chars = typed.chars();
        let sign = chars.next() == code && chars.next().is_none();
        code.is_some_and(|code| sign || hex_code_point(typed) == Some(u32::from(code)))
    }
}

/// The base letter of a name such as `Dcroat` or `a.alt`.
fn base_of(name: &str) -> impl Iterator<Item = &str> {
    let stem = name.split('.').next().unwrap_or(name);
    let letter = stem.split_at_checked(1).filter(|(_, rest)| MARKS.iter().any(|mark| rest.starts_with(mark))).map(|(letter, _)| letter);
    [Some(stem), letter].into_iter().flatten()
}

/// The name of the glyph that is asked about, and its character.
fn missing_of<'a>(cx: &Cx<'a>) -> (&'a str, Option<char>) {
    let name = cx.stand.question.as_ref().and_then(|question| question.names.first()).map_or("", String::as_str);
    let glyph = cx.font().and_then(|font| font.glyph(name));
    (name, glyph.and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32))
}

impl Choose {
    fn ask(&mut self, cx: &Cx<'_>) {
        let Some(question) = &cx.stand.question else { return };
        let Some(file) = question.params.get("files").and_then(|files| files.get(0)).cloned() else { return };
        let mut params = json!({ "file": file, "outlines": true });
        if let (Some(map), Some(master)) = (params.as_object_mut(), question.params.get("master")) {
            map.insert("master".to_owned(), master.clone());
        }
        self.asked = true;
        let source = Rc::clone(&self.source);
        cx.work(move |session, _, _| match session.execute("layers.backgroundSource", &params) {
            Ok(reply) => {
                let list = |key: &str| {
                    let all = reply.get(key).and_then(Value::as_array).into_iter().flatten();
                    all.filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()
                };
                let upm = reply.get("unitsPerEm").and_then(Value::as_f64).unwrap_or(1000.0).max(1.0) as f32;
                let codes = reply.get("unicodes").and_then(Value::as_array).into_iter().flatten();
                let unicodes = codes.map(|code| code.as_u64().and_then(|code| u32::try_from(code).ok())).collect();
                *source.borrow_mut() = Source { names: list("glyphs"), outlines: list("outlines"), unicodes, upm };
                None
            }
            Err(e) => Some(plain(&e)),
        });
    }

    /// The places of the glyphs whose names contain what was typed: the same name or code point first, then those that begin with it.
    fn found(&self) -> Vec<usize> {
        let typed = self.typed.to_lowercase();
        let source = self.source.borrow();
        let mut found: Vec<(u8, usize)> = source
            .names
            .iter()
            .enumerate()
            .filter_map(|(at, name)| {
                let low = name.to_lowercase();
                let rank = if typed.is_empty() {
                    0
                } else if source.is_sign(at, &self.typed) {
                    0
                } else {
                    closeness(name, &self.typed)
                };
                (low.contains(&typed) || rank == 0).then_some((rank, at))
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, at)| at).collect()
    }

    /// The glyph the main button takes: the chosen one while it is listed; else, before anything is typed, the base letter of
    /// the missing one; else the first.
    fn taken(&self, found: &[usize], missing: &str, sign: Option<char>) -> Option<usize> {
        let source = self.source.borrow();
        let named = |wanted: &str| found.iter().copied().find(|at| source.names.get(*at).is_some_and(|name| name == wanted));
        // The character without its marks, where Unicode takes it apart: `a` for `ấ`, also in a font with other names.
        let plain = sign.and_then(|sign| std::iter::once(sign).nfd().next()).filter(|plain| Some(*plain) != sign);
        let coded = |wanted: char| found.iter().copied().find(|at| source.unicodes.get(*at).copied().flatten() == Some(u32::from(wanted)));
        let base = || base_of(missing).find_map(named).or_else(|| plain.and_then(coded)).filter(|_| self.typed.is_empty());
        self.chosen.as_deref().and_then(named).or_else(base).or_else(|| found.first().copied())
    }

    fn path(&mut self, at: usize) -> &BezPath {
        let source = &self.source;
        self.paths.entry(at).or_insert_with(|| source.borrow().outlines.get(at).and_then(|svg| BezPath::from_svg(svg).ok()).unwrap_or_default())
    }

    /// The letter as an outline in front of the chosen glyph, both where the background would stand.
    fn compare(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, taken: Option<usize>) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, size::RADIUS, look.paper);
        let question = cx.stand.question.as_ref();
        let missing = question.and_then(|question| question.names.first());
        let master = question.and_then(|question| question.params.get("master")?.as_str()).or_else(|| cx.master());
        let Some(((doc, missing), master)) = cx.doc().zip(missing).zip(master) else { return };
        let upm = f32::from(doc.font.units_per_em.max(1));
        let own = cx.letters.outline(doc, missing, master);
        let advance = doc.font.glyph(missing).and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width) as f32;
        let source_upm = self.source.borrow().upm.max(1.0);
        let behind = taken.map(|at| self.path(at).clone()).filter(|path| !path.elements().is_empty());
        // The em fits the height; a wide letter makes it smaller.
        let ends = |path: &BezPath, upm: f32| (path.bounding_box().x0 as f32 / upm, path.bounding_box().x1 as f32 / upm);
        let shown = own.iter().map(|path| ends(path, upm)).chain(behind.iter().map(|path| ends(path, source_upm)));
        let (low, high) = shown.reduce(|one, other| (one.0.min(other.0), one.1.max(other.1))).unwrap_or((0.0, advance / upm));
        let em = (rect.height() * 0.6).min((rect.width() - 2.0 * gap::m()) / (high - low).max(0.01));
        let at = pos2(rect.center().x - (low + high) / 2.0 * em, rect.center().y + em * 0.35);
        let painter = ui.painter().with_clip_rect(rect);
        if let Some(path) = &behind {
            fill(&painter, path, at, em / source_upm, look.apart.gamma_multiply(0.45));
        }
        if let Some(path) = own {
            let scale = f64::from(em / upm);
            let affine = Affine::new([scale, 0.0, 0.0, -scale, f64::from(at.x), f64::from(at.y)]);
            for contour in flatten(&path, affine) {
                painter.add(Shape::closed_line(contour, Stroke::new(1.5, look.ink)));
            }
        }
    }

    fn grid(&mut self, ui: &mut Ui, found: &[usize], taken: Option<usize>) {
        let columns = ((ui.available_width() / CELL) as usize).max(1);
        let upm = self.source.borrow().upm.max(1.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let rows = found.len().div_ceil(columns);
        let height = ui.available_height();
        let mut area = ScrollArea::vertical().id_salt("glyphs").auto_shrink(false).max_height(height);
        // A glyph that was not clicked may be far down: it is brought to the middle. Passes that only measure the dialog drop
        // the scroll, so only the others count.
        if self.shown.0 != taken {
            self.shown = (taken, 0);
        }
        if self.chosen.is_none()
            && self.shown.1 < 3
            && let Some(place) = found.iter().position(|at| Some(*at) == taken)
        {
            self.shown.1 += u8::from(!ui.is_sizing_pass());
            area = area.vertical_scroll_offset(((place / columns) as f32 * CELL - (height - CELL) / 2.0).max(0.0));
            ui.ctx().request_repaint();
        }
        area.show_rows(ui, CELL, rows, |ui, seen| {
            let look = Look::of(ui);
            for row in seen {
                ui.horizontal(|ui| {
                    for &at in found.iter().skip(row * columns).take(columns) {
                        let name = self.source.borrow().names.get(at).cloned().unwrap_or_default();
                        let (rect, response) = ui.allocate_exact_size(vec2(CELL, CELL), Sense::click());
                        let on = taken == Some(at);
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &name));
                        if on || response.hovered() {
                            ui.painter().rect_filled(rect, size::RADIUS, if on { look.chosen } else { look.hover });
                        }
                        self.cell(ui, rect, at, &name, upm);
                        if response.on_hover_text(&name).clicked() {
                            self.chosen = Some(name);
                        }
                    }
                });
            }
        });
    }

    fn cell(&mut self, ui: &Ui, rect: Rect, at: usize, name: &str, upm: f32) {
        let look = Look::of(ui);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let path = self.path(at);
        if path.elements().is_empty() {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(10.0), look.quiet);
            return;
        }
        let bounds = path.bounding_box();
        let scale = (CELL * 0.62 / upm).min((CELL - gap::s()) / (bounds.width() as f32).max(1.0));
        let origin: Pos2 = pos2(rect.center().x - bounds.center().x as f32 * scale, rect.center().y + upm * 0.33 * scale);
        fill(&painter, path, origin, scale, look.text);
    }
}

impl Part for Choose {
    fn room(&self) -> Room {
        Room::Size([WIDE, HIGH + 100.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let first = !self.asked;
        if first {
            self.ask(cx);
        }
        let found = self.found();
        let (missing, sign) = missing_of(cx);
        let taken = self.taken(&found, missing, sign);
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::hover());
        let way = Way::of(all);
        let (left, right) = all.split_left_right_at_x(all.left() + LETTER);
        self.compare(ui, cx, way.rect(left), taken);
        let right = right.with_min_x(right.left() + gap::m());
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(way.rect(right)).id_salt("choose"));
        search(&mut side, "Find Glyph", &mut self.typed, first, right.width());
        self.grid(&mut side, &found, taken);
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Choose" || !self.found().is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Choose" {
            return true;
        }
        let Some(question) = &cx.stand.question else { return true };
        let (missing, sign) = missing_of(cx);
        let taken = self.taken(&self.found(), missing, sign);
        let Some(name) = taken.and_then(|at| self.source.borrow().names.get(at).cloned()) else { return true };
        let mut params = question.params.clone();
        if let Some(map) = params.as_object_mut() {
            map.insert("sourceGlyph".to_owned(), json!(name));
        }
        cx.work(move |session, _, _| match session.execute("layers.backgroundFromFile", &params) {
            Ok(reply) => files_in::behind(&reply),
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
