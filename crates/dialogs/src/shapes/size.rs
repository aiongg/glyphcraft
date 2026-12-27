//! 23.1.3 Size of the shape: a click with Rectangle or Ellipse draws one of an exact size, its lower left corner at the click.

use glyphcraft_kit::part::Room;
use glyphcraft_kit::{Cx, Front, Part, Ui, Value, plain};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::fields::{Cursor, Num};
use glyphcraft_widgets::form;

/// The size the fields start with until one was typed.
const FIRST: [f64; 2] = [100.0, 100.0];
const FIELD: f32 = 90.0;

#[derive(Default)]
pub struct Size {
    typed: Option<[f64; 2]>,
    cursor: Cursor,
}

impl Size {
    fn now(&self, cx: &Cx<'_>) -> [f64; 2] {
        self.typed.or(cx.stand.shape_size).unwrap_or(FIRST)
    }
}

impl Part for Size {
    fn room(&self) -> Room {
        Room::Wide(300.0)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let [mut width, mut height] = self.now(cx);
        let cursor = Some(self.cursor.clone());
        width = form::row(ui, "Width", |ui| Num::new("Width", width).cursor(cursor).show(ui, FIELD)).unwrap_or(width);
        height = form::row(ui, "Height", |ui| Num::new("Height", height).show(ui, FIELD)).unwrap_or(height);
        self.typed = Some([width, height]);
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Draw" || self.now(cx).iter().all(|side| side.is_finite() && *side != 0.0)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let size = self.now(cx);
        let draws = button == "Draw";
        cx.work(move |session, desk, stand| {
            let mut shape = stand.shape.take().filter(|_| draws)?;
            stand.shape_size = Some(size);
            let [width, height] = size;
            let params = shape.params.as_object_mut()?;
            params.insert("width".to_owned(), Value::from(width));
            params.insert("height".to_owned(), Value::from(height));
            let reply = match session.execute(shape.command, &shape.params) {
                Ok(reply) => reply,
                Err(e) => return Some(plain(&e)),
            };
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
                && let Some(drawn) = reply.get("selection").and_then(|selection| Selection::from_value(selection).ok())
            {
                tab.selection = drawn;
            }
            None
        });
        true
    }
}
