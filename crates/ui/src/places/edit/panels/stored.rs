//! The selections that are stored in the held glyph, as rows in the menu of Properties: Store Selection, one row for each
//! that selects it again, and one that deletes it. Storing under a name that is there replaces that one.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_model::Glyph;
use serde_json::json;

use crate::dialogs::font_questions::stored_names;
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::kit::panel::MenuRow;

craft::ui::words! {
    /// The words of those rows.
    pub struct StoredWords {
        store: "glyphcraftStored.store" = "Store Selection\u{2026}";
        recall: "glyphcraftStored.recall" = "Recall Selection";
        delete: "glyphcraftStored.delete" = "Delete Stored Selection";
    }
}

const STORE: &str = "stored.store";
/// The rows that select again and that delete, by the place of the name. Those that are stored after them are in the menu
/// Edit.
const RECALL: [&str; 8] = ["recall.0", "recall.1", "recall.2", "recall.3", "recall.4", "recall.5", "recall.6", "recall.7"];
const DELETE: [&str; 8] = ["delete.0", "delete.1", "delete.2", "delete.3", "delete.4", "delete.5", "delete.6", "delete.7"];

/// What the rows are made of, read when the panel shows.
#[derive(Default)]
pub struct Stored {
    of: Option<Arc<Glyph>>,
    names: Vec<String>,
    /// Something is selected that can be stored.
    any: bool,
}

impl Stored {
    pub fn read(&mut self, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let glyph = canvas.edited_name().and_then(|name| doc.font.glyph(name));
        let app = cx.old_window();
        let selection = &app.view.selected().selection;
        self.any = glyph.is_some() && !(selection.points.is_empty() && selection.shapes.is_empty() && selection.anchors.is_empty());
        let same = match (&self.of, glyph) {
            (Some(before), Some(now)) => Arc::ptr_eq(before, now),
            (before, now) => before.is_none() && now.is_none(),
        };
        if !same {
            self.of = glyph.cloned();
            self.names = glyph.map(|glyph| stored_names(&mut app.session, &glyph.name)).unwrap_or_default();
        }
    }

    /// None without a glyph.
    pub fn rows(&self, ui: &Ui) -> Vec<MenuRow> {
        if self.of.is_none() {
            return Vec::new();
        }
        let words = Env::of(ui).words::<StoredWords>();
        let mut rows = vec![MenuRow::new(STORE, words.store.as_str()).off(!self.any)];
        for (ids, head) in [(RECALL, &words.recall), (DELETE, &words.delete)] {
            if !self.names.is_empty() {
                rows.push(MenuRow::Head(head.as_str().to_string()));
            }
            rows.extend(ids.into_iter().zip(&self.names).map(|(id, name)| MenuRow::new(id, name.as_str())));
        }
        rows
    }

    /// One of the rows was picked; `false` when `id` is none of them.
    pub fn picked(&self, id: &str, cx: &mut PlaceCx<'_>) -> bool {
        if id == STORE {
            cx.fire(CommandRef::new("edit.storeSelection"));
            return true;
        }
        let Some(glyph) = &self.of else { return false };
        let name = |ids: [&str; 8]| ids.iter().position(|row| *row == id).and_then(|nth| self.names.get(nth));
        if let Some(name) = name(RECALL) {
            cx.run("edit.recallSelection", json!({ "name": name }));
        } else if let Some(name) = name(DELETE) {
            cx.run("edit.removeStoredSelection", json!({ "glyph": glyph.name, "name": name }));
        } else {
            return false;
        }
        true
    }
}
