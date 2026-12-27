//! Part of `dialog::session`: what no area uses of it.

pub use glyphcraft_engine_base::dialog::session::*;

use serde_json::{Map, Value, json};

use super::spec::{DialogSpec, Fields};
use crate::Result;
use glyphcraft_engine_base::Session;

/// Most dialogs whose last values are kept.
const MAX_REMEMBERED: usize = 256;

/// The reply of a confirmed dialog, and the question its result asks.
type Confirmed = (Map<String, Value>, Option<(DialogSpec, Map<String, Value>)>);

/// Answers the session's open dialog. An extension of the session: which command an answer leads to is known where
/// every dialog is.
pub(crate) trait ConfirmDialog {
    /// `dialog.confirm`: OK, or the third button. The last preview becomes one undo step, or the command runs; the
    /// dialog closes and the question the result asks opens. An error keeps the dialog open.
    fn confirm_dialog(&mut self, id: &str, number: u64, button: &str) -> Result<Value>;

    /// What confirming does → the reply, and the question it asks.
    fn run_dialog(&mut self, id: &str, d: &mut OpenDialog, button: &str) -> Result<Confirmed>;
}

impl ConfirmDialog for Session {
    fn confirm_dialog(&mut self, id: &str, number: u64, button: &str) -> Result<Value> {
        let mut d = self.take_dialog(number)?;
        let (mut reply, next) = match self.run_dialog(id, &mut d, button) {
            Ok(done) => done,
            Err(e) => {
                self.slot_mut::<Dialogs>().open = Some(d);
                return Err(e);
            }
        };
        if matches!(d.built.spec.fields, Fields::Filter) {
            let remembered = &mut self.slot_mut::<Dialogs>().remembered;
            if remembered.len() < MAX_REMEMBERED || remembered.contains_key(&d.built.id) {
                remembered.insert(d.built.id, d.built.values);
            }
        }
        if let Some((spec, given)) = next {
            let opening = Opening { spec, tabs: None, given, master: d.master, also: Vec::new() };
            // The command has run: a question that cannot open is reported beside its result.
            match self.open_dialog_session(id, opening) {
                Ok(open) => reply.insert("next".into(), open),
                Err(e) => reply.insert("nextError".into(), json!(e.to_string())),
            };
        }
        Ok(Value::Object(reply))
    }

    fn run_dialog(&mut self, id: &str, d: &mut OpenDialog, button: &str) -> Result<Confirmed> {
        if let Some((key, value)) = d.built.answer(button).map_err(|e| bad(id, e))?
            && d.built.values.get(key).and_then(Value::as_str) != Some(value)
        {
            self.settle(id, d, &Map::from_iter([(key.to_string(), json!(value))]), Some(key))?;
        }
        if !d.shown {
            self.preview_dialog(id, d)?;
        }
        if let Some((_, text)) = d.errors.first() {
            return Err(bad(id, text.clone()));
        }
        if let Some(key) = d.built.needs_destination().first() {
            return Err(bad(id, format!("`{key}` needs a path: give it one with dialog.set")));
        }
        let (command, params) = self.dialog_run(id, d)?;
        let mut reply = Map::new();
        reply.insert("confirmed".into(), json!(true));
        let mut next = None;
        if d.previews() {
            match self.commit_now() {
                Ok(changed) => reply.insert("changed".into(), json!(changed)),
                Err(e) => {
                    // Unless it goes on, the interaction ended with the font put back; the open dialog needs one.
                    if self.interaction.is_none() {
                        d.shown = false;
                        self.begin_now(&d.built.title)?;
                    }
                    return Err(e);
                }
            };
            if let Some(result) = self.committed() {
                reply.insert("result".into(), result.clone());
            }
        } else {
            let result = self.execute(&command, &params)?;
            next = super::after(&command, &params, &result);
            reply.insert("result".into(), result);
        }
        reply.insert("command".into(), json!(command));
        reply.insert("params".into(), params);
        Ok((reply, next))
    }
}
