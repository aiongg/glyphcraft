//! The image files the font links to: Relink in every place that has it, and a picture shown in the window Links (22.2.20).

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::links::{Spot, image_at};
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

/// Asks for the new place of the file of a picture, for every glyph that uses it.
pub fn relink_picture(cx: &Cx<'_>, at: &PictureAt) {
    let layer = cx.font().and_then(|font| font.glyph(&at.glyph)).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == at.layer));
    let spot = if at.background { Spot::Background } else { Spot::Image };
    let Some(image) = layer.and_then(|layer| image_at(layer, spot)) else { return };
    relink_path(cx, image.path.as_deref().unwrap_or_default());
}

/// The same for a path as the font has it.
pub fn relink_path(cx: &Cx<'_>, path: &str) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    relink(cx, path.to_owned(), name, |_, words| words);
}

/// Asks for the new place of the file `link`, a path as the font has it or the id of a link, and links all its pictures to
/// it. `done` gets the path the font has for it then, `None` when it was refused, with what is to be said, and gives what the
/// main window says.
pub fn relink(cx: &Cx<'_>, link: String, name: &str, done: impl FnOnce(Option<String>, Option<String>) -> Option<String> + 'static) {
    let kinds = vec![("Pictures".to_owned(), KINDS.to_vec())];
    let pick = FilePick { saves: false, title: format!("Relink {name}"), kinds, name: None };
    cx.pick(pick, move |session, file| {
        let (reply, words) = run(session, "links.relink", &json!({ "link": link, "to": file }));
        done(reply["relinked"][0]["to"].as_str().map(str::to_owned), words)
    });
}

/// Runs a command on links: its reply, which is null when it was refused, and what is to be said.
pub fn run(session: &mut Session, command: &'static str, params: &Value) -> (Value, Option<String>) {
    match session.execute(command, params) {
        Ok(reply) => {
            let words = [skipped(&reply), lost(&reply)].into_iter().flatten().collect::<Vec<_>>().join(". ");
            (reply, Some(words).filter(|words| !words.is_empty()))
        }
        Err(e) => (Value::Null, Some(plain(&e))),
    }
}

/// The files that were not copied. Of a single one the reason is said, too.
fn skipped(reply: &Value) -> Option<String> {
    let files = reply["skipped"].as_array()?;
    let names: Vec<&str> = files.iter().filter_map(|one| one["name"].as_str()).collect();
    match (files.as_slice(), names.as_slice()) {
        ([one], [name]) => Some(format!("{name} was not copied: {}", one["reason"].as_str().unwrap_or_default())),
        _ => listed(&names).map(|names| format!("Not copied: {names}")),
    }
}

/// The glyphs whose crop lies outside the new file, which show the whole picture now.
fn lost(reply: &Value) -> Option<String> {
    let glyphs: Vec<&str> = reply["cropsLost"].as_array()?.iter().filter_map(Value::as_str).collect();
    listed(&glyphs).map(|names| format!("The crop is outside the new file: {names}"))
}

/// The first names and how many more there are; `None` without any.
fn listed(names: &[&str]) -> Option<String> {
    let more = names.len().saturating_sub(NAMED);
    let mut words = names.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if more > 0 {
        words.push_str(&format!(" and {more} more"));
    }
    (!names.is_empty()).then_some(words)
}
