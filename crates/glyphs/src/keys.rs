//! The keys of the Glyphs view: arrows and pages move through the glyphs, Return opens, typed letters jump.

use egui::{Event, Key, Modifiers};
use glyphcraft_kit::controls::{escape, keys_free};
use glyphcraft_kit::{Cx, Ui};

use crate::shown::List;
use crate::{Glyphs, menu};
use glyphcraft_widgets::acting::targets;

/// Typed letters that are further apart than this, in seconds, begin a new word.
const PAUSE: f64 = 1.0;
/// The most letters of a word that is typed to jump.
const WORD: usize = 100;

impl Glyphs {
    pub(crate) fn keys(&mut self, ui: &Ui, cx: &Cx<'_>, list: &List) {
        if escape(ui) {
            if cx.stand.picked.is_empty() && self.pale.is_empty() {
                cx.leave_full_screen(ui);
            } else {
                self.pale.clear();
                cx.desk(|_, stand| stand.picked.clear());
            }
        }
        if !keys_free(ui) || self.renaming.is_some() {
            return;
        }
        let (events, now) = ui.input(|input| (input.events.clone(), input.time));
        for event in events {
            match event {
                Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers, cx, list),
                Event::Text(text) => self.word(&text, now, cx, list),
                Event::Copy => menu::copy(cx, ui.ctx(), &targets(cx)),
                Event::Cut => menu::cut(cx, ui.ctx(), targets(cx)),
                Event::Paste(text) => menu::paste(glyphcraft_kit::clip::own(&text).to_owned(), cx),
                _ => {}
            }
        }
    }

    /// The place the keys start from: the glyph clicked or moved to last, else the first selected one.
    fn place(&self, cx: &Cx<'_>, list: &List) -> Option<usize> {
        let cursor = self.cursor.as_deref().filter(|name| self.is_picked(cx, name));
        let first = || cx.stand.picked.iter().chain(&self.pale).filter_map(|name| list.place(name)).min();
        cursor.and_then(|name| list.place(name)).or_else(first)
    }

    fn key(&mut self, key: Key, modifiers: Modifiers, cx: &Cx<'_>, list: &List) {
        if modifiers.command || modifiers.alt {
            return;
        }
        let table = self.show == crate::Show::Table;
        let columns = if table { 1 } else { self.flow.columns.max(1) };
        let page = columns.saturating_mul(self.page_rows.max(1));
        let last = list.len().saturating_sub(1);
        let now = self.place(cx, list);
        let to = match if table { key } else { glyphcraft_kit::way::key(key) } {
            Key::ArrowLeft => now.map(|at| at.saturating_sub(1)),
            Key::ArrowRight => now.map(|at| at.saturating_add(1)),
            Key::ArrowUp => now.map(|at| if table { at.saturating_sub(1) } else { self.flow.step(at, false) }),
            Key::ArrowDown => now.map(|at| if table { at.saturating_add(1) } else { self.flow.step(at, true) }),
            Key::PageUp => now.map(|at| at.saturating_sub(page)),
            Key::PageDown => now.map(|at| at.saturating_add(page)),
            Key::Home => Some(0),
            Key::End => Some(last),
            Key::Enter => {
                if let Some(name) = now.and_then(|at| list.names.get(at)) {
                    self.open(name, cx, list);
                }
                return;
            }
            _ => return,
        };
        // With nothing selected, any arrow takes the first glyph.
        let Some(name) = list.names.get(to.unwrap_or(0).min(last)) else { return };
        self.reveal = Some(name.clone());
        let anchor = self.anchor.as_deref().and_then(|anchor| list.place(anchor)).or(now);
        match anchor.zip(list.place(name)).filter(|_| modifiers.shift) {
            Some((from, to)) => {
                let names = list.between(from, to).cloned().collect();
                self.cursor = Some(name.clone());
                self.select(cx, names);
            }
            None => self.pick_one(name, cx),
        }
    }

    /// Jumps to the glyph the typed word names: by its name, its character or the beginning of its name.
    fn word(&mut self, text: &str, now: f64, cx: &Cx<'_>, list: &List) {
        if now - self.typed.1 > PAUSE || self.typed.0.len() > WORD {
            self.typed.0.clear();
        }
        self.typed.0.push_str(text);
        self.typed.1 = now;
        let word = self.typed.0.as_str();
        let mut chars = word.chars();
        let character = chars.next().filter(|_| chars.next().is_none()).map(u32::from);
        let by_character = || {
            let font = cx.font()?;
            list.names.iter().find(|name| font.glyph(name).is_some_and(|glyph| character.is_some_and(|c| glyph.unicodes.contains(&c))))
        };
        let lower = word.to_lowercase();
        let found = list
            .place(word)
            .and_then(|at| list.names.get(at))
            .or_else(by_character)
            .or_else(|| list.names.iter().find(|name| name.starts_with(word)))
            .or_else(|| list.names.iter().find(|name| name.to_lowercase().starts_with(&lower)));
        if let Some(name) = found {
            self.reveal = Some(name.clone());
            self.pick_one(name, cx);
        }
    }
}
