//! 23.2.10 Replace your drawing: Create Composite on letters a person drew. One question for all of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, plain, size};
use glyphcraft_widgets::composite::{COMMAND, build};
use glyphcraft_widgets::form;

use super::{character, names, picture};

/// The height of one glyph of the list, and the room of the arrow between its two pictures.
const ROW: f32 = 40.0;
const ARROW: f32 = 24.0;

#[derive(Default)]
pub struct Replace {
    /// The font and its state the rest was worked out for.
    of: Option<(u64, u64)>,
    after: Rc<RefCell<After>>,
}

/// What Replace makes of the letters.
#[derive(Default)]
struct After {
    /// A copy of the font with the letters built, for their pictures.
    copy: Option<Session>,
    letters: Letters,
    /// The parts of each letter of the question.
    parts: Vec<String>,
    /// Why they can't be built.
    problem: Option<String>,
}

impl After {
    fn of(session: &Session, question: &Question) -> After {
        let worked = session.detached().and_then(|copy| {
            let mut copy = Session::from(copy.session());
            let answer = copy.execute(question.command, &question.params)?;
            Ok((copy, answer))
        });
        let (copy, answer) = match worked {
            Ok(worked) => worked,
            Err(e) => return After { problem: Some(plain(&e)), ..After::default() },
        };
        let built = answer.get("glyphs").and_then(Value::as_array).into_iter().flatten();
        let parts: HashMap<&str, String> =
            built.filter_map(|one| Some((one.get("glyph").and_then(Value::as_str)?, names(one, "components").join(" + ")))).collect();
        let parts = question.names.iter().map(|name| parts.get(name.as_str()).cloned().unwrap_or_default()).collect();
        After { copy: Some(copy), parts, ..After::default() }
    }
}

fn question<'a>(cx: &Cx<'a>) -> Option<&'a Question> {
    cx.stand.question.as_ref().filter(|question| question.command == COMMAND)
}

impl Replace {
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>, question: &Question) {
        let of = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.of == of {
            return;
        }
        self.of = of;
        let (after, question) = (Rc::clone(&self.after), question.clone());
        cx.work(move |session, _, _| {
            *after.borrow_mut() = After::of(session, &question);
            None
        });
        ui.ctx().request_repaint();
    }
}

impl Part for Replace {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = question(cx) else { return };
        self.look(ui, cx, question);
        let (look, after) = (Look::of(ui), self.after.borrow());
        let head = match question.names.len() {
            1 => "You have drawn this letter yourself. Replace it with its components?".to_owned(),
            count => format!("You have drawn these {count} letters yourself. Replace them with their components?"),
        };
        let (words, color) = after.problem.as_ref().map_or((&head, look.text), |problem| (problem, look.warn));
        ui.add(Label::new(RichText::new(words).color(color)).wrap());
        ui.add_space(gap::S);
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
        let layer = cx.layer().unwrap_or(master);
        let built = after.copy.as_ref().and_then(|copy| copy.active());
        let (list, height) = form::listing(ui, ROW, question.names.len());
        list.show_rows(ui, height, question.names.len(), |ui, shown| {
            for at in shown {
                let Some(name) = question.names.get(at) else { continue };
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (now, rest) = rect.split_left_right_at_x(rect.left() + ROW);
                let (arrow, rest) = rest.split_left_right_at_x(rest.left() + ARROW);
                let (then, rest) = rest.split_left_right_at_x(rest.left() + ROW);
                picture(ui, now, cx.letters, doc, name, layer, character(&doc.font, name));
                if let Some(built) = built {
                    words_in(ui, arrow, "→", FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
                    picture(ui, then, &after.letters, built, name, layer, character(&built.font, name));
                }
                let (name_place, parts_place) = rest.split_left_right_at_x(rest.left() + rest.width() * 0.4);
                words_in(ui, name_place.shrink2(vec2(gap::M, 0.0)), name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                let parts = after.parts.get(at).map_or("", String::as_str);
                words_in(ui, parts_place, parts, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
            }
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Replace" || self.after.borrow().problem.is_none()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if let Some(question) = question(cx) {
            let mut params = question.params.clone();
            match button {
                "Replace" => build(cx, params),
                "Keep Drawings" => {
                    let others: Vec<String> = names(&params, "glyphs").into_iter().filter(|name| !question.names.contains(name)).collect();
                    if !others.is_empty() {
                        if let Some(params) = params.as_object_mut() {
                            params.insert("glyphs".to_owned(), json!(others));
                        }
                        build(cx, params);
                    }
                }
                _ => {}
            }
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
