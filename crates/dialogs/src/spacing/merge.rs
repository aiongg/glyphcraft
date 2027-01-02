//! 23.3.7 Merge Groups: a kerning group was given the name of another one. Which letters come together.

use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, json, plain};
use glyphcraft_spacing::kerning::{Direction, GroupSide, members};
use glyphcraft_widgets::blocks::{Drawn, Joined};
use glyphcraft_widgets::{Beside, form};

const COMMAND: &str = "kerning.joinGroups";

#[derive(Default)]
pub struct Merge {
    /// The parameters of the command with what counts for each partner.
    worked: Beside<Value>,
}

/// The value of the group that stays counts, and where that has none, the value of the one that goes.
fn found(session: &mut Session, params: &Value) -> Result<Value, String> {
    let mut params = params.clone();
    if let Some(params) = params.as_object_mut() {
        params.insert("keepOthers".to_owned(), json!(false));
        params.insert("apply".to_owned(), json!(false));
    }
    let reply = session.execute(COMMAND, &params).map_err(|e| plain(&e))?;
    let mut partners = Vec::new();
    for difference in reply["differences"].as_array().into_iter().flatten() {
        let (Some(partner), Some(way)) = (difference["partner"].as_str(), difference["direction"].as_str()) else { continue };
        if Direction::from_name(way).is_none() {
            continue;
        }
        if difference["masters"].as_array().into_iter().flatten().all(|one| one["into"].as_f64().is_none()) {
            partners.push(json!({ "partner": partner, "values": "from", "direction": way }));
        }
    }
    if let Some(params) = params.as_object_mut() {
        params.remove("apply");
        params.insert("partners".to_owned(), json!(partners));
    }
    Ok(params)
}

impl Part for Merge {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND)?;
        // The sign belongs to the name: apart from it, it would stand behind the name in a line from the right.
        let group = |key: &str| format!("@{}", question.params[key].as_str().unwrap_or_default());
        Some(glyphcraft_kit::fill!("Merge {from} into {into}?", from = group("from"), into = group("into")))
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND);
        let (Some(question), Some(doc)) = (question, cx.doc()) else { return };
        let word = |key: &str| question.params[key].as_str().unwrap_or_default();
        if let Some(side) = GroupSide::from_name(word("side")) {
            let letters = |group: &str| members(&doc.font, side, group).into_iter().map(str::to_owned).collect::<Vec<_>>();
            let (from, into) = (letters(word("from")), letters(word("into")));
            // The left side of a glyph is that of the right glyph of a pair.
            let second = match side {
                GroupSide::Left => Some(true),
                GroupSide::Right => Some(false),
                GroupSide::Top | GroupSide::Bottom => None,
            };
            Joined::new(&from, &into).side(second).show(ui, Drawn::of(cx));
        }
        let params = question.params.clone();
        let worked = self.worked.get(ui, cx, &params.to_string(), move |session| found(session, &params));
        if let Some(Err(problem)) = worked.as_deref() {
            form::warn(ui, &super::preview::sentence(problem));
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Merge" || self.worked.last(cx).is_some_and(|worked| worked.is_ok())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == "Merge" {
            let Some(worked) = self.worked.last(cx) else { return false };
            let Ok(params) = worked.as_ref() else { return false };
            let params = params.clone();
            cx.work(move |session, _, _| session.execute(COMMAND, &params).err().map(|e| plain(&e)));
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
