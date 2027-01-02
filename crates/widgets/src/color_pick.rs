//! 23.7.7 Choose a color: the picker at a swatch, and how a swatch looks. A drag in the picker is one step of Undo,
//! Return closes it.
//!
//! A part that has a swatch holds one [`Picker`] and a flag for whether it is open, paints the swatch with
//! [`paint_swatch`] in the color [`Picker::painted`] gives, and while the flag is set calls [`Picker::show`] with the
//! swatch's response and the command that writes a color.

use craft::behavior::GesturePhase;
use craft::color_ui::ui::{ColorPopover, ColorPopoverKind, PickedColor};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Color32, Event, Key, Rect, Response, Ui, pos2, vec2};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Value, size, t};

use crate::fields::Line;

/// A color as red, green, blue and opacity, a byte each.
pub type Rgba = [u8; 4];

/// The height of the picker, with the field for a name.
const PICKER: f32 = 430.0;

/// The width of the field for the name of a color.
const NAME: f32 = 200.0;

/// The name of a color, and the command that writes another one.
pub struct Name<'a> {
    pub now: &'a str,
    pub set: &'a dyn Fn(&str) -> (&'static str, Value),
}

/// What the one open picker holds.
#[derive(Default)]
pub struct Picker {
    /// The color during a drag. The font's answer is a frame behind and rounded to bytes, and the picker would take either
    /// for a change from elsewhere and give the drag up.
    dragged: Option<PickedColor>,
    /// The last color picked, with the values it was picked in. The font holds four bytes, from which hue and saturation
    /// would come back a little off; these stay while the font's color is still this one.
    kept: Option<PickedColor>,
}

impl Picker {
    /// The color to paint for the swatch whose picker this is.
    pub fn painted(&self, font: Rgba) -> Rgba {
        self.dragged.as_ref().map_or(font, bytes)
    }

    /// Shows the picker at `swatch` while `open`. `set` gives the command that writes a color, and its parameters.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, swatch: &Response, open: &mut bool, color: Rgba, set: &dyn Fn(Rgba) -> (&'static str, Value)) {
        self.show_named(ui, cx, (swatch, open), color, set, None);
    }

    /// As [`Picker::show`], with a field for the color's name below.
    pub fn show_named(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        (swatch, open): (&Response, &mut bool),
        color: Rgba,
        set: &dyn Fn(Rgba) -> (&'static str, Value),
        name: Option<Name<'_>>,
    ) {
        let [r, g, b, a] = color.map(|part| f32::from(part) / 255.0);
        let kept = self.kept.filter(|kept| bytes(kept) == color);
        let now = self.dragged.or(kept).unwrap_or_else(|| PickedColor::rgb(Srgba::new(r, g, b, a)));
        // From what the window system sent: a field of the picker takes the key out of the events.
        let entered = ui.input(|input| input.raw.events.iter().any(|event| matches!(event, Event::Key { key: Key::Enter, pressed: true, .. })));
        let mut popover =
            ColorPopover::new(t("Change Color"), Bind::given(now)).picker(|picker| picker.alpha(true)).anchor(swatch, Bind::bound(open));
        popover = fitted(ui, swatch, popover);
        if let Some(name) = name {
            popover = popover.below(move |ui| {
                // The picker is measured with the whole window as its room.
                let width = ui.available_width().min(NAME);
                if let Some(typed) = Line::new("Name", Some(name.now)).gray("Name").show(ui, width) {
                    let (command, params) = (name.set)(typed.trim());
                    cx.run(command, params);
                }
            });
        }
        let shown = popover.show(ui);
        for event in shown.events.iter() {
            let color = event.value().map(bytes);
            self.kept = event.value().copied().or(self.kept);
            let live = |live| cx.ask(Ask::Live(live));
            let preview = |color| {
                let (command, params) = set(color);
                live(Live::Preview(command.to_owned(), params));
            };
            match (event.phase(), color) {
                (None, Some(color)) => {
                    let (command, params) = set(color);
                    cx.run(command, params);
                }
                (Some(GesturePhase::Begin), _) => live(Live::Begin("Change Color".to_owned())),
                (Some(GesturePhase::Update), Some(color)) => {
                    self.dragged = event.value().copied();
                    preview(color);
                }
                (Some(GesturePhase::Commit), color) => {
                    if let Some(color) = color {
                        preview(color);
                    }
                    live(Live::Commit);
                }
                (Some(GesturePhase::Cancel), _) => live(Live::Cancel),
                _ => {}
            }
        }
        if !ui.input(|input| input.pointer.any_down()) {
            self.dragged = None;
            if entered {
                *open = false;
            }
        }
        if !*open {
            self.kept = None;
        }
    }
}

/// The picker at `swatch`, where all of it can be seen. Hanging, it is cut off where neither under nor over the swatch
/// has its height; as a window it stands beside.
pub fn fitted<'a>(ui: &Ui, swatch: &Response, popover: ColorPopover<'a>) -> ColorPopover<'a> {
    let around = ui.ctx().content_rect();
    let room = (around.bottom() - swatch.rect.bottom()).max(swatch.rect.top() - around.top());
    if room < PICKER { popover.kind(ColorPopoverKind::Window) } else { popover }
}

fn bytes(picked: &PickedColor) -> Rgba {
    let color = picked.color;
    [color.r, color.g, color.b, color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `#RRGGBBAA` as its four bytes; what is missing is black and opaque.
pub fn parse(text: &str) -> Rgba {
    let part = |at: usize, or: u8| text.get(1 + 2 * at..3 + 2 * at).and_then(|two| u8::from_str_radix(two, 16).ok()).unwrap_or(or);
    [part(0, 0), part(1, 0), part(2, 0), part(3, 255)]
}

/// The four bytes as `#RRGGBBAA`.
pub fn hex([r, g, b, a]: Rgba) -> String {
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// A color, over a checkered ground where it lets light through.
pub fn paint_swatch(ui: &Ui, rect: Rect, color: Rgba) {
    paint_swatch_cornered(ui, rect, size::RADIUS, color);
}

/// [`paint_swatch`] with corners of its own, for a square so small that the usual ones make a disk of it.
pub fn paint_swatch_cornered(ui: &Ui, rect: Rect, radius: f32, [r, g, b, a]: Rgba) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if a < 255 {
        painter.rect_filled(rect, radius, Color32::WHITE);
        let half = rect.width() / 4.0;
        for row in 0..4 {
            for column in 0..4 {
                if (row + column) % 2 == 1 {
                    let min = pos2(rect.left() + column as f32 * half, rect.top() + row as f32 * half);
                    painter.rect_filled(Rect::from_min_size(min, vec2(half, half)), 0.0, Color32::from_gray(200));
                }
            }
        }
    }
    painter.rect_filled(rect, radius, Color32::from_rgba_unmultiplied(r, g, b, a));
}
