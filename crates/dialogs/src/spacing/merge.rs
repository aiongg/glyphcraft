//! 23.3.7 Merge Groups: a kerning group was given the name of another one. Which letters come together, and which pairs get
//! another value by it.

use egui::{Align2, FontId, Label, Rect, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, plain, size};
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, facing, members};
use glyphcraft_widgets::{Beside, form};

use super::pairs::{Change, ROW, change, letter, master_name, sides};
use super::suggest::group_line;

const COMMAND: &str = "kerning.joinGroups";
/// The room of a master's name.
const MASTER: f32 = 112.0;

/// What a pair of one of the two groups becomes, in the master where it changes most.
struct Row {
    left: String,
    right: String,
    letters: [Option<String>; 2],
    master: String,
    right_to_left: bool,
    was: Option<f64>,
    then: Option<f64>,
}

impl Row {
    fn size(&self) -> f64 {
        (self.then.unwrap_or(0.0) - self.was.unwrap_or(0.0)).abs()
    }
}

struct Found {
    /// The parameters of the command with what counts for each partner.
    params: Value,
    rows: Vec<Row>,
}

#[derive(Default)]
pub struct Merge {
    worked: Beside<Found>,
}

/// The value of the group that stays counts, and where that has none, the value of the one that goes.
fn found(session: &mut Session, params: &Value) -> Result<Found, String> {
    let mut params = params.clone();
    if let Some(params) = params.as_object_mut() {
        params.insert("keepOthers".to_owned(), json!(false));
        params.insert("apply".to_owned(), json!(false));
    }
    let reply = session.execute(COMMAND, &params).map_err(|e| plain(&e))?;
    let index = KernIndex::new(session.font().map_err(|e| plain(&e))?);
    let word = |key: &str| reply[key].as_str().unwrap_or_default();
    let (into, from) = (format!("@{}", word("into")), format!("@{}", word("from")));
    let side = GroupSide::from_name(word("side"));
    let (mut rows, mut partners) = (Vec::new(), Vec::new());
    for difference in reply["differences"].as_array().into_iter().flatten() {
        let (Some(partner), Some(way)) = (difference["partner"].as_str(), difference["direction"].as_str()) else { continue };
        let Some(direction) = Direction::from_name(way) else { continue };
        let masters: Vec<(&str, Option<f64>, Option<f64>)> = difference["masters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| Some((one["master"].as_str()?, one["into"].as_f64(), one["from"].as_f64())))
            .collect();
        let comes = masters.iter().all(|(_, into, _)| into.is_none());
        if comes {
            partners.push(json!({ "partner": partner, "values": "from", "direction": way }));
        }
        // The letters of the other group get this value.
        let group = if comes { &into } else { &from };
        let first = side == Some(facing(direction, Position::First));
        let (left, right) = if first { (group.as_str(), partner) } else { (partner, group.as_str()) };
        let row = |(master, into, from): (&str, Option<f64>, Option<f64>)| Row {
            left: left.to_owned(),
            right: right.to_owned(),
            letters: [letter(&index, direction, Position::First, left), letter(&index, direction, Position::Second, right)],
            master: master.to_owned(),
            right_to_left: direction == Direction::Rtl,
            was: if comes { into } else { from },
            then: if comes { from } else { into },
        };
        rows.extend(masters.into_iter().map(row).max_by(|one, other| one.size().total_cmp(&other.size())));
    }
    rows.sort_by(|one, other| other.size().total_cmp(&one.size()));
    if let Some(params) = params.as_object_mut() {
        params.remove("apply");
        params.insert("partners".to_owned(), json!(partners));
    }
    Ok(Found { params, rows })
}

impl Part for Merge {
    fn title(&mut self, cx: &Cx<'_>) -> Option<String> {
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND)?;
        let word = |key: &str| question.params[key].as_str().unwrap_or_default();
        Some(format!("Merge {} into {}?", word("from"), word("into")))
    }

    fn room(&self) -> Room {
        Room::Size([560.0, 480.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let question = cx.stand.question.as_ref().filter(|question| question.command == COMMAND);
        let (Some(question), Some(doc)) = (question, cx.doc()) else { return };
        let word = |key: &str| question.params[key].as_str().unwrap_or_default();
        let (into, from) = (word("into"), word("from"));
        let look = Look::of(ui);
        if let Some(side) = GroupSide::from_name(word("side")) {
            for group in [into, from] {
                group_line(ui, cx, side, group, &members(&doc.font, side, group));
            }
        }
        ui.add_space(gap::S);
        let params = question.params.clone();
        let Some(worked) = self.worked.get(ui, cx, &params.to_string(), move |session| found(session, &params)) else { return };
        let found = match worked.as_ref() {
            Ok(found) => found,
            Err(problem) => {
                form::warn(ui, &super::preview::sentence(problem));
                return;
            }
        };
        let sentence = match found.rows.len() {
            0 => "No pair gets another value.".to_owned(),
            1 => format!("1 pair gets another value. Where both groups have one, that of {into} counts."),
            count => format!("{count} pairs get another value. Where both groups have one, that of {into} counts."),
        };
        ui.add(Label::new(RichText::new(sentence).color(look.text)).wrap());
        ui.add_space(gap::XS);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (scroll, height) = form::listing(ui, ROW, found.rows.len());
        scroll.show_rows(ui, height, found.rows.len(), |ui, shown| {
            for row in found.rows.get(shown).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let about = Change {
                    letters: [row.letters[0].as_deref(), row.letters[1].as_deref()],
                    master: &row.master,
                    right_to_left: row.right_to_left,
                    was: row.was,
                    then: row.then,
                };
                let mut name = change(ui, cx, doc, rect, &about);
                let master = master_name(doc, &row.master);
                if !master.is_empty() {
                    let place = Rect::from_x_y_ranges((name.right() - MASTER).max(name.left())..=name.right(), name.y_range());
                    words_in(ui, place, master, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
                    name = name.with_max_x(place.left() - gap::S);
                }
                sides(ui, name.with_min_x(name.left() + gap::S), &row.left, &row.right);
            }
        });
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Merge" || self.worked.last(cx).is_some_and(|worked| worked.is_ok())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == "Merge" {
            let Some(worked) = self.worked.last(cx) else { return false };
            let Ok(found) = worked.as_ref() else { return false };
            let params = found.params.clone();
            cx.work(move |session, _, _| session.execute(COMMAND, &params).err().map(|e| plain(&e)));
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
