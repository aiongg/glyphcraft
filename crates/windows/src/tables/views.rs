//! The views of a table: heights on letters, a tile for each glyph or pair, a row for each feature or class, and plain
//! names with their values. Only what is seen is drawn.

use std::collections::BTreeSet;

use egui::{Align2, Color32, FontId, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Look, Value, gap, size};

use super::asked::Got;

pub struct Looked<'a> {
    pub got: &'a Got,
    pub two: bool,
    pub table: &'a str,
}

/// A tile of a glyph, and one that holds those of two files.
const TILE: egui::Vec2 = vec2(82.0, 104.0);
const TILE_TWO: f32 = 164.0;
/// The points of an em in a tile and in a chip.
const EM: f32 = 60.0;
const CHIP_EM: f32 = 38.0;
const CHIP: f32 = 50.0;
const CHART: f32 = 270.0;
/// The room of the names of the features.
const NAMES: f32 = 150.0;
/// The color the engine gives the layers that take the color of the text.
const FOREGROUND: [u8; 4] = [0x1d, 0x1f, 0x22, 0xff];

fn items(got: &Got) -> Vec<&Value> {
    got.answer.as_ref().ok().and_then(|answer| answer.get("items")?.as_array()).into_iter().flatten().collect()
}

fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: Option<&Value>) -> f32 {
    value.and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-1.0e6, 1.0e6) as f32
}

fn color(value: &Value) -> Option<Color32> {
    let part = |at: usize| value.get(at).and_then(Value::as_u64).map(|v| v.min(255) as u8);
    Some(Color32::from_rgba_unmultiplied(part(0)?, part(1)?, part(2)?, part(3)?))
}

/// Draws the glyphs of a picture with their origin at `at`.
fn paint(ui: &Ui, got: &Got, painter: &egui::Painter, pic: &Value, at: egui::Pos2, scale: f32) {
    let ink = Look::of(ui).ink;
    for glyph in pic.get("g").and_then(Value::as_array).into_iter().flatten() {
        let Some(path) = glyph.get(0).and_then(Value::as_str).and_then(|key| got.glyphs.get(key)) else { continue };
        let origin = at + vec2(number(glyph.get(1)) * scale, -number(glyph.get(2)) * scale);
        let layer = glyph.get(3);
        let foreground =
            layer.is_some_and(|layer| layer.as_array().is_some_and(|l| l.iter().filter_map(Value::as_u64).eq(FOREGROUND.map(u64::from))));
        let colour = layer.filter(|_| !foreground).and_then(color).unwrap_or(ink);
        fill(painter, path, origin, scale, colour);
    }
}

fn width_of(pic: &Value) -> f32 {
    number(pic.get("w")).max(0.0)
}

/// Gives the first item that is to be had, when the view is one that comes a page at a time.
pub fn show(ui: &mut Ui, looked: &Looked<'_>, wide: &mut BTreeSet<String>) -> Option<usize> {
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
        ui.label(RichText::new(why).size(size::WORDS).color(Look::of(ui).quiet));
        return None;
    }
    let mut from = None;
    match kind {
        "chart" => chart(ui, looked),
        "tiles" => from = Some(tiles(ui, looked, total)),
        "rows" => rows(ui, looked, wide),
        "fields" => fields(ui, looked),
        _ => {}
    }
    if answer.get("capped").and_then(Value::as_bool) == Some(true) {
        ui.label(RichText::new("The table holds more than is shown.").size(size::SMALL).color(Look::of(ui).warn));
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
    let across = (((room + gap::S) / (least + gap::S)).floor() as usize).max(1);
    let wide = (room - gap::S * (across - 1) as f32) / across as f32;
    let first = got.params.get("from").and_then(Value::as_u64).unwrap_or(0) as usize;
    let had = items(got);
    let mut needed = first;
    ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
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
    let upm = |side: usize| got.answer.as_ref().ok().map_or(1000.0, |answer| number(answer.get("upm").and_then(|upm| upm.get(side))).max(1.0));
    let halves: &[(usize, &str)] = if looked.two { &[(0, "a"), (1, "b")] } else { &[(0, "a")] };
    let each = rect.width() / halves.len() as f32;
    for &(side, key) in halves {
        let half = Rect::from_min_size(rect.min + vec2(side as f32 * each, 0.0), vec2(each, rect.height()));
        let Some(cell) = item.get(key) else {
            words_in(ui, half, "–", FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
            continue;
        };
        if let Some(pic) = cell.get("pics").and_then(|pics| pics.get(0)) {
            let wide = width_of(pic);
            let scale = (EM / upm(side)).min((half.width() - 10.0) / wide.max(1.0));
            let at = pos2(half.center().x - wide * scale / 2.0, half.top() + 56.0);
            let painter = ui.painter().with_clip_rect(half.intersect(ui.clip_rect()));
            if sides {
                for x in [at.x, at.x + wide * scale] {
                    painter.vline(x, (half.top() + 8.0)..=(half.top() + 70.0), Stroke::new(1.0, look.level));
                }
            }
            paint(ui, got, &painter, pic, at, scale);
        }
        let (value, sub) = (text(cell, "text"), text(cell, "sub"));
        let below = [value, sub].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" · ");
        let line = Rect::from_min_size(pos2(half.left() + 3.0, half.bottom() - 17.0), vec2(half.width() - 6.0, 13.0));
        words_in(ui, line, &below, FontId::proportional(size::SMALL), if differs { look.bad } else { look.quiet }, Align2::CENTER_CENTER);
    }
    // A pair is told by its letters; its name stands under the pointer.
    if !matches!(looked.table, "GPOS" | "kern") {
        let line = Rect::from_min_size(pos2(rect.left() + 3.0, rect.bottom() - 32.0), vec2(rect.width() - 6.0, 15.0));
        words_in(ui, line, text(item, "label"), FontId::proportional(size::WORDS), look.text, Align2::CENTER_CENTER);
    }
}

/// One chip: what a picture shows, and what it turns into. Gives its width.
fn chip_width(pic: &Value, upm: f32) -> f32 {
    let scale = CHIP_EM / upm;
    let part = |pic: &Value| (width_of(pic) * scale).clamp(8.0, 260.0);
    let to = pic.get("to").map_or(0.0, |to| part(to) + 22.0);
    part(pic) + to + 16.0
}

fn chip(ui: &Ui, looked: &Looked<'_>, rect: Rect, pic: &Value, upm: f32) {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, size::RADIUS, look.paper);
    if pic.get("differs").and_then(Value::as_bool) == Some(true) {
        ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.5, look.bad), StrokeKind::Inside);
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let scale = CHIP_EM / upm;
    let base = rect.top() + 34.0;
    let mut x = rect.left() + 8.0;
    paint(ui, looked.got, &painter, pic, pos2(x, base), scale);
    x += (width_of(pic) * scale).clamp(8.0, 260.0);
    if let Some(to) = pic.get("to") {
        painter.text(pos2(x + 11.0, rect.center().y), Align2::CENTER_CENTER, "→", FontId::proportional(size::WORDS), look.quiet);
        paint(ui, looked.got, &painter, to, pos2(x + 22.0, base), scale);
    }
}

fn rows(ui: &mut Ui, looked: &Looked<'_>, wide: &mut BTreeSet<String>) {
    let got = looked.got;
    let Ok(answer) = &got.answer else { return };
    let items = items(got);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt(("rows", looked.table)).auto_shrink(false).show(ui, |ui| {
        for item in items {
            let look = Look::of(ui);
            let key = text(item, "key");
            let open = wide.contains(key);
            let full = ui.available_width() - 10.0;
            let names = if full < 480.0 { 112.0 } else { NAMES };
            let columns: &[(usize, &str)] = if looked.two { &[(0, "a"), (1, "b")] } else { &[(0, "a")] };
            let room = (full - names - gap::S * columns.len() as f32) / columns.len() as f32;
            // The places of the chips of each file, in lines.
            let mut placed = Vec::new();
            let mut high = CHIP;
            for &(side, name) in columns {
                let upm = number(answer.get("upm").and_then(|upm| upm.get(side))).max(1.0);
                let left = names + side as f32 * (room + gap::S);
                let Some(cell) = item.get(name) else { continue };
                let pics: Vec<&Value> = cell.get("pics").and_then(Value::as_array).into_iter().flatten().collect();
                let (mut x, mut y, mut drawn) = (0.0, 0.0, 0);
                // Room for what follows the chips: "+8", and the count of the rules no chip says.
                let after_chips = if text(cell, "text").is_empty() { 44.0 } else { 44.0 + 140.0_f32.min(room / 2.0) };
                for pic in &pics {
                    let chip = chip_width(pic, upm).min(room);
                    // A row that is not opened keeps to one line, with room for what follows.
                    if x + chip > room - if open { 0.0 } else { after_chips } && x > 0.0 {
                        if !open {
                            break;
                        }
                        (x, y) = (0.0, y + CHIP + gap::S);
                    }
                    placed.push((vec2(left + x, y), chip, *pic, upm));
                    x += chip + gap::S;
                    drawn += 1;
                }
                let more = pics.len() - drawn + cell.get("more").and_then(Value::as_u64).unwrap_or(0) as usize;
                let colors: Vec<Color32> = cell.get("colors").and_then(Value::as_array).into_iter().flatten().filter_map(color).collect();
                high = f32::max(high, y + CHIP);
                let after = (vec2(left + x, y), more, text(cell, "text"), colors, left + room);
                placed_after(ui, &mut high, after, &mut |ui, at, after| draw_after(ui, at, after, key, open, wide));
            }
            let (rect, _) = ui.allocate_exact_size(vec2(full, high + 12.0), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());
            let top = rect.top() + 6.0;
            let label = Rect::from_min_size(pos2(rect.left(), top), vec2(names - gap::S, CHIP));
            let painter = ui.painter().with_clip_rect(label.intersect(ui.clip_rect()));
            let galley = painter.layout(text(item, "label").to_owned(), FontId::proportional(size::WORDS), look.text, label.width());
            let tag = text(item, "tag");
            let tagged = if tag.is_empty() { 0.0 } else { 14.0 };
            let above = label.center().y - (galley.size().y + tagged) / 2.0;
            let below = above + galley.size().y;
            painter.galley(pos2(label.left(), above), galley, look.text);
            painter.text(pos2(label.left(), below), Align2::LEFT_TOP, tag, FontId::proportional(size::SMALL), look.quiet);
            for (at, width, pic, upm) in placed {
                chip(ui, looked, Rect::from_min_size(pos2(rect.left(), top) + at, vec2(width, CHIP)), pic, upm);
            }
        }
    });
}

type After<'a> = (egui::Vec2, usize, &'a str, Vec<Color32>, f32);

/// What follows the chips of a cell is drawn after the row has its height; this keeps the room for it.
fn placed_after<'a>(ui: &mut Ui, high: &mut f32, after: After<'a>, draw: &mut dyn FnMut(&mut Ui, egui::Pos2, After<'a>)) {
    let at = ui.cursor().min + after.0 + vec2(0.0, 6.0);
    if !after.3.is_empty() {
        let across = (((after.4 - after.0.x) / 28.0).floor() as usize).max(1);
        *high = f32::max(*high, after.0.y + after.3.len().div_ceil(across) as f32 * 28.0);
    }
    draw(ui, at, after);
}

fn draw_after(ui: &mut Ui, at: egui::Pos2, after: After<'_>, key: &str, open: bool, wide: &mut BTreeSet<String>) {
    let look = Look::of(ui);
    let (place, more, said, colors, right) = after;
    let edge = at.x + (right - place.x);
    let mut x = at.x;
    if more > 0 || open {
        let words = if more > 0 { format!("+{more}") } else { "Less".to_owned() };
        let rect = Rect::from_min_size(pos2(x, at.y + 15.0), vec2(40.0, 20.0));
        let response = ui.interact(rect, ui.id().with(("more", key, place.x.to_bits())), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &words));
        words_in(ui, rect, &words, FontId::proportional(size::WORDS), look.hold, Align2::LEFT_CENTER);
        if response.clicked() {
            if !wide.remove(key) {
                wide.insert(key.to_owned());
            }
            ui.ctx().request_repaint();
        }
        x += 40.0 + gap::S;
    }
    if !said.is_empty() {
        let rect = Rect::from_min_max(pos2(x, at.y + 15.0), pos2(edge.max(x), at.y + 35.0));
        words_in(ui, rect, said, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
    }
    let across = (((right - place.x) / 28.0).floor() as usize).max(1);
    for (number, color) in colors.into_iter().enumerate() {
        let corner = pos2(at.x + (number % across) as f32 * 28.0, at.y + 14.0 + (number / across) as f32 * 28.0);
        let square = Rect::from_min_size(corner, vec2(22.0, 22.0));
        ui.painter().rect(square, 3.0, color, Stroke::new(1.0, look.edge), StrokeKind::Inside);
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
            let room = (full - names) / columns.len() as f32 - gap::S;
            let differs = item.get("differs").and_then(Value::as_bool) == Some(true);
            let galleys: Vec<_> = columns
                .iter()
                .map(|&(side, name)| {
                    let words = item.get(name).map_or("–", |cell| text(cell, "text"));
                    let color = if differs && side > 0 { look.bad } else { look.text };
                    ui.painter().layout(words.to_owned(), FontId::proportional(size::WORDS), color, room)
                })
                .collect();
            let high = galleys.iter().map(|galley| galley.size().y + 12.0).fold(30.0, f32::max);
            let (rect, _) = ui.allocate_exact_size(vec2(full, high), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());
            let tag = text(item, "tag");
            let label = if tag.is_empty() { text(item, "label").to_owned() } else { format!("{}, {tag}", text(item, "label")) };
            let named = Rect::from_min_size(rect.min, vec2(names - gap::S, 30.0));
            words_in(ui, named, &label, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
            for (at, galley) in galleys.into_iter().enumerate() {
                let corner = pos2(rect.left() + names + at as f32 * (room + gap::S), rect.top() + (30.0 - 15.0) / 2.0);
                ui.painter().galley(corner, galley, look.text);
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
            let wide = if stacked { full } else { (full - gap::S * (columns.len() - 1) as f32) / columns.len() as f32 };
            let layout = if stacked { egui::Layout::top_down(egui::Align::Min) } else { egui::Layout::left_to_right(egui::Align::Min) };
            ui.with_layout(layout, |ui| {
                ui.spacing_mut().item_spacing.x = gap::S;
                for &(side, name) in columns {
                    let (rect, _) = ui.allocate_exact_size(vec2(wide, CHART), Sense::hover());
                    let upm = number(answer.get("upm").and_then(|upm| upm.get(side))).max(1.0);
                    if let Some(cell) = head.get(name) {
                        heights(ui, got, rect, cell, upm);
                    }
                }
            });
            ui.add_space(gap::S);
        }
        let across = match (looked.two, full < 560.0) {
            (true, true) => 1,
            (false, false) => 4,
            _ => 2,
        };
        let each = (full - gap::XL * (across - 1) as f32) / across as f32;
        ui.spacing_mut().item_spacing = vec2(gap::XL, 0.0);
        for line in values.chunks(across) {
            ui.horizontal(|ui| {
                for item in line {
                    let look = Look::of(ui);
                    let (rect, _) = ui.allocate_exact_size(vec2(each, 29.0), Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());
                    let font = FontId::proportional(size::WORDS);
                    let value = |name: &str| item.get(name).map_or("–", |cell| text(cell, "text"));
                    words_in(ui, rect, text(item, "label"), font.clone(), look.text, Align2::LEFT_CENTER);
                    let differs = item.get("differs").and_then(Value::as_bool) == Some(true);
                    if looked.two {
                        let second = Rect::from_min_max(pos2(rect.right() - rect.width() * 0.22, rect.top()), rect.max);
                        let first = second.translate(vec2(-second.width() - gap::S, 0.0));
                        words_in(ui, first, value("a"), font.clone(), look.text, Align2::RIGHT_CENTER);
                        words_in(ui, second, value("b"), font, if differs { look.bad } else { look.text }, Align2::RIGHT_CENTER);
                    } else {
                        words_in(ui, rect, value("a"), font, look.text, Align2::RIGHT_CENTER);
                    }
                }
            });
        }
    });
}

/// The heights as lines on letters of the font, their names at the left and their values at the right.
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
        let room = (rect.width() - 160.0).max(40.0);
        let letters = scale.min(room / width_of(pic).max(1.0));
        let x = rect.left() + 118.0 + (room - width_of(pic) * letters).max(0.0) / 2.0;
        paint(ui, got, &painter, pic, pos2(x, base), letters);
    }
    // Each name stands above its line; those that would lie on each other move down.
    let mut order = lines.clone();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut free = rect.top();
    for (name, value) in order {
        let above = y(value) - 16.0;
        let top = if above >= free { above } else { (y(value) + 2.0).max(free) };
        let top = top.min(rect.bottom() - 15.0);
        free = top + 14.0;
        let font = FontId::proportional(size::SMALL);
        painter.text(pos2(rect.left() + 10.0, top), Align2::LEFT_TOP, name, font.clone(), look.quiet);
        painter.text(pos2(rect.right() - 10.0, top), Align2::RIGHT_TOP, value.to_string().replace('-', "−"), font, look.text);
    }
}
