//! 23.2.14 Find Glyph: puts glyphs into the line of the tab. In the Glyphs view the menu row goes to the search field there.

use glyphcraft_kit::{Cx, Part, Room, RowDef, RowState, Ui};
use glyphcraft_widgets::NameField;
use glyphcraft_widgets::name_field::put;

const ID: &str = "23.2.14";

pub const ROWS: [RowDef; 1] =
    [RowDef::new("edit.find-glyph", |cx| cx.open(ID)).when(|cx| if cx.tab().is_some() { RowState::ON } else { RowState::OFF })];

#[derive(Default)]
pub struct Find(NameField);

impl Part for Find {
    fn room(&self) -> Room {
        Room::Size([460.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.0.show(ui, cx) && self.press("Insert", cx) {
            cx.close(ID);
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Insert" || !self.0.named().is_empty()
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<String> {
        (button == "Insert" && self.0.adds()).then(|| "Add to Font".to_owned())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let named = self.0.named();
        if button == "Insert" {
            if named.is_empty() {
                return false;
            }
            put(cx, named);
        }
        true
    }
}
