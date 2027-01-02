//! 23.2.14 Find Glyph: puts glyphs into the line of the tab. In the Glyphs view the menu row goes to the search field there.

use glyphcraft_kit::controls::icon_toggle;
use glyphcraft_kit::{Cx, Label, Look, Part, Room, RowDef, RowState, Ui, t};
use glyphcraft_widgets::NameField;
use glyphcraft_widgets::name_field::{put, put_next};

const ID: &str = "23.2.14";

pub const ROWS: [RowDef; 1] =
    [RowDef::new("edit.find-glyph", |cx| cx.open(ID)).when(|cx| if cx.tab().is_some() { RowState::ON } else { RowState::OFF })];

#[derive(Default)]
pub struct Find {
    field: NameField,
    /// It stays open beside the line, and *Insert* doesn't close it.
    pinned: bool,
    /// Something went in since it was pinned: the next goes behind it.
    went: bool,
}

impl Part for Find {
    fn room(&self) -> Room {
        Room::Size([460.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.field.show(ui, cx) && self.press("Insert", cx) {
            cx.close(ID);
        }
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let pin = icon_toggle(ui, "pin", "Keep Open", self.pinned);
        let words = egui::Label::new(egui::RichText::new(t("Keep Open")).color(Look::of(ui).text)).selectable(false).sense(egui::Sense::click());
        if ui.add(words).clicked() || pin {
            (self.pinned, self.went) = (!self.pinned, false);
        }
    }

    fn stands_aside(&self) -> bool {
        self.pinned
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Insert" || !self.field.named().is_empty()
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        (button == "Insert" && self.field.adds()).then(|| Label::from("Add to Font"))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Insert" {
            return true;
        }
        let named = self.field.named();
        if named.is_empty() {
            return false;
        }
        if self.went {
            put_next(cx, named);
        } else {
            put(cx, named);
        }
        if self.pinned {
            self.went = true;
            self.field.again();
        }
        !self.pinned
    }
}
