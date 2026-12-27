//! The color picker at a swatch. A drag in it is one step of Undo.

use craft::behavior::GesturePhase;
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Response, Ui};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Value};

/// A color as red, green, blue and opacity, a byte each.
pub(super) type Rgba = [u8; 4];

/// What the one open picker holds.
#[derive(Default)]
pub(super) struct Picker {
    /// The color during a drag. The font's answer is a frame behind and rounded to bytes, and the picker would take either
    /// for a change from elsewhere and give the drag up.
    dragged: Option<PickedColor>,
}

impl Picker {
    /// The color to paint for the swatch whose picker this is.
    pub(super) fn painted(&self, font: Rgba) -> Rgba {
        self.dragged.as_ref().map_or(font, bytes)
    }

    /// Shows the picker at `swatch` while `open`. `set` gives the command that writes a color, and its parameters.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        swatch: &Response,
        open: &mut bool,
        color: Rgba,
        set: &dyn Fn(Rgba) -> (&'static str, Value),
    ) {
        let [r, g, b, a] = color.map(|part| f32::from(part) / 255.0);
        let now = self.dragged.unwrap_or_else(|| PickedColor::rgb(Srgba::new(r, g, b, a)));
        let shown =
            ColorPopover::new("Change Color", Bind::given(now)).picker(|picker| picker.alpha(true)).anchor(swatch, Bind::bound(open)).show(ui);
        for event in shown.events.iter() {
            let color = event.value().map(bytes);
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
        }
    }
}

pub(super) fn bytes(picked: &PickedColor) -> Rgba {
    let color = picked.color;
    [color.r, color.g, color.b, color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}
