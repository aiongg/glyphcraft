//! 23.2.3 Add Languages: which scripts, with their languages, stand in the sidebar of the Glyphs view.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use egui::{Align2, FontId, Rect, Sense, UiBuilder, pos2, vec2};
use glyphcraft_glyphquery::DEFAULT_VISIBLE_SCRIPTS;
use glyphcraft_kit::controls::{check, words_in};
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size};
use glyphcraft_widgets::asked::settings_changed;
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;

use super::{path, sidebar_languages};

/// The least height of a row.
const ROW: f32 = 26.0;
/// How far what lies under an entry stands in: under its name, after the box.
const INDENT: f32 = 24.0;
/// The room of the number at the end of a row.
const NUMBER: f32 = 60.0;

#[derive(Default)]
pub struct Languages {
    find: String,
    cursor: Cursor,
    asked: bool,
    offer: Rc<RefCell<Offer>>,
}

#[derive(Default)]
struct Offer {
    entries: Vec<Entry>,
    problem: Option<String>,
}

/// What can be ticked.
struct Entry {
    id: String,
    name: String,
    /// How many characters it needs.
    characters: usize,
    /// It stood in the sidebar when the dialog opened, and it is to stand there.
    was: bool,
    on: bool,
    /// The font has glyphs of it, so it stands in the sidebar in any case.
    used: bool,
    /// The languages that come with it, each with its name in the language itself.
    under: Vec<(String, String)>,
}

/// A row of the list: an entry, or one of the languages that come with it.
#[derive(Clone, Copy)]
enum Row {
    Entry(usize),
    Under(usize, usize),
}

impl Offer {
    fn read(session: &mut Session) -> Result<Offer, EngineError> {
        #[derive(Default)]
        struct Script {
            characters: BTreeSet<u32>,
            under: Vec<(String, String)>,
        }
        let mut scripts: BTreeMap<String, Script> = BTreeMap::new();
        for id in DEFAULT_VISIBLE_SCRIPTS {
            scripts.entry((*id).to_owned()).or_default();
        }
        for language in session.languages()?.iter() {
            let script = scripts.entry(language.script.clone()).or_default();
            script.characters.extend(&language.characters);
            script.under.push((language.name.clone(), language.own_name.clone()));
        }
        // What stands there now: the scripts that were chosen, and those of the glyphs.
        let mut shown: BTreeMap<String, bool> = BTreeMap::new();
        for entry in sidebar_languages(session)?.iter().filter(|entry| entry.get("kind").and_then(Value::as_str) == Some("script")) {
            let used = entry.get("count").and_then(Value::as_u64).unwrap_or(0) > 0;
            if let Some(id) = path(entry).strip_prefix("languages/") {
                scripts.entry(id.to_owned()).or_default();
                shown.insert(id.to_owned(), used);
            }
        }
        let data = session.glyph_data()?;
        let entry = |(id, script): (String, Script)| Entry {
            name: data.script_display_name(&id),
            characters: script.characters.len(),
            was: shown.contains_key(&id),
            on: shown.contains_key(&id),
            used: shown.get(&id).copied().unwrap_or(false),
            under: script.under,
            id,
        };
        let mut entries: Vec<Entry> = scripts.into_iter().map(entry).collect();
        entries.sort_by_key(|entry| entry.name.to_lowercase());
        Ok(Offer { entries, problem: None })
    }

    /// The rows for what is searched: the entries whose name has the words, then the others that have languages that do, with
    /// these under them.
    fn rows(&self, words: &str) -> Vec<Row> {
        let words = words.trim().to_lowercase();
        let has = |name: &str| name.to_lowercase().contains(&words);
        let (named, others): (Vec<_>, Vec<_>) = self.entries.iter().enumerate().partition(|(_, entry)| has(&entry.name));
        let mut rows: Vec<Row> = named.into_iter().map(|(at, _)| Row::Entry(at)).collect();
        for (at, entry) in others {
            let mut found = entry.under.iter().enumerate().filter(|(_, (name, own))| has(name) || has(own)).peekable();
            if found.peek().is_some() {
                rows.push(Row::Entry(at));
                rows.extend(found.map(|(language, _)| Row::Under(at, language)));
            }
        }
        rows
    }

    fn show(&mut self, ui: &mut Ui, row: Row, height: f32) {
        let look = Look::of(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let end = Rect::from_min_max(pos2(rect.right() - NUMBER, rect.top()), pos2(rect.right() - gap::S, rect.bottom()));
        let small = FontId::proportional(size::SMALL);
        match row {
            Row::Entry(at) => {
                let Some(entry) = self.entries.get_mut(at) else { return };
                let place = rect.with_max_x(end.left() - gap::S);
                let mut place =
                    ui.new_child(UiBuilder::new().max_rect(place).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt(&entry.id));
                let ticked = place.add_enabled_ui(!entry.used, |ui| check(ui, &entry.name, entry.on)).inner;
                if let Some(on) = ticked {
                    entry.on = on;
                }
                if entry.characters > 0 {
                    words_in(ui, end, &entry.characters.to_string(), small, look.quiet, Align2::RIGHT_CENTER);
                }
                if entry.used {
                    response.on_hover_text("The font has glyphs of it");
                }
            }
            Row::Under(at, language) => {
                let Some((name, own)) = self.entries.get(at).and_then(|entry| entry.under.get(language)) else { return };
                let both = if own.is_empty() || own == name { name.clone() } else { format!("{name} · {own}") };
                words_in(ui, rect.with_min_x(rect.left() + INDENT), &both, small, look.quiet, Align2::LEFT_CENTER);
            }
        }
    }

    /// The ids of the entries whose tick is to change to `on`.
    fn turned(&self, on: bool) -> Vec<&str> {
        self.entries.iter().filter(|entry| entry.on != entry.was && entry.on == on).map(|entry| entry.id.as_str()).collect()
    }
}

impl Part for Languages {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if !self.asked {
            self.asked = true;
            let offer = Rc::clone(&self.offer);
            cx.work(move |session, _, _| {
                let read = Offer::read(session).unwrap_or_else(|e| Offer { problem: Some(plain(&e)), ..Offer::default() });
                *offer.borrow_mut() = read;
                None
            });
            ui.ctx().request_repaint();
        }
        fields::finding(ui, "Find language", &mut self.find, "Find language", &self.cursor, ui.available_width());
        let look = Look::of(ui);
        let mut offer = self.offer.borrow_mut();
        if let Some(problem) = &offer.problem {
            form::warn(ui, problem);
            return;
        }
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words_in(ui, head.with_max_x(head.right() - gap::S), "Characters", FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = offer.rows(&self.find);
        let (list, height) = form::listing(ui, ROW, rows.len());
        list.show_rows(ui, height, rows.len(), |ui, shown| {
            for row in rows.get(shown).unwrap_or_default() {
                offer.show(ui, *row, height);
            }
        });
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let offer = self.offer.borrow();
        let (show, hide) = (offer.turned(true), offer.turned(false));
        if button == "Done" && !(show.is_empty() && hide.is_empty()) {
            let params = json!({ "show": show, "hide": hide });
            let gone: Vec<String> = hide.iter().map(|id| format!("languages/{id}")).collect();
            cx.work(move |session, _, stand| {
                if let Err(e) = session.execute("fontView.setVisibleScripts", &params) {
                    return Some(plain(&e));
                }
                settings_changed();
                // What no longer stands in the sidebar can't be taken off there.
                let under = |entry: &str, gone: &str| entry.strip_prefix(gone).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
                stand.overview.entries.retain(|entry| !gone.iter().any(|gone| under(entry, gone)));
                None
            });
        }
        true
    }
}
