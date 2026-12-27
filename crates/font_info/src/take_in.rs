//! 7.2.7 and 8.7: feature code from a file or the clipboard, the question 23.4.6 when the font has some of its names
//! already, and the question 23.4.8 when the code has kerning.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Id, Ui};
use glyphcraft_kit::engine::{BaseSession, Session};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, json, plain, sentence, size};
use glyphcraft_widgets::side_list::order;

use crate::sheet::{Hand, warnings};

const TITLE: &str = "Feature Code";
const ENDINGS: &[&str] = &["fea"];
/// The name an import gives to statements outside of features and classes. That the font has one too means nothing.
const LOOSE: &str = "Prefix";
/// Most names the question or a sentence lists.
const LISTED: usize = 12;
/// Most rules that stay in the code shown, and the most letters of one.
const RULES: usize = 5;
const LONGEST: usize = 100;
/// Rules on one page of `font.features.rules`, which is also the most that one command removes, and the most pages read of an entry.
const PAGE: usize = 1_000;
const PAGES: usize = 20;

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

/// A question for the person.
enum Question {
    AlreadyThere(Waiting),
    Kerning(Kerning),
}

/// What `kerning.pairsInCode` says of the font with this number.
#[derive(Clone, Default)]
struct Kerning {
    font: u64,
    answer: Arc<Value>,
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

fn kerning() -> Id {
    Id::unique("glyphcraft.fontInfo.kerningInCode")
}

/// Takes code into the font, for the page Features.
#[derive(Clone, Default)]
pub struct TakeIn(Rc<RefCell<Option<Question>>>);

impl TakeIn {
    /// Asks what waits. A file window has no way to open the question itself.
    pub fn show(&self, ui: &Ui, cx: &Cx<'_>) {
        match self.0.borrow_mut().take() {
            Some(Question::AlreadyThere(about)) => {
                ui.data_mut(|data| data.insert_temp(waiting(), about));
                cx.open("23.4.6");
            }
            Some(Question::Kerning(about)) => {
                ui.data_mut(|data| data.insert_temp(kerning(), about));
                cx.open("23.4.8");
            }
            None => {}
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
fn begin(session: &mut Session, source: Source, waits: &RefCell<Option<Question>>, hand: &Hand) {
    match there_already(session, &source) {
        Ok((_, names)) if names.is_empty() => match take_in(session, &source, false) {
            Ok((words, about)) => {
                hand.tell(Ok(words));
                *waits.borrow_mut() = about.map(Question::Kerning);
            }
            Err(words) => hand.tell(Err(words)),
        },
        Ok((font, names)) => {
            hand.clear();
            *waits.borrow_mut() = Some(Question::AlreadyThere(Waiting { font, source: Arc::new(source), names: Arc::new(names) }));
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
/// what the person should know of it, and the kerning in the code, when some of it can become pairs.
fn take_in(session: &mut Session, source: &Source, replace: bool) -> Result<(String, Option<Kerning>), String> {
    let label = if matches!(source, Source::File(_)) { "Import Features" } else { "Paste Features" };
    let (answer, left_out) = session
        .one_step(label, |session| {
            let had = session.font()?.features.features.len();
            let answer = add(session, source, replace)?;
            let mut left_out = Vec::new();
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
            } else {
                left_out = leave_known_rules_out(session, had);
            }
            Ok((answer, left_out))
        })
        .map_err(|e| plain(&e))?;
    let mut lines = told(&answer);
    if !left_out.is_empty() {
        let names = some_of(left_out.iter().map(String::as_str), left_out.len());
        lines.push(format!("Rules that the app writes itself did not come in twice: {names}."));
    }
    if !list(&answer, "features").any(|tag| tag == "kern") {
        return Ok((lines.join("\n"), None));
    }
    let font = session.doc().map_err(|e| plain(&e))?.id;
    let about = match session.query("kerning.pairsInCode", &json!({})) {
        Ok(found) if number(&found, "pairs") > 0 => Some(Kerning { font, answer: Arc::new(found) }),
        Ok(found) => {
            let reason = list(&found, "kept").find_map(|rule| rule.get("reason")?.as_str());
            let because = reason.map(|reason| format!(": {reason}")).unwrap_or_default();
            lines.push(format!("The kerning of the file stays in the code of the feature kern{because}."));
            None
        }
        Err(e) => {
            lines.push(format!("The kerning of the file stays in the code of the feature kern. {}", plain(&e)));
            None
        }
    };
    Ok((lines.join("\n"), about))
}

fn number(answer: &Value, key: &str) -> usize {
    answer.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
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

/// The rules of a feature that only replace letters, each with its number, what it says and its lookup flags. What it says is told by
/// its text and by all else that decides where it holds. `None` when there are too many to compare.
fn rules_of(session: &mut BaseSession, tag: &str, index: usize) -> glyphcraft_kit::engine::Result<Option<Vec<(String, String, String)>>> {
    let mut rules = Vec::new();
    for page in 0..PAGES {
        let asked = json!({
            "kind": "feature", "name": tag, "index": index, "from": page * PAGE, "limit": PAGE, "glyphs": 0,
            "kinds": ["single", "ligature", "multiple", "alternates"],
        });
        let answer = session.query("font.features.rules", &asked)?;
        for rule in list(&answer, "rules") {
            let (Some(id), Some(text)) = (rule.get("id").and_then(Value::as_str), rule.get("text").and_then(Value::as_str)) else { continue };
            // A named lookup can be used by other features, and a text that was cut says too little.
            if rule.get("lookup").is_some_and(|name| !name.is_null()) || text.ends_with('…') {
                continue;
            }
            let place = ["script", "languages", "condition", "build"].map(|key| rule.get(key).map(Value::to_string).unwrap_or_default());
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let flags = rule.get("flags").and_then(Value::as_str).unwrap_or_default();
            rules.push((id.to_owned(), format!("{words}\n{}", place.join("\n")), flags.to_owned()));
        }
        if answer.get("next").is_none_or(Value::is_null) {
            return Ok(Some(rules));
        }
    }
    Ok(None)
}

/// Takes out of the features from place `had` on, which just came in, the rules that a feature written by the app has too.
/// Gives the features it changed. One whose code can't do without them stays as it came.
fn leave_known_rules_out(session: &mut BaseSession, had: usize) -> Vec<String> {
    let Ok(font) = session.font() else { return Vec::new() };
    let on = font.features.features.iter().enumerate().filter(|(_, entry)| !entry.disabled);
    let (old, new): (Vec<_>, Vec<_>) = on.map(|(at, entry)| (at, entry.name.clone(), entry.automatic)).partition(|(at, ..)| *at < had);
    let mut written: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, tag, _) in old.into_iter().filter(|(_, _, automatic)| *automatic) {
        written.entry(tag).or_default().push(at);
    }
    let mut changed = Vec::new();
    // From the last to the first, as one that is left empty goes.
    for (at, tag, _) in new.into_iter().rev() {
        let Some(places) = written.get(&tag) else { continue };
        if leave_out(session, &tag, places, at).unwrap_or(false) {
            changed.push(tag);
        }
    }
    changed.reverse();
    changed.dedup();
    changed
}

/// Takes the rules of the features at `places` out of the one at `at`, all of the name `tag`. Gives whether there were any.
fn leave_out(session: &mut BaseSession, tag: &str, places: &[usize], at: usize) -> glyphcraft_kit::engine::Result<bool> {
    let mut known = HashSet::new();
    for place in places {
        for (_, says, flags) in rules_of(session, tag, *place)?.into_iter().flatten() {
            // A rule that skips marks as well holds wherever the same one without a flag does.
            if flags.split_whitespace().all(|flag| flag.starts_with("Ignore")) {
                known.insert((says.clone(), String::new()));
            }
            known.insert((says, flags));
        }
    }
    let Some(rules) = rules_of(session, tag, at)? else { return Ok(false) };
    let twice: Vec<String> = rules.into_iter().filter_map(|(id, says, flags)| known.contains(&(says, flags)).then_some(id)).collect();
    for ids in twice.chunks(PAGE) {
        session.execute("font.features.removeRules", &json!({"ids": ids, "takeOver": true}))?;
    }
    let left = session.font()?.features.features.get(at).filter(|entry| entry.name == tag);
    if !twice.is_empty() && left.is_some_and(|entry| entry.labels.is_empty() && says_nothing(&entry.code)) {
        session.execute("font.features.remove", &json!({"entries": [{"kind": "feature", "name": tag, "index": at}]}))?;
    }
    Ok(!twice.is_empty())
}

/// Whether feature code has only comments and lines that say for what the rules after them are.
fn says_nothing(code: &str) -> bool {
    code.lines().map(str::trim).all(|line| {
        let first = line.split(|c: char| c.is_whitespace() || c == ';').next().unwrap_or_default();
        // More than one statement in a line could be a rule.
        line.is_empty()
            || line.starts_with('#')
            || (matches!(first, "script" | "language" | "lookupflag") && line.matches(';').count() == 1 && line.ends_with(';'))
    })
}

fn some_of<'a>(names: impl Iterator<Item = &'a str>, count: usize) -> String {
    let names: Vec<&str> = names.take(LISTED).collect();
    let more = count.saturating_sub(names.len());
    names.join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

/// What came of it that the list doesn't show.
fn told(answer: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let glyphs = list(answer, "missingGlyphs").filter_map(|row| row.get("glyph")?.as_str());
    let count = number(answer, "missingCount");
    if count > 0 {
        lines.push(format!("The code names glyphs that are not in the font: {}.", some_of(glyphs, count)));
    }
    let files: Vec<&str> = list(answer, "unresolvedIncludes").filter_map(Value::as_str).collect();
    if !files.is_empty() {
        lines.push(format!("Files the code includes were not found: {}.", some_of(files.iter().copied(), files.len())));
    }
    lines
}

/// 23.4.6 Settings already there: one question for all the names.
#[derive(Default)]
pub struct AlreadyThere {
    about: Option<Waiting>,
    ctx: Option<egui::Context>,
}

impl Part for AlreadyThere {
    fn room(&self) -> Room {
        Room::Wide(440.0)
    }

    fn show(&mut self, ui: &mut Ui, _cx: &Cx<'_>) {
        if let Some(about) = ui.data_mut(|data| data.remove_temp::<Waiting>(waiting())) {
            *self = AlreadyThere { about: Some(about), ctx: Some(ui.ctx().clone()) };
        }
        let Some(about) = &self.about else { return };
        let names = some_of(about.names.iter().map(String::as_str), about.names.len());
        let text = format!("The font has other code for {names}. Replace puts the new code in its place.");
        ui.add(egui::Label::new(egui::RichText::new(text).size(size::WORDS).color(Look::of(ui).text)).wrap());
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let replace = button == "Replace";
        let Some(about) = self.about.take().filter(|_| replace || button == "Keep Both") else { return true };
        if cx.doc().is_none_or(|doc| doc.id != about.font) {
            cx.say("Another font is in front now. Nothing was added.");
            return true;
        }
        let ctx = self.ctx.clone();
        cx.work_then(
            move |session, _, _| take_in(session, &about.source, replace),
            move |cx, taken| {
                let (words, about) = taken.unwrap_or_else(|words| (words, None));
                if !words.is_empty() {
                    cx.say(words);
                }
                if let (Some(about), Some(ctx)) = (about, ctx) {
                    ctx.data_mut(|data| data.insert_temp(kerning(), about));
                    cx.open("23.4.8");
                }
            },
        );
        true
    }
}

/// 23.4.8 Kerning in the Imported Code: pairs for the panel Kerning, or code.
#[derive(Default)]
pub struct InCode(Kerning);

impl Part for InCode {
    fn room(&self) -> Room {
        Room::Wide(440.0)
    }

    fn show(&mut self, ui: &mut Ui, _cx: &Cx<'_>) {
        if let Some(about) = ui.data_mut(|data| data.remove_temp::<Kerning>(kerning())) {
            self.0 = about;
        }
        let look = Look::of(ui);
        let answer = &self.0.answer;
        let say = |ui: &mut Ui, text: String, size: f32, ink| {
            ui.add(egui::Label::new(egui::RichText::new(text).size(size).color(ink)).wrap());
        };
        let pairs = match number(answer, "pairs") {
            1 => "The code has 1 kerning pair. As a pair it can be changed in the panel Kerning.".to_owned(),
            n => format!("The code has {n} kerning pairs. As pairs they can be changed in the panel Kerning."),
        };
        say(ui, pairs, size::WORDS, look.text);
        let groups: Vec<&str> = list(answer, "groups").filter_map(|group| group.get("name")?.as_str()).collect();
        if !groups.is_empty() {
            say(ui, format!("New kerning groups: {}.", some_of(groups.iter().copied(), groups.len())), size::SMALL, look.quiet);
        }
        let kept = number(answer, "keptCount");
        if kept > 0 {
            say(ui, "These rules stay in the code:".to_owned(), size::SMALL, look.quiet);
            for rule in list(answer, "kept").take(RULES) {
                let part = |key: &str| rule.get(key).and_then(Value::as_str).unwrap_or_default();
                let mut code: String = part("rule").split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some((end, _)) = code.char_indices().nth(LONGEST) {
                    code.truncate(end);
                    code.push('…');
                }
                say(ui, format!("{code}\n{}", sentence(part("reason"))), size::SMALL, look.quiet);
            }
            if kept > RULES {
                say(ui, format!("and {} more", kept.saturating_sub(RULES)), size::SMALL, look.quiet);
            }
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let about = std::mem::take(&mut self.0);
        if button != "Take into Kerning" {
            return true;
        }
        if cx.doc().is_none_or(|doc| doc.id != about.font) {
            cx.say("Another font is in front now. The kerning stays in the code.");
            return true;
        }
        cx.work(move |session, _, _| {
            Some(match session.execute("kerning.takeFromCode", &json!({})) {
                Ok(answer) => match number(&answer, "pairs") {
                    1 => "1 pair is in the kerning now.".to_owned(),
                    n => format!("{n} pairs are in the kerning now."),
                },
                Err(e) => plain(&e),
            })
        });
        true
    }
}
