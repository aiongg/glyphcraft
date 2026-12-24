//! The page of Start that begins a font with more than the basic letters: ready-made sets, languages and the person's own
//! sets, any number of them together. Each letter is counted once, by the rules the engine makes the font with.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Key, Layout, Rect, Response, ScrollArea, Ui, pos2, vec2};
use glyphcraft_engine::language_list::{Entry, folded};
use glyphcraft_engine::ready_letters::{self, Letter, once};
use glyphcraft_model::glyphdata::GlyphData;
use serde_json::{Value, json};

use super::{LIST, StartWords};
use crate::places::glyphs::data::{OwnSet, on_computer};
use crate::places::kit::{self, Icon, icon, press_on, say};
use crate::places::shared::language_list::{Finder, Listing, Row, key_of};
use crate::places::shared::languages::First;
use crate::places::shared::ready_sets::{self, Pick, Ready, ReadySet, ReadyWords, SET_ROW, SetRow};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The height of a row, as [`kit::row`] has it.
const ROW: f32 = 32.0;

/// What a font can begin with, and what was picked of it.
pub struct Picking {
    text: String,
    /// The field has the keyboard.
    begun: bool,
    /// The sets behind "More sets" show.
    sets_open: bool,
    languages: Finder,
    data: Arc<GlyphData>,
    sets: Rc<Vec<ReadySet>>,
    /// The person's own sets on this computer.
    own: Vec<OwnSet>,
    listing: Arc<Listing>,
    picks: Vec<Pick>,
    /// The letters of what was shown or picked, looked up once.
    letters: HashMap<Pick, Rc<Vec<Letter>>>,
    /// How many letters the picks have together; `None` after they changed.
    count: Option<usize>,
}

/// The letters of an own set. A name the glyph data cannot read is left out.
fn letters_of(data: &GlyphData, own: &OwnSet) -> Vec<Letter> {
    let read = |text: &str| ready_letters::of_text(data, text).ok();
    read(&own.names.join(" ")).unwrap_or_else(|| own.names.iter().filter_map(|name| read(name)).flatten().collect())
}

/// A set or a language in its list: a check when it is picked, its name, the line about a ready-made set, and how many
/// letters it has.
fn pick_row(ui: &mut Ui, name: &str, about: Option<&str>, count: usize, on: bool) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(if about.is_some() { SET_ROW } else { ROW }))).1;
    let mut response = press_on(ui, rect, ui.scope_id().with("pick"), name, true, on);
    if let Some(about) = about {
        response = response.on_hover_text(about);
    }
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
    }
    let check = Rect::from_center_size(pos2(rect.left() + gap::S + size::icon() / 2.0, rect.center().y), vec2(size::icon(), size::icon()));
    if on {
        icon::paint(ui.painter(), check, Icon::Check, size::icon(), look.hold);
    }
    let (from, count, colour) = (check.right() + gap::S, count.to_string(), if on { look.hold } else { look.text });
    if let Some(about) = about {
        ready_sets::write(ui, rect, from, (name, count.as_str()), about, colour);
    } else {
        let end = say(ui, pos2(rect.right() - gap::S, rect.center().y), Align2::RIGHT_CENTER, &count, font(size::SMALL), look.quiet);
        kit::lay_line(ui, pos2(from, rect.center().y), name, font(size::TEXT), colour, end.left() - gap::S - from);
    }
    response
}

impl Picking {
    pub fn new(cx: &mut PlaceCx<'_>) -> Result<Picking, String> {
        cx.languages.renew();
        // A new font has no letters yet, so the languages of every script stand in the list.
        let first = First { used: cx.languages.first().used.clone(), chosen: Vec::new() };
        let session = &cx.old_window().session;
        let data = session.glyph_data_without_document().map_err(|e| e.to_string())?;
        let all = session.languages().map_err(|e| e.to_string())?;
        Ok(Picking {
            text: String::new(),
            begun: false,
            sets_open: false,
            languages: Finder::default(),
            sets: Ready::default().sets(&data),
            data,
            own: on_computer(session),
            listing: Arc::new(Listing::of(all, |_| false, &first)),
            picks: Vec::new(),
            letters: HashMap::new(),
            count: None,
        })
    }

    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }

    /// The keys of the languages picked.
    pub fn picked_languages(&self) -> Vec<String> {
        let key = |pick: &Pick| match pick {
            Pick::Language(key) => Some(key.clone()),
            _ => None,
        };
        self.picks.iter().filter_map(key).collect()
    }

    /// Picks something, or takes it out again.
    pub fn toggle(&mut self, pick: Pick) {
        match self.picks.iter().position(|p| *p == pick) {
            Some(at) => drop(self.picks.remove(at)),
            None => self.picks.push(pick),
        }
        self.count = None;
    }

    fn language(&self, key: &str) -> Option<&Entry> {
        self.listing.place(key).and_then(|at| self.listing.all.get(at))
    }

    pub fn name<'a>(&'a self, pick: &'a Pick) -> &'a str {
        let name = match pick {
            Pick::Set(id) => self.sets.iter().find(|s| s.id == *id).map(|s| s.name.as_str()),
            Pick::Language(key) => self.language(key).map(|l| l.name.as_str()),
            Pick::Own(path) => path.last().map(String::as_str),
        };
        name.unwrap_or_default()
    }

    fn letters(&mut self, pick: &Pick) -> Rc<Vec<Letter>> {
        if let Some(known) = self.letters.get(pick) {
            return Rc::clone(known);
        }
        let letters = match pick {
            Pick::Set(id) => self.sets.iter().find(|s| s.id == *id).map(|s| s.letters.clone()),
            Pick::Language(key) => self.language(key).map(|l| ready_letters::of_language(&self.data, l)),
            Pick::Own(path) => self.own.iter().find(|o| o.path == *path).map(|own| letters_of(&self.data, own)),
        };
        let mut letters = once(letters.unwrap_or_default());
        // Signs such as `.notdef` are no letters.
        letters.retain(|l| !l.name.starts_with('.'));
        let letters = Rc::new(letters);
        self.letters.insert(pick.clone(), Rc::clone(&letters));
        letters
    }

    /// How many letters `pick` has.
    pub fn count_of(&mut self, pick: &Pick) -> usize {
        self.letters(pick).len()
    }

    /// How many letters all picks have together, each counted once.
    pub fn count(&mut self) -> usize {
        if let Some(count) = self.count {
            return count;
        }
        let picks = self.picks.clone();
        let mut all = Vec::new();
        for pick in &picks {
            all.extend(self.letters(pick).iter().cloned());
        }
        let count = once(all).len();
        self.count = Some(count);
        count
    }

    /// The parameters of New from Glyph Sets for what was picked.
    pub fn params(&mut self) -> Value {
        let mut scripts: Vec<(String, Vec<String>)> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for pick in self.picks.clone() {
            match &pick {
                Pick::Set(id) => {
                    let Some(script) = self.sets.iter().find(|s| s.id == *id).map(|s| s.script.clone()) else { continue };
                    match scripts.iter_mut().find(|(of, _)| *of == script) {
                        Some((_, ids)) => ids.push(id.clone()),
                        None => scripts.push((script, vec![id.clone()])),
                    }
                }
                Pick::Own(_) => names.extend(self.letters(&pick).iter().map(|l| l.name.clone())),
                Pick::Language(_) => {}
            }
        }
        let scripts: Vec<Value> = scripts.into_iter().map(|(script, ids)| json!({ "script": script, "glyphSets": ids })).collect();
        // Only what was picked: the command reads an empty call as the picks of the last one.
        let parts = [("scripts", json!(scripts)), ("languages", json!(self.picked_languages())), ("text", json!(names.join(" ")))];
        let some = parts.into_iter().filter(|(_, value)| value.as_array().is_none_or(|l| !l.is_empty()) && value.as_str() != Some(""));
        Value::Object(some.map(|(key, value)| (key.to_string(), value)).collect())
    }

    /// Draws the field and the two lists. Returns whether Enter asks for the font: without a search, once there are picks.
    pub fn page(&mut self, ui: &mut Ui, id: Id, words: &StartWords) -> bool {
        let whole = ui.max_rect();
        let width = (whole.width() - 2.0 * gap::XL).clamp(0.0, LIST);
        let page =
            Rect::from_min_max(pos2(whole.center().x - width / 2.0, whole.top() + gap::L), pos2(whole.center().x + width / 2.0, whole.bottom()));
        // The field takes Enter for itself, so it is read before.
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let field = Rect::from_min_size(page.min, vec2(page.width(), 30.0));
        let typed = kit::find(ui, field, id, words.find.as_str(), &mut self.text, !self.begun);
        self.begun |= typed.has_focus;

        let find = self.text.trim().to_string();
        let query = folded(&find);
        let own: Vec<Pick> = self.own.iter().filter(|o| folded(&o.name).contains(&query)).map(|o| Pick::Own(o.path.clone())).collect();
        let sets = Rc::clone(&self.sets);
        let usual = |_: usize, set: &ReadySet| set.default || self.picks.iter().any(|p| matches!(p, Pick::Set(id) if *id == set.id));
        let set_rows = ready_sets::rows(&sets, &find, self.sets_open, self.listing.scripts(), usual);
        let languages = self.languages.rows(&self.listing, &find, None, None);

        let lists = page.with_min_y(field.bottom() + gap::M);
        let middle = lists.center().x;
        let mut pressed = None;
        let titles = Env::of(ui).words::<ReadyWords>();
        kit::part(ui, lists.with_max_x(middle - gap::M), "sets", Layout::top_down(Align::Min), |ui| {
            ready_sets::title(ui, titles.sets.as_str());
            kit::bare_scroll(ui);
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for pick in &own {
                    self.row(ui, pick, None, &mut pressed);
                }
                for row in &set_rows {
                    match row {
                        SetRow::Set(at) => {
                            if let Some(set) = sets.get(*at) {
                                self.row(ui, &Pick::Set(set.id.clone()), Some(&set.about(&titles)), &mut pressed);
                            }
                        }
                        SetRow::More(count) => inset(ui, gap::S, |ui| ready_sets::more(ui, &mut self.sets_open, *count)),
                        SetRow::Script(at) => ready_sets::title(ui, sets.get(*at).map_or("", |s| s.script_name.as_str())),
                    }
                }
            });
        });
        kit::part(ui, lists.with_min_x(middle + gap::M), "languages", Layout::top_down(Align::Min), |ui| {
            ready_sets::title(ui, titles.languages.as_str());
            kit::bare_scroll(ui);
            ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, size::row(ROW), languages.len(), |ui, range| {
                for at in range {
                    match languages.get(at) {
                        Some(Row::Language(at)) => {
                            if let Some(pick) = self.listing.all.get(*at).map(|l| Pick::Language(key_of(l))) {
                                self.row(ui, &pick, None, &mut pressed);
                            }
                        }
                        Some(Row::More(count)) => inset(ui, gap::S, |ui| self.languages.more(ui, *count)),
                        Some(Row::LeftOut(_)) | None => {}
                    }
                }
            });
        });
        if own.is_empty() && set_rows.is_empty() && languages.is_empty() {
            say(ui, lists.center_top() + vec2(0.0, 96.0), Align2::CENTER_CENTER, words.nothing.as_str(), font(size::TEXT), Look::of(ui).quiet);
        }

        // Enter takes the first row a search finds, and without a search it makes the font.
        let entered = enter && typed.has_focus;
        if entered && !find.is_empty() {
            let set = set_rows.iter().find_map(|row| match row {
                SetRow::Set(at) => sets.get(*at).map(|s| Pick::Set(s.id.clone())),
                _ => None,
            });
            let language = languages.iter().find_map(|row| match row {
                Row::Language(at) => self.listing.all.get(*at).map(|l| Pick::Language(key_of(l))),
                _ => None,
            });
            if let Some(found) = own.first().cloned().or(set).or(language) {
                self.text.clear();
                pressed = Some(found).filter(|p| !self.picks.contains(p));
            }
            // Enter takes the keyboard out of the field; the next name is typed there too.
            self.begun = false;
        }
        if let Some(pick) = pressed {
            self.toggle(pick);
            ui.ctx().request_repaint();
        }
        entered && find.is_empty() && !self.picks.is_empty()
    }

    fn row(&mut self, ui: &mut Ui, pick: &Pick, about: Option<&str>, pressed: &mut Option<Pick>) {
        let count = self.count_of(pick);
        let on = self.picks.contains(pick);
        let response = ui.push_id(pick, |ui| inset(ui, gap::S, |ui| pick_row(ui, self.name(pick), about, count, on))).inner;
        if response.clicked() {
            *pressed = Some(pick.clone());
        }
    }
}
