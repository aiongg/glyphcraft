//! The font as places read it: what is worked out once per change and shared by every place in the window.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_engine::spacing_state::SessionSpacingExt as _;
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::KernIndex;
use glyphcraft_textlayout::text::{Charmap, Item, parse_prefix};

use super::order::{Kind, Order};
use super::weights::{self, Weight};
use crate::places::tokens::{font, size};

/// Most letters a text of a place has.
pub const MAX_TEXT: usize = 2_000;

/// What the font has, for choosing which places it shows and which letters stand beside which.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// More than one weight can be shown.
    pub weights: bool,
    /// It has kerning, or letters that could be kerned.
    pub letters: bool,
    /// It has marks to attach.
    pub marks: bool,
    pub glyphs: usize,
}

/// The font at one revision.
pub struct Doc {
    pub id: u64,
    pub revision: u64,
    pub font: Arc<Font>,
    pub title: String,
    pub modified: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub weights: Rc<Vec<Weight>>,
    /// The place in `weights` of the one the font starts from.
    pub start: usize,
    pub order: Rc<Order>,
    pub kerning: Option<Arc<KernIndex>>,
    pub facts: Facts,
    map: Rc<Charmap>,
    /// The window that shows it, whose own font says which characters a name can be written with.
    pub window: OnceCell<egui::Context>,
}

impl Doc {
    /// The active document, keeping from `old` what the change left alone. `None` without a document.
    pub fn read(session: &mut Session, old: Option<&Rc<Doc>>) -> Option<Rc<Doc>> {
        let doc = session.active()?;
        let (id, revision, font) = (doc.id, doc.revision, Arc::clone(&doc.font));
        let (title, modified) = (doc.title.clone(), doc.modified());
        let (can_undo, can_redo) = (!doc.history.undo.is_empty(), !doc.history.redo.is_empty());
        let old = old.filter(|o| o.id == id);
        if let Some(o) = old
            && o.revision == revision
            && Arc::ptr_eq(&o.font, &font)
            && (o.modified, o.can_undo, o.can_redo) == (modified, can_undo, can_redo)
            && o.title == title
        {
            return Some(Rc::clone(o));
        }
        let kept = old.filter(|o| {
            let (a, b) = (o.font.glyphs.as_arcs(), font.glyphs.as_arcs());
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b) || Order::same(a, b))
        });
        let (order, map) = match kept {
            Some(o) => (Rc::clone(&o.order), Rc::clone(&o.map)),
            None => {
                let props = session.effective_props().ok()?;
                (Rc::new(Order::of(&font, &props)), Rc::new(Charmap::new(&font)))
            }
        };
        let same_weights = old.filter(|o| {
            Arc::ptr_eq(&o.font.masters, &font.masters) && Arc::ptr_eq(&o.font.axes, &font.axes) && Arc::ptr_eq(&o.font.instances, &font.instances)
        });
        let (weights, start) = match same_weights {
            Some(o) => (Rc::clone(&o.weights), o.start),
            None => {
                let space = (!font.axes.is_empty()).then(|| session.designspace().ok()).flatten();
                let (list, start) = weights::of(&font, space.as_deref());
                (Rc::new(list), start)
            }
        };
        let kerning = session.kern_index().ok();
        let has = |kinds: &[Kind]| order.sections.iter().any(|(k, _)| kinds.contains(k));
        let facts = Facts {
            weights: weights.len() > 1,
            letters: has(&[Kind::Upper, Kind::Lower, Kind::Letter]),
            marks: has(&[Kind::Mark]),
            glyphs: font.glyphs.len(),
        };
        Some(Rc::new(Doc {
            id,
            revision,
            font,
            title,
            modified,
            can_undo,
            can_redo,
            weights,
            start,
            order,
            kerning,
            facts,
            map,
            window: OnceCell::new(),
        }))
    }

    /// What stands for a font where none is open: no letters, no weights.
    pub fn none() -> Doc {
        let mut font = Font::new("");
        font.glyphs = Default::default();
        Doc {
            id: 0,
            revision: 0,
            map: Rc::new(Charmap::new(&font)),
            font: Arc::new(font),
            title: String::new(),
            modified: false,
            can_undo: false,
            can_redo: false,
            weights: Rc::default(),
            start: 0,
            order: Rc::default(),
            kerning: None,
            facts: Facts::default(),
            window: OnceCell::new(),
        }
    }

    /// The letters of `text`: characters, and `/name` for a glyph without one. What the font lacks is left out.
    pub fn letters(&self, text: &str) -> Vec<Arc<str>> {
        let Ok((items, _)) = parse_prefix(&self.map, text, MAX_TEXT) else { return Vec::new() };
        items
            .iter()
            .filter_map(|item| match item {
                Item::Glyph { name, .. } => Some(Arc::from(&**name)),
                _ => None,
            })
            .filter(|n: &Arc<str>| self.font.glyph(n).is_some())
            .collect()
    }

    /// The items of `text`, at most `limit`: characters, `/name` for a glyph without one, and line breaks. A character the
    /// font lacks stays in as [`Item::Missing`].
    pub fn items(&self, text: &str, limit: usize) -> Vec<Item> {
        parse_prefix(&self.map, text, limit).map(|(items, _)| items).unwrap_or_default()
    }

    /// The letter for one character.
    pub fn letter(&self, c: char) -> Option<&Arc<str>> {
        self.map.glyph(c)
    }

    /// The character of `name`, or the name itself where the window's font has no such character: how a letter is called
    /// in words.
    pub fn show(&self, name: &str) -> String {
        let code = self.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
        code.filter(|c| !c.is_control() && !c.is_whitespace() && self.writes(*c)).map_or_else(|| name.to_string(), |c| c.to_string())
    }

    /// Whether the window's font has `c`. Its Latin letters need no look.
    pub fn writes(&self, c: char) -> bool {
        u32::from(c) < 0x250 || self.window.get().is_none_or(|ctx| ctx.fonts_mut(|f| f.has_glyph(&font(size::TEXT), c)))
    }
}
