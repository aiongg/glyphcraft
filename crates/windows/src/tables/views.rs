//! The views of a table: heights on letters, a tile for each glyph or pair, a row for each feature or class, and plain
//! names with their values. Only what is seen is drawn.

use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Align, Align2, Color32, FontId, Galley, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Look, Value, Way, gap, own, size, t, told, told_as, way};
use kurbo::Shape as _;

use super::asked::Got;
use super::rows::Rows;

pub struct Looked<'a> {
    pub got: &'a Got,
    pub two: bool,
    pub table: &'a str,
}

impl Looked<'_> {
    /// The units per em of one of the files.
    pub fn upm(&self, side: usize) -> f32 {
        self.got.answer.as_ref().ok().map_or(1000.0, |answer| number(answer.get("upm").and_then(|upm| upm.get(side))).max(1.0))
    }
}

/// A tile of a glyph, and one that holds those of two files.
const TILE: egui::Vec2 = vec2(82.0, 104.0);
const TILE_TWO: f32 = 164.0;
/// The points of an em in a tile.
const EM: f32 = 60.0;
const CHART: f32 = 270.0;
/// The color the engine gives the layers that take the color of the text.
const FOREGROUND: [u8; 4] = [0x1d, 0x1f, 0x22, 0xff];

pub fn items(got: &Got) -> Vec<&Value> {
    got.answer.as_ref().ok().and_then(|answer| answer.get("items")?.as_array()).into_iter().flatten().collect()
}

pub fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn number(value: Option<&Value>) -> f32 {
    value.and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-1.0e6, 1.0e6) as f32
}

pub fn color(value: &Value) -> Option<Color32> {
    let part = |at: usize| value.get(at).and_then(Value::as_u64).map(|v| v.min(255) as u8);
    Some(Color32::from_rgba_unmultiplied(part(0)?, part(1)?, part(2)?, part(3)?))
}

/// Draws the glyphs of a picture with their origin at `at`; `outline` has those that are there.
pub fn paint<'g>(ui: &Ui, outline: &impl Fn(&str) -> Option<&'g BezPath>, painter: &egui::Painter, pic: &Value, at: egui::Pos2, scale: f32) {
    let ink = Look::of(ui).ink;
    for glyph in pic.get("g").and_then(Value::as_array).into_iter().flatten() {
        let Some(path) = glyph.get(0).and_then(Value::as_str).and_then(outline) else { continue };
        let origin = at + vec2(number(glyph.get(1)) * scale, -number(glyph.get(2)) * scale);
        let layer = glyph.get(3);
        let foreground =
            layer.is_some_and(|layer| layer.as_array().is_some_and(|l| l.iter().filter_map(Value::as_u64).eq(FOREGROUND.map(u64::from))));
        let colour = layer.filter(|_| !foreground).and_then(color).unwrap_or(ink);
        fill(painter, path, origin, scale, colour);
    }
}

/// Words on as many lines as they need in `width`. They are drawn from the place where a line begins to read, turned by its [`Way`].
pub fn lines(ui: &Ui, words: String, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(words, FontId::proportional(size::WORDS), color, width);
    job.halign = if way::from_right() { Align::Max } else { Align::Min };
    ui.painter().layout_job(job)
}

pub fn width_of(pic: &Value) -> f32 {
    number(pic.get("w")).max(0.0)
}

/// Gives the first item that is to be had, when the view is one that comes a page at a time.
pub fn show(ui: &mut Ui, looked: &Looked<'_>, listed: &mut Rows) -> Option<usize> {
    let Ok(answer) = &looked.got.answer else { return None };
    let total = answer.get("total").and_then(Value::as_u64).unwrap_or(0) as usize;
    let kind = text(answer, "view");
    if total == 0 {
        let found = looked.got.params.get("find").and_then(Value::as_str).is_some_and(|find| !find.is_empty());
        let differing = looked.got.params.get("differing").and_then(Value::as_bool) == Some(true);
        let why = match (found, differing) {
            (true, _) => "Nothing found.",
            (_, true) => "Nothing differs.",
            _ => "Nothing in this table.",
        };
        ui.label(RichText::new(t(why)).size(size::WORDS).color(Look::of(ui).quiet));
        return None;
    }
    let mut from = None;
    match kind {
        "chart" => chart(ui, looked),
        "tiles" => from = Some(tiles(ui, looked, total)),
        "rows" => listed.show(ui, looked),
        "fields" => fields(ui, looked),
        _ => {}
    }
    if answer.get("capped").and_then(Value::as_bool) == Some(true) {
        ui.label(RichText::new(t("The table holds more than is shown.")).size(size::SMALL).color(Look::of(ui).warn));
    }
    from
}

fn tiles(ui: &mut Ui, looked: &Looked<'_>, total: usize) -> usize {
    let look = Look::of(ui);
    let got = looked.got;
    let Ok(answer) = &got.answer else { return 0 };
    let sides = answer.get("sides").and_then(Value::as_bool) == Some(true);
    let pairs = looked.table == "GPOS" || looked.table == "kern";
    let least = if looked.two {
        TILE_TWO
    } else if pairs {
        100.0
    } else {
        TILE.x
    };
    let room = ui.available_width() - 10.0;
    let across = (((room + gap::s()) / (least + gap::s())).floor() as usize).max(1);
    let wide = (room - gap::s() * (across - 1) as f32) / across as f32;
    let first = got.params.get("from").and_then(Value::as_u64).unwrap_or(0) as usize;
    let had = items(got);
    let mut needed = first;
    ui.spacing_mut().item_spacing = vec2(gap::s(), gap::s());
    let lines = total.div_ceil(across);
    ScrollArea::vertical().id_salt(("tiles", looked.table)).auto_shrink(false).show_rows(ui, TILE.y, lines, |ui, seen| {
        // The page is that of the first tile seen; it reaches a page further than that.
        needed = seen.start * across;
        for line in seen {
            ui.horizontal(|ui| {
                for place in line * across..((line + 1) * across).min(total) {
                    let (rect, response) = ui.allocate_exact_size(vec2(wide, TILE.y), Sense::hover());
                    ui.painter().rect_filled(rect, size::RADIUS, look.paper);
                    let Some(item) = place.checked_sub(first).and_then(|at| had.get(at)) else {
                        ui.ctx().request_repaint();
                        continue;
                    };
                    tile(ui, looked, rect, item, sides);
                    let label = text(item, "label");
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label));
                    response.on_hover_text(label);
                }
            });
        }
    });
    needed
}

fn tile(ui: &Ui, looked: &Looked<'_>, rect: Rect, item: &Value, sides: bool) {
    let look = Look::of(ui);
    let got = looked.got;
    let differs = item.get("differs").and_then(Value::as_bool) == Some(true);
    if differs {
        ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.5, look.bad), StrokeKind::Inside);
    }
    let halves: &[(usize, &str)] = if looked.two { &[(0, "a"), (1, "b")] } else { &[(0, "a")] };
    let (each, way) = (rect.width() / halves.len() as f32, Way::of(rect));
    for &(side, key) in halves {
        let half = way.rect(Rect::from_min_size(rect.min + vec2(side as f32 * each, 0.0), vec2(each, rect.height())));
        let Some(cell) = item.get(key) else {
            words_in(ui, half, own("–"), FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
            continue;
        };
        if let Some(pic) = cell.get("pics").and_then(|pics| pics.get(0)) {
            let wide = width_of(pic);
            // A tall glyph is drawn smaller: its accents stay inside the tile.
            let top = pic.get("g").and_then(Value::as_array).into_iter().flatten().filter_map(|glyph| {
                let path = got.glyphs.get(glyph.get(0)?.as_str()?)?;
                (!path.elements().is_empty()).then(|| number(glyph.get(2)) + path.bounding_box().y1 as f32)
            });
            let top = top.fold(1.0_f32, f32::max);
            let scale = (EM / looked.upm(side)).min((half.width() - 10.0) / wide.max(1.0)).min(52.0 / top);
            let at = pos2(half.center().x - wide * scale / 2.0, half.top() + 56.0);
            let painter = ui.painter().with_clip_rect(half.intersect(ui.clip_rect()));
            if sides {
                for x in [at.x, at.x + wide * scale] {
                    painter.vline(x, (half.top() + 8.0)..=(half.top() + 70.0), Stroke::new(1.0, look.level));
                }
            }
            paint(ui, &|key| got.glyphs.get(key), &painter, pic, at, scale);
        }
        let (value, sub) = (text(cell, "text"), told(text(cell, "sub")));
        let below = [value, sub.as_str()].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" · ");
        let line = Rect::from_min_size(pos2(half.left() + 3.0, half.bottom() - 17.0), vec2(half.width() - 6.0, 13.0));
        words_in(ui, line, own(below), FontId::proportional(size::SMALL), if differs { look.bad } else { look.quiet }, Align2::CENTER_CENTER);
    }
    // A pair is told by its letters; its name stands under the pointer.
    if !matches!(looked.table, "GPOS" | "kern") {
        let line = Rect::from_min_size(pos2(rect.left() + 3.0, rect.bottom() - 32.0), vec2(rect.width() - 6.0, 15.0));
        words_in(ui, line, own(text(item, "label")), FontId::proportional(size::WORDS), look.text, Align2::CENTER_CENTER);
    }
}

fn fields(ui: &mut Ui, looked: &Looked<'_>) {
    let items = items(looked.got);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt(("fields", looked.table)).auto_shrink(false).show(ui, |ui| {
        for item in items {
            let look = Look::of(ui);
            let full = ui.available_width() - 10.0;
            let names = (full * 0.28).clamp(110.0, 200.0);
            let columns: &[(usize, &str)] = if looked.two { &[(0, "a"), (1, "b")] } else { &[(0, "a")] };
            let room = (full - names) / columns.len() as f32 - gap::s();
            let differs = item.get("differs").and_then(Value::as_bool) == Some(true);
            let galleys: Vec<_> = columns
                .iter()
                .map(|&(side, name)| {
                    let words = item.get(name).map_or("–", |cell| text(cell, "text"));
                    let color = if differs && side > 0 { look.bad } else { look.text };
                    lines(ui, words.to_owned(), color, room)
                })
                .collect();
            let high = galleys.iter().map(|galley| galley.size().y + 12.0).fold(30.0, f32::max);
            let (rect, _) = ui.allocate_exact_size(vec2(full, high), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());
            let way = Way::of(rect);
            // The tag is the language of a name. A field the app has no name for is called as in the format.
            let (label, tag) = (told(text(item, "label")), told(text(item, "tag")));
            let label = if tag.is_empty() { label } else { format!("{label}, {tag}") };
            let named = Rect::from_min_size(rect.min, vec2(names - gap::s(), 30.0));
            words_in(ui, way.rect(named), own(label), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
            for (at, galley) in galleys.into_iter().enumerate() {
                let corner = pos2(rect.left() + names + at as f32 * (room + gap::s()), rect.top() + (30.0 - 15.0) / 2.0);
                ui.painter().galley(way.pos(corner), galley, look.text);
            }
        }
    });
}

fn chart(ui: &mut Ui, looked: &Looked<'_>) {
    let got = looked.got;
    let Ok(answer) = &got.answer else { return };
    let items = items(got);
    let Some((head, values)) = items.split_first() else { return };
    // The letters are not an item when a search or the filter leaves them out.
    let charted = text(head, "key").is_empty();
    let values = if charted { values } else { &items[..] };
    ScrollArea::vertical().id_salt(("chart", looked.table)).auto_shrink(false).show(ui, |ui| {
        let full = ui.available_width() - 10.0;
        if charted {
            let columns: &[(usize, &str)] = if looked.two { &[(0, "a"), (1, "b")] } else { &[(0, "a")] };
            // Where two charts beside each other would leave the letters no room, one stands over the other.
            let stacked = looked.two && full < 600.0;
            let wide = if stacked { full } else { (full - gap::s() * (columns.len() - 1) as f32) / columns.len() as f32 };
            let layout = if stacked { Layout::top_down(Align::Min) } else { Layout::left_to_right(Align::Min) };
            ui.with_layout(way::layout(layout), |ui| {
                ui.spacing_mut().item_spacing.x = gap::s();
                for &(side, name) in columns {
                    let (rect, _) = ui.allocate_exact_size(vec2(wide, CHART), Sense::hover());
                    let upm = number(answer.get("upm").and_then(|upm| upm.get(side))).max(1.0);
                    if let Some(cell) = head.get(name) {
                        heights(ui, got, rect, cell, upm);
                    }
                }
            });
            ui.add_space(gap::s());
        }
        let across = match (looked.two, full < 560.0) {
            (true, true) => 1,
            (false, false) => 4,
            _ => 2,
        };
        let each = (full - gap::xl() * (across - 1) as f32) / across as f32;
        ui.spacing_mut().item_spacing = vec2(gap::xl(), 0.0);
        for line in values.chunks(across) {
            ui.horizontal(|ui| {
                for item in line {
                    let look = Look::of(ui);
                    let (rect, _) = ui.allocate_exact_size(vec2(each, 29.0), Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());
                    let font = FontId::proportional(size::WORDS);
                    let value = |name: &str| item.get(name).map_or("–", |cell| text(cell, "text"));
                    let way = Way::of(rect);
                    let differs = item.get("differs").and_then(Value::as_bool) == Some(true);
                    let room = if looked.two {
                        let second = Rect::from_min_max(pos2(rect.right() - rect.width() * 0.22, rect.top()), rect.max);
                        let first = second.translate(vec2(-second.width() - gap::s(), 0.0));
                        words_in(ui, way.rect(first), own(value("a")), font.clone(), look.text, Align2::RIGHT_CENTER);
                        let color = if differs { look.bad } else { look.text };
                        words_in(ui, way.rect(second), own(value("b")), font.clone(), color, Align2::RIGHT_CENTER);
                        first.left() - gap::s()
                    } else {
                        words_in(ui, rect, own(value("a")), font.clone(), look.text, Align2::RIGHT_CENTER);
                        let wide = ui.painter().layout_no_wrap(value("a").to_owned(), font.clone(), look.text).size().x;
                        rect.right() - wide - gap::xs()
                    };
                    words_in(ui, way.rect(rect.with_max_x(room)), told_as(text(item, "label")), font, look.text, Align2::LEFT_CENTER);
                }
            });
        }
    });
}

/// The heights as lines on letters of the font, their names at the left and their values at the right, in every language.
fn heights(ui: &Ui, got: &Got, rect: Rect, cell: &Value, upm: f32) {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, size::RADIUS, look.paper);
    let lines: Vec<(&str, f32)> = cell
        .get("lines")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|line| (line.get(0).and_then(Value::as_str).unwrap_or_default(), number(line.get(1))))
        .collect();
    let highest = lines.iter().map(|line| line.1).fold(upm * 0.5, f32::max);
    let lowest = lines.iter().map(|line| line.1).fold(0.0, f32::min);
    let scale = (rect.height() - 52.0) / (highest - lowest).max(1.0);
    let base = rect.top() + 30.0 + highest * scale;
    let y = |value: f32| base - value * scale;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    for &(name, value) in &lines {
        let strong = name.starts_with("Typo") || name == "Baseline" || name.ends_with("scender");
        painter.hline(rect.x_range(), y(value), Stroke::new(1.0, if strong { look.quiet } else { look.line }));
    }
    if let Some(pic) = cell.get("pics").and_then(|pics| pics.get(0)) {
        // Between the names and the values where there is room.
        let wide = |name: &str| painter.layout_no_wrap(told(name), FontId::proportional(size::SMALL), look.quiet).size().x;
        let names = lines.iter().map(|line| wide(line.0) + 20.0).fold(118.0, f32::max);
        let room = (rect.width() - (names + 42.0)).max(40.0);
        let letters = scale.min(room / width_of(pic).max(1.0));
        let x = rect.left() + names + (room - width_of(pic) * letters).max(0.0) / 2.0;
        paint(ui, &|key| got.glyphs.get(key), &painter, pic, pos2(x, base), letters);
    }
    // Each name stands above its line; those that would lie on each other move down.
    let mut order = lines.clone();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut free = rect.top();
    for (name, value) in order {
        let font = FontId::proportional(size::SMALL);
        let number = painter.layout_no_wrap(value.to_string().replace('-', "−"), font.clone(), look.text);
        let name = painter.layout_no_wrap(told(name), font, look.quiet);
        // Letters of another script can be higher than the numbers: the name goes up by that, to stay off the line.
        let more = (name.size().y - number.size().y).max(0.0);
        let above = y(value) - 16.0;
        let (top, up) = if above - more >= free { (above, more) } else { ((y(value) + 2.0).max(free), 0.0) };
        let top = top.min(rect.bottom() - 15.0 - more);
        free = top - up + 14.0 + more;
        painter.galley(pos2(rect.left() + 10.0, top - up), name, look.quiet);
        painter.galley(pos2(rect.right() - 10.0 - number.size().x, top), number, look.text);
    }
}
