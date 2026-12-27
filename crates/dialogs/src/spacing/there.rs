//! 23.3.8 Pairs already there: one question for all pasted pairs that the master has with other values.

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::kern_pairs::paste_with;
use glyphcraft_widgets::{Beside, form};

use super::pairs::{Change, ROW, change, letter, master_name, sides};

const COMMAND: &str = "kerning.pastePairs";

struct Row {
    left: String,
    right: String,
    letters: [Option<String>; 2],
    was: f64,
    then: f64,
}

struct Found {
    /// The largest change first.
    rows: Vec<Row>,
    /// How many there are; the engine names only the first of very many.
    count: u64,
    master: String,
    right_to_left: bool,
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
    let listed = reply["conflicts"].as_array().into_iter().flatten();
    let mut rows: Vec<Row> = listed
        .filter_map(|pair| {
            let (left, right) = (pair["left"].as_str()?, pair["right"].as_str()?);
            let letters = [letter(&index, direction, Position::First, left), letter(&index, direction, Position::Second, right)];
            Some(Row { left: left.to_owned(), right: right.to_owned(), letters, was: pair["existing"].as_f64()?, then: pair["value"].as_f64()? })
        })
        .collect();
    rows.sort_by(|one, other| (other.then - other.was).abs().total_cmp(&(one.then - one.was).abs()));
    Ok(Found {
        rows,
        count: reply["conflictCount"].as_u64().unwrap_or(0),
        master: reply["master"].as_str().unwrap_or_default().to_owned(),
        right_to_left: direction == Direction::Rtl,
    })
}

impl Part for There {
    fn room(&self) -> Room {
        Room::Size([520.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND);
        let (Some(question), Some(doc)) = (question, cx.doc()) else { return };
        let params = question.params.clone();
        let Some(worked) = self.worked.get(ui, cx, &params.to_string(), move |session| found(session, &params)) else { return };
        let found = match worked.as_ref() {
            Ok(found) => found,
            Err(problem) => {
                form::warn(ui, &super::preview::sentence(problem));
                return;
            }
        };
        let look = Look::of(ui);
        let place = match master_name(doc, &found.master) {
            "" => "here".to_owned(),
            name => format!("in {name}"),
        };
        let head = match found.count {
            1 => format!("This pair has another value {place}:"),
            count => format!("These {count} pairs have other values {place}:"),
        };
        ui.add(Label::new(RichText::new(head).color(look.text)).wrap());
        ui.add_space(gap::S);
        ui.spacing_mut().item_spacing.y = 0.0;
        let more = found.count.saturating_sub(found.rows.len() as u64);
        let foot = if more > 0 { size::CONTROL } else { 0.0 };
        let (scroll, height) = form::listing_above(ui, foot, ROW, found.rows.len());
        scroll.show_rows(ui, height, found.rows.len(), |ui, shown| {
            for row in found.rows.get(shown).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let about = Change {
                    letters: [row.letters[0].as_deref(), row.letters[1].as_deref()],
                    master: &found.master,
                    right_to_left: found.right_to_left,
                    was: Some(row.was),
                    then: Some(row.then),
                };
                let rest = change(ui, cx, doc, rect, &about);
                sides(ui, rest.with_min_x(rest.left() + gap::S), &row.left, &row.right);
            }
        });
        if more > 0 {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words_in(ui, rect, &format!("and {more} more"), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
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
