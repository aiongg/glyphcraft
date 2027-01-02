//! 7.2.7 and 8.7: feature code from a file or the clipboard, the question 23.4.6 when the font has some of its names
//! already, and the question 23.4.8 when the code has kerning.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use egui::{Context, Ui, ViewportId};
use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::model::noun;
use glyphcraft_kit::engine::{BaseSession, Session};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, FilePick, Label, Part, Room, Value, count, fill, gap, json, plain, sentence, t};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::blocks::{CodeText, Count, Drawn, Kern, PairRow, PairRows, Side, grouped, headline};
use glyphcraft_widgets::kern_pairs::letter;
use glyphcraft_widgets::side_list::order;

use crate::features::{Kind, ask};
use crate::sheet::{Hand, warnings};

const TITLE: &str = "Feature Code";
const ENDINGS: &[&str] = &["fea"];
/// The name an import gives to statements outside of features and classes. That the font has one too means nothing.
const LOOSE: &str = "Prefix";
/// Most names a sentence lists.
const LISTED: usize = 12;
/// What the two questions are about.
const THERE: &str = "font.features.pasteEntries";
const PAIRS: &str = "kerning.takeFromCode";
/// Rules on one page of `font.features.rules`, which is also the most that one command removes, and the most pages read of an entry.
const PAGE: usize = 1_000;
const PAGES: usize = 20;

/// Where the code comes from.
#[derive(Clone)]
pub enum Source {
    File(PathBuf),
    Text(String),
}

impl Source {
    fn json(&self) -> Value {
        match self {
            Source::File(path) => json!({"file": path.to_string_lossy()}),
            Source::Text(text) => json!({"text": text}),
        }
    }

    fn read(value: &Value) -> Option<Source> {
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        text("file").map(|path| Source::File(path.into())).or_else(|| text("text").map(|text| Source::Text(text.to_owned())))
    }
}

/// Takes code into the font, for the page Features. What waits is a question and the number of its dialog.
#[derive(Clone, Default)]
pub struct TakeIn(Rc<RefCell<Waits>>);

type Waits = Option<(Question, &'static str)>;

impl TakeIn {
    /// Asks what waits. A file window has no way to open the question itself.
    pub fn show(&self, cx: &Cx<'_>) {
        if let Some((question, dialog)) = self.0.borrow_mut().take() {
            ask(cx, question, dialog);
        }
    }

    /// Asks for a file. `drawn` is told to draw again once the code is in: a dialog has a window of its own, which is drawn
    /// anew only when it is asked for.
    pub fn import(&self, cx: &Cx<'_>, hand: &Hand, drawn: (Context, ViewportId)) {
        let pick = FilePick { saves: false, title: t("Import").to_owned(), kinds: vec![(t(TITLE).to_owned(), ENDINGS.to_vec())], name: None };
        let (waits, hand) = (Rc::clone(&self.0), hand.clone());
        cx.pick(pick, move |session, path| {
            begin(session, Source::File(path.to_owned()), &waits, &hand);
            let (ctx, window) = drawn;
            ctx.request_repaint_of(window);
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
    let kinds = vec![(t(TITLE).to_owned(), ENDINGS.to_vec())];
    let pick = FilePick { saves: true, title: t("Export").to_owned(), kinds, name: Some(format!("{name}.fea")) };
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
fn begin(session: &mut Session, source: Source, waits: &RefCell<Waits>, hand: &Hand) {
    match there_already(session, &source) {
        Ok(found) if found.is_empty() => match take_in(session, &source, false) {
            Ok((words, about)) => {
                hand.tell(Ok(words));
                *waits.borrow_mut() = about.map(|about| (about, "23.4.8"));
            }
            Err(words) => hand.tell(Err(words)),
        },
        Ok(found) => {
            hand.clear();
            let font = session.doc().map(|doc| doc.id).unwrap_or_default();
            let params = json!({"font": font, "source": source.json(), "counts": counts(&found)});
            let names = found.into_iter().map(|(_, name)| name).collect();
            *waits.borrow_mut() = Some((Question { command: THERE, params, names }, "23.4.6"));
        }
        Err(words) => hand.tell(Err(words)),
    }
}

/// The names of the code that the font has with other code, each with its kind, found on a copy.
fn there_already(session: &Session, source: &Source) -> Result<Vec<(Kind, String)>, String> {
    let font = session.doc().map_err(|e| plain(&e))?.id;
    let away = session.detached_from(font).map_err(|e| plain(&e))?;
    let answer = add(&mut Session::from(away.session()), source, false).map_err(|e| plain(&e))?;
    let classes = renamed(&answer).map(|(kind, from, _)| match kind {
        "class" => (Kind::Class, format!("@{from}")),
        _ => (Kind::Prefix, from.to_owned()),
    });
    let tags = if matches!(source, Source::File(_)) { "sameTags" } else { "sharedTags" };
    let tags = list(&answer, tags).filter_map(|tag| tag.as_str().or_else(|| tag.get("tag")?.as_str()));
    Ok(classes.chain(tags.map(|tag| (Kind::Feature, tag.to_owned()))).collect())
}

/// How many of them there are of each kind, by its name.
fn counts(found: &[(Kind, String)]) -> Value {
    let count = |kind: Kind| found.iter().filter(|(of, _)| *of == kind).count();
    json!({"class": count(Kind::Class), "prefix": count(Kind::Prefix), "feature": count(Kind::Feature)})
}

/// `2 classes and 1 feature already exist`.
fn title(counts: &Value) -> Label<'static> {
    let [classes, prefixes, features] = ["class", "prefix", "feature"].map(|kind| number(counts, kind));
    let mut parts = Vec::new();
    if classes > 0 {
        parts.push(count!(classes, "{n} class", "{n} classes"));
    }
    if prefixes > 0 {
        parts.push(count!(prefixes, "{n} prefix", "{n} prefixes"));
    }
    if features > 0 {
        parts.push(count!(features, "{n} feature", "{n} features"));
    }
    let all = match parts.as_slice() {
        [first, second, third] => fill!("{first}, {second} and {third}", first, second, third),
        [first, second] => fill!("{first} and {second}", first, second),
        [one] => one.clone(),
        _ => Label::from(""),
    };
    let found = classes.saturating_add(prefixes).saturating_add(features);
    count!(found, "{all} already exists", "{all} already exist", all)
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
            session.execute("file.importFeatures", &json!({"file": path.to_string_lossy(), "onSameTag": same}))
        }
        Source::Text(text) => session.execute(THERE, &json!({"text": text})),
    }
}

/// Adds the code in one step of Undo. With `replace` it takes the place of what the font has under the same names. Gives
/// what the person should know of it, and the kerning in the code, when some of it can become pairs.
fn take_in(session: &mut Session, source: &Source, replace: bool) -> Result<(String, Option<Question>), String> {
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
    let mut lines = vec![said(&answer)];
    lines.extend(told(&answer));
    if !left_out.is_empty() {
        let list = some_of(left_out.iter().map(String::as_str), left_out.len());
        lines.push(format!("Rules that the app writes itself did not come in twice: {list}."));
    }
    if !list(&answer, "features").any(|tag| tag == "kern") {
        return Ok((lines.join("\n"), None));
    }
    let font = session.doc().map_err(|e| plain(&e))?.id;
    let about = match session.query("kerning.pairsInCode", &json!({})) {
        Ok(found) if number(&found, "pairs") > 0 => {
            Some(Question { command: PAIRS, params: json!({"font": font, "found": found}), names: Vec::new() })
        }
        Ok(found) => {
            let reason = list(&found, "kept").find_map(|rule| rule.get("reason")?.as_str());
            lines.push(match reason {
                Some(why) => format!("The kerning of the file stays in the code of the feature kern: {why}."),
                None => "The kerning of the file stays in the code of the feature kern.".to_owned(),
            });
            None
        }
        Err(e) => {
            let why = plain(&e);
            lines.push(format!("The kerning of the file stays in the code of the feature kern. {why}"));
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

/// The first of `count` names. In a message it is `{list}`, by which its words are found again in another language.
fn some_of<'a>(names: impl Iterator<Item = &'a str>, count: usize) -> String {
    let names: Vec<&str> = names.take(LISTED).collect();
    let (list, n) = (names.join(", "), count.saturating_sub(names.len()));
    if n > 0 { format!("{list} and {n} more") } else { list }
}

/// `2 features (ss01, liga)`: how many of a kind came in, with the names in `list`. By its name the list of texts
/// (`xtask/i18n-report`) knows that it gives a message, as [`said`].
fn detail(kind: &str, n: usize, list: &str) -> String {
    match (kind, list.is_empty()) {
        ("features", true) => format!("{n} {}", noun(n, "feature", "features")),
        ("features", false) => format!("{n} {} ({list})", noun(n, "feature", "features")),
        ("classes", true) => format!("{n} {}", noun(n, "class", "classes")),
        ("classes", false) => format!("{n} {} ({list})", noun(n, "class", "classes")),
        (_, true) => format!("{n} {}", noun(n, "prefix", "prefixes")),
        (_, false) => format!("{n} {} ({list})", noun(n, "prefix", "prefixes")),
    }
}

/// What came in: `Imported 2 features (ss01, liga) and 1 class (@round).`
fn said(answer: &Value) -> String {
    let kinds = [("features", "feature"), ("classes", "class"), ("prefixes", "prefix")];
    let mut parts = Vec::new();
    for (kind, one) in kinds {
        // A file's answer names what it added and counts it; pasted text gives its entries.
        let names: Vec<String> = match answer.get("counts") {
            Some(_) => list(answer, kind).filter_map(Value::as_str).map(str::to_owned).collect(),
            None => list(answer, "entries")
                .filter(|entry| entry.get("kind").and_then(Value::as_str) == Some(one))
                .filter_map(|entry| Some(entry.get("name")?.as_str()?.to_owned()))
                .collect(),
        };
        let count = answer.get("counts").map_or(names.len(), |counts| number(counts, kind));
        if count == 0 {
            continue;
        }
        let at = if kind == "classes" { "@" } else { "" };
        let shown: Vec<String> = names.iter().filter(|name| *name != LOOSE).map(|name| format!("{at}{name}")).collect();
        let listed = if shown.is_empty() { String::new() } else { some_of(shown.iter().map(String::as_str), count) };
        parts.push(detail(kind, count, &listed));
    }
    match parts.as_slice() {
        [] => "Nothing new came in.".to_owned(),
        // By these names the parts are looked up by themselves in another language (`glyphcraft_i18n::english::KINDS`).
        [what] => format!("Imported {what}."),
        [what, message] => format!("Imported {what} and {message}."),
        [what, message, reason, ..] => format!("Imported {what}, {message} and {reason}."),
    }
}

/// What came of it that the list doesn't show.
fn told(answer: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let glyphs = list(answer, "missingGlyphs").filter_map(|row| row.get("glyph")?.as_str());
    let count = number(answer, "missingCount");
    if count > 0 {
        let list = some_of(glyphs, count);
        lines.push(format!("The code names glyphs that are not in the font: {list}."));
    }
    let files: Vec<&str> = list(answer, "unresolvedIncludes").filter_map(Value::as_str).collect();
    if !files.is_empty() {
        let list = some_of(files.iter().copied(), files.len());
        lines.push(format!("Files the code includes were not found: {list}."));
    }
    lines
}

/// The question of `command` that waits in the window.
fn about<'a>(cx: &'a Cx<'_>, command: &str) -> Option<&'a Question> {
    cx.stand.question.as_ref().filter(|question| question.command == command)
}

/// Whether the font a question is about is still in front.
fn in_front(cx: &Cx<'_>, about: &Value) -> bool {
    let font = about.get("font").and_then(Value::as_u64);
    cx.doc().is_some_and(|doc| Some(doc.id) == font)
}

/// 23.4.6 Classes or features already exist: one question for all the names.
#[derive(Default)]
pub struct AlreadyThere {
    about: Option<Question>,
}

impl Part for AlreadyThere {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        if self.about.is_none() {
            self.about = about(cx, THERE).cloned();
        }
        self.about.as_ref()?.params.get("counts").map(title)
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if let Some(about) = &self.about {
            CodeText::new("Already there", &about.names).show(ui);
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let replace = button == "Replace";
        let Some(about) = self.about.take().filter(|_| replace || button == "Keep Both") else { return true };
        if !in_front(cx, &about.params) {
            cx.say("Another font is in front now. Nothing was added.");
            return true;
        }
        let Some(source) = about.params.get("source").and_then(Source::read) else { return true };
        cx.work_then(
            move |session, _, _| take_in(session, &source, replace),
            move |cx, taken| {
                let (words, about) = taken.unwrap_or_else(|words| (words, None));
                if !words.is_empty() {
                    cx.say(words);
                }
                if let Some(about) = about {
                    ask(cx, about, "23.4.8");
                }
            },
        );
        true
    }
}

/// 23.4.8 Kerning in imported code: pairs for the panel Kerning, or code.
#[derive(Default)]
pub struct InCode {
    /// The font, and what `kerning.pairsInCode` says of it.
    about: Option<Value>,
    pairs: Beside<Vec<PairRow>>,
}

impl InCode {
    fn found(&self) -> Option<&Value> {
        self.about.as_ref()?.get("found")
    }
}

impl Part for InCode {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        if self.about.is_none() {
            self.about = about(cx, PAIRS).map(|question| question.params.clone());
        }
        let pairs = number(self.found()?, "pairs");
        Some(count!(pairs, "{n} kerning pair in the code", "{n} kerning pairs in the code", n = grouped(pairs as u64)))
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(found) = self.found() else { return };
        let master = cx.master().map(str::to_owned);
        let about = master.clone().unwrap_or_default();
        let pairs = self.pairs.get(ui, cx, &about, move |session| pairs_in_code(session, master.as_deref()));
        let pairs = pairs.as_deref().and_then(|pairs| pairs.as_deref().ok()).unwrap_or_default();
        PairRows::new(pairs).unnamed().bare().waiting(number(found, "pairs").clamp(1, 3)).show(ui, Drawn::of(cx));
        let kept = number(found, "keptCount");
        if kept == 0 {
            return;
        }
        ui.add_space(gap::s());
        headline(ui, "Stays in the code", &Count::Number(kept as u64));
        let part = |rule: &Value, key: &str| rule.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let rules = list(found, "kept").map(|rule| part(rule, "rule").split_whitespace().collect::<Vec<_>>().join(" "));
        let reasons = list(found, "kept").map(|rule| sentence(&part(rule, "reason")));
        CodeText::new("Stays in the code", &rules.collect::<Vec<_>>()).remarks(&reasons.collect::<Vec<_>>()).show(ui);
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(about) = self.about.take().filter(|_| button == "Add to Kerning") else { return true };
        if !in_front(cx, &about) {
            cx.say("Another font is in front now. The kerning stays in the code.");
            return true;
        }
        cx.work(move |session, _, _| {
            Some(match session.execute(PAIRS, &json!({})) {
                Ok(answer) => match number(&answer, "pairs") {
                    1 => "1 pair is in the kerning now.".to_owned(),
                    n => format!("{} pairs are in the kerning now.", grouped(n as u64)),
                },
                Err(e) => plain(&e),
            })
        });
        true
    }
}

/// The pairs that the code gives a master, the strongest first: what its kerning has more when a copy takes them in.
fn pairs_in_code(session: &mut Session, master: Option<&str>) -> Result<Vec<PairRow>, String> {
    let listed = |session: &mut Session| -> Result<Vec<(String, String, f64)>, String> {
        let asked = master.map_or_else(|| json!({}), |master| json!({"master": master}));
        let answer = session.query("kerning.listPairs", &asked).map_err(|e| plain(&e))?;
        let pair =
            |pair: &Value| Some((pair.get("left")?.as_str()?.to_owned(), pair.get("right")?.as_str()?.to_owned(), pair.get("value")?.as_f64()?));
        Ok(list(&answer, "pairs").filter_map(pair).collect())
    };
    let before: HashMap<(String, String), f64> = listed(session)?.into_iter().map(|(left, right, value)| ((left, right), value)).collect();
    session.execute(PAIRS, &json!({})).map_err(|e| plain(&e))?;
    let mut new = listed(session)?;
    new.retain(|(left, right, value)| before.get(&(left.clone(), right.clone())) != Some(value));
    new.sort_by(|a, b| b.2.abs().total_cmp(&a.2.abs()));
    let index = KernIndex::new(session.font().map_err(|e| plain(&e))?);
    let row = |(left, right, value): (String, String, f64)| PairRow {
        letters: [(Position::First, &left), (Position::Second, &right)].map(|(at, side)| letter(&index, Direction::Ltr, at, side)),
        master: String::new(),
        right_to_left: false,
        kern: Kern::At(value),
        sides: [Side::new(left), Side::new(right)],
        same_as: String::new(),
        note: String::new(),
    };
    Ok(new.into_iter().map(row).collect())
}
