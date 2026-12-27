//! 23.2.3 Add Languages: which scripts, languages and character sets stand in the sidebar of the Glyphs view.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use egui::{Align2, FontId, Sense, vec2};
use glyphcraft_glyphquery::DEFAULT_VISIBLE_SCRIPTS;
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::engine::cmd::font_view::visible_scripts;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, json, size};
use glyphcraft_widgets::asked::settings_changed;
use glyphcraft_widgets::fields::{self, Cursor};
use glyphcraft_widgets::form;
use glyphcraft_widgets::language_list::{Key, LanguageList, Row, turn};

use super::{path, sidebar_languages};

#[derive(Default)]
pub struct Languages {
    find: String,
    cursor: Cursor,
    asked: bool,
    offer: Rc<RefCell<Offer>>,
}

#[derive(Default)]
struct Offer {
    list: LanguageList,
    /// What was chosen when the dialog opened, and what is now.
    was: BTreeSet<Key>,
    ticked: BTreeSet<Key>,
    problem: Option<String>,
}

/// The id of an entry as `fontView.setVisibleScripts` takes it.
fn id(key: &Key) -> String {
    match key {
        Key::Script(script) => script.clone(),
        Key::Set(script, id) | Key::Language(script, id) => format!("{script}/{id}"),
    }
}

/// The scripts to tick, each with how many characters its languages need. One the font has glyphs of stands in the sidebar in
/// any case.
fn scripts(session: &mut Session) -> Result<Vec<Row>, EngineError> {
    let mut scripts: BTreeMap<String, BTreeSet<u32>> = DEFAULT_VISIBLE_SCRIPTS.iter().map(|id| ((*id).to_owned(), BTreeSet::new())).collect();
    for language in session.languages()?.iter() {
        scripts.entry(language.script.clone()).or_default().extend(&language.characters);
    }
    let mut used = BTreeSet::new();
    for entry in sidebar_languages(session)?.iter().filter(|entry| entry.get("kind").and_then(Value::as_str) == Some("script")) {
        let Some(id) = path(entry).strip_prefix("languages/").map(str::to_owned) else { continue };
        scripts.entry(id.clone()).or_default();
        if entry.get("count").and_then(Value::as_u64).unwrap_or(0) > 0 {
            used.insert(id);
        }
    }
    let data = session.glyph_data()?;
    let mut named: Vec<(String, String, usize)> =
        scripts.into_iter().map(|(id, characters)| (data.script_display_name(&id), id, characters.len())).collect();
    named.sort_by_key(|(name, ..)| name.to_lowercase());
    let row = |(name, id, characters): (String, String, usize)| {
        let note = if characters > 0 { format!("{characters} characters") } else { String::new() };
        let fixed = used.contains(&id);
        let row = Row::new(Key::Script(id), name, note);
        if fixed { row.fixed("The font has glyphs of it") } else { row }
    };
    Ok(named.into_iter().map(row).collect())
}

impl Offer {
    fn read(session: &mut Session) -> Result<Offer, EngineError> {
        let sets = session.query("glyphData.glyphSets", &json!({}))?;
        let languages = session.query("settings.listLanguages", &json!({}))?;
        let mut list = LanguageList::of(&sets, &languages);
        list.before_languages("Scripts", scripts(session)?);
        let chosen: BTreeSet<String> = visible_scripts(session)?.into_iter().collect();
        let was: BTreeSet<Key> = list.keys().filter(|key| chosen.contains(&id(key))).cloned().collect();
        Ok(Offer { list, ticked: was.clone(), was, problem: None })
    }
}

/// The paths of the entries and of all under them.
fn paths(entries: &[Value], into: &mut BTreeSet<String>) {
    for entry in entries {
        into.insert(path(entry));
        if let Some(under) = entry.get("children").and_then(Value::as_array) {
            paths(under, into);
        }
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
        fields::finding(ui, "Search", &mut self.find, "Find language or character set", &self.cursor, ui.available_width());
        let mut offer = self.offer.borrow_mut();
        if let Some(problem) = &offer.problem {
            form::warn(ui, problem);
            return;
        }
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        let names = offer.list.names(&offer.ticked).join(", ");
        words_in(ui, line, &names, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::LEFT_CENTER);
        if let Some(key) = offer.list.show(ui, &self.find, &offer.ticked) {
            turn(&mut offer.ticked, key);
        }
    }

    fn room(&self) -> Room {
        Room::Size([460.0, 480.0])
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let offer = self.offer.borrow();
        if button == "Done" && offer.ticked != offer.was {
            let show: Vec<String> = offer.ticked.difference(&offer.was).map(id).collect();
            let hide: Vec<String> = offer.was.difference(&offer.ticked).map(id).collect();
            let params = json!({ "show": show, "hide": hide });
            cx.work(move |session, _, stand| {
                if let Err(e) = session.execute("fontView.setVisibleScripts", &params) {
                    return Some(plain(&e));
                }
                settings_changed();
                // What no longer stands in the sidebar can't be taken off there.
                match sidebar_languages(session) {
                    Ok(entries) => {
                        let mut there = BTreeSet::new();
                        paths(&entries, &mut there);
                        stand.overview.entries.retain(|entry| !entry.starts_with("languages/") || there.contains(entry));
                        None
                    }
                    Err(e) => Some(plain(&e)),
                }
            });
        }
        true
    }
}
