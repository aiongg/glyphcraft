//! 7.2.7 and 8.7: feature code from a file or the clipboard, and the question 23.4.6 when the font has some of its names
//! already.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Id, Ui};
use glyphcraft_kit::engine::{BaseSession, Session};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, json, plain, size};
use glyphcraft_widgets::side_list::order;

use crate::sheet::{Hand, warnings};

const TITLE: &str = "Feature Code";
const ENDINGS: &[&str] = &["fea"];
/// The name an import gives to statements outside of features and classes. That the font has one too means nothing.
const LOOSE: &str = "Prefix";
/// Most names the question or a sentence lists.
const LISTED: usize = 12;

/// Where the code comes from.
pub enum Source {
    File(PathBuf),
    Text(String),
}

impl Default for Source {
    fn default() -> Source {
        Source::Text(String::new())
    }
}

/// Code that waits for an answer, and the names the font has already.
#[derive(Clone, Default)]
struct Waiting {
    font: u64,
    source: Arc<Source>,
    names: Arc<Vec<String>>,
}

fn waiting() -> Id {
    Id::unique("glyphcraft.fontInfo.takeIn")
}

/// Takes code into the font, for the page Features.
#[derive(Clone, Default)]
pub struct TakeIn(Rc<RefCell<Option<Waiting>>>);

impl TakeIn {
    /// Asks what waits. A file window has no way to open the question itself.
    pub fn show(&self, ui: &Ui, cx: &Cx<'_>) {
        if let Some(about) = self.0.borrow_mut().take() {
            ui.data_mut(|data| data.insert_temp(waiting(), about));
            cx.open("23.4.6");
        }
    }

    pub fn import(&self, cx: &Cx<'_>, hand: &Hand) {
        let pick = FilePick { saves: false, title: "Import".to_owned(), kinds: vec![(TITLE.to_owned(), ENDINGS.to_vec())], name: None };
        let (waits, hand) = (Rc::clone(&self.0), hand.clone());
        cx.pick(pick, move |session, path| {
            begin(session, Source::File(path.to_owned()), &waits, &hand);
            None
        });
    }

    pub fn paste(&self, cx: &Cx<'_>, hand: &Hand, text: String) {
        let (waits, hand) = (Rc::clone(&self.0), hand.clone());
        cx.work(move |session, _, _| {
            begin(session, Source::Text(text), &waits, &hand);
            None
        });
    }
}

/// Writes the features that are on for the master in view, with their classes, and with `kerning` its pairs.
pub fn export(cx: &Cx<'_>, hand: &Hand, kerning: bool) {
    let Some(font) = cx.font() else { return };
    let master = cx.master().map(str::to_owned);
    let shown = font.masters.iter().find(|m| Some(m.id.as_str()) == master.as_deref()).map(|m| m.name.as_str()).unwrap_or_default();
    let name = [font.family_name.trim(), shown.trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    let name = if name.is_empty() { "Features".to_owned() } else { name.replace(['/', '\\', ':'], "-") };
    let pick =
        FilePick { saves: true, title: "Export".to_owned(), kinds: vec![(TITLE.to_owned(), ENDINGS.to_vec())], name: Some(format!("{name}.fea")) };
    let hand = hand.clone();
    cx.pick(pick, move |session, path| {
        let mut params = json!({"path": path, "kerning": kerning});
        if let (Some(params), Some(master)) = (params.as_object_mut(), master) {
            params.insert("master".to_owned(), json!(master));
        }
        hand.tell(session.execute("file.exportFeatures", &params).map(|answer| warnings(&answer)).map_err(|e| plain(&e)));
        None
    });
}

/// Takes the code in at once, or has it wait when the font has some of its names already.
fn begin(session: &mut Session, source: Source, waits: &RefCell<Option<Waiting>>, hand: &Hand) {
    match there_already(session, &source) {
        Ok((_, names)) if names.is_empty() => hand.tell(take_in(session, &source, false)),
        Ok((font, names)) => {
            hand.clear();
            *waits.borrow_mut() = Some(Waiting { font, source: Arc::new(source), names: Arc::new(names) });
        }
        Err(words) => hand.tell(Err(words)),
    }
}

/// The font, and the names of the code that it has with other code, found on a copy.
fn there_already(session: &Session, source: &Source) -> Result<(u64, Vec<String>), String> {
    let font = session.doc().map_err(|e| plain(&e))?.id;
    let away = session.detached_from(font).map_err(|e| plain(&e))?;
    let answer = add(&mut Session::from(away.session()), source, false).map_err(|e| plain(&e))?;
    let classes = renamed(&answer).map(|(kind, from, _)| if kind == "class" { format!("@{from}") } else { from.to_owned() });
    let tags = if matches!(source, Source::File(_)) { "sameTags" } else { "sharedTags" };
    let tags = list(&answer, tags).filter_map(|tag| tag.as_str().or_else(|| tag.get("tag")?.as_str())).map(str::to_owned);
    Ok((font, classes.chain(tags).collect()))
}

fn list<'a>(answer: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    answer.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// The classes and prefixes that got a number because the font has their name: the kind, the name and the one they got.
fn renamed(answer: &Value) -> impl Iterator<Item = (&str, &str, &str)> {
    list(answer, "renamed")
        .filter_map(|row| Some((row.get("kind")?.as_str()?, row.get("from")?.as_str()?, row.get("to")?.as_str()?)))
        .filter(|(kind, from, _)| *kind != "prefix" || *from != LOOSE)
}

fn add(session: &mut BaseSession, source: &Source, replace: bool) -> glyphcraft_kit::engine::Result<Value> {
    match source {
        Source::File(path) => {
            let same = if replace { "replace" } else { "add" };
            session.execute("file.importFeatures", &json!({"file": path, "onSameTag": same}))
        }
        Source::Text(text) => session.execute("font.features.pasteEntries", &json!({"text": text})),
    }
}

/// Adds the code in one step of Undo. With `replace` it takes the place of what the font has under the same names. Gives
/// what the person should know of it.
fn take_in(session: &mut Session, source: &Source, replace: bool) -> Result<String, String> {
    let label = if matches!(source, Source::File(_)) { "Import Features" } else { "Paste Features" };
    let answer = session.one_step(label, |session| {
        let answer = add(session, source, replace)?;
        if replace {
            for (kind, from, to) in renamed(&answer) {
                take_place(session, kind, from, to)?;
            }
            if let Source::Text(_) = source {
                for tag in list(&answer, "sharedTags").filter_map(Value::as_str) {
                    let new = list(&answer, "entries").filter(|entry| entry.get("name").and_then(Value::as_str) == Some(tag)).count();
                    take_feature_place(session, tag, new)?;
                }
            }
        }
        Ok(answer)
    });
    Ok(told(&answer.map_err(|e| plain(&e))?))
}

fn names_of(session: &mut BaseSession, kind: &str) -> glyphcraft_kit::engine::Result<Vec<String>> {
    let answer = session.query("font.features.list", &json!({"kind": kind}))?;
    Ok(list(&answer, "entries").filter_map(|entry| Some(entry.get("name")?.as_str()?.to_owned())).collect())
}

/// Removes the entry `from` and puts `to` in its place, under its name.
fn take_place(session: &mut BaseSession, kind: &str, from: &str, to: &str) -> glyphcraft_kit::engine::Result<()> {
    let Some(place) = names_of(session, kind)?.iter().position(|name| name == from) else { return Ok(()) };
    session.execute("font.features.remove", &json!({"entries": [{"kind": kind, "name": from}]}))?;
    session.execute("font.features.rename", &json!({"kind": kind, "name": to, "newName": from, "updateFeatureCode": true}))?;
    let names = names_of(session, kind)?;
    if let Some(now) = names.iter().position(|name| name == from).filter(|now| *now != place) {
        session.execute("font.features.reorder", &json!({"kind": kind, "order": order(names.len(), now, place)}))?;
    }
    Ok(())
}

/// Removes the features `tag` but the last `new` ones, which take their place.
fn take_feature_place(session: &mut BaseSession, tag: &str, new: usize) -> glyphcraft_kit::engine::Result<()> {
    let places = |names: &[String]| -> Vec<usize> { (0..).zip(names).filter(|(_, name)| *name == tag).map(|(at, _)| at).collect() };
    let mut old = places(&names_of(session, "feature")?);
    old.truncate(old.len().saturating_sub(new));
    let Some(first) = old.first().copied() else { return Ok(()) };
    let entries: Vec<Value> = old.iter().map(|at| json!({"kind": "feature", "name": tag, "index": at})).collect();
    session.execute("font.features.remove", &json!({"entries": entries}))?;
    let names = names_of(session, "feature")?;
    for (place, now) in (first..).zip(places(&names)) {
        if now != place {
            session.execute("font.features.reorder", &json!({"kind": "feature", "order": order(names.len(), now, place)}))?;
        }
    }
    Ok(())
}

fn some_of<'a>(names: impl Iterator<Item = &'a str>, count: usize) -> String {
    let names: Vec<&str> = names.take(LISTED).collect();
    let more = count.saturating_sub(names.len());
    names.join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

/// What came of it that the list doesn't show.
fn told(answer: &Value) -> String {
    let mut lines = Vec::new();
    let glyphs = list(answer, "missingGlyphs").filter_map(|row| row.get("glyph")?.as_str());
    let count = answer.get("missingCount").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    if count > 0 {
        lines.push(format!("The code names glyphs that are not in the font: {}.", some_of(glyphs, count)));
    }
    let files: Vec<&str> = list(answer, "unresolvedIncludes").filter_map(Value::as_str).collect();
    if !files.is_empty() {
        lines.push(format!("Files the code includes were not found: {}.", some_of(files.iter().copied(), files.len())));
    }
    if list(answer, "features").any(|tag| tag == "kern") {
        lines.push("The kerning of the file stays in the code of the feature kern.".to_owned());
    }
    lines.join("\n")
}

/// 23.4.6 Settings already there: one question for all the names.
#[derive(Default)]
pub struct AlreadyThere(Option<Waiting>);

impl Part for AlreadyThere {
    fn room(&self) -> Room {
        Room::Wide(440.0)
    }

    fn show(&mut self, ui: &mut Ui, _cx: &Cx<'_>) {
        if let Some(about) = ui.data_mut(|data| data.remove_temp::<Waiting>(waiting())) {
            self.0 = Some(about);
        }
        let Some(about) = &self.0 else { return };
        let names = some_of(about.names.iter().map(String::as_str), about.names.len());
        let text = format!("The font has other code for {names}. Replace puts the new code in its place.");
        ui.add(egui::Label::new(egui::RichText::new(text).size(size::WORDS).color(Look::of(ui).text)).wrap());
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let replace = button == "Replace";
        let Some(about) = self.0.take().filter(|_| replace || button == "Keep Both") else { return true };
        if cx.doc().is_none_or(|doc| doc.id != about.font) {
            cx.say("Another font is in front now. Nothing was added.");
            return true;
        }
        cx.work(move |session, _, _| match take_in(session, &about.source, replace) {
            Ok(words) => Some(words).filter(|words| !words.is_empty()),
            Err(words) => Some(words),
        });
        true
    }
}
