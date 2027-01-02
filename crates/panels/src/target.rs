//! What the commands of a panel act on: what is selected in the open letter, that letter when nothing is selected, or the
//! glyphs selected in the Glyphs view. Nothing while a locked picture is selected.

use std::borrow::Cow;
use std::collections::BTreeSet;

use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::{Cx, Value, json};

pub enum Target<'a> {
    Letter {
        glyph: &'a str,
        master: &'a str,
        /// The glyph's drawing in that master.
        layer: &'a Layer,
        /// Whether something in it is selected.
        chosen: bool,
    },
    Glyphs {
        glyphs: Cow<'a, BTreeSet<String>>,
        master: &'a str,
    },
}

impl<'a> Target<'a> {
    pub fn of(cx: &Cx<'a>) -> Option<Target<'a>> {
        let font = cx.font()?;
        let master = cx.master()?;
        let Some(tab) = cx.tab() else {
            // An Undo can take away glyphs that are still selected.
            let picked: &BTreeSet<String> = &cx.stand.picked;
            let there = |name: &&String| font.glyph(name).is_some();
            let glyphs = match picked.iter().all(|name| there(&name)) {
                true => Cow::Borrowed(picked),
                false => Cow::Owned(picked.iter().filter(there).cloned().collect()),
            };
            return (!glyphs.is_empty()).then_some(Target::Glyphs { glyphs, master });
        };
        let glyph = font.glyph(tab.open_letter()?)?;
        // In a letter the drawing that is open counts, which need not be the master's.
        let master = cx.layer()?;
        let layer = glyph.layers.iter().find(|layer| layer.id == master)?;
        let selection = &tab.selection;
        let chosen = !(selection.points.is_empty()
            && selection.shapes.is_empty()
            && selection.anchors.is_empty()
            && selection.guides.is_empty()
            && selection.annotations.is_empty());
        let locked = cx.stand.picture && !cx.in_mask() && layer.image_on(cx.side()).is_some_and(|image| image.locked);
        // Hints alone and a locked picture are nothing these commands move, and without a list they would take the whole letter.
        if !chosen && (locked || !selection.hints.is_empty()) {
            return None;
        }
        Some(Target::Letter { glyph: &glyph.name, master, layer, chosen })
    }

    /// The parameters that name it, for the commands that move and reshape.
    pub fn params(&self, cx: &Cx<'_>) -> Value {
        match self {
            Target::Glyphs { glyphs, master } => json!({"glyphs": glyphs, "layer": master}),
            Target::Letter { glyph, master, chosen, .. } => {
                let mut params = json!({"glyph": glyph, "layer": master, "side": side(cx)});
                if *chosen && let Some((tab, map)) = cx.tab().zip(params.as_object_mut()) {
                    let selection = &tab.selection;
                    let mut put = |key: &str, empty: bool, list: Value| {
                        if !empty {
                            map.insert(key.to_owned(), list);
                        }
                    };
                    put("points", selection.points.is_empty(), json!(selection.points));
                    put("shapes", selection.shapes.is_empty(), json!(selection.shapes));
                    put("anchors", selection.anchors.is_empty(), json!(selection.anchors));
                    put("guides", selection.guides.is_empty(), json!(selection.guides));
                    put("annotations", selection.annotations.is_empty(), json!(selection.annotations));
                }
                params
            }
        }
    }
}

/// Which drawing of the layer is being worked on.
pub fn side(cx: &Cx<'_>) -> &'static str {
    cx.side().as_str()
}

/// `params` with the members of `more`.
pub fn with(mut params: Value, more: Value) -> Value {
    if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
        params.extend(more);
    }
    params
}
