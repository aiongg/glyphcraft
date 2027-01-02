//! The features of the font the lines are set with, and their menu at the foot of the tab.
//!
//! The lines are shaped with a compile of the feature code that is made beside the window: when the font is opened, and again when
//! the code or the names of the glyphs have changed. The master that shows comes first, the others where the code differs in them
//! follow one by one, and each counts as soon as it is there. Kerning and anchors are not read from it: the lines take them from
//! the font as it is. Until a compile is done the lines go on with what they had:
//!
//! | when | shaped with |
//! |---|---|
//! | a compiled font was just opened | the layout tables of its file |
//! | any other font was just opened | nothing yet: the turning ring stands beside the line |
//! | after an edit | the compile before, with new names for renamed glyphs; the ring only when it takes long |
//! | the code has an error | the compile before, or the tables of the file; without one that knows all glyphs, the code without its faulty parts |

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use egui::Ui;
use glyphcraft_kit::engine::guard::catch_panic;
use glyphcraft_kit::engine::model::{Font, Glyph, GlyphTable, Shape};
use glyphcraft_kit::engine::prelude::SessionFeaturesExt as _;
use glyphcraft_kit::engine::preview_shapers::{FeatureSummary, PreviewPlace, code_differs_by_master, full_shaper, opened, text_shaper, text_state};
use glyphcraft_kit::engine::{DocState, Session, feature_name, language_name, script_name};
use glyphcraft_kit::menu::{menu_check, menu_line, menu_row, menu_words};
use glyphcraft_kit::state::Features;
use glyphcraft_kit::{Cx, Label, Look, icons, json, ours, own, plain, size, told};
use glyphcraft_textlayout::PreviewShaper;
use glyphcraft_textlayout::shape::{LIVE, is_by_script};
use glyphcraft_textlayout::shaping::Tag;
use glyphcraft_widgets::{Beside, ChangedGlyphs, changed_sign};

/// The most rows of features and of languages in the menu.
const MOST: usize = 128;
/// The features that put accents on letters.
const MARKS: [&str; 4] = ["mark", "mkmk", "abvm", "blwm"];
/// The most names of what is left out of faulty code that the red sign gives.
const NAMED: usize = 6;
/// The most masters besides the first that are compiled for the places of their accents and the distances in the code.
const MOST_MASTERS: usize = 6;

/// What the lines are shaped with. Before the first compile of a font opened from a compiled one these are its own layout tables.
#[derive(Clone, Default)]
pub(crate) struct Compiled {
    /// The state of the font it read ([`state_of`]); `None` before the first compile.
    of: Option<u64>,
    /// `None` when the font has no features, or nothing shapes it yet.
    shaper: Option<Arc<PreviewShaper>>,
    /// The master of `shaper`.
    master: String,
    /// Those of the other masters, where the code can place accents, space or replace letters otherwise in each.
    others: HashMap<String, Arc<PreviewShaper>>,
    /// The other masters that are still to be compiled.
    waiting: Vec<String>,
    /// The glyphs that are accents.
    pub marks: Arc<HashSet<String>>,
    /// The font as it was compiled, where its code says where accents stand.
    placed: Option<Arc<Font>>,
    /// The features that replace, space or move letters: the tag, and the name the font itself gives.
    features: Vec<(String, Option<String>)>,
    /// Script and language, by their tags.
    languages: Vec<(String, String)>,
    /// What is wrong with the code.
    wrong: Option<String>,
    /// `shaper` is made of a part of the code, as the rest has errors.
    partly: bool,
    /// The font has changed since, or nothing was compiled yet, and that has taken a moment.
    late: bool,
}

impl Compiled {
    /// What the lines in `master` are shaped with.
    pub fn shaper_for(&self, master: &str) -> Option<&PreviewShaper> {
        self.others.get(master).or(self.shaper.as_ref()).map(Arc::as_ref)
    }

    /// The font whose features say where the accents of `master` stand, those its code places among them.
    pub fn placed_in(&self, master: &str) -> Option<&Font> {
        self.placed.as_deref().filter(|_| self.master == master || self.others.contains_key(master))
    }

    /// Whether the lines in `master` can still change by themselves, once a compile is done.
    pub fn waits(&self, master: &str) -> bool {
        self.late || self.waiting.iter().any(|waiting| waiting == master)
    }

    /// The same after some glyphs got other names. Their accents stand by the anchors until the next compile.
    fn renamed(&self, names: &HashMap<String, String>) -> Compiled {
        let other = |shaper: &Arc<PreviewShaper>| Arc::new(shaper.renamed(names));
        Compiled {
            shaper: self.shaper.as_ref().map(other),
            others: self.others.iter().map(|(master, shaper)| (master.clone(), other(shaper))).collect(),
            marks: Arc::new(self.marks.iter().map(|name| names.get(name).unwrap_or(name).clone()).collect()),
            ..self.clone()
        }
    }

    /// Whether it knows every glyph of `font`.
    fn knows(&self, font: &Font) -> bool {
        self.shaper.as_ref().is_some_and(|shaper| font.glyphs.iter().all(|glyph| !glyph.export || shaper.has_glyph(&glyph.name)))
    }
}

/// How long lines may stand as the font was before a change until they say that they wait: most compiles are faster.
const SOON: f64 = 0.5;

/// What the lines of one font are shaped with, in every window that shows it.
#[derive(Default)]
struct OfFont {
    work: Beside<Compiled>,
    /// The other masters, one after the other.
    others: Beside<(String, Option<Arc<PreviewShaper>>)>,
    /// The revision last looked at, and the state it is.
    seen: Option<(u64, u64)>,
    glyphs: GlyphTable,
    font: Weak<Font>,
    last: Option<Rc<Compiled>>,
    /// Since when the lines wait for a compile.
    since: Option<f64>,
}

thread_local! {
    static FONTS: RefCell<HashMap<u64, OfFont>> = RefCell::default();
}

/// Has the font of this window compiled when that is needed: when it is opened, not when its first line is drawn.
pub fn read_features(ui: &Ui, cx: &Cx<'_>) {
    let Some(doc) = cx.doc() else { return };
    FONTS.with_borrow_mut(|fonts| {
        // What a closed font leaves: only its own compile holds it.
        fonts.retain(|id, of| *id == doc.id || of.font.strong_count() > usize::from(of.holds_font()));
        fonts.entry(doc.id).or_default().follow(ui, cx, doc);
    });
}

impl OfFont {
    fn holds_font(&self) -> bool {
        let placed = self.last.as_ref().and_then(|last| last.placed.as_ref());
        placed.is_some_and(|placed| std::ptr::eq(Arc::as_ptr(placed), self.font.as_ptr()))
    }

    /// Takes a finished compile, and has the font compiled when what a compile reads has changed.
    fn follow(&mut self, ui: &Ui, cx: &Cx<'_>, doc: &DocState) {
        if self.seen.is_none_or(|(revision, _)| revision != doc.revision) {
            let names = renamed(&self.glyphs, &doc.font.glyphs);
            if let Some(last) = self.last.as_ref().filter(|_| !names.is_empty()) {
                self.last = Some(Rc::new(last.renamed(&names)));
            }
            self.glyphs = doc.font.glyphs.clone();
            self.font = Arc::downgrade(&doc.font);
            self.seen = Some((doc.revision, state_of(&doc.font)));
        }
        let Some((_, state)) = self.seen else { return };
        let last = Rc::clone(self.last.get_or_insert_with(|| Rc::new(as_opened(&doc.font))));
        let shown = cx.master().or_else(|| doc.font.masters.first().map(|master| master.id.as_str())).unwrap_or_default().to_owned();
        if last.of == Some(state) {
            self.since = None;
            let next = last.waiting.iter().find(|master| **master == shown).or_else(|| last.waiting.first()).cloned();
            if let Some(master) = next {
                self.one_more(ui, cx, &last, state, master);
            }
            return;
        }
        let now = ui.input(|input| input.time);
        let late = last.shaper.is_none() || now - *self.since.get_or_insert(now) > SOON;
        // The tables a font was opened with are right for it as it is.
        let late = late && !(last.of.is_none() && last.shaper.is_some());
        if late != last.late {
            self.last = Some(Rc::new(Compiled { late, ..(*last).clone() }));
        }
        let before = (*last).clone();
        let done = self.work.by(ui, cx, &state.to_string(), move |session| Ok(compiled(session, state, &shown, before)));
        match done.as_deref() {
            Some(Ok(compiled)) => {
                self.last = Some(Rc::new(compiled.clone()));
                ui.ctx().request_repaint();
            }
            Some(Err(e)) => {
                log::warn!("the features could not be read: {e}");
                self.last = Some(Rc::new(Compiled { of: Some(state), late: false, ..(*last).clone() }));
            }
            None => {}
        }
    }

    /// Compiles `master` as well, one of those `last` waits for.
    fn one_more(&mut self, ui: &Ui, cx: &Cx<'_>, last: &Compiled, state: u64, master: String) {
        let partly = last.wrong.is_some();
        let asked = master.clone();
        let done = self.others.by(ui, cx, &format!("{state} {master}"), move |session| {
            let place = PreviewPlace::Master(asked.clone());
            let made = if partly { text_shaper(session, &place).map(|made| made.map(|made| made.shaper)) } else { full_shaper(session, &place) };
            Ok((asked, made.ok().and_then(Result::ok)))
        });
        let Some(done) = done else { return };
        let mut next = last.clone();
        next.waiting.retain(|waiting| *waiting != master);
        match done.as_ref() {
            Ok((master, Some(shaper))) => {
                next.others.insert(master.clone(), Arc::clone(shaper));
            }
            Ok((_, None)) => {}
            Err(e) => log::warn!("the features of a master could not be read: {e}"),
        }
        self.last = Some(Rc::new(next));
        ui.ctx().request_repaint();
    }
}

/// The glyphs that have another name in `after` than in `before`: `(before, after)`. A renamed glyph goes to another place in the
/// list, so it is known again by what is drawn in it; of several that look the same the first goes with the first.
fn renamed(before: &GlyphTable, after: &GlyphTable) -> HashMap<String, String> {
    if Arc::ptr_eq(before.names(), after.names()) {
        return HashMap::new();
    }
    let mut gone: HashMap<u64, VecDeque<&str>> = HashMap::new();
    for glyph in before.iter().filter(|glyph| after.position(&glyph.name).is_none()) {
        gone.entry(drawn(glyph)).or_default().push_back(&glyph.name);
    }
    if gone.is_empty() {
        return HashMap::new();
    }
    let new = after.iter().filter(|glyph| before.position(&glyph.name).is_none());
    new.filter_map(|glyph| Some((gone.get_mut(&drawn(glyph))?.pop_front()?.to_owned(), glyph.name.clone()))).collect()
}

/// A number for the drawing of `glyph` that its name and its characters are not in, nor the names of its components.
fn drawn(glyph: &Glyph) -> u64 {
    let mut hasher = DefaultHasher::new();
    for layer in &glyph.layers {
        (&layer.id, layer.width.to_bits(), layer.shapes.len()).hash(&mut hasher);
        for anchor in &layer.anchors {
            (&anchor.name, anchor.x.to_bits(), anchor.y.to_bits()).hash(&mut hasher);
        }
        for shape in &layer.shapes {
            if let Shape::Path(path) = shape {
                path.nodes.len().hash(&mut hasher);
                for node in path.nodes.iter() {
                    (node.x.to_bits(), node.y.to_bits()).hash(&mut hasher);
                }
            }
        }
    }
    hasher.finish()
}

/// A number for what a compile reads: the code, and the names, characters and anchors of the glyphs. Drawing doesn't
/// change it, nor does moving an anchor.
fn state_of(font: &Font) -> u64 {
    let mut hasher = DefaultHasher::new();
    text_state(font).hash(&mut hasher);
    for glyph in font.glyphs.iter() {
        for anchor in glyph.layers.first().into_iter().flat_map(|layer| &layer.anchors) {
            anchor.name.hash(&mut hasher);
        }
    }
    for entry in &font.features.features {
        for label in &entry.labels {
            (&label.language, &label.value).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// What shapes the lines before the first compile: the layout tables `font` was opened with, if it was a compiled font.
fn as_opened(font: &Arc<Font>) -> Compiled {
    // The tables of a foreign file, read outside of the canvas: a fault here would end the app.
    let Some((shaper, features)) = catch_panic(|| opened(font)).ok().flatten() else { return Compiled::default() };
    let marks = Arc::new(shaper.marks().map(|name| name.to_string()).collect());
    let master = font.masters.first().map(|master| master.id.clone()).unwrap_or_default();
    let placed = places_accents(font).then(|| Arc::clone(font));
    let mut made = Compiled { shaper: Some(shaper), master, marks, placed, ..Compiled::default() };
    made.list(&features, font);
    made
}

/// The features of the font the lines are set with, as one window shows them.
#[derive(Default)]
pub(crate) struct Shaped {
    changed: ChangedGlyphs,
}

impl Shaped {
    /// What the lines of the tab are shaped with; `None` while no feature is on.
    pub fn of_tab(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<Rc<Compiled>> {
        read_features(ui, cx);
        cx.tab().filter(|tab| tab.features.any()).and_then(|_| self.now(cx))
    }

    fn now(&self, cx: &Cx<'_>) -> Option<Rc<Compiled>> {
        let font = cx.doc()?.id;
        FONTS.with_borrow(|fonts| fonts.get(&font)?.last.clone())
    }

    /// *Features* at the foot: what is on, a triangle when glyphs changed since the last update, and a red sign for an error.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, width: f32) {
        let Some(on) = cx.tab().map(|tab| &tab.features) else { return };
        let compiled = self.now(cx);
        let known = compiled.as_ref().map(|compiled| compiled.features.as_slice()).unwrap_or_default();
        let mut words: Vec<&str> = known.iter().map(|(tag, _)| tag.as_str()).filter(|tag| on.on.iter().any(|on| on == tag)).collect();
        let language = on.language.as_ref().map(|(_, language)| named(language_name(language), language));
        words.extend(language.as_ref().map(Label::shown));
        let words = if words.is_empty() { Label::from("Features") } else { own(words.join(", ")) };
        menu_words(ui, "Features", words, width, |ui| rows(ui, cx, on, compiled.as_deref()));
        if let Some(words) = self.changed.words(ui, cx) {
            changed_sign(ui, &words);
        }
        if let Some(words) = compiled.as_ref().and_then(|compiled| compiled.wrong.as_deref()) {
            let words = told(words);
            let (place, sign) = ui.allocate_exact_size(egui::vec2(size::ICON, size::control()), egui::Sense::hover());
            icons::paint(ui.painter(), place.center(), "warning", size::ICON, Look::of(ui).bad);
            sign.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &words));
            sign.on_hover_text(words);
        }
    }
}

fn rows(ui: &mut Ui, cx: &Cx<'_>, on: &Features, compiled: Option<&Compiled>) {
    let Some(compiled) = compiled.filter(|compiled| compiled.of.is_some() || compiled.shaper.is_some()) else {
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
        let name = name.as_deref().map(own).or_else(|| feature_name(tag).map(ours)).filter(|name| !name.is_empty());
        let words = name.map_or_else(|| own(tag), |name| own(format!("{tag}  {name}")));
        if menu_check(ui, words, Some(on.on.contains(tag))) {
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
        let words = if several { own(format!("{language} ({script})")) } else { language };
        let chosen = on.language.as_ref() == Some(pair);
        if menu_check(ui, words, Some(chosen)) {
            let next = (!chosen).then(|| pair.clone());
            cx.change_tab(move |tab| tab.features.language = next);
        }
    }
}

fn named<'a>(name: Option<&'static str>, tag: &'a str) -> Label<'a> {
    match name {
        Some(name) => ours(name),
        None => own(tag),
    }
}

fn text(tag: Tag) -> String {
    tag.to_string().trim_end().to_owned()
}

fn accents(session: &Session) -> HashSet<String> {
    let Some((doc, data)) = session.active().and_then(|doc| Some((doc, session.glyph_data_of(doc).ok()?))) else { return HashSet::new() };
    let names = doc.font.glyphs.iter().map(|glyph| glyph.name.to_string());
    names.filter(|name| glyphcraft_components::compose::is_mark(&doc.font, &data, name)).collect()
}

/// Whether the code of `font` itself says where accents stand.
fn places_accents(font: &Font) -> bool {
    let says = |line: &str| !line.trim().is_empty() && !line.trim_start().starts_with('#');
    font.features.features.iter().any(|entry| !entry.disabled && MARKS.contains(&entry.name.as_str()) && entry.code.lines().any(says))
}

/// Compiles the feature code of the session's font for `master`.
fn compiled(session: &mut Session, of: u64, master: &str, before: Compiled) -> Compiled {
    let of = Some(of);
    let marks = Arc::new(accents(session));
    let failed = session.execute("font.features.compile", &json!({ "master": master })).err().map(|e| plain(&e));
    let state = session.feature_state();
    let preview = state.as_ref().and_then(|state| state.preview.as_ref());
    let first = state.as_ref().and_then(|state| state.diagnostics.iter().find(|found| found.diagnostic.is_error()));
    let mut wrong = failed.or_else(|| first.map(|found| format!("The feature code has an error: {}", found.diagnostic.message)));
    let Ok(font) = session.doc().map(|doc| Arc::clone(&doc.font)) else { return Compiled { of, marks, wrong, ..Compiled::default() } };
    let place = PreviewPlace::Master(master.to_owned());
    let (shaper, features) = match preview {
        Some(_) => {
            let features = state.as_ref().map(|state| state.features.clone()).unwrap_or_default();
            (full_shaper(session, &place).ok().and_then(Result::ok), features)
        }
        None if wrong.is_none() => return Compiled { of, marks, ..Compiled::default() },
        // The lines and the menu stay as they are when someone is writing code.
        None if !before.partly && before.knows(&font) => return Compiled { of, marks, wrong, late: false, ..before },
        None => match text_shaper(session, &place) {
            Ok(Ok(made)) => {
                if !made.left_out.is_empty() {
                    let more = made.left_out.len().saturating_sub(NAMED);
                    let names = made.left_out.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
                    wrong = wrong.map(|wrong| match more {
                        0 => format!("{wrong}\nUntil it is repaired the lines are set without {names}."),
                        _ => format!("{wrong}\nUntil it is repaired the lines are set without {names} and {more} more."),
                    });
                }
                (Some(made.shaper), made.features)
            }
            _ => (None, Vec::new()),
        },
    };
    let places_accents = places_accents(&font);
    let mut waiting = Vec::new();
    // Read here, not when the first line is set.
    let has_distances = shaper.as_ref().is_some_and(|shaper| shaper.has_code_distances());
    if shaper.is_some() && font.masters.len() > 1 && (places_accents || has_distances && code_differs_by_master(&font)) {
        waiting = font.masters.iter().map(|other| other.id.clone()).filter(|id| id != master).take(MOST_MASTERS).collect();
    }
    let placed = places_accents.then(|| Arc::clone(&font));
    let partly = preview.is_none();
    let mut made = Compiled { of, shaper, master: master.to_owned(), waiting, marks, placed, wrong, partly, ..Compiled::default() };
    made.list(&features, &font);
    made
}

impl Compiled {
    /// Lists `features` for the menu, those of the code with the names `font` gives them.
    fn list(&mut self, features: &[FeatureSummary], font: &Font) {
        let own = &font.features.features;
        let own_name = |tag: &str| own.iter().find(|entry| entry.name == tag).and_then(|entry| entry.labels.first()).map(|label| label.value.clone());
        for feature in features.iter().filter(|feature| !LIVE.contains(&feature.tag) && !is_by_script(feature.tag)) {
            let tag = text(feature.tag);
            if tag == "locl" {
                for (script, language) in &feature.language_systems {
                    let pair = (text(*script), text(*language));
                    if pair.1 != "dflt" && self.languages.len() < MOST && !self.languages.contains(&pair) {
                        self.languages.push(pair);
                    }
                }
            } else if self.features.len() < MOST && !self.features.iter().any(|(known, _)| *known == tag) {
                let name = own_name(&tag);
                self.features.push((tag, name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_kit::engine::model::Anchor;

    #[test]
    fn a_renamed_glyph_is_known_again_at_another_place() {
        let mut font = Font::new("Test");
        font.glyphs = GlyphTable::default();
        for (name, x) in [("a", 1.0), ("b", 2.0), ("c", 3.0)] {
            font.add_glyph(name, Vec::new(), 500.0).unwrap();
            let master = font.masters[0].id.clone();
            font.glyph_mut(name).unwrap().layer_mut(&master).unwrap().anchors.push(Anchor::new("top", x, 0.0));
        }
        let before = font.glyphs.clone();
        let mut glyph = (*font.glyphs.remove("a").unwrap()).clone();
        glyph.name = "z".into();
        font.glyphs.push(glyph);
        assert_eq!(renamed(&before, &font.glyphs), HashMap::from([("a".to_owned(), "z".to_owned())]));

        font.glyphs.remove("b");
        font.add_glyph("new", Vec::new(), 500.0).unwrap();
        assert_eq!(renamed(&before, &font.glyphs).get("b"), None, "one glyph gone and another added is no new name");
    }
}
