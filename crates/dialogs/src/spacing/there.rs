//! 23.3.8 Pairs already there: one question for all pasted pairs that the master has with other values.

use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, count, json, own, plain};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::blocks::{Drawn, Kern, PairRow, PairRows, headline_quiet};
use glyphcraft_widgets::kern_pairs::paste_with;
use glyphcraft_widgets::{Beside, form};

use super::pairs::{both, letter, master_name};

const COMMAND: &str = "kerning.pastePairs";

struct Found {
    /// The largest change first.
    rows: Vec<PairRow>,
    /// How many there are; the engine names only the first of very many.
    count: u64,
    master: String,
}

#[derive(Default)]
pub struct There {
    worked: Beside<Found>,
}

fn found(session: &mut Session, params: &Value) -> Result<Found, String> {
    let mut asked = params.clone();
    if let Some(asked) = asked.as_object_mut() {
        asked.insert("onConflict".to_owned(), json!("ask"));
    }
    let reply = session.execute(COMMAND, &asked).map_err(|e| plain(&e))?;
    let direction = reply["direction"].as_str().and_then(Direction::from_name).unwrap_or(Direction::Ltr);
    let index = KernIndex::new(session.font().map_err(|e| plain(&e))?);
    let master = reply["master"].as_str().unwrap_or_default().to_owned();
    let listed = reply["conflicts"].as_array().into_iter().flatten();
    let mut rows: Vec<(f64, PairRow)> = listed
        .filter_map(|pair| {
            let (left, right) = (pair["left"].as_str()?, pair["right"].as_str()?);
            let (was, then) = (pair["existing"].as_f64()?, pair["value"].as_f64()?);
            let row = PairRow {
                letters: [letter(&index, direction, Position::First, left), letter(&index, direction, Position::Second, right)],
                master: master.clone(),
                right_to_left: direction == Direction::Rtl,
                sides: both(left, right),
                kern: Kern::To(was, then),
                same_as: String::new(),
                note: String::new(),
            };
            Some(((then - was).abs(), row))
        })
        .collect();
    rows.sort_by(|(one, _), (other, _)| other.total_cmp(one));
    Ok(Found { rows: rows.into_iter().map(|(_, row)| row).collect(), count: reply["conflictCount"].as_u64().unwrap_or(0), master })
}

impl Part for There {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        let worked = self.worked.last(cx)?;
        let (found, doc) = (worked.as_ref().as_ref().ok()?, cx.doc()?);
        let pairs = usize::try_from(found.count).unwrap_or(usize::MAX);
        Some(match master_name(doc, &found.master) {
            "" => count!(pairs, "Replace {n} pair?", "Replace {n} pairs?"),
            master => count!(pairs, "Replace {n} pair in {master}?", "Replace {n} pairs in {master}?", master),
        })
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn label(&self, button: &str, _cx: &Cx<'_>) -> Option<Label<'static>> {
        (button == "Keep Existing").then(|| Label::from("Keep"))
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND);
        let Some(question) = question else { return };
        let params = question.params.clone();
        let Some(worked) = self.worked.get(ui, cx, &params.to_string(), move |session| found(session, &params)) else { return };
        let found = match worked.as_ref() {
            Ok(found) => found,
            Err(problem) => {
                form::warn(ui, &super::preview::sentence(problem));
                return;
            }
        };
        PairRows::new(&found.rows).unnamed().bare().show(ui, Drawn::of(cx));
        let more = found.count.saturating_sub(found.rows.len() as u64);
        if more > 0 {
            headline_quiet(ui, own(format!("+{more}")));
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let answer = match button {
            "Replace" => Some("overwrite"),
            "Keep Existing" => Some("keepExisting"),
            _ => None,
        };
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND);
        if let (Some(answer), Some(question)) = (answer, question) {
            let params = question.params.clone();
            cx.work(move |session, _, _| Some(paste_with(session, &params, answer)));
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
