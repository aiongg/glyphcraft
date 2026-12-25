//! The panel Bitmaps (card B4): the pixels of a glyph at one pixel size. The strokes, the tools and what is shown are the
//! Bitmap Glyph Editor's (`shell::bitmap_editor`), its canvas is [`crate::panels::bitmap_editor::pixels`].

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Color32, Layout, Painter, Rect, Shape, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::models::bitmap_editor::BitmapEditorModel;
use crate::app::models::font_view::{StrikeCell, StrikeShown};
use crate::canvas::tokens::{chosen, metric_line};
use crate::panels::bitmap_editor::{BitmapEditorWords, MIN_GRID_CELL, paint_bitmap, pixels};
use crate::places::kit::panel::{Choice, HeadIcon, IconButton, List, MenuRow, Number, Section, Slider, Turn, body_and_foot, empty, foot, one};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{DARK, LIGHT, Look, part};
use crate::places::{PlaceCx, inset};
use crate::shell::bitmap_editor::{PixelFrame, SET, WINDOW};
use crate::shell::dock::PanelId;

/// It opens in a font without sizes too, where the first one is added: its command is about a glyph of a size.
pub const DEF: PanelDef =
    PanelDef::new("edit.bitmaps", |w| &w.edit_bitmaps, |w| &w.edit_bitmaps_for, "tool-pixel", Stands::Window(None), Body::Own(show))
        .reads(&[PanelId::BitmapEditor])
        .menu(rows, picked);

craft::ui::words! {
    /// The words of the panel Bitmaps, beside those of the Bitmap Glyph Editor.
    pub struct BitmapWords {
        size: "glyphcraftBitmaps.size" = "Pixel size";
        ppem: template "glyphcraftBitmaps.ppem" = "{size} ppem";
        /// A size with shades of gray.
        gray: template "glyphcraftBitmaps.gray" = "{size} ppem, {depth} bits";
        redraw: "glyphcraftBitmaps.redraw" = "Redraw from Outline";
        add: "glyphcraftBitmaps.add" = "Add Size…";
        delete: "glyphcraftBitmaps.delete" = "Delete Size";
        settings: "glyphcraftBitmaps.settings" = "Size Settings…";
        shade: "glyphcraftBitmaps.shade" = "Shade";
        /// The panel in a font without sizes, and without a glyph.
        no_size: "glyphcraftBitmaps.noSize" = "No pixel sizes";
        no_glyph: "glyphcraftBitmaps.noGlyph" = "No glyph selected";
    }
}

/// The rows of the panel's menu that are no tool.
const OUTLINE: &str = "bitmaps.outline";
const GRID: &str = "bitmaps.grid";
const SETTINGS: &str = "bitmaps.settings";
/// The icons of the bottom row.
const ADD: &str = "add";
const DELETE: &str = "delete";
/// The room between the actual-size picture and the edges of the bottom row, in points.
const AROUND: f32 = part::XS;

/// What the panel keeps from pass to pass: what its menu says, which is asked for without the font at hand.
#[derive(Default)]
pub struct State {
    tool: String,
    outline: bool,
    grid: bool,
    strike: Option<(u16, u8)>,
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let state = &edit.panels.bitmaps;
    let words = Env::of(ui).words::<BitmapWords>();
    let editor = Env::of(ui).words::<BitmapEditorWords>();
    let none = state.strike.is_none();
    let tool = |word: &'static str, name: &str, icon: Icon| MenuRow::new(word, name).icon(icon).on(state.tool == word).off(none);
    vec![
        MenuRow::Head(editor.tool.as_str().to_string()),
        tool("pencil", editor.pencil.as_str(), Icon::Pencil),
        tool("line", editor.line.as_str(), Icon::Straight),
        tool("rectangle", editor.rectangle.as_str(), Icon::Rectangle),
        tool("filledRectangle", editor.filled_rectangle.as_str(), Icon::Rectangle),
        tool("ellipse", editor.ellipse.as_str(), Icon::Oval),
        tool("filledEllipse", editor.filled_ellipse.as_str(), Icon::Oval),
        tool("shift", editor.shift.as_str(), Icon::Across),
        tool("magnify", editor.magnify.as_str(), Icon::Zoom),
        tool("hand", editor.hand.as_str(), Icon::Hand),
        MenuRow::Line,
        MenuRow::new(OUTLINE, editor.outline.as_str()).on(state.outline).off(none),
        MenuRow::new(GRID, editor.grid.as_str()).on(state.grid).off(none),
        MenuRow::Line,
        MenuRow::new(SETTINGS, words.settings.as_str()).off(none),
    ]
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    let state = &edit.panels.bitmaps;
    let set = |params: Value| CommandRef::with_params(SET, params);
    match (id, state.strike) {
        (OUTLINE, _) => cx.edit(set(json!({ "outline": !state.outline }))),
        (GRID, _) => cx.edit(set(json!({ "grid": !state.grid }))),
        (SETTINGS, Some(strike)) => {
            let params = json!({ "dialog": "dialog.strikeProperties", "params": { "strike": strike_param(strike) } });
            cx.edit(CommandRef::with_params("dialog.open", params));
        }
        (SETTINGS, None) => {}
        (tool, _) => cx.edit(set(json!({ "tool": tool }))),
    }
}

fn strike_param((ppem, depth): (u16, u8)) -> Value {
    json!({ "ppem": ppem, "depth": depth })
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<BitmapWords>();
    let editor = Env::of(ui).words::<BitmapEditorWords>();
    let choices: Vec<Choice<(u16, u8)>> =
        cx.view.doc.font.bitmap_strikes.iter().map(|s| Choice::new((s.ppem, s.depth), named(&words, s.ppem, s.depth))).collect();
    let all = ui.available_rect_before_wrap();
    let floor = all.bottom() - part::foot();

    let app = cx.old_window();
    let settings = app.session.settings();
    // Without a color the person chose the lines have one that shows among the pixels.
    let chosen_lines = [&LIGHT, &DARK].map(|look| chosen(settings, "metricLines", look.dark).map(|_| metric_line(settings, look)));
    let model: &BitmapEditorModel = &app.models.bitmap_editor;
    let (canvas, sent) = (&mut app.bitmap_canvas, &mut app.sent);
    let shown = model.strike.filter(|_| !choices.is_empty());
    let now = shown.map(|s| (s.ppem, s.depth));
    edit.panels.bitmaps = State { tool: model.tool.clone(), outline: model.show_outline, grid: model.show_grid, strike: now };

    let body = |ui: &mut Ui| {
        let (Some(strike), Some(glyph)) = (shown, model.glyph.as_deref()) else {
            inset(ui, part::SIDE, |ui| empty(ui, if choices.is_empty() { words.no_size.as_str() } else { words.no_glyph.as_str() }));
            return None;
        };
        ui.add_space(part::M);
        let ask = Section::bare(ui, "bitmaps.size", |ui| head(ui, &words, model, now, glyph, &choices));
        let top = ui.cursor().top();
        let room = Rect::from_min_max(pos2(all.left(), top), pos2(all.right(), floor.max(top)));
        let look = &Look::of(ui);
        let [light, dark] = chosen_lines;
        let lines = if look.dark { dark } else { light }.unwrap_or(look.side);
        ui.painter().rect_filled(room, 0.0, look.paper);
        ui.painter().hline(room.x_range(), room.top() + 0.5, look.rule());
        let under = Rect::from_min_max(pos2(room.left(), room.top() + 1.0), room.max);
        if under.height() > part::row() {
            kit::part(ui, under, "bitmaps.pixels", Layout::top_down(Align::Min), |ui| {
                pixels(ui, &editor, model, strike, canvas, sent, &|painter, frame, area| paint(painter, frame, area, model, strike, look, lines));
            });
        }
        ui.allocate_space(room.size());
        ask
    };
    let below = |ui: &mut Ui| {
        if let Some(cell) = model.bitmap.as_deref().filter(|_| shown.is_some()) {
            actual_size(ui, cell, editor.actual_size.as_str());
        }
        let add = HeadIcon::new(ADD, Icon::Plus, words.add.as_str());
        foot(ui, vec![add], vec![HeadIcon::new(DELETE, Icon::Trash, words.delete.as_str()).off(now.is_none())])
    };
    let (ask, pressed) = body_and_foot(ui, "edit.bitmaps", body, below);

    let glyph = app.view.bitmap_editor.glyph.clone();
    match ask {
        Some(Ask::Size(strike)) => {
            let mut params = json!({ "strike": strike_param(strike) });
            // The panel stays on the glyph it was opened on, else it goes on following the one that is edited.
            if let (Some(glyph), Some(map)) = (glyph, params.as_object_mut()) {
                map.insert("glyph".into(), json!(glyph));
            }
            cx.edit(CommandRef::with_params(WINDOW, params));
        }
        Some(Ask::Redraw(params)) => cx.run("bitmap.regenerateGlyphs", params),
        Some(Ask::Shade(level)) => cx.edit(CommandRef::with_params(SET, json!({ "level": level }))),
        None => {}
    }
    match (pressed, now) {
        // As in the menu, it asks which size.
        (Some(ADD), _) => cx.fire(CommandRef::new("bitmap.setStrikes")),
        (Some(DELETE), Some(strike)) => cx.run("bitmap.setStrikes", json!({ "remove": [strike_param(strike)] })),
        _ => {}
    }
}

/// What was asked for over the canvas.
enum Ask {
    Size((u16, u8)),
    /// With the parameters of `bitmap.regenerateGlyphs`.
    Redraw(Value),
    Shade(u8),
}

fn named(words: &BitmapWords, ppem: u16, depth: u8) -> String {
    let size = ppem.to_string();
    if depth > 1 {
        words.gray.fill(&[("size", size.as_str()), ("depth", depth.to_string().as_str())])
    } else {
        words.ppem.fill(&[("size", size.as_str())])
    }
}

/// The size, the button that draws the glyph again, and in a size with grays the shade that is drawn with.
fn head(
    ui: &mut Ui,
    words: &BitmapWords,
    model: &BitmapEditorModel,
    now: Option<(u16, u8)>,
    glyph: &str,
    choices: &[Choice<(u16, u8)>],
) -> Option<Ask> {
    let rect = one(ui);
    let slot = Rect::from_center_size(pos2(rect.right() + part::OUT - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
    let field = Rect::from_min_max(rect.min, pos2(slot.left() - part::XS, rect.bottom()));
    let [slot, field] = [slot, field].map(|at| Way::of(rect).rect(at));
    let mut ask = List::new(words.size.as_str(), now.as_ref(), choices).show(ui, field).map(Ask::Size);
    let redraw = IconButton::new(Icon::Refresh, words.redraw.as_str()).show(ui, slot).clicked();
    if let Some(strike) = now.filter(|_| redraw) {
        ask = Some(Ask::Redraw(json!({ "glyphs": [glyph], "strikes": [strike_param(strike)] })));
    }
    if now.is_some_and(|(_, depth)| depth > 1) {
        let number = Number::new(words.shade.as_str(), Some(f64::from(model.level))).range(0.0..=f64::from(model.max_level.max(1)));
        if let Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) = Slider::new(number).show(ui) {
            ask = Some(Ask::Shade(to.round().clamp(0.0, f64::from(u8::MAX)) as u8));
        }
    }
    ask
}

/// The bitmap at one screen pixel a pixel, in the middle of the bottom row, while it fits there.
fn actual_size(ui: &Ui, cell: &StrikeCell, name: &str) {
    let line = ui.available_rect_before_wrap();
    let pixel = 1.0 / ui.pixels_per_point().max(f32::MIN_POSITIVE);
    let size = vec2(f32::from(cell.width) * pixel, f32::from(cell.height) * pixel);
    if size.y > line.height() - 2.0 * AROUND || size.x > line.width() - 4.0 * part::slot() {
        return;
    }
    // On whole screen pixels, so that it shows unscaled.
    let snap = |v: f32| (v / pixel).round() * pixel;
    let at = line.center() - size / 2.0;
    let rect = Rect::from_min_size(pos2(snap(at.x), snap(at.y)), size);
    paint_bitmap(ui.painter(), rect, cell, Look::of(ui).ink);
    kit::tip(ui, "bitmaps.actual", rect.expand(AROUND), name);
}

/// The pixels as squares with a line of paper between them, the lines of the size, and the outline.
fn paint(
    painter: &Painter,
    frame: &PixelFrame,
    (left, bottom, right, top): (i32, i32, i32, i32),
    model: &BitmapEditorModel,
    strike: StrikeShown,
    look: &Look,
    lines: Color32,
) {
    let at = |x: i32, y: i32| frame.to_screen(f64::from(x), f64::from(y));
    let (Some(a), Some(b)) = (at(left, top), at(right, bottom)) else { return };
    painter.rect_filled(Rect::from_two_pos(a, b), 0.0, look.hair);
    if let Some(cell) = &model.bitmap {
        let corners =
            (at(cell.left, cell.bottom.saturating_add(i32::from(cell.height))), at(cell.left.saturating_add(i32::from(cell.width)), cell.bottom));
        if let (Some(p), Some(q)) = corners {
            paint_bitmap(painter, Rect::from_two_pos(p, q), cell, look.ink);
        }
    }
    let line = |from: Option<egui::Pos2>, to: Option<egui::Pos2>, stroke: Stroke| {
        if let (Some(p), Some(q)) = (from, to) {
            painter.line_segment([p, q], stroke);
        }
    };
    if model.show_grid && frame.cell >= MIN_GRID_CELL {
        let gap = Stroke::new(1.0, look.paper);
        for x in left..=right {
            line(at(x, bottom), at(x, top), gap);
        }
        for y in bottom..=top {
            line(at(left, y), at(right, y), gap);
        }
    }
    let metric = Stroke::new(1.0, lines);
    for y in [0, strike.ascent, strike.descent.saturating_neg()] {
        line(at(left, y), at(right, y), metric);
    }
    for x in [0, model.advance] {
        line(at(x, bottom), at(x, top), metric);
    }
    if model.show_outline {
        for contour in &model.guide.contours {
            let points: Vec<egui::Pos2> = contour.iter().filter_map(|[x, y]| frame.to_screen(f64::from(*x), f64::from(*y))).collect();
            if points.len() > 1 {
                painter.add(Shape::closed_line(points, Stroke::new(1.0, look.between)));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use serde_json::json;

    use crate::places::testing::{go, press, started, steps};
    use crate::testing::TestApp;

    fn panel(add: serde_json::Value) -> TestApp {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        if !add.is_null() {
            t.ok("engine.execute", json!({"command": "bitmap.setStrikes", "params": {"add": add}}));
        }
        t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.bitmaps", "show": true}}));
        t.frames(6);
        t
    }

    fn sizes(t: &TestApp) -> Vec<u16> {
        t.app.session.font().unwrap().bitmap_strikes.iter().map(|s| s.ppem).collect()
    }

    /// A size is picked, drawn again from the outline and deleted, each as one step of its own command.
    #[test]
    fn a_size_is_picked_redrawn_and_deleted() {
        let mut t = panel(json!([{"ppem": 12}, {"ppem": 16}]));
        press(&mut t, "Pixel size");
        press(&mut t, "16 ppem");
        t.frames(3);
        assert_eq!(t.app.view.bitmap_editor.strike, Some((16, 1)));
        assert_eq!(t.app.view.bitmap_editor.glyph, None, "the panel still follows the glyph");

        let pixel = json!({"glyph": "n", "strike": {"ppem": 16, "depth": 1}, "pixels": [{"x": 0, "y": -2, "value": 1}]});
        t.ok("engine.execute", json!({"command": "bitmap.setPixels", "params": pixel}));
        t.frames(3);
        let height = |t: &TestApp| t.app.session.font().unwrap().bitmap_strikes[1].glyph("n").unwrap().height;
        let (before, drawn) = (steps(&t), height(&t));
        press(&mut t, "Redraw from Outline");
        t.frames(3);
        assert_eq!(steps(&t), before + 1);
        assert!(height(&t) < drawn, "the pixel under the baseline is gone");

        press(&mut t, "Delete Size");
        t.frames(3);
        assert_eq!(sizes(&t), [12]);
    }

    /// A font without sizes shows the panel all the same: the first size is added there.
    #[test]
    fn a_font_without_sizes_has_the_button_that_adds_one() {
        let mut t = panel(json!(null));
        press(&mut t, "Add Size…");
        t.frames(3);
        assert_ne!(t.ok("ui.inspect", json!({}))["dialog"], json!(null), "it asks which size");
        assert!(sizes(&t).is_empty());
    }
}
