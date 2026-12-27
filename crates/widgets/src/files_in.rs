//! Pictures and drawings from files, chosen in a window or dragged in: one goes to a letter, several to the glyphs they are
//! named after.

use std::path::{Path, PathBuf};

use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Value, json, plain};

const OUTLINES: &str = "file.importOutlines";
const IMAGE: &str = "glyph.addImage";
/// The number of the question about files that are named after no glyph.
pub const NO_GLYPH: &str = "23.5.10";
/// The most files named one by one.
const NAMED: usize = 3;

/// Puts pictures behind letters. A single one goes to `letter`, a glyph and its layer.
pub fn pictures(cx: &Cx<'_>, files: Vec<PathBuf>, letter: Option<(String, String)>) {
    let params = match letter.filter(|_| files.len() == 1) {
        Some((glyph, layer)) => json!({ "files": files, "layer": layer, "glyphs": [glyph] }),
        None => json!({ "files": files, "layer": cx.layer() }),
    };
    cx.work(move |session, _, _| match session.execute(IMAGE, &params) {
        Ok(reply) => left_out(&reply, "placed", "picture"),
        Err(e) => Some(plain(&e)),
    });
}

/// Brings in drawings. A single one goes to `letter`, a glyph and its layer; else the question comes up when the font lacks
/// a glyph for one. In an icon set each becomes an icon of its own.
pub fn outlines(cx: &Cx<'_>, files: Vec<PathBuf>, letter: Option<(String, String)>) {
    let Some(font) = cx.font() else { return };
    if let Some((glyph, layer)) = letter.filter(|_| files.len() == 1) {
        bring_in(cx, json!({ "files": files, "layer": layer, "glyphs": [glyph] }));
        return;
    }
    if is_icon_set(font) {
        bring_in(cx, json!({ "files": files, "as": "icons" }));
        return;
    }
    let named = |file: &PathBuf| file.file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| font.glyph(stem).is_some());
    let names: Vec<String> = files.iter().filter(|file| !named(file)).map(|file| shown(file)).collect();
    let params = json!({ "files": files, "layer": cx.master() });
    if names.is_empty() {
        bring_in(cx, params);
        return;
    }
    cx.desk(move |_, stand| stand.question = Some(Question { command: OUTLINES, params, names }));
    cx.open(NO_GLYPH);
}

/// Whether the font holds icons and no letters: each glyph but .notdef and space has a code of the private area, or there
/// is no other yet.
fn is_icon_set(font: &Font) -> bool {
    let mut others = font.glyphs.iter().filter(|glyph| glyph.name != ".notdef" && glyph.name != "space");
    others.all(|glyph| !glyph.unicodes.is_empty() && glyph.unicodes.iter().all(|code| (0xE000..=0xF8FF).contains(code)))
}

/// Imports drawings with `params`, and says what came in.
pub fn bring_in(cx: &Cx<'_>, params: Value) {
    cx.work(move |session, _, _| match session.execute(OUTLINES, &params) {
        Ok(reply) => left_out(&reply, "imported", "drawing"),
        Err(e) => Some(plain(&e)),
    });
}

fn shown(file: &Path) -> String {
    file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// What the foot of the window says: how many came in, and which files didn't.
fn left_out(reply: &Value, done: &str, what: &str) -> Option<String> {
    let list = |key: &str| reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let count = list(done).len();
    let mut words = if count == 1 { format!("1 {what} added") } else { format!("{count} {what}s added") };
    let file = |entry: &Value| entry.as_str().or_else(|| entry.get("file")?.as_str()).map(|file| shown(Path::new(file)));
    let without = list("unmatched");
    let failed = list("failed");
    for (entries, why) in [(without, "no glyph of that name"), (failed, "could not be read")] {
        if entries.is_empty() {
            continue;
        }
        let names: Vec<String> = entries.iter().filter_map(file).take(NAMED).collect();
        let more = entries.len().saturating_sub(names.len());
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        words.push_str(&format!("; {why}: {}{more}", names.join(", ")));
    }
    if !list("skipped").is_empty() {
        words.push_str(&format!("; {} left out because the glyph is locked", list("skipped").len()));
    }
    Some(words)
}
