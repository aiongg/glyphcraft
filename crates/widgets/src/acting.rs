//! Which glyphs a row, a menu or a dialog acts on, and which others use them.

use std::collections::HashSet;

use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::{Font, Glyph, Shape};
use glyphcraft_kit::{Cx, Value};

/// The command of Paste Special. As a question of the window it brings the text of the clipboard to the dialog, as `json`.
pub const PASTE_SPECIAL: &str = "edit.pasteSpecial";

/// The glyphs a row or menu acts on: the selected ones in the Glyphs view, else the open letter of the tab.
pub fn targets(cx: &Cx<'_>) -> Vec<String> {
    let Some(font) = cx.font() else { return Vec::new() };
    match cx.tab() {
        None => cx.stand.picked.iter().filter(|name| font.glyph(name).is_some()).cloned().collect(),
        Some(tab) => tab.open_letter().filter(|name| font.glyph(name).is_some()).map(str::to_owned).into_iter().collect(),
    }
}

/// The path of an entry of the sidebar as the query answers it, in the form of
/// [`glyphcraft_kit::state::Overview::entries`].
pub fn path(entry: &Value) -> String {
    let parts = entry.get("path").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    parts.collect::<Vec<_>>().join("/")
}

/// A glyph that is built with others.
pub struct User<'a> {
    pub glyph: &'a str,
    /// Those of the others it is built with, each once.
    pub of: Vec<&'a str>,
}

/// Every glyph that has one of `names` as a component, corner, cap, segment component or brush, in any layer or its
/// background.
pub fn users<'a>(font: &'a Font, names: &[String]) -> Vec<User<'a>> {
    let names: HashSet<&str> = names.iter().map(String::as_str).collect();
    let user = |glyph: &'a Glyph| {
        let mut of: Vec<&str> = Vec::new();
        for name in parts(glyph).filter(|name| names.contains(name)) {
            if !of.contains(&name) {
                of.push(name);
            }
        }
        (!of.is_empty()).then_some(User { glyph: &glyph.name, of })
    };
    font.glyphs.iter().filter_map(|glyph| user(glyph)).collect()
}

/// The [`users`] of `names` that are not among them: those that lose a part when `names` are deleted.
pub fn other_users<'a>(font: &'a Font, names: &[String]) -> Vec<User<'a>> {
    let own: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut found = users(font, names);
    found.retain(|user| !own.contains(user.glyph));
    found
}

/// The names of the glyphs `glyph` is built with, one for each use.
fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().flat_map(|layer| {
        let back = layer.info.background.as_ref();
        let shapes = layer.shapes.iter().chain(back.into_iter().flat_map(|back| back.shapes.iter()));
        let hints = layer.info.hints.iter().chain(back.into_iter().flat_map(|back| back.hints.iter()));
        let components = shapes.filter_map(|shape| match shape {
            Shape::Component(component) => Some(component.glyph.as_str()),
            _ => None,
        });
        components.chain(hints.filter_map(|hint| used_glyph(hint).map(|(_, name)| name)))
    })
}
