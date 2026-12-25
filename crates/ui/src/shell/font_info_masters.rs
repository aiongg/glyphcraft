//! The Masters tab's view state and the shell command that changes it.
//!
//! | Command | Does |
//! |---|---|
//! | `font.info.masters.select {masters: [index]}` | selects masters of the Masters tab's list; the sections at the right edit every selected master |
//! | `font.info.masters.setMapAxes {across?: tag, up?: tag}` | the axes the Masters tab's designspace map shows |
//!
//! The selection is view state, kept as [`Picked`]. While nothing of it is in the font the first master shows.

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{AxisId, Font};
use serde_json::{Value, json};

use super::commands::{Module, UiCommand};
use super::picked::Picked;
use crate::app::GlyphCraftApp;

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "font.info.masters.select",
        label: "Select Masters",
        menu: &[],
        shortcut: None,
        params: "{masters: [index]} select masters in the Masters tab's list; the sections at the right edit every selected master. An empty list selects the first master",
    },
    UiCommand {
        id: "font.info.masters.setMapAxes",
        label: "Designspace Map Axes",
        menu: &[],
        shortcut: None,
        params: "{across?: tag, up?: tag} the axes the designspace map of the Masters tab shows; one left out stays, and the axis the other takes trades places with it",
    },
];

/// Most masters one selection names.
const MAX_SELECTED: usize = 4096;

/// The Masters tab's view state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MastersTabView {
    /// The selected masters, by their ids; without one the first shows.
    pub selected: Picked<String>,
    /// The axes the designspace map shows across and up; without both the first two show.
    pub map_axes: Picked<AxisId>,
}

impl MastersTabView {
    /// The places of the axes the map shows across and up in `font`, that of the document `doc`.
    pub fn shown_axes(&self, doc: u64, font: &Font) -> (usize, usize) {
        let place = |id: &AxisId| font.axes.iter().position(|axis| axis.id == *id);
        match self.map_axes.keys(doc) {
            [across, up] => place(across).zip(place(up)).unwrap_or((0, 1)),
            _ => (0, 1),
        }
    }
}

/// The masters at `places` in the font of the active document.
pub(super) fn masters_at(app: &GlyphCraftApp, places: &[usize]) -> Result<Picked<String>, String> {
    let doc = app.session.doc().map_err(|e| e.to_string())?;
    Ok(Picked::at(doc.id, doc.font.masters.iter().map(|m| m.id.clone()), places))
}

/// The command that selects `masters`.
pub fn select_masters(masters: &[usize]) -> CommandRef {
    CommandRef::with_params("font.info.masters.select", json!({ "masters": masters }))
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    match command.id.as_str() {
        "font.info.masters.select" => {
            let list = command.params.get("masters").and_then(Value::as_array).ok_or("`masters` is required")?;
            let selected: Vec<usize> = list
                .iter()
                .take(MAX_SELECTED)
                .map(|v| v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or("`masters` holds indices"))
                .collect::<Result<_, _>>()?;
            app.view.font_info.masters.selected = masters_at(app, &selected)?;
            Ok(())
        }
        "font.info.masters.setMapAxes" => {
            let doc = app.session.doc().map_err(|e| e.to_string())?;
            let font = &doc.font;
            let axis = |key: &str| -> Result<Option<usize>, String> {
                let Some(tag) = command.params.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
                let tag = tag.as_str().ok_or_else(|| format!("`{key}` is an axis tag"))?;
                font.axes.iter().position(|a| a.tag == tag).map(Some).ok_or_else(|| format!("`{key}`: the font has no axis `{tag}`"))
            };
            let (across, up) = (axis("across")?, axis("up")?);
            let shown = app.view.font_info.masters.shown_axes(doc.id, font);
            let (across, up) = match (across, up) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a, if a == shown.1 { shown.0 } else { shown.1 }),
                (None, Some(b)) => (if b == shown.0 { shown.1 } else { shown.0 }, b),
                (None, None) => shown,
            };
            let ids = [across, up].into_iter().filter_map(|place| font.axes.get(place)).map(|axis| axis.id).collect();
            app.view.font_info.masters.map_axes = Picked::new(doc.id, ids);
            Ok(())
        }
        other => Err(format!("no Masters tab command `{other}`")),
    }
}
