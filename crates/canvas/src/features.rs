//! The features of the font the lines are set with, and their menu at the foot of the tab. The lines are shaped with a compile
//! of the feature code that is made beside the window: again when the code or the names of the glyphs have changed.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::Arc;

use egui::Ui;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::prelude::SessionFeaturesExt as _;
use glyphcraft_kit::engine::preview_shapers::{PreviewPlace, code_differs_by_master, full_shaper};
use glyphcraft_kit::engine::{DocState, Session, feature_name, language_name, script_name};
use glyphcraft_kit::menu::{menu_check, menu_line, menu_row, menu_words};
use glyphcraft_kit::state::Features;
use glyphcraft_kit::{Cx, Look, icons, json, plain, size};
use glyphcraft_textlayout::PreviewShaper;
use glyphcraft_textlayout::shape::{LIVE, is_by_script};
use glyphcraft_textlayout::shaping::Tag;
use glyphcraft_widgets::{Beside, ChangedGlyphs, changed_sign};

/// The most rows of features and of languages in the menu.
const MOST: usize = 128;
const WIDTH: f32 = 150.0;
/// The features that put accents on letters.
const MARKS: [&str; 4] = ["mark", "mkmk", "abvm", "blwm"];
/// The most masters that are compiled for the places of their accents and the distances in the code.
const MOST_MASTERS: usize = 6;

/// What a compile of the feature code gave.
#[derive(Clone, Default)]
pub(crate) struct Compiled {
    /// The state of the font it read ([`Shaped::state`]).
    of: u64,
    /// `None` when the font has no features; that of the compile before while the code has an error.
    shaper: Option<Arc<PreviewShaper>>,
    /// Those of the other masters, where the code itself says where accents stand or how far apart letters are, and says so for
    /// each master.
    others: HashMap<String, Arc<PreviewShaper>>,
    /// The glyphs that are accents.
    pub marks: HashSet<String>,
    /// The font as it was compiled, where its code says where accents stand.
    placed: Option<Arc<Font>>,
    /// The features that replace, space or move letters: tag and name.
    features: Vec<(String, String)>,
    /// Script and language, by their tags.
    languages: Vec<(String, String)>,
    /// What is wrong with the code.
    wrong: Option<String>,
}

impl Compiled {
    /// What the lines in `master` are shaped with.
    pub fn shaper_for(&self, master: &str) -> Option<&PreviewShaper> {
        self.others.get(master).or(self.shaper.as_ref()).map(Arc::as_ref)
    }

    /// The font whose features say where the accents of `master` stand, those its code places among them.
    pub fn placed_in(&self, master: &str) -> Option<&Font> {
        let first = self.placed.as_deref()?;
        (self.others.contains_key(master) || first.masters.first().is_some_and(|own| own.id == master)).then_some(first)
    }
}

#[derive(Default)]
pub(crate) struct Shaped {
    work: Beside<Compiled>,
    /// The font and revision last looked at, and the state they are.
    seen: Option<((u64, u64), u64)>,
    /// The last compile, of the font with this id.
    last: Option<(u64, Rc<Compiled>)>,
    changed: ChangedGlyphs,
}

impl Shaped {
    /// The compile the lines of the tab are shaped with; `None` while no feature is on.
    pub fn of_tab(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<Rc<Compiled>> {
        self.follow(ui, cx);
        cx.tab().filter(|tab| tab.features.any()).and_then(|_| self.now(cx))
    }

    fn now(&self, cx: &Cx<'_>) -> Option<Rc<Compiled>> {
        let font = cx.doc()?.id;
        self.last.as_ref().filter(|(id, _)| *id == font).map(|(_, compiled)| Rc::clone(compiled))
    }

    /// Takes a finished compile, and has the font compiled when what a compile reads has changed.
    fn follow(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let state = self.state(doc);
        let before = self.now(cx);
        if before.as_ref().is_some_and(|compiled| compiled.of == state) {
            return;
        }
        let earlier = before.as_deref().cloned().unwrap_or_default();
        self.work.get(ui, cx, &state.to_string(), move |session| Ok(compiled(session, state, earlier)));
        if let Some(done) = self.work.last(cx) {
            match done.as_ref() {
                Ok(compiled) if before.as_ref().is_none_or(|before| before.of != compiled.of) => {
                    self.last = Some((doc.id, Rc::new(compiled.clone())));
                    ui.ctx().request_repaint();
                }
                Ok(_) => {}
                Err(e) => log::warn!("the features could not be read: {e}"),
            }
        }
    }

    /// A number for what a compile reads: the code, and the names, characters and anchors of the glyphs. Drawing doesn't
    /// change it, nor does moving an anchor.
    fn state(&mut self, doc: &DocState) -> u64 {
        let now = (doc.id, doc.revision);
        if let Some((_, state)) = self.seen.filter(|(seen, _)| *seen == now) {
            return state;
        }
        let mut hasher = DefaultHasher::new();
        for glyph in doc.font.glyphs.iter() {
            (&*glyph.name, &glyph.unicodes, glyph.export).hash(&mut hasher);
            for anchor in glyph.layers.first().into_iter().flat_map(|layer| &layer.anchors) {
                anchor.name.hash(&mut hasher);
            }
        }
        let features = &doc.font.features;
        for entry in features.prefixes.iter().chain(&features.classes).chain(&features.features) {
            format!("{entry:?}").hash(&mut hasher);
        }
        let state = hasher.finish();
        self.seen = Some((now, state));
        state
    }

    /// *Features* at the foot: what is on, a triangle when glyphs changed since the last update, and a red sign for an error.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(on) = cx.tab().map(|tab| &tab.features) else { return };
        let compiled = self.now(cx);
        let known = compiled.as_ref().map(|compiled| compiled.features.as_slice()).unwrap_or_default();
        let mut words: Vec<&str> = known.iter().map(|(tag, _)| tag.as_str()).filter(|tag| on.on.iter().any(|on| on == tag)).collect();
        words.extend(on.language.as_ref().map(|(_, language)| language_name(language).unwrap_or(language)));
        let words = if words.is_empty() { "Features".to_owned() } else { words.join(", ") };
        menu_words(ui, "Features", &words, WIDTH, |ui| rows(ui, cx, on, compiled.as_deref()));
        if let Some(words) = self.changed.words(ui, cx) {
            changed_sign(ui, &words);
        }
        if let Some(words) = compiled.as_ref().and_then(|compiled| compiled.wrong.as_deref()) {
            let (place, sign) = ui.allocate_exact_size(egui::vec2(size::ICON, size::CONTROL), egui::Sense::hover());
            icons::paint(ui.painter(), place.center(), "warning", size::ICON, Look::of(ui).bad);
            sign.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, words));
            sign.on_hover_text(words);
        }
    }
}

fn rows(ui: &mut Ui, cx: &Cx<'_>, on: &Features, compiled: Option<&Compiled>) {
    let Some(compiled) = compiled else {
        menu_row(ui, "Reading the features\u{2026}", false);
        return;
    };
    if menu_row(ui, "All Off", on.any()) {
        cx.change_tab(|tab| tab.features = Features::none());
    }
    menu_line(ui);
    if compiled.features.is_empty() {
        menu_row(ui, if compiled.wrong.is_some() { "The code has errors" } else { "The font has no features" }, false);
    }
    for (tag, name) in &compiled.features {
        let words = if name.is_empty() { tag.clone() } else { format!("{tag}  {name}") };
        if menu_check(ui, &words, Some(on.on.contains(tag))) {
            let tag = tag.clone();
            cx.change_tab(move |tab| tab.features.turn(&tag));
        }
    }
    if !compiled.languages.is_empty() {
        menu_line(ui);
    }
    for pair in &compiled.languages {
        let (script, language) = (named(script_name(&pair.0), &pair.0), named(language_name(&pair.1), &pair.1));
        // The script only where one language stands in several.
        let several = compiled.languages.iter().filter(|other| other.1 == pair.1).count() > 1;
        let words = if several { format!("{language} ({script})") } else { language };
        let chosen = on.language.as_ref() == Some(pair);
        if menu_check(ui, &words, Some(chosen)) {
            let next = (!chosen).then(|| pair.clone());
            cx.change_tab(move |tab| tab.features.language = next);
        }
    }
}

fn named(name: Option<&str>, tag: &str) -> String {
    name.unwrap_or(tag).to_owned()
}

fn text(tag: Tag) -> String {
    tag.to_string().trim_end().to_owned()
}

fn accents(session: &Session) -> HashSet<String> {
    let Some((doc, data)) = session.active().and_then(|doc| Some((doc, session.glyph_data_of(doc).ok()?))) else { return HashSet::new() };
    let names = doc.font.glyphs.iter().map(|glyph| glyph.name.to_string());
    names.filter(|name| glyphcraft_components::compose::is_mark(&doc.font, &data, name)).collect()
}

/// Compiles the feature code of the session's font.
fn compiled(session: &mut Session, of: u64, before: Compiled) -> Compiled {
    let marks = accents(session);
    let failed = session.execute("font.features.compile", &json!({})).err().map(|e| plain(&e));
    let state = session.feature_state();
    let preview = state.as_ref().and_then(|state| state.preview.as_ref());
    let first = state.as_ref().and_then(|state| state.diagnostics.iter().find(|found| found.diagnostic.is_error()));
    let wrong = failed.or_else(|| first.map(|found| format!("The feature code has an error: {}", found.diagnostic.message)));
    let Some(preview) = preview else {
        // The lines and the menu stay as they are when someone is writing code.
        return if wrong.is_some() { Compiled { of, marks, wrong, ..before } } else { Compiled { of, marks, ..Compiled::default() } };
    };
    let (first, features) = (preview.master.clone(), state.as_ref().map(|state| state.features.clone()).unwrap_or_default());
    let (own, masters) = session.doc().map(|doc| (doc.font.features.features.clone(), Arc::clone(&doc.font.masters))).unwrap_or_default();
    let differs = masters.len() > 1 && session.doc().is_ok_and(|doc| code_differs_by_master(&doc.font));
    let mut shaper_of = |master: String| full_shaper(session, &PreviewPlace::Master(master)).ok().and_then(Result::ok);
    let shaper = shaper_of(first.clone());
    let mut others = HashMap::new();
    // Read here, not when the first line is set.
    let has_distances = shaper.as_ref().is_some_and(|shaper| shaper.has_code_distances());
    let says = |line: &str| !line.trim().is_empty() && !line.trim_start().starts_with('#');
    let places_accents = own.iter().any(|entry| !entry.disabled && MARKS.contains(&entry.name.as_str()) && entry.code.lines().any(says));
    if places_accents || has_distances && differs {
        for master in masters.iter().filter(|master| master.id != first).take(MOST_MASTERS) {
            others.extend(shaper_of(master.id.clone()).map(|shaper| (master.id.clone(), shaper)));
        }
    }
    let own_name = |tag: &str| own.iter().find(|entry| entry.name == tag).and_then(|entry| entry.labels.first()).map(|label| label.value.clone());
    let placed = session.doc().ok().filter(|_| places_accents).map(|doc| doc.font.clone());
    let mut made = Compiled { of, shaper, others, marks, placed, wrong, ..Compiled::default() };
    for feature in features.iter().filter(|feature| !LIVE.contains(&feature.tag) && !is_by_script(feature.tag)) {
        let tag = text(feature.tag);
        if tag == "locl" {
            for (script, language) in &feature.language_systems {
                let pair = (text(*script), text(*language));
                if pair.1 != "dflt" && made.languages.len() < MOST && !made.languages.contains(&pair) {
                    made.languages.push(pair);
                }
            }
        } else if made.features.len() < MOST && !made.features.iter().any(|(known, _)| *known == tag) {
            let name = own_name(&tag).or_else(|| feature_name(&tag).map(str::to_owned)).unwrap_or_default();
            made.features.push((tag, name));
        }
    }
    made
}
