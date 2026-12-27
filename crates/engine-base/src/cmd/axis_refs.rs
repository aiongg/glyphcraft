//! Part of `cmd::axis_refs`: what more than one area uses of it.

use std::sync::Arc;

use glyphcraft_model::plist::{Dict, Str, Value as Plist};
use glyphcraft_model::{Font, Layer, Shape, fc_keys};

/// What happens to the axis whose tag is `tag`.
#[derive(Clone, Copy)]
pub enum TagEdit<'a> {
    Rename { tag: &'a str, to: &'a str },
    Remove { tag: &'a str },
}

impl<'a> TagEdit<'a> {
    pub fn tag(&self) -> &'a str {
        match self {
            TagEdit::Rename { tag, .. } | TagEdit::Remove { tag } => tag,
        }
    }
}

/// Renames the entry `from` to `to`, in place of an entry `to` left over from another axis.
pub fn rename_key(d: &mut Dict, from: &str, to: &str) {
    if from == to || d.get(from).is_none() {
        return;
    }
    drop_key(d, to);
    for (k, _) in &mut d.entries {
        if k.as_str() == from {
            *k = Str::new(to);
        }
    }
}

/// Removes every entry `key`; whether there was one.
pub fn drop_key(d: &mut Dict, key: &str) -> bool {
    let mut found = false;
    while let Some(i) = d.entries.iter().position(|(k, _)| k.as_str() == key) {
        d.remove_at(i);
        found = true;
    }
    found
}

/// Drops the ignored audit results of the glyphs that leave the font. A glyph made later under such a name is another one.
pub fn drop_ignored_of_glyphs(font: &mut Font, gone: impl Fn(&str) -> bool) {
    edit_ignored(font, |entry| !entry.get("glyph").and_then(Plist::as_str).is_some_and(&gone));
}

/// Runs `keep` on every entry of the document's list of ignored audit results, which it may
/// change; an entry it answers `false` for is removed.
pub fn edit_ignored(font: &mut Font, mut keep: impl FnMut(&mut Dict) -> bool) {
    let Some(before) = font.info.user_data.get(fc_keys::AUDIT).and_then(Plist::as_dict) else { return };
    let mut root = before.clone();
    let Some(Plist::Array(list)) = root.get_mut("ignored") else { return };
    list.items.retain_mut(|item| if let Plist::Dict(entry) = item { keep(entry) } else { true });
    let empty = list.items.is_empty();
    if root == *before {
        return;
    }
    if empty {
        drop_key(&mut root, "ignored");
    }
    let data = &mut Arc::make_mut(&mut font.info).user_data.0;
    if root.is_empty() {
        drop_key(data, fc_keys::AUDIT);
    } else {
        data.insert(fc_keys::AUDIT, Plist::Dict(root));
    }
}

pub fn shape_names(shape: &Shape, tag: &str) -> bool {
    match shape {
        Shape::Path(p) => p.nodes.iter().any(|n| n.info.hoi.get(tag).is_some()),
        Shape::Component(c) => {
            c.info.user_data.get(fc_keys::COMPONENT_LOCATION).and_then(Plist::as_dict).is_some_and(|location| location.get(tag).is_some())
        }
        Shape::Image(_) | Shape::Raw(_) => false,
    }
}

fn edit_shape(shape: &mut Shape, edit: TagEdit) {
    let tag = edit.tag();
    match shape {
        Shape::Path(p) => {
            for n in p.nodes.iter_mut().filter(|n| n.info.hoi.get(tag).is_some()) {
                let mut hoi = n.info.hoi.clone();
                match edit {
                    TagEdit::Rename { to, .. } => {
                        // A curve left over from another axis of that tag would make two.
                        hoi.0.retain(|e| e.axis != to);
                        for e in hoi.0.iter_mut().filter(|e| e.axis == tag) {
                            e.axis = to.to_string();
                        }
                    }
                    TagEdit::Remove { .. } => hoi.0.retain(|e| e.axis != tag),
                }
                n.info.hoi = hoi;
                n.info.tidy();
            }
        }
        Shape::Component(c) => {
            let data = &mut c.info.user_data.0;
            let Some(Plist::Dict(location)) = data.get_mut(fc_keys::COMPONENT_LOCATION) else { return };
            match edit {
                TagEdit::Rename { to, .. } => rename_key(location, tag, to),
                TagEdit::Remove { .. } => {
                    if drop_key(location, tag) && location.is_empty() {
                        drop_key(data, fc_keys::COMPONENT_LOCATION);
                    }
                }
            }
        }
        Shape::Image(_) | Shape::Raw(_) => {}
    }
}

/// The curves and component locations of `layer` and its background.
pub fn edit_layer(layer: &mut Layer, edit: TagEdit) {
    let tag = edit.tag();
    for shape in layer.shapes.iter_mut().filter(|s| shape_names(s, tag)) {
        edit_shape(shape, edit);
    }
    if layer.info.background.as_ref().is_some_and(|b| b.shapes.iter().any(|s| shape_names(s, tag)))
        && let Some(b) = &mut layer.info.background
    {
        for shape in b.shapes.iter_mut().filter(|s| shape_names(s, tag)) {
            edit_shape(shape, edit);
        }
    }
}
