//! 23.2.8 Component name: what is selected in the open letter becomes a glyph of its own. Whole shapes make a component; the
//! nodes of a drawn serif or of a stroke's end make a serif or an end. The engine says which of them it is, and what
//! comes of it.

use glyphcraft_kit::engine::model::{Font, MAX_NAME_LEN};
use glyphcraft_kit::part::Room;
use glyphcraft_kit::{Cx, Front, Look, Part, Ui, Value, json, plain};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;

use super::wrong_name;

/// The room for what is said under the field: two lines.
const NOTES: f32 = 38.0;

#[derive(Default)]
pub struct NewPart {
    /// What is typed; the suggested name until then.
    name: Option<String>,
    cursor: Cursor,
    asked: Asked,
    /// What the engine makes of the selection.
    plan: Option<Plan>,
}

/// The answer of `glyph.shapeFromSelection`.
struct Plan {
    command: &'static str,
    params: Value,
    /// The name the new glyph gets by itself, or that of a glyph that draws the same.
    name: String,
    created: bool,
    /// How the name has to begin.
    start: &'static str,
    linked: u64,
    /// The masters that stay as they are.
    unlike: Vec<String>,
}

impl Plan {
    fn of(answer: &Value) -> Option<Plan> {
        let (command, start) = match answer.get("kind")?.as_str()? {
            "component" => ("glyph.componentFromSelection", ""),
            "corner" => ("cornerComponent.fromSelection", "_corner."),
            "cap" => ("capComponent.fromSelection", "_cap."),
            _ => return None,
        };
        let mut unlike: Vec<String> = Vec::new();
        for one in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
            if let Some(name) = one.get("name").and_then(Value::as_str).filter(|name| !unlike.iter().any(|other| other == name)) {
                unlike.push(name.to_owned());
            }
        }
        Some(Plan {
            command,
            params: answer.get("params")?.clone(),
            name: answer.get("name")?.as_str()?.to_owned(),
            created: answer.get("created").and_then(Value::as_bool).unwrap_or(true),
            start,
            linked: answer.get("linked").and_then(Value::as_u64).unwrap_or(0),
            unlike,
        })
    }

    /// Why the new glyph can't have this name.
    fn wrong(&self, font: &Font, name: &str) -> Option<String> {
        if name == self.name {
            None
        } else if font.glyph(name).is_some() {
            Some(format!("{name} is already in the font"))
        } else if !name.starts_with(self.start) || (!self.start.is_empty() && name.len() == self.start.len()) {
            Some(format!("The name begins with {}", self.start))
        } else {
            wrong_name(name, !name.starts_with('_'))
        }
    }
}

/// The question to the engine, or why there is none.
fn question(cx: &Cx<'_>) -> Result<Value, &'static str> {
    let tab = cx.tab().ok_or("Open a letter and select a shape in it")?;
    let (glyph, layer) = tab.open_letter().zip(cx.layer()).ok_or("Open a letter and select a shape in it")?;
    if cx.in_background() {
        return Err("Select a shape in the foreground");
    }
    if Some(layer) != cx.master() {
        return Err("Select a shape in the drawing of a master");
    }
    if tab.selection.points.is_empty() && tab.selection.shapes.is_empty() {
        return Err("Select a shape first");
    }
    Ok(json!({ "glyph": glyph, "layer": layer, "points": tab.selection.points, "shapes": tab.selection.shapes }))
}

impl NewPart {
    /// What there is to say about the selection and the name, under the field.
    fn notes(&self, ui: &mut Ui, cx: &Cx<'_>, refused: Option<String>) {
        let quiet = Look::of(ui).quiet;
        let (Some(plan), Some(font)) = (&self.plan, cx.font()) else {
            if let Some(why) = refused {
                form::warn(ui, &why);
            }
            return;
        };
        let typed = self.typed();
        if let Some(wrong) = Some(typed).filter(|typed| !typed.is_empty()).and_then(|typed| plan.wrong(font, typed)) {
            form::warn(ui, &wrong);
            return;
        }
        match (typed == plan.name && !plan.created, plan.linked) {
            (true, _) => form::note(ui, "This glyph draws the same and is used.", quiet),
            (false, 0) => {}
            (false, 1) => form::note(ui, "1 equal shape is replaced too.", quiet),
            (false, count) => form::note(ui, &format!("{count} equal shapes are replaced too."), quiet),
        }
        match &*plan.unlike {
            [] => {}
            [one] => form::warn(ui, &format!("{one} doesn’t match and stays as it is.")),
            [one, other] => form::warn(ui, &format!("{one} and {other} don’t match and stay as they are.")),
            several => form::warn(ui, &format!("{} masters don’t match and stay as they are.", several.len())),
        }
    }

    fn typed(&self) -> &str {
        self.name.as_deref().unwrap_or_default().trim()
    }
}

impl Part for NewPart {
    fn room(&self) -> Room {
        Room::Wide(400.0)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let asked = question(cx);
        self.plan =
            asked.as_ref().ok().and_then(|params| self.asked.get(ui, cx, "glyph.shapeFromSelection", params)).and_then(|answer| Plan::of(&answer));
        if self.name.is_none() {
            self.name = self.plan.as_ref().map(|plan| plan.name.clone());
        }
        let mut words = self.name.clone().unwrap_or_default();
        form::row(ui, "Name", |ui| {
            let width = ui.available_width();
            fields::typing(ui, "Name", &mut words, "", MAX_NAME_LEN, Some(&self.cursor), width);
        });
        if self.name.is_some() || !words.is_empty() {
            self.name = Some(words);
        }
        let refused = asked.err().map(str::to_owned).or_else(|| self.asked.refused());
        // The dialog doesn't grow once it is open.
        let top = ui.cursor().top();
        self.notes(ui, cx, refused);
        ui.add_space((NOTES - (ui.cursor().top() - top)).max(0.0));
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        let name = self.typed();
        let fits = |plan: &Plan| !name.is_empty() && cx.font().is_some_and(|font| plan.wrong(font, name).is_none());
        button != "Create" || self.plan.as_ref().is_some_and(fits)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Create" {
            return true;
        }
        if !self.ready(button, cx) {
            return false;
        }
        let Some(plan) = &self.plan else { return false };
        let (command, mut params) = (plan.command, plan.params.clone());
        // Without a name the engine takes its own, also one of a glyph that is there.
        if self.typed() != plan.name
            && let Some(params) = params.as_object_mut()
        {
            params.insert("name".to_owned(), json!(self.typed()));
        }
        cx.work(move |session, desk, stand| {
            let reply = match session.execute(command, &params) {
                Ok(reply) => reply,
                Err(e) => return Some(plain(&e)),
            };
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                tab.selection = reply.get("selection").and_then(|selection| Selection::from_value(selection).ok()).unwrap_or_default();
            }
            None
        });
        true
    }
}
