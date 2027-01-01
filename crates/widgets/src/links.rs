//! The image files the font links to: Relink in every place that has it, and a picture shown in the window Links (22.2.20).

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::{Cx, FilePick, Value, json, plain};

/// The window.
pub const WINDOW: &str = "22.2.20";
/// What is offered to link to.
const KINDS: [&str; 8] = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf", "svg"];
/// Most names in one message.
const NAMED: usize = 5;

/// Shows the file of a picture in the window.
pub fn show(cx: &Cx<'_>, at: PictureAt) {
    cx.desk(move |_, stand| stand.linked_at = Some(at));
    cx.open(WINDOW);
}

/// Asks for the new place of the file `link`, a path as the font has it or the id of a link, and links all its pictures to
/// it. `done` gets the path that is stored then.
pub fn relink(cx: &Cx<'_>, link: String, name: &str, done: impl FnOnce(&str) + 'static) {
    let kinds = vec![("Pictures".to_owned(), KINDS.to_vec())];
    let pick = FilePick { saves: false, title: format!("Relink {name}"), kinds, name: None };
    cx.pick(pick, move |session, file| match session.execute("links.relink", &json!({ "link": link, "to": file })) {
        Ok(reply) => {
            done(reply["relinked"][0]["to"].as_str().unwrap_or_default());
            lost(&reply)
        }
        Err(e) => Some(plain(&e)),
    });
}

/// Runs a command on links; what is to be said comes back.
pub fn run(session: &mut Session, command: &'static str, params: &Value) -> Option<String> {
    match session.execute(command, params) {
        Ok(reply) => lost(&reply),
        Err(e) => Some(plain(&e)),
    }
}

/// The glyphs whose crop lies outside the new file, which show the whole picture now.
fn lost(reply: &Value) -> Option<String> {
    let glyphs: Vec<&str> = reply["cropsLost"].as_array()?.iter().filter_map(Value::as_str).collect();
    let more = glyphs.len().saturating_sub(NAMED);
    let mut names = glyphs.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if more > 0 {
        names.push_str(&format!(" and {more} more"));
    }
    (!glyphs.is_empty()).then(|| format!("The crop is outside the new file: {names}"))
}
