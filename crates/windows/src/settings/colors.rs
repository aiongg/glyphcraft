//! The page Colors: the two canvases with the letters in the colors as they are set, and under them each color for light
//! and dark.

use craft::behavior::GesturePhase;
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Align2, Color32, Event, FontId, Key, Rect, Response, Role, ScrollArea, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, button_if, icon_button, text_or, words, words_as_in, words_in};
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::engine::settings::{COLOR_LABELS, LABEL_NAMES, MAX_NAME_CHARS};
use glyphcraft_kit::{Cx, Label, Look, Value, Way, fill, gap, json, ours, size, t};
use glyphcraft_widgets::color_pick::{fitted, hex, parse};
use glyphcraft_widgets::glyph_cell::label_color;

use super::sample::{self, Ink, Sample};
use super::{set, text};

const COLOR: &str = "appearance.color.";
/// The colors in the order of the list, each by its setting and its name here.
const ORDER: [(&str, &str); 17] = [
    ("cornerNodes", "Corner Nodes"),
    ("smoothNodes", "Smooth Nodes"),
    ("foregroundStroke", "Outline"),
    ("letterFill", "Fill of a Letter"),
    ("backgroundStroke", "Background"),
    ("otherLayersStroke", "Other Masters"),
    ("canvas", "Canvas"),
    ("metricLines", "Metric Lines"),
    ("alignmentZones", "Zones"),
    ("grid", "Grid"),
    ("characterSquare", "Character Square"),
    ("localGuides", "Guides of a Letter"),
    ("globalGuides", "Guides of the Font"),
    ("kerningNegative", "Kerning, Closer"),
    ("kerningPositive", "Kerning, Apart"),
    ("kerningGroupText", "Kerning Group"),
    ("kerningGlyphText", "Kerning Exception"),
];
/// A column of swatches, a swatch, and a row of the list.
const COLUMN: f32 = 38.0;
const SWATCH: f32 = 20.0;
const ROW: f32 = 32.0;

#[derive(Default)]
pub struct Colors {
    /// The setting whose picker is open, and the color a drag in it is at.
    picking: Option<String>,
    dragged: Option<PickedColor>,
    /// Which swatch it hangs at is asked for again when the page was left.
    sample: Sample,
}

impl Colors {
    pub fn leave(&mut self) {
        (self.picking, self.dragged) = (None, None);
    }

    pub fn follow(&mut self, ui: &Ui) {
        if ui.ctx().input(|input| input.viewport().close_requested()) {
            self.leave();
        }
    }

    pub fn picks(&self, id: &str) -> bool {
        self.picking.as_deref() == Some(id)
    }

    /// The picker at `swatch` for the setting `id`, which a click on the swatch opens; `clear` when light can go through
    /// the color. A drag is written once, when it ends.
    pub fn pick_at(&mut self, ui: &mut Ui, cx: &Cx<'_>, id: &str, value: &str, clear: bool, swatch: &Response) {
        if swatch.clicked() {
            let open = self.picks(id);
            self.picking = (!open).then(|| id.to_owned());
            self.dragged = None;
        }
        if !self.picks(id) {
            return;
        }
        let [r, g, b, a] = parse(value).map(|part| f32::from(part) / 255.0);
        let now = self.dragged.unwrap_or_else(|| PickedColor::rgb(Srgba::new(r, g, b, a)));
        // Return closes it. From what the window system sent: a field of the picker takes the key out of the events.
        let entered = ui.input(|input| input.raw.events.iter().any(|event| matches!(event, Event::Key { key: Key::Enter, pressed: true, .. })));
        let mut open = true;
        let popover =
            ColorPopover::new(t("Change Color"), Bind::given(now)).picker(|picker| picker.alpha(clear)).anchor(swatch, Bind::bound(&mut open));
        let shown = fitted(ui, swatch, popover).show(ui);
        for event in shown.events.iter() {
            let Some(picked) = event.value().copied() else { continue };
            self.dragged = Some(picked);
            if matches!(event.phase(), None | Some(GesturePhase::Commit)) {
                set(cx, id.to_owned(), json!(hex(bytes(&picked))));
            }
        }
        if !open || entered {
            self.picking = None;
        }
    }

    /// The color of the setting `id` as it shows now: that of a drag in its picker, else its value.
    fn now(&self, id: &str, value: &str) -> Color32 {
        let [r, g, b, a] = self.dragged.filter(|_| self.picks(id)).map_or_else(|| parse(value), |picked| bytes(&picked));
        Color32::from_rgba_unmultiplied(r, g, b, a)
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, all: &[Value]) {
        let colors: Vec<&Value> = all.iter().filter(|one| text(one, "id").starts_with(COLOR)).collect();
        // Each color by its stem: the names of the order, then any the order doesn't know.
        let mut stems: Vec<(String, String)> = ORDER.iter().map(|(stem, name)| ((*stem).to_owned(), (*name).to_owned())).collect();
        for one in &colors {
            if let Some(stem) = text(one, "id").strip_prefix(COLOR).and_then(|id| id.strip_suffix(".light"))
                && !stems.iter().any(|(known, _)| known == stem)
            {
                let label = text(one, "label");
                stems.push((stem.to_owned(), label.rsplit_once(", ").map_or(label, |(name, _)| name).to_owned()));
            }
        }
        let inks = ["light", "dark"].map(|mode| {
            let color = |stem: &str| {
                let id = format!("{COLOR}{stem}.{mode}");
                let value = colors.iter().find(|one| text(one, "id") == id).map_or("", |one| text(one, "value"));
                self.now(&id, value)
            };
            Ink {
                canvas: color("canvas"),
                corner: color("cornerNodes"),
                smooth: color("smoothNodes"),
                outline: color("foregroundStroke"),
                background: color("backgroundStroke"),
                others: color("otherLayersStroke"),
                line: color("metricLines"),
                zone: color("alignmentZones"),
                closer: color("kerningNegative"),
                apart: color("kerningPositive"),
                group: color("kerningGroupText"),
                exception: color("kerningGlyphText"),
                fill: color("letterFill"),
                grid: color("grid"),
                guide: color("localGuides"),
                font_guide: color("globalGuides"),
            }
        });
        ScrollArea::vertical().id_salt("colors").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.canvases(ui, cx, &inks);
            ui.add_space(gap::m());
            let between = if ui.available_width() > 560.0 { 40.0 } else { gap::l() };
            let half = (ui.available_width() - between) / 2.0;
            let rows = stems.len().div_ceil(2);
            let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0 + size::row(ROW) * rows as f32), Sense::hover());
            for (side, part) in stems.chunks(rows.max(1)).enumerate() {
                let min = whole.min + vec2(side as f32 * (half + between), 0.0);
                let rect = Way::of(whole).rect(Rect::from_min_size(min, vec2(half, whole.height())));
                let mut list = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("colors", side)));
                self.half(&mut list, cx, rect, part, (&colors, &inks));
            }
            let changed: Vec<String> =
                colors.iter().filter(|one| one.get("isSet").and_then(Value::as_bool) == Some(true)).map(|one| text(one, "id").to_owned()).collect();
            ui.add_space(gap::m());
            ui.horizontal(|ui| {
                if button_if(ui, "Reset All", !changed.is_empty()) {
                    self.leave();
                    for id in changed {
                        set(cx, id, Value::Null);
                    }
                }
            });
            labels(ui, cx, all);
        });
    }

    fn canvases(&mut self, ui: &mut Ui, cx: &Cx<'_>, inks: &[Ink; 2]) {
        let look = Look::of(ui);
        let wide = (ui.available_width() - gap::l()) / 2.0;
        let high = (wide * 0.6).clamp(100.0, 220.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0 + high), Sense::hover());
        let way = Way::of(rect);
        for (at, (name, ink)) in ["Light", "Dark"].into_iter().zip(inks).enumerate() {
            let left = rect.left() + at as f32 * (wide + gap::l());
            let title = way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2(wide, 20.0)));
            words_as_in(ui, title, name, Face::Bold, size::WORDS, look.text, Align2::CENTER_CENTER);
            let canvas = way.rect(Rect::from_min_size(pos2(left, rect.top() + 24.0), vec2(wide, high)));
            let response = ui.interact(canvas, ui.scope_id().with(("canvas", at)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Image, true, fill!("{name} canvas", name = Label::from(name)).shown()));
            ui.painter().rect_filled(canvas, 7.0, ink.canvas);
            sample::paint(ui, cx, &mut self.sample, canvas, ink);
            ui.painter().rect_stroke(canvas, 7.0, look.rule(), StrokeKind::Inside);
        }
    }

    /// A half of the list: a column Light and a column Dark with a square swatch per color, the name, and the arrow that
    /// takes back what was changed.
    fn half(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, stems: &[(String, String)], (colors, inks): (&[&Value], &[Ink; 2])) {
        let (look, way) = (Look::of(ui), Way::of(rect));
        let small = |words: &str| ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::SMALL), look.quiet).size().x.ceil();
        let wide = small(t("Light")).max(small(t("Dark"))).max(COLUMN);
        for (at, name) in ["Light", "Dark"].into_iter().enumerate() {
            let head = Rect::from_min_size(rect.min + vec2(at as f32 * (wide + 6.0), 0.0), vec2(wide, 25.0));
            words_in(ui, way.rect(head), name, FontId::proportional(size::SMALL), look.quiet, Align2::CENTER_CENTER);
        }
        ui.painter().hline(rect.x_range(), rect.top() + 25.5, look.rule());
        for (at, (stem, name)) in stems.iter().enumerate() {
            let name = ours(name);
            let row = Rect::from_min_size(rect.min + vec2(0.0, 26.0 + size::row(ROW) * at as f32), vec2(rect.width(), size::row(ROW)));
            ui.painter().hline(row.x_range(), row.bottom() - 0.5, look.rule());
            let mut changed = Vec::new();
            for (side, (mode, column)) in [("light", "Light"), ("dark", "Dark")].into_iter().enumerate() {
                let id = format!("{COLOR}{stem}.{mode}");
                let Some(one) = colors.iter().find(|one| text(one, "id") == id) else { continue };
                if one.get("isSet").and_then(Value::as_bool) == Some(true) {
                    changed.push(id.clone());
                }
                let cell = Rect::from_min_size(row.min + vec2(side as f32 * (wide + 6.0), 0.0), vec2(wide, size::row(ROW)));
                let square = Rect::from_center_size(way.pos(cell.center()), vec2(SWATCH, SWATCH));
                let response = ui.interact(square.expand(4.0), ui.scope_id().with(&id), Sense::click());
                let whole = format!("{name}, {}", t(column));
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &whole));
                // What lets light through stands on the canvas of its mode.
                let ground = inks.get(side).map_or(look.paper, |ink| ink.canvas);
                ui.painter().rect_filled(square, 4.0, ground);
                ui.painter().rect_filled(square, 4.0, self.now(&id, text(one, "value")));
                ui.painter().rect_stroke(square, 4.0, look.rule(), StrokeKind::Inside);
                let response = response.on_hover_text(whole);
                self.pick_at(ui, cx, &id, text(one, "value"), true, &response);
            }
            let left = row.left() + 2.0 * (wide + 6.0);
            let label = Rect::from_min_max(pos2(left, row.top()), pos2(row.right() - size::control(), row.bottom()));
            words(ui, way.rect(label), &name, look.text);
            if !changed.is_empty() {
                let place = Rect::from_min_max(pos2(label.right(), row.top()), row.max);
                let mut back = ui.new_child(UiBuilder::new().max_rect(way.rect(place)).id_salt(("back", stem)));
                back.add_space((size::row(ROW) - size::control()) / 2.0);
                if icon_button(&mut back, "reset", fill!("Reset {name}", name), true) {
                    self.leave();
                    for id in changed {
                        set(cx, id, Value::Null);
                    }
                }
            }
        }
    }
}

/// The color labels of glyphs, each by its dot with the person's name for it; an empty field shows the color's name.
fn labels(ui: &mut Ui, cx: &Cx<'_>, all: &[Value]) {
    let look = Look::of(ui);
    ui.add_space(gap::m());
    let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), gap::m()), Sense::hover());
    ui.painter().hline(rule.x_range(), rule.center().y, look.rule());
    let (title, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    words_as_in(ui, title, "Labels", Face::Bold, size::WORDS, look.text, Align2::LEFT_CENTER);
    let between = gap::xl();
    let column = (ui.available_width() - 2.0 * between) / 3.0;
    let high = size::control() + gap::s();
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0 * high), Sense::hover());
    let way = Way::of(whole);
    for (at, (color, id)) in (0u8..).zip(COLOR_LABELS.into_iter().zip(LABEL_NAMES)) {
        let place = vec2(f32::from(at / 4) * (column + between), f32::from(at % 4) * high);
        let cell = Rect::from_min_size(whole.min + place, vec2(column, size::control()));
        ui.painter().circle_filled(way.pos(pos2(cell.left() + 9.0, cell.center().y)), 9.0, label_color(ColorLabel::Index(at)));
        let room = way.rect(Rect::from_min_max(pos2(cell.left() + 18.0 + gap::m(), cell.top()), cell.max));
        let value = all.iter().find(|one| text(one, "id") == id).map_or("", |one| text(one, "value"));
        let mut field = ui.new_child(UiBuilder::new().max_rect(room).id_salt(id));
        if let Some(name) = text_or(&mut field, fill!("{color} Label", color = Label::from(color)), value, color, MAX_NAME_CHARS, room.width()) {
            set(cx, id, json!(name));
        }
    }
}

fn bytes(picked: &PickedColor) -> [u8; 4] {
    let color = picked.color;
    [color.r, color.g, color.b, color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}
