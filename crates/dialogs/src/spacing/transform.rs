//! 23.3.2 Transform Metrics: another width for the selected letters, with the difference on both sides or on one.

use glyphcraft_engine_core::field_text::parse_number;
use glyphcraft_kit::{Cx, Look, Part, Room, RowDef, RowState, Ui, gap, json};
use glyphcraft_spacing::WIDTH_RANGE;
use glyphcraft_widgets::choose::radios;
use glyphcraft_widgets::fields::{self, Cursor, SEVERAL, trimmed};
use glyphcraft_widgets::form;

use super::preview::{Preview, Wish, line_with};
use crate::shapes::{has_letters, letters};

pub const ROWS: [RowDef; 1] = [RowDef::new("glyph.transform-metrics", |cx| cx.open("23.3.2")).when(state).needs("Select one or more letters first")];

fn state(cx: &Cx<'_>) -> RowState {
    if !has_letters(cx) { RowState::OFF } else { RowState::ON }
}

/// Where the difference goes: the words of the list, and those of the command.
const SIDES: [(&str, &str); 3] = [("On Both Sides", "both"), ("Left", "left"), ("Right", "right")];

/// The most that is typed for a width; it can be a sum.
const MOST: usize = 64;

#[derive(Default)]
pub struct Transform {
    width: String,
    cursor: Cursor,
    /// The place in [`SIDES`].
    side: usize,
    /// ⌥ is held.
    every_master: bool,
    preview: Preview,
}

/// What is typed as a width.
#[derive(Clone, Copy)]
struct Typed {
    value: f64,
    /// It is added to the width of each letter.
    relative: bool,
}

impl Typed {
    /// Leaves each width as it is.
    const NOTHING: Typed = Typed { value: 0.0, relative: true };

    /// `None` while the field is empty.
    fn read(text: &str) -> Result<Option<Typed>, String> {
        let text = text.trim().replace('−', "-");
        if text.is_empty() {
            return Ok(None);
        }
        let value = parse_number(&text).map_err(|_| "A width is a number such as 600, or +20 or −20 to change it".to_owned())?;
        let relative = text.starts_with(['+', '-']);
        let most = *WIDTH_RANGE.end();
        if value.abs() > most || (!relative && value < 0.0) {
            return Err(format!("A width is between 0 and {most}"));
        }
        Ok(Some(Typed { value, relative }))
    }
}

impl Transform {
    fn masters(&self, cx: &Cx<'_>) -> Vec<String> {
        match cx.font() {
            Some(font) if self.every_master => font.masters.iter().map(|master| master.id.clone()).collect(),
            _ => cx.master().map(str::to_owned).into_iter().collect(),
        }
    }

    /// What is asked for; the letters as they are while no width is typed.
    fn wish(&self, cx: &Cx<'_>) -> Result<Wish, String> {
        self.wish_of(cx, Typed::read(&self.width)?.unwrap_or(Typed::NOTHING))
    }

    fn wish_of(&self, cx: &Cx<'_>, typed: Typed) -> Result<Wish, String> {
        let (names, masters) = (letters(cx), self.masters(cx));
        if let Some(font) = cx.font().filter(|_| typed.relative) {
            let layers = |name: &String| font.glyph(name).into_iter().flat_map(|glyph| masters.iter().filter_map(|master| glyph.layer(master)));
            // The command leaves combining marks as they are, unless only such are selected.
            let some_width = names.iter().flat_map(layers).any(|layer| layer.width != 0.0);
            for glyph in names.iter().filter_map(|name| font.glyph(name)).filter(|glyph| !glyph.info.locked) {
                for layer in layers(&glyph.name).filter(|layer| layer.width != 0.0 || !some_width) {
                    let width = layer.width + typed.value;
                    if !WIDTH_RANGE.contains(&width) {
                        return Err(format!("The width of {} would be {}", glyph.name, trimmed(width, 1)));
                    }
                }
            }
        }
        let side = SIDES.get(self.side).map_or("both", |(_, side)| *side);
        let params = json!({
            "glyphs": names, "layers": masters, "width": typed.value, "relative": typed.relative, "difference": side, "keepLinked": true, "keepComposites": true,
        });
        Ok(Wish { command: "glyph.transformMetrics", params, listed: names, masters })
    }

    /// What stands in the empty field: the width all letters have.
    fn gray(&self, cx: &Cx<'_>) -> String {
        let Some(font) = cx.font() else { return String::new() };
        let masters = self.masters(cx);
        let mut widths = letters(cx)
            .iter()
            .filter_map(|name| font.glyph(name))
            .flat_map(|glyph| masters.iter().filter_map(|master| glyph.layer(master)))
            .map(|layer| trimmed(layer.width, 1))
            .collect::<Vec<_>>();
        widths.dedup();
        match &*widths {
            [one] => one.clone(),
            [] => String::new(),
            _ => SEVERAL.to_owned(),
        }
    }
}

impl Part for Transform {
    fn room(&self) -> Room {
        Room::Size([600.0, 520.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let alt = ui.input(|input| input.modifiers.alt) && cx.font().is_some_and(|font| font.masters.len() > 1);
        if self.every_master != alt {
            self.every_master = alt;
            // The buttons were asked for before.
            ui.ctx().request_repaint();
        }
        let gray = self.gray(cx);
        form::row(ui, "Width", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Width", &mut self.width, &gray, MOST, Some(&self.cursor), width);
        });
        let wish = self.wish(cx);
        if let Err(problem) = &wish {
            form::warn(ui, problem);
        }
        form::row(ui, "The difference goes", |ui| {
            if let Some(side) = radios(ui, "The difference goes", self.side, &SIDES.map(|(name, _)| name)) {
                self.side = side;
                ui.ctx().request_repaint();
            }
        });
        // What can't be made leaves the letters as they are in view.
        let Ok(wish) = wish.or_else(|_| self.wish_of(cx, Typed::NOTHING)) else { return };
        if wish.listed.is_empty() {
            ui.add_space(gap::S);
            ui.label(egui::RichText::new("No letter is selected.").color(Look::of(ui).quiet));
            return;
        }
        let names = &wish.listed;
        self.preview.show(ui, cx, &wish, |_, _| line_with(cx, |letter| names.iter().any(|name| name == letter)).unwrap_or_else(|| names.clone()));
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<String> {
        (button == "Change" && self.every_master).then(|| "Change All Masters".to_owned())
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Change" || self.wish(cx).is_ok_and(|wish| self.preview.ready(cx, &wish))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Change" || self.wish(cx).is_ok_and(|wish| self.preview.make(cx, wish))
    }
}
