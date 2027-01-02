//! 23.2.10 Replace your drawing: Create Composite on letters a person drew. One question for all of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, json, plain};
use glyphcraft_widgets::blocks::{Built, BuiltFrom, Drawn, grouped};
use glyphcraft_widgets::composite::{COMMAND, build};
use glyphcraft_widgets::form;

use super::{character, names};

#[derive(Default)]
pub struct Replace {
    /// The font and its state the rest was worked out for.
    of: Option<(u64, u64)>,
    after: Rc<RefCell<After>>,
}

/// What Replace makes of the letters.
#[derive(Default)]
struct After {
    /// A copy of the font with the letters built, for the pictures of their parts.
    copy: Option<Session>,
    letters: Letters,
    /// The letters of the question; without parts until the copy is there.
    built: Vec<Built>,
    /// Why they can't be built.
    problem: Option<String>,
}

fn letters(cx: &Cx<'_>, question: &Question) -> Vec<Built> {
    let letter = |name: &String| Built { name: name.clone(), character: cx.font().and_then(|font| character(font, name)), parts: Vec::new() };
    question.names.iter().map(letter).collect()
}

impl After {
    fn of(session: &Session, question: &Question, mut built: Vec<Built>) -> After {
        let worked = session.detached().and_then(|copy| {
            let mut copy = Session::from(copy.session());
            let answer = copy.execute(question.command, &question.params)?;
            Ok((copy, answer))
        });
        let (copy, answer) = match worked {
            Ok(worked) => worked,
            Err(e) => return After { built, problem: Some(plain(&e)), ..After::default() },
        };
        let glyphs = answer.get("glyphs").and_then(Value::as_array).into_iter().flatten();
        let mut parts: HashMap<&str, Vec<String>> =
            glyphs.filter_map(|one| Some((one.get("glyph").and_then(Value::as_str)?, names(one, "components")))).collect();
        for one in &mut built {
            one.parts = parts.remove(one.name.as_str()).unwrap_or_default();
        }
        After { copy: Some(copy), built, ..After::default() }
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
        let built = letters(cx, question);
        *self.after.borrow_mut() = After { built: built.clone(), ..After::default() };
        let (after, question) = (Rc::clone(&self.after), question.clone());
        cx.work(move |session, _, _| {
            *after.borrow_mut() = After::of(session, &question, built);
            None
        });
        ui.ctx().request_repaint();
    }
}

impl Part for Replace {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        Some(match question(cx)?.names.len() {
            1 => Label::from("Replace your drawing?"),
            count => glyphcraft_kit::count!(count, "Replace {n} drawing?", "Replace {n} drawings?", n = grouped(count as u64)),
        })
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = question(cx) else { return };
        self.look(ui, cx, question);
        let after = self.after.borrow();
        let before = Drawn::of(cx).map(|drawn| Drawn { master: cx.layer().unwrap_or(drawn.master), ..drawn });
        // The parts have the layers of the masters only.
        let built = after.copy.as_ref().and_then(|copy| copy.active());
        let built = built.zip(cx.master()).map(|(doc, master)| Drawn { letters: &after.letters, doc, master });
        BuiltFrom::new(&after.built).show(ui, before, built);
        if let Some(problem) = &after.problem {
            form::refusal(ui, problem);
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Replace" || self.after.borrow().problem.is_none()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        // The next dialog may take its place.
        cx.desk(|_, stand| stand.question = None);
        if let Some(question) = question(cx) {
            let mut params = question.params.clone();
            match button {
                "Replace" => build(cx, params),
                "Keep" => {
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
        true
    }
}
