//! Texts and the names of the letters in them: a letter that has another name, and one that is gone.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_textlayout::{Item, Text};

use crate::Change;

/// The names one change gave: all at once, so two letters can have exchanged theirs.
pub(crate) struct Names<'a> {
    now: HashMap<&'a str, &'a str>,
    was: HashMap<&'a str, &'a str>,
    before: &'a Font,
}

impl<'a> Names<'a> {
    pub fn of(change: &'a Change) -> Names<'a> {
        let names = || change.renames.iter().map(|(from, to)| (from.as_str(), to.as_str())).filter(|(from, to)| from != to);
        Names { now: names().collect(), was: names().map(|(from, to)| (to, from)).collect(), before: &change.before }
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_empty()
    }

    /// The name that `name` from before has now. `None` for a glyph that is gone and whose name another one took: what names it must
    /// not come to name that one. Any other glyph that is gone keeps its name here, which the font lacks now.
    pub fn now<'n>(&self, name: &'n str) -> Option<&'n str>
    where
        'a: 'n,
    {
        match self.now.get(name) {
            Some(now) => Some(*now),
            None => Some(name).filter(|name| !(self.is_given(name) && self.before.glyph(name).is_some())),
        }
    }

    /// [`Names::now`] for a shared name.
    pub fn follow(&self, name: Arc<str>) -> Option<Arc<str>> {
        let now = self.now(&name)?;
        Some(if *now == *name { name } else { Arc::from(now) })
    }

    /// The name that `name` of now had before.
    pub fn was<'n>(&self, name: &'n str) -> &'n str
    where
        'a: 'n,
    {
        self.was.get(name).copied().unwrap_or(name)
    }

    /// Whether a glyph got `name`, which had another one before.
    pub fn is_given(&self, name: &str) -> bool {
        self.was.contains_key(name)
    }
}

/// What becomes of the letters of a text that are gone and whose names other ones took ([`Names::now`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taken {
    /// They stay as they are written: a typed one is what its character says, which nobody has now, and one that was entered by its
    /// name means the glyph that has it.
    Stay,
    Leave,
}

/// Gives the letters of `text` the names they have now. Whether any left it.
pub(crate) fn rename(text: &mut Text, names: &Names<'_>, taken: Taken) -> bool {
    let stay = taken == Taken::Stay;
    let new = |item: &Item| match item {
        Item::Glyph { name, typed } => match (names.now(name), typed) {
            (Some(now), _) if now == &**name => Some(item.clone()),
            (Some(now), typed) => Some(Item::Glyph { name: Arc::from(now), typed: *typed }),
            (None, _) if !stay => None,
            (None, Some(c)) => Some(Item::Missing(*c)),
            (None, None) => Some(item.clone()),
        },
        other => Some(other.clone()),
    };
    let current = text.current_glyph().and_then(|name| names.now(name).or(Some(name).filter(|_| stay))).map(str::to_string);
    let mut same = current.as_deref() == text.current_glyph();
    let mut left = text.current_glyph().is_some() && current.is_none();
    for item in text.items() {
        let now = new(item);
        same &= now.as_ref() == Some(item);
        left |= now.is_none();
    }
    if !same {
        rebuild(text, new, current.as_deref());
    }
    left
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
