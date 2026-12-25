//! Texts and the names of the letters in them: a letter that has another name, and one that is gone.

use std::sync::Arc;

use glyphcraft_textlayout::{Item, Text};

/// The name `name` has now. The pairs are of one change: none of them names what another one made.
pub(crate) fn now<'n>(name: &'n str, renames: &'n [(String, String)]) -> &'n str {
    renames.iter().find(|(from, _)| from == name).map_or(name, |(_, to)| to)
}

/// Gives the letters of `text` the names they have now.
pub(crate) fn rename(text: &mut Text, renames: &[(String, String)]) {
    let other = |name: &str| now(name, renames) != name;
    let named = |item: &Item| matches!(item, Item::Glyph { name, .. } if other(name));
    if !text.items().iter().any(named) && !text.current_glyph().is_some_and(other) {
        return;
    }
    let current = text.current_glyph().map(|name| now(name, renames).to_string());
    let new = |item: &Item| match item {
        Item::Glyph { name, typed } => Item::Glyph { name: Arc::from(now(name, renames)), typed: *typed },
        other => other.clone(),
    };
    rebuild(text, |item| Some(new(item)), current.as_deref());
}

/// Takes the letters that `gone` names out of `text`; where the current one goes, the one at the caret is it then. Whether
/// anything was taken out.
pub(crate) fn remove(text: &mut Text, gone: &dyn Fn(&str) -> bool) -> bool {
    let named = |item: &Item| matches!(item, Item::Glyph { name, .. } if gone(name));
    let current_gone = text.current_glyph().is_some_and(gone);
    if !text.items().iter().any(named) && !current_gone {
        return false;
    }
    let current = text.current_glyph().filter(|_| !current_gone).map(str::to_string);
    rebuild(text, |item| (!named(item)).then(|| item.clone()), current.as_deref());
    true
}

/// Passes every item of `text` through `new`, without those it gives `None` for, with `current` as the current glyph
/// where the caret stands at none. The items that stay keep their own layers, and the caret and the selection their places among them.
fn rebuild(text: &mut Text, new: impl Fn(&Item) -> Option<Item>, current: Option<&str>) {
    let (selection, cursor) = (text.selection(), text.cursor());
    let anchor = if cursor == selection.start { selection.end } else { selection.start };
    let (mut new_cursor, mut new_anchor) = (0, 0);
    let mut items = Vec::with_capacity(text.len());
    let mut layers = Vec::new();
    for (i, item) in text.items().iter().enumerate() {
        if let Some(item) = new(item) {
            layers.extend(text.layer(i).map(|layer| (items.len(), layer.to_string())));
            items.push(item);
            new_cursor += usize::from(i < cursor);
            new_anchor += usize::from(i < anchor);
        }
    }
    // There are no more items than before, so the text can't outgrow its limit.
    if text.replace(0..text.len(), items).is_ok() {
        for (at, layer) in &layers {
            text.set_layer(*at, Some(layer));
        }
        text.set_current_glyph(current);
        text.select(new_anchor, new_cursor);
    }
}
