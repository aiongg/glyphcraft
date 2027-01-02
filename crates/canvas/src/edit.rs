//! The rows of the menu Edit in the open letter and in the text: what is selected is cut, copied, pasted and deleted. A row leaves its name in
//! `Stand::wish`; `hand` carries it out, as it has the selection.

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{Cx, NOT_IN_BACKGROUND, NOT_IN_MASK, RowDef, RowState, Tool, Value, clip, json, plain};
use glyphcraft_tools::attachment::{AttachmentKind, copied_kind};
use glyphcraft_tools::selection::select_all;
use glyphcraft_tools::{Scene, Selection};
use serde_json::Map;

pub const ROWS: [RowDef; 8] = [
    RowDef::new("edit.cut", |cx| wish(cx, "edit.cut")).when(taken),
    RowDef::new("edit.copy", |cx| wish(cx, "edit.copy")).when(|cx| if typing(cx) { taken(cx) } else { in_letter(cx) }),
    RowDef::new("edit.paste", |cx| wish(cx, "edit.paste")).when(in_either),
    RowDef::new("edit.paste-after", |cx| wish(cx, "edit.paste-after")).when(in_letter),
    // A drawing has one picture, so there is no second one to make of it.
    RowDef::new("edit.duplicate", |cx| wish(cx, "edit.duplicate"))
        .when(|cx| if typing(cx) || cx.stand.picture { RowState::OFF } else { selected(cx) }),
    RowDef::new("edit.delete", |cx| wish(cx, "edit.delete")).when(|cx| if typing(cx) { taken(cx) } else { in_letter(cx) }),
    RowDef::new("edit.select-all", |cx| wish(cx, "edit.select-all")).when(in_either),
    RowDef::new("edit.deselect-all", |cx| wish(cx, "edit.deselect-all")).when(taken),
];

fn wish(cx: &Cx<'_>, row: &'static str) {
    cx.desk(move |_, stand| stand.wish = Some(row));
}

/// Whether the rows are about the text of a tab.
fn typing(cx: &Cx<'_>) -> bool {
    cx.types_line() && cx.tab().is_some()
}

fn in_either(cx: &Cx<'_>) -> RowState {
    if typing(cx) { RowState::ON } else { in_letter(cx) }
}

/// Something is selected, in the text or in the open letter.
fn taken(cx: &Cx<'_>) -> RowState {
    if !typing(cx) {
        return selected(cx);
    }
    if cx.tab().is_some_and(|tab| tab.text_selection().is_some()) { RowState::ON } else { RowState::OFF }
}

fn in_letter(cx: &Cx<'_>) -> RowState {
    let open = !matches!(cx.tool(), Tool::Text | Tool::Hand | Tool::Zoom) && cx.tab().is_some_and(|tab| tab.open_letter().is_some());
    if open { RowState::ON } else { RowState::OFF }
}

fn selected(cx: &Cx<'_>) -> RowState {
    if cx.stand.picture || cx.tab().is_some_and(|tab| !tab.selection.is_empty()) { in_letter(cx) } else { RowState::OFF }
}

/// The copy as the engine reads it, inside a drawing for other apps.
fn for_clipboard(answer: &Value) -> Option<String> {
    let text = |key: &str| answer.get(key).and_then(Value::as_str);
    let own = text("json")?;
    Some(text("svg").map_or_else(|| own.to_owned(), |svg| clip::both(own, svg)))
}

/// The drawing the rows are about.
pub(crate) struct Letter<'a> {
    pub glyph: &'a str,
    pub master: &'a str,
    pub layer: &'a str,
    pub side: LayerSide,
    /// The places of the shapes of a path that is open alone; nothing else is touched then.
    pub alone: Option<&'a [usize]>,
}

impl Letter<'_> {
    pub fn scene<'a>(&self, session: &'a Session) -> Option<Scene<'a>> {
        let mut scene = Scene::from_font_side(session.font().ok()?, None, self.glyph, Some(self.layer), self.side)?;
        scene.hide_shapes(&session.hidden_shapes);
        scene.focus = self.alone.map(<[usize]>::to_vec);
        // Anchors are no part of a path that is open alone.
        scene.anchors_shown = self.alone.is_none();
        Some(scene)
    }

    /// The paths; if they are all selected, the anchors and components too.
    pub fn all(&self, session: &Session, now: &Selection) -> Option<Selection> {
        Some(select_all(&self.scene(session)?, now))
    }

    /// What Cut and Copy are about: the picture, the selected corner components and the like, else what is selected.
    fn taken(&self, session: &Session, now: &Selection, picture: bool) -> Option<Map<String, Value>> {
        let scene = self.scene(session)?;
        if picture {
            let mut targets = scene.target();
            targets.insert("image".to_owned(), json!(true));
            return Some(targets);
        }
        // Corner components, caps and brushes hang on the drawing and are copied without it, one kind at a time.
        let attached = now.points.is_empty() && now.shapes.is_empty();
        if let Some((kind, hints)) = copied_kind(&scene, now).filter(|_| attached) {
            let mut targets = scene.target();
            targets.remove("side");
            targets.insert(kind.list_key().to_owned(), json!(hints));
            return Some(targets);
        }
        Some(now.targets(&scene))
    }

    /// Whether the glyph has the layer; else the open letter is the empty one that stands in for it.
    fn is_there(&self, session: &Session) -> bool {
        session.font().ok().and_then(|font| font.glyph(self.glyph)).is_some_and(|glyph| glyph.layers.iter().any(|layer| layer.id == self.layer))
    }

    /// What the clipboard gets. With nothing selected it is the whole drawing.
    pub fn copy(&self, session: &mut Session, now: &Selection, picture: bool) -> Result<Option<String>, String> {
        if !self.is_there(session) {
            return Ok(None);
        }
        let Some(targets) = self.taken(session, now, picture) else { return Ok(None) };
        let answer = session.query("edit.copy", &Value::Object(targets)).map_err(|e| plain(&e))?;
        Ok(for_clipboard(&answer))
    }

    pub fn cut(&self, session: &mut Session, now: &Selection, picture: bool) -> Result<Option<String>, String> {
        let Some(mut targets) = self.taken(session, now, picture) else { return Ok(None) };
        // The engine cuts no corner component: it is copied, then deleted.
        if let Some(key) = AttachmentKind::ALL.iter().map(|kind| kind.list_key()).find(|key| targets.contains_key(*key)) {
            let answer = session.query("edit.copy", &Value::Object(targets.clone())).map_err(|e| plain(&e))?;
            if let Some(hints) = targets.remove(key) {
                targets.insert("hints".to_owned(), hints);
            }
            session.execute("edit.delete", &Value::Object(targets)).map_err(|e| plain(&e))?;
            return Ok(for_clipboard(&answer));
        }
        let answer = session.execute("edit.cut", &Value::Object(targets)).map_err(|e| plain(&e))?;
        Ok(for_clipboard(&answer))
    }

    /// Adds a copy of what is selected and selects it: a little to the right and below, so that it doesn't cover the original.
    /// The clipboard keeps what it has.
    pub fn duplicate(&self, session: &mut Session, now: &Selection) -> Result<Option<Selection>, String> {
        let Some(mut params) = self.scene(session).map(|scene| now.targets(&scene)) else { return Ok(None) };
        let by = session.font().map_or(20.0, |font| (f64::from(font.units_per_em) / 50.0).round().max(1.0));
        params.extend([("dx", json!(by)), ("dy", json!(-by)), ("duplicate", json!(true))].map(|(key, value)| (key.to_owned(), value)));
        let answer = session.execute("selection.move", &Value::Object(params)).map_err(|e| plain(&e))?;
        Ok(answer.get("selection").and_then(|selection| Selection::from_reply(selection).ok()))
    }

    /// Adds what the text of the clipboard holds. What came in is selected. `after`: a copied glyph comes to the right of the
    /// letter, which gets wider; so it is refused while a mask or a background is open.
    pub fn paste(&self, session: &mut Session, now: &Selection, text: &str, after: bool) -> Result<Pasted, String> {
        let text = clip::own(text);
        if after && !self.side.is_outline() {
            return Err(if self.side.is_mask() { NOT_IN_MASK } else { NOT_IN_BACKGROUND }.to_owned());
        }
        if after {
            let params = json!({ "glyph": self.glyph, "layer": self.layer, "text": text });
            return session
                .execute("edit.pasteAfter", &params)
                .map(|answer| Pasted { left_out: left_out(&answer), ..Pasted::default() })
                .map_err(|e| plain(&e));
        }
        // The selected nodes say where a corner or a cap goes; everything else is added to the drawing, whatever is selected.
        let targets = |selection: &Selection| self.scene(session).map(|scene| selection.targets(&scene));
        let (Some(whole), Some(chosen)) = (targets(&Selection::new()), targets(now)) else { return Ok(Pasted::default()) };
        let mut question = json!({ "text": text, "front": "canvas", "editedGlyph": self.glyph, "master": self.master, "points": chosen.get("points"), "targets": whole });
        if let Some(map) = question.as_object_mut() {
            map.retain(|_, value| !value.is_null());
        }
        let plan = session.query("edit.pasteTarget", &question).map_err(|e| plain(&e))?;
        if let Some(refused) = plan.get("refused").and_then(Value::as_str) {
            return Err(refused.to_owned());
        }
        let Some(command) = plan.get("command").and_then(Value::as_str) else { return Ok(Pasted::default()) };
        let answer = session.execute(command, plan.get("params").unwrap_or(&Value::Null)).map_err(|e| plain(&e))?;
        let pasted = answer.get("selection").and_then(|selection| Selection::from_reply(selection).ok());
        let back = || {
            let by = |at: usize| answer.get("correction")?.get(at)?.as_f64();
            let mut params = self.scene(session).map(|scene| pasted.as_ref().map(|pasted| pasted.targets(&scene)))??;
            params.insert("dx".to_owned(), json!(by(0)?));
            params.insert("dy".to_owned(), json!(by(1)?));
            Some(Value::Object(params))
        };
        let back = back();
        Ok(Pasted { selection: pasted, back, left_out: left_out(&answer) })
    }
}

/// What came of a paste.
#[derive(Default)]
pub(crate) struct Pasted {
    pub selection: Option<Selection>,
    /// The parameters of the `selection.move` that brings what lies far outside the letter into it.
    pub back: Option<Value>,
    /// What didn't come along, in words.
    pub left_out: Option<String>,
}

/// What the answer to a paste says of text, pictures and effects that stayed behind, and its first warning.
fn left_out(answer: &Value) -> Option<String> {
    let notes = answer.get("notes").and_then(Value::as_str);
    let warning = answer.get("warnings").and_then(|list| list.get(0)).and_then(Value::as_str);
    let words: Vec<&str> = notes.into_iter().chain(warning).map(|words| words.trim_end_matches('.')).collect();
    (!words.is_empty()).then(|| words.join(". "))
}
