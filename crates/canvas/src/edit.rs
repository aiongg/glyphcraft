//! The rows of the menu Edit in the open letter: what is selected is cut, copied, pasted and deleted. A row leaves its name in
//! `Stand::wish`; `hand` carries it out, as it has the selection.

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{Cx, RowDef, RowState, Tool, Value, json, plain};
use glyphcraft_tools::selection::select_all;
use glyphcraft_tools::{Scene, Selection};

pub const ROWS: [RowDef; 7] = [
    RowDef::new("edit.cut", |cx| wish(cx, "edit.cut")).when(selected),
    RowDef::new("edit.copy", |cx| wish(cx, "edit.copy")).when(in_letter),
    RowDef::new("edit.paste", |cx| wish(cx, "edit.paste")).when(in_letter),
    RowDef::new("edit.paste-after", |cx| wish(cx, "edit.paste-after")).when(in_letter),
    RowDef::new("edit.delete", |cx| wish(cx, "edit.delete")).when(in_letter),
    RowDef::new("edit.select-all", |cx| wish(cx, "edit.select-all")).when(in_letter),
    RowDef::new("edit.deselect-all", |cx| wish(cx, "edit.deselect-all")).when(selected),
];

fn wish(cx: &Cx<'_>, row: &'static str) {
    cx.desk(move |_, stand| stand.wish = Some(row));
}

fn in_letter(cx: &Cx<'_>) -> RowState {
    let open = !matches!(cx.tool(), Tool::Text | Tool::Hand | Tool::Zoom) && cx.tab().is_some_and(|tab| tab.open_place().is_some());
    if open { RowState::ON } else { RowState::OFF }
}

fn selected(cx: &Cx<'_>) -> RowState {
    if cx.tab().is_some_and(|tab| !tab.selection.is_empty()) { in_letter(cx) } else { RowState::OFF }
}

/// The drawing the rows are about.
pub(crate) struct Letter<'a> {
    pub glyph: &'a str,
    pub master: &'a str,
    pub layer: &'a str,
    pub side: LayerSide,
}

impl Letter<'_> {
    fn scene<'a>(&self, session: &'a Session) -> Option<Scene<'a>> {
        Scene::from_font_side(session.font().ok()?, None, self.glyph, Some(self.layer), self.side)
    }

    /// The paths; if they are all selected, the anchors and components too.
    pub fn all(&self, session: &Session, now: &Selection) -> Option<Selection> {
        Some(select_all(&self.scene(session)?, now))
    }

    /// What the clipboard gets. With nothing selected it is the whole drawing.
    pub fn copy(&self, session: &mut Session, now: &Selection) -> Result<Option<String>, String> {
        let Some(targets) = self.scene(session).map(|scene| now.targets(&scene)) else { return Ok(None) };
        let answer = session.query("edit.copy", &Value::Object(targets)).map_err(|e| plain(&e))?;
        Ok(answer.get("json").and_then(Value::as_str).map(str::to_owned))
    }

    pub fn cut(&self, session: &mut Session, now: &Selection) -> Result<Option<String>, String> {
        let Some(targets) = self.scene(session).map(|scene| now.targets(&scene)) else { return Ok(None) };
        let answer = session.execute("edit.cut", &Value::Object(targets)).map_err(|e| plain(&e))?;
        Ok(answer.get("json").and_then(Value::as_str).map(str::to_owned))
    }

    /// Adds what the text of the clipboard holds. What came in is selected. `after`: a copied glyph comes to the right of the
    /// letter, which gets wider.
    pub fn paste(&self, session: &mut Session, now: &Selection, text: &str, after: bool) -> Result<Option<Selection>, String> {
        if after {
            let params = json!({ "glyph": self.glyph, "layer": self.layer, "text": text });
            return session.execute("edit.pasteAfter", &params).map(|_| None).map_err(|e| plain(&e));
        }
        let Some(targets) = self.scene(session).map(|scene| now.targets(&scene)) else { return Ok(None) };
        let mut question = json!({ "text": text, "front": "canvas", "editedGlyph": self.glyph, "master": self.master, "points": targets.get("points"), "targets": targets });
        if let Some(map) = question.as_object_mut() {
            map.retain(|_, value| !value.is_null());
        }
        let plan = session.query("edit.pasteTarget", &question).map_err(|e| plain(&e))?;
        if let Some(refused) = plan.get("refused").and_then(Value::as_str) {
            return Err(refused.to_owned());
        }
        let Some(command) = plan.get("command").and_then(Value::as_str) else { return Ok(None) };
        let answer = session.execute(command, plan.get("params").unwrap_or(&Value::Null)).map_err(|e| plain(&e))?;
        Ok(answer.get("selection").and_then(|selection| Selection::from_reply(selection).ok()))
    }
}
