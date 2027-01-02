//! 23.2.8 Component name: what is selected in the open letter becomes a glyph of its own. Whole shapes make a component; the
//! nodes of a drawn serif or of a stroke's end make a serif or an end. The engine says which of them it is, and what
//! comes of it.

use egui::Sense;
use glyphcraft_kit::controls;
use glyphcraft_kit::engine::model::{Font, MAX_NAME_LEN};
use glyphcraft_kit::part::Room;
use glyphcraft_kit::{Cx, Front, Part, Ui, Value, json, plain, told};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::{GlyphState, headline_quiet, warning};
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;

use super::wrong_name;

#[derive(Default)]
pub struct NewPart {
    /// What the selection is to become, where there is a choice; a component until one is pressed.
    kind: Option<usize>,
    /// Whether the choice is shown, which takes room.
    choosing: bool,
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
            Some("Already in the font".to_owned())
        } else if !name.starts_with(self.start) || (!self.start.is_empty() && name.len() == self.start.len()) {
            let why = format!("Begins with {}", self.start);
            Some(why)
        } else {
            wrong_name(name, !name.starts_with('_'))
        }
    }
}

/// What can be picked for nodes of one outline, in the order of the engine's `choices`.
const KINDS: [(&str, &str); 3] = [("Component", "part"), ("Cap", "cap-round"), ("Corner", "corner")];

/// The question to the engine, or why there is none.
fn question(cx: &Cx<'_>) -> Result<Value, &'static str> {
    let tab = cx.tab().ok_or("No shape selected")?;
    let (glyph, layer) = tab.open_letter().zip(cx.layer()).ok_or("No shape selected")?;
    if cx.in_background() {
        return Err("Foreground only");
    }
    if Some(layer) != cx.master() {
        return Err("Masters only");
    }
    if tab.selection.points.is_empty() && tab.selection.shapes.is_empty() {
        return Err("No shape selected");
    }
    Ok(json!({ "glyph": glyph, "layer": layer, "points": tab.selection.points, "shapes": tab.selection.shapes }))
}

impl NewPart {
    fn typed(&self) -> &str {
        self.name.as_deref().unwrap_or_default().trim()
    }

    /// Component, Cap or Corner; a choice that is refused is gray, with the reason as its hint. Gives the answer of the one
    /// that is picked.
    fn pick<'a>(&mut self, ui: &mut Ui, answer: &'a Value) -> Option<&'a Value> {
        let Some(choices) = answer.get("choices").and_then(Value::as_array) else { return Some(answer) };
        let open = |i: usize| choices.get(i).is_some_and(|one| one.get("why").is_none());
        self.choosing = true;
        let shown = self.kind.filter(|&i| open(i)).or_else(|| (0..choices.len()).find(|&i| open(i)))?;
        let mut picked = shown;
        for (i, ((word, icon), one)) in KINDS.iter().zip(choices).enumerate() {
            let why = one.get("why").and_then(Value::as_str);
            let response = ui.add_enabled_ui(why.is_none(), |ui| (controls::choice(ui, icon, *word, i == shown), ui.min_rect()));
            let (pressed, rect) = response.inner;
            if pressed {
                picked = i;
            }
            if let Some(why) = why {
                ui.interact(rect, ui.id().with(("why", i)), Sense::hover()).on_hover_text(told(why));
            }
        }
        if picked != shown {
            self.kind = Some(picked);
            // Each kind has its own name.
            self.name = None;
        }
        choices.get(picked)
    }
}

impl Part for NewPart {
    fn room(&self) -> Room {
        Room::Size([372.0, if self.choosing { 310.0 } else { 220.0 }])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let asked = question(cx);
        let answer = asked.as_ref().ok().and_then(|params| self.asked.get(ui, cx, "glyph.shapeFromSelection", params));
        self.plan = answer.as_ref().and_then(|answer| self.pick(ui, &answer.value)).and_then(Plan::of);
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
        let typed = Some(self.typed()).filter(|typed| !typed.is_empty());
        let wrong = match (&self.plan, cx.font()) {
            (Some(plan), Some(font)) => typed.and_then(|typed| plan.wrong(font, typed)),
            _ => asked.err().map(str::to_owned).or_else(|| self.asked.refused()),
        };
        if let Some(wrong) = wrong {
            form::warn(ui, &wrong);
        }
    }

    /// What comes of it besides the new glyph.
    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let Some(plan) = &self.plan else { return };
        // A glyph that draws the same is used as it is.
        if self.typed() == plan.name && !plan.created {
            GlyphState::There.show(ui);
        }
        if plan.linked > 0 {
            let linked = usize::try_from(plan.linked).unwrap_or(usize::MAX);
            headline_quiet(ui, glyphcraft_kit::count!(linked, "{more} equal", "{more} equal", more = format!("+{linked}")));
        }
        if !plan.unlike.is_empty() {
            warning(ui, glyphcraft_kit::fill!("Unchanged: {masters}", masters = plan.unlike.join(", ")));
        }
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
