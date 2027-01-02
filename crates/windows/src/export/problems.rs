//! What is wrong with the font for this export, and what settles it.

use std::collections::{BTreeSet, HashMap};

use egui::{Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, vec2};
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::engine::lost_kerning::{tells_pairs_apart, tells_pairs_left_out};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, Value, gap, icons, json, plain, sentence, size, t};
use glyphcraft_widgets::blocks::{Drawn, PROBLEM_ROW, ProblemHit, ProblemRow, ProblemRows};
use glyphcraft_widgets::code_place::show_code;

use super::listed::{Listed, Lost, empty_words, marks_words};
use super::{Export, under_way};

/// The problems of one kind that are read at most.
const MOST: usize = 20_000;
/// How many rows of problems are seen at once; their room is there from the start.
const SEEN_ROWS: usize = 4;

/// What the engine says about the export as it is chosen now.
#[derive(Default)]
pub struct Checked {
    /// How many fonts it would write; `None` while the export as it is chosen now is still being looked at.
    pub files: Option<usize>,
    /// The answer about this export is still waited for.
    pub checking: bool,
    /// The engine has answered, about this export or the one chosen before.
    pub known: bool,
    /// Something in it stops the export.
    pub stops: bool,
    pub color: bool,
    /// How many color palettes it has.
    pub palettes: usize,
    /// The fonts of this family that are installed from elsewhere.
    pub elsewhere: Vec<String>,
    /// The glyphs that are exported and have a character but no drawing.
    pub empty: Vec<String>,
    /// The letters with a mark that has no place.
    marks: Vec<Value>,
    problems: Vec<Problem>,
}

struct Problem {
    row: ProblemRow,
    leads: Leads,
    settles: Settles,
}

enum Leads {
    Nowhere,
    Glyph(String),
    /// The error of the feature code, with its place.
    Code(Value),
    /// The list of the empty glyphs.
    Empty,
    /// A list of these glyphs under how many they are and what is said of them.
    Glyphs(String, String, Vec<String>),
    /// The list of the marks without a place.
    Marks,
    /// The list of the kerning pairs left out, of all these warnings, and whether it is that of glyphs in different files.
    Kerning(bool, Vec<String>),
}

enum Settles {
    Nothing,
    LeavingOut(Vec<String>),
    PuttingBack(Vec<String>),
    Updating,
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn word<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn letter(font: &Font, glyph: &str) -> String {
    let code = font.glyph(glyph).and_then(|glyph| glyph.unicodes.first()).and_then(|code| char::from_u32(*code));
    code.filter(|letter| !letter.is_control() && !letter.is_whitespace()).map(String::from).unwrap_or_default()
}

/// The first glyph of the font that `words` of the engine name.
pub fn named<'w>(font: &Font, words: &'w str) -> Option<&'w str> {
    words.split('`').skip(1).step_by(2).find(|name| font.glyph(name).is_some())
}

/// What the engine says of a glyph that can be drawn between its masters, but not well.
const FOLDS: &str = "between its masters: ";
const PARTLY_COLORED: &str = "in some masters only";
const TWO_ANCHORS: &str = "two anchors to attach by";
const NOT_BETWEEN: &str = "lists cannot be interpolated";
/// What the engine says of a parameter that names glyphs, masters or features the font lacks, and of glyph names it changes.
const NOT_IN_FONT: &str = "names what the font does not have";
const RENAMED: &str = "changed to be valid and unique";
/// Warnings that something is seen otherwise in the font than in the window. They stand before those that only tell something,
/// in this order.
const SEEN: [&str; 4] = [PARTLY_COLORED, FOLDS, NOT_BETWEEN, TWO_ANCHORS];

/// The place of a warning among the others: the lower, the higher up.
fn place(warning: &str) -> usize {
    SEEN.iter().position(|words| warning.contains(words)).unwrap_or(SEEN.len())
}

/// A warning of the engine in a few words.
#[derive(Default)]
pub struct Short {
    /// What it is about where that is no glyph.
    pub name: String,
    /// `name` is a text of the app in English, and no name out of the font.
    pub named_by_app: bool,
    /// In English.
    pub words: String,
}

/// A warning of the engine in a few words. All of it stands under the pointer.
pub fn short(warning: &str) -> Short {
    let quoted = || warning.split('`').nth(1).unwrap_or_default();
    let told = |name: &str, words: &str| Short { name: name.to_owned(), named_by_app: false, words: words.to_owned() };
    if warning.contains(FOLDS) {
        return told("", "Masters don’t match");
    }
    if warning.contains(PARTLY_COLORED) {
        return told("", "Color in some masters only");
    }
    if warning.starts_with("no .notdef glyph") {
        return told(".notdef", "Missing, a box is used");
    }
    if warning.contains(TWO_ANCHORS) {
        return told("", "Two anchors for one mark");
    }
    if warning.contains(NOT_BETWEEN) {
        return told(quoted(), "Masters don’t match");
    }
    if warning.contains(NOT_IN_FONT) {
        return told(quoted(), "Names what the font doesn’t have");
    }
    if warning.contains(RENAMED) {
        return told("", "Name changed in the font file");
    }
    if let Some((_, rest)) = warning.split_once("PostScript hint settings (") {
        let about = rest.split_once("): ").map_or(rest, |(_, about)| about);
        let why = if rest.contains("zones.tooTall") { "zone too large".to_owned() } else { head(about) };
        let message = format!("Hints: {why}");
        return told("", &message);
    }
    let (about, named_by_app, rest) = subject(warning);
    if about == AUTOHINT || rest.starts_with("the stem analysis failed") || rest.contains("cannot be used for the stem analysis") {
        let name = if about == AUTOHINT { String::new() } else { about };
        let why = autohint_lacks(rest);
        let message = format!("Autohint: {why}");
        return Short { name, named_by_app, words: message };
    }
    Short { name: about, named_by_app, words: head(rest) }
}

const AUTOHINT: &str = "PostScript autohinting";
const INSTRUCTIONS: &str = "control instructions";

/// What a row about the feature code is called, in English: by the name somebody gave that part of the code, where it has one.
fn note(name: Option<&str>, line: Option<&str>) -> String {
    match (name, line) {
        (Some(name), Some(line)) => format!("{name}, line {line}"),
        (Some(name), None) => name.to_owned(),
        (None, Some(line)) => format!("Features, line {line}"),
        (None, None) => "Features".to_owned(),
    }
}

/// What a warning is about, when it begins with that, whether the app named it, and what the warning says of it: `glyph `x`: why`,
/// `control instructions, line 3: why`.
fn subject(warning: &str) -> (String, bool, &str) {
    const KINDS: [&str; 5] = ["glyph ", "instance ", "master ", "feature ", ""];
    let named = KINDS.iter().find_map(|kind| {
        let (name, rest) = warning.strip_prefix(kind)?.strip_prefix('`')?.split_once('`')?;
        let rest = rest.strip_prefix(": ").or_else(|| rest.strip_prefix(' '))?;
        Some((name.to_owned(), false, rest))
    });
    if let Some(named) = named {
        return named;
    }
    for kind in [INSTRUCTIONS, "feature code", AUTOHINT] {
        if let Some((line, rest)) = warning.strip_prefix(kind).and_then(|rest| rest.split_once(": "))
            && (line.is_empty() || line.starts_with(", line ") || line == " is not possible")
        {
            let said = match (kind, line.strip_prefix(", line ")) {
                (INSTRUCTIONS, Some(line)) => format!("Control instructions, line {line}"),
                (INSTRUCTIONS, None) => "Control instructions".to_owned(),
                (AUTOHINT, _) => AUTOHINT.to_owned(),
                (_, line) => note(None, line),
            };
            return (said, true, rest);
        }
    }
    (String::new(), false, warning)
}

/// What the autohinter lacks.
fn autohint_lacks(why: &str) -> String {
    let words = [
        ("no horizontal standard stem", "no horizontal stem set"),
        ("no vertical standard stem", "no vertical stem set"),
        ("fewer than 4 BlueValues", "too few alignment zones"),
        ("alignment zones cannot be used", "alignment zones can’t be used"),
        ("standard stems cannot be used", "stem widths can’t be used"),
        ("stem analysis", "zones only"),
    ];
    words.iter().find(|(part, _)| why.contains(part)).map_or_else(|| head(why), |(_, words)| (*words).to_owned())
}

/// The first part of a sentence, up to its reason.
fn head(words: &str) -> String {
    let end = [": ", " (", "; ", ", so ", ", because ", ", which "].iter().filter_map(|sign| words.find(sign)).min().unwrap_or(words.len());
    sentence(words.get(..end).unwrap_or(words))
}

/// A row about a glyph, or about `name` where it is about none.
pub fn row(font: &Font, bad: bool, glyph: Option<&str>, name: &str, words: &str, full: &str) -> ProblemRow {
    ProblemRow {
        bad,
        bare: false,
        letter: glyph.map(|glyph| letter(font, glyph)).unwrap_or_default(),
        glyph: glyph.map(str::to_owned),
        name: name.to_owned(),
        named_by_app: false,
        words: words.to_owned(),
        full: full.to_owned(),
        button: None,
        leads: glyph.is_some(),
    }
}

/// The row that leads to the list of the empty glyphs.
pub fn empty_row(font: &Font, count: usize) -> ProblemRow {
    ProblemRow { leads: true, ..row(font, false, None, "", &empty_words(count), "") }
}

/// The row that leads to the list of the pairs left out.
pub fn kerning_row(font: &Font, lost: &Lost<'_>) -> ProblemRow {
    let why = if lost.apart { "Their glyphs are in different files" } else { "They need glyphs that aren’t exported" };
    ProblemRow { leads: true, ..row(font, false, None, "", &lost.words(), why) }
}

fn about_glyph(glyph: Option<&str>) -> Leads {
    glyph.map_or(Leads::Nowhere, |glyph| Leads::Glyph(glyph.to_owned()))
}

/// `12 glyphs`, or `12 hinted glyphs`.
fn said(count: usize, hinted: bool) -> String {
    match hinted {
        true => format!("{count} hinted glyph{}", if count == 1 { "" } else { "s" }),
        false => format!("{count} glyph{}", if count == 1 { "" } else { "s" }),
    }
}

/// One row about several glyphs that leads to their list. `hinted`: it says that these are hinted ones.
fn several(font: &Font, bad: bool, hinted: bool, words: &str, names: Vec<String>) -> Problem {
    let count = said(names.len(), hinted);
    let row = ProblemRow { leads: true, named_by_app: true, ..row(font, bad, None, &count, words, "") };
    Problem { leads: Leads::Glyphs(count, words.to_owned(), names), row, settles: Settles::Nothing }
}

/// The rows that say the same of different glyphs, as one row with their number and one button.
fn grouped(font: &Font, problems: Vec<Problem>) -> Vec<Problem> {
    let key = |one: &Problem| one.row.glyph.is_some().then(|| (one.row.bad, one.row.name.clone(), one.row.words.clone(), one.row.button));
    let mut counts: HashMap<_, usize> = HashMap::new();
    for found in problems.iter().filter_map(key) {
        *counts.entry(found).or_default() += 1;
    }
    let mut at: HashMap<_, usize> = HashMap::new();
    // Each with the place its first row had.
    let mut groups: Vec<(usize, Vec<String>, Vec<Problem>)> = Vec::new();
    let mut out = Vec::new();
    for problem in problems {
        match key(&problem).filter(|key| counts.get(key).is_some_and(|count| *count > 1)) {
            None => out.push(problem),
            Some(key) => {
                let group = *at.entry(key).or_insert_with(|| {
                    groups.push((out.len(), Vec::new(), Vec::new()));
                    groups.len() - 1
                });
                if let Some((_, names, rows)) = groups.get_mut(group) {
                    names.extend(problem.row.glyph.clone());
                    rows.push(problem);
                }
            }
        }
    }
    // From the last, so that the places of those before stay.
    for (place, mut names, rows) in groups.into_iter().rev() {
        // A glyph can have the same said of it more than once.
        let mut seen = BTreeSet::new();
        names.retain(|name| seen.insert(name.clone()));
        let Some(first) = rows.first() else { continue };
        let mut one = several(font, first.row.bad, false, &first.row.words, names.clone());
        one.row.button = first.row.button;
        one.settles = match first.settles {
            Settles::LeavingOut(_) => Settles::LeavingOut(names),
            Settles::PuttingBack(_) => Settles::PuttingBack(names),
            _ => Settles::Nothing,
        };
        out.insert(place.min(out.len()), one);
    }
    out
}

/// An error of the check in two or three words; all of it stands under the pointer.
fn error(font: &Font, without: &BTreeSet<String>, error: &Value) -> Problem {
    let message = word(error, "message").unwrap_or_default();
    let full = sentence(message);
    let kind = word(error, "kind").unwrap_or_default();
    let glyph = word(error, "glyph").or_else(|| list(error, "glyphs").next()?.as_str()).filter(|name| font.glyph(name).is_some());
    let other = || list(error, "glyphs").filter_map(Value::as_str).find(|name| Some(*name) != glyph);
    let words = match kind {
        "incompatible" => "Masters don’t match".to_owned(),
        "codepoint" => other().map_or_else(|| "Code used twice".to_owned(), |other| format!("Same code as {other}")),
        "glyphName" => "Name not allowed".to_owned(),
        "axis" => "Axis turns back".to_owned(),
        "file" => "Two files with this name".to_owned(),
        "features" => {
            message.split_once(", line ").and_then(|(_, rest)| rest.split_once(": ")).map_or_else(|| full.clone(), |(_, why)| sentence(why))
        }
        _ => full.clone(),
    };
    let code = error.get("entry").is_some_and(Value::is_object);
    let (name, named_by_app) = match kind {
        "axis" => (word(error, "axis").unwrap_or_default().to_owned(), false),
        "file" => (word(error, "file").unwrap_or_default().to_owned(), false),
        "features" if code => {
            let name = error.get("entry").and_then(|entry| word(entry, "name")).filter(|name| !name.is_empty());
            let line = error.get("line").and_then(Value::as_u64).map(|line| line.to_string());
            (note(name, line.as_deref()), name.is_none() || line.is_some())
        }
        _ => (String::new(), false),
    };
    let mut row = ProblemRow { named_by_app, ..row(font, true, glyph, &name, &words, &full) };
    let leads = if glyph.is_none() && code { Leads::Code(error.clone()) } else { about_glyph(glyph) };
    row.leads = !matches!(leads, Leads::Nowhere);
    // One that is left out and still needed is a part of another glyph.
    let settles = match glyph.filter(|glyph| matches!(kind, "incompatible" | "codepoint" | "glyphName" | "glyph") && !without.contains(*glyph)) {
        Some(glyph) => {
            row.button = Some("Leave Out");
            Settles::LeavingOut(vec![glyph.to_owned()])
        }
        None => Settles::Nothing,
    };
    Problem { row, leads, settles }
}

impl Export {
    /// Asks about the export of `params`; what was said last goes on until the answer is there.
    pub(super) fn check(&self, ui: &Ui, cx: &Cx<'_>, params: Option<&Value>) -> Checked {
        let Some(font) = cx.font() else { return Checked::default() };
        let mut out = Checked::default();
        let words = self.changed.words(ui, cx);
        let mut fresh = false;
        let answer = params.and_then(|params| {
            let asked = params.clone();
            let now =
                self.checked.get(ui, cx, &params.to_string(), move |session| session.query("file.exportFontsCheck", &asked).map_err(|e| plain(&e)));
            fresh = now.is_some();
            now.or_else(|| self.checked.last(cx))
        });
        out.known = answer.is_some();
        out.checking = params.is_some() && !fresh;
        match answer.as_deref() {
            None => {}
            Some(Err(words)) => {
                let glyph = named(font, words);
                let words = sentence(words);
                out.problems.push(Problem { row: row(font, true, glyph, "", &words, &words), leads: about_glyph(glyph), settles: Settles::Nothing });
                out.stops = true;
            }
            Some(Ok(found)) => {
                out.files = found.get("files").filter(|_| fresh).and_then(Value::as_u64).and_then(|files| usize::try_from(files).ok());
                out.color = found.get("color").and_then(Value::as_bool).unwrap_or(false);
                out.palettes = found.get("palettes").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
                out.empty = list(found, "empty").filter_map(|name| name.as_str().map(str::to_owned)).collect();
                out.marks = list(found, "marksWithoutPlace").cloned().collect();
                out.elsewhere = list(found, "installedElsewhere").filter_map(|path| path.as_str().map(str::to_owned)).collect();
                out.problems.extend(list(found, "errors").take(MOST).map(|one| error(font, &self.without, one)));
                out.stops = !out.problems.is_empty();
                for skipped in list(found, "skipped").take(MOST) {
                    let failed = skipped.get("error").and_then(Value::as_bool).unwrap_or(false);
                    // What stops a font stands among the errors already.
                    if failed && list(found, "errors").next().is_some() {
                        continue;
                    }
                    out.stops |= failed;
                    let reason = sentence(word(skipped, "reason").unwrap_or_default());
                    let row = row(font, failed, None, word(skipped, "instance").unwrap_or_default(), &reason, &reason);
                    out.problems.push(Problem { row, leads: Leads::Nowhere, settles: Settles::Nothing });
                }
            }
        }
        if params.is_some() {
            for name in &self.without {
                let mut row = row(font, false, Some(name), "", "Left out", "");
                row.button = Some("Put Back");
                out.problems.push(Problem { row, leads: Leads::Glyph(name.clone()), settles: Settles::PuttingBack(vec![name.clone()]) });
            }
            if let Some(words) = words {
                let mut row = row(font, false, None, "Features", "Older than the glyphs", &words);
                row.named_by_app = true;
                row.button = Some("Update");
                out.problems.push(Problem { row, leads: Leads::Nowhere, settles: Settles::Updating });
            }
        }
        if let Some(Ok(found)) = answer.as_deref() {
            if !out.empty.is_empty() {
                let row = empty_row(font, out.empty.len());
                out.problems.push(Problem { row, leads: Leads::Empty, settles: Settles::Nothing });
            }
            if !out.marks.is_empty() {
                let row = ProblemRow { leads: true, ..row(font, false, None, "", &marks_words(out.marks.len()), "") };
                out.problems.push(Problem { row, leads: Leads::Marks, settles: Settles::Nothing });
            }
            let (pairs, mut warnings): (Vec<&str>, Vec<&str>) =
                list(found, "warnings").filter_map(Value::as_str).partition(|warning| tells_pairs_left_out(warning) || tells_pairs_apart(warning));
            for lost in [Lost::of(pairs.iter().copied()), Lost::apart(pairs.iter().copied())].into_iter().flatten() {
                let leads = Leads::Kerning(lost.apart, pairs.iter().map(|&warning| warning.to_owned()).collect());
                out.problems.push(Problem { row: kerning_row(font, &lost), leads, settles: Settles::Nothing });
            }
            warnings.sort_by_key(|warning| place(warning));
            for warning in warnings.into_iter().take(MOST) {
                let glyph = named(font, warning);
                // The engine looks at the drawings before it takes the left out ones away.
                if warning.contains(FOLDS) && glyph.is_some_and(|glyph| self.without.contains(glyph)) {
                    continue;
                }
                let Short { name, named_by_app, words } = short(warning);
                let mut row = ProblemRow { named_by_app, ..row(font, false, glyph, &name, &words, &sentence(warning)) };
                let settles = match glyph.filter(|_| warning.contains(FOLDS)) {
                    Some(glyph) => {
                        row.button = Some("Leave Out");
                        Settles::LeavingOut(vec![glyph.to_owned()])
                    }
                    None => Settles::Nothing,
                };
                out.problems.push(Problem { row, leads: about_glyph(glyph), settles });
            }
        }
        out.problems = grouped(font, out.problems);
        out.problems.sort_by_key(|one| (!one.row.bad, place(&one.row.full)));
        // What the fonts do to the hinting stands right under what stops them: it is seen before the export.
        if let Some(Ok(found)) = answer.as_deref() {
            let mut at = out.problems.iter().take_while(|one| one.row.bad).count();
            // With Autohint on, every hinted glyph gets new hinting, changed or not.
            for (key, hinted, one, many) in
                [("lost", false, "Loses its hinting", "Lose their hinting"), ("replaced", true, "Gets new hinting", "All get new hinting")]
            {
                let names: Vec<String> = found
                    .get("hinting")
                    .into_iter()
                    .flat_map(|hinting| list(hinting, key))
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .collect();
                if !names.is_empty() {
                    let words = if names.len() == 1 { one } else { many };
                    out.problems.insert(at, several(font, false, hinted, words, names));
                    at += 1;
                }
            }
        }
        out
    }

    pub(super) fn problems(&mut self, ui: &mut Ui, cx: &Cx<'_>, checked: &Checked) {
        ui.add_space(gap::l());
        // The window has its full height before the check has answered.
        let room = SEEN_ROWS as f32 * size::row(PROBLEM_ROW) + 2.0;
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), room), Sense::hover());
        if checked.problems.is_empty() {
            return;
        }
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(room).id_salt("problems"));
        let rows: Vec<ProblemRow> = checked.problems.iter().map(|one| one.row.clone()).collect();
        match ProblemRows::new(&rows).seen(SEEN_ROWS).show(ui, Drawn::of(cx)) {
            None => {}
            Some(ProblemHit::Open(at)) => self.go_to(ui, cx, checked, at),
            Some(ProblemHit::Button(at)) => match checked.problems.get(at).map(|one| &one.settles) {
                Some(Settles::LeavingOut(names)) => self.without.extend(names.iter().cloned()),
                Some(Settles::PuttingBack(names)) => self.without.retain(|name| !names.contains(name)),
                Some(Settles::Updating) => cx.run("font.features.update", json!({})),
                _ => {}
            },
        }
    }

    /// Goes where the problem in row `at` is about.
    fn go_to(&mut self, ui: &Ui, cx: &Cx<'_>, checked: &Checked, at: usize) {
        let Some(problem) = checked.problems.get(at) else { return };
        let listed = match &problem.leads {
            Leads::Nowhere => return,
            Leads::Glyph(name) => return self.opened.glyph(cx, name),
            Leads::Code(error) => return show_code(ui, cx, error),
            Leads::Empty => cx.font().map(|font| Listed::empty(font, &checked.empty)),
            Leads::Glyphs(title, about, names) => cx.font().map(|font| Listed::glyphs(font, title.clone(), about.clone(), names)),
            Leads::Marks => cx.font().map(|font| Listed::marks(font, &checked.marks)),
            Leads::Kerning(apart, warnings) => {
                let warnings = warnings.iter().map(String::as_str);
                let lost = if *apart { Lost::apart(warnings) } else { Lost::of(warnings) };
                cx.font().zip(lost).map(|(font, lost)| Listed::kerning(font, &lost))
            }
        };
        *self.listed.borrow_mut() = listed;
    }

    /// At the start of the row of the buttons: a turning sign as long as the export is looked at, a red one when something
    /// stops it, which leads to the reason.
    pub(super) fn sign(&mut self, ui: &mut Ui, cx: &Cx<'_>, checked: &Checked) {
        if checked.checking {
            return under_way(ui, "Checking", None);
        }
        let (place, response) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::click());
        let place = Rect::from_center_size(place.center(), vec2(size::ICON, size::ICON));
        if checked.stops {
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Show what stops the export")));
            icons::paint(ui.painter(), place.center(), "error", size::ICON, Look::of(ui).bad);
            if let Some(at) = checked.problems.iter().position(|one| one.row.bad)
                && response.clicked()
                && fresh(ui)
            {
                self.go_to(ui, cx, checked, at);
            }
        }
    }
}
