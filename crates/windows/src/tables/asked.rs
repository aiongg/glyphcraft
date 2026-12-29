//! A query about files: it needs no open font. The last answer is given while a newer question waits for its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Ui, Value, plain};

/// What was asked, the answer, and the outlines that came with it.
pub struct Got {
    pub params: Value,
    pub answer: Result<Rc<Value>, String>,
    pub glyphs: HashMap<String, BezPath>,
}

#[derive(Default)]
struct Slot {
    asked: String,
    got: Option<Rc<Got>>,
}

#[derive(Default)]
pub struct Ask(Rc<RefCell<Slot>>);

impl Ask {
    pub fn get(&self, ui: &Ui, cx: &Cx<'_>, command: &'static str, params: &Value) -> Option<Rc<Got>> {
        let asked = params.to_string();
        let mut slot = self.0.borrow_mut();
        if slot.asked != asked {
            slot.asked.clone_from(&asked);
            let (cell, params) = (Rc::clone(&self.0), params.clone());
            cx.work(move |session, _, _| {
                let answer = timed(command, || session.query(command, &params));
                let mut glyphs = HashMap::new();
                if let Ok(answer) = &answer {
                    for (key, glyph) in answer.get("glyphs").and_then(Value::as_object).into_iter().flatten() {
                        let path = glyph.get("d").and_then(Value::as_str).and_then(|d| BezPath::from_svg(d).ok());
                        glyphs.insert(key.clone(), path.unwrap_or_default());
                    }
                }
                let mut slot = cell.borrow_mut();
                if slot.asked == asked {
                    slot.got = Some(Rc::new(Got { params, answer: answer.map(Rc::new).map_err(|e| plain(&e)), glyphs }));
                }
                None
            });
            ui.ctx().request_repaint();
        }
        slot.got.clone()
    }
}
