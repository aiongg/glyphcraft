//! What is wrong with the font for this export, and what settles it.

use std::collections::BTreeSet;

use egui::Ui;
use glyphcraft_kit::engine::lost_kerning::tells_pairs_left_out;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Value, gap, json, plain, sentence};
use glyphcraft_widgets::blocks::{Drawn, ProblemHit, ProblemRow, ProblemRows};
use glyphcraft_widgets::code_place::show_code;

use super::Export;
use super::listed::{Listed, Lost, empty_words, marks_words};

/// The problems that are listed at most.
const MOST: usize = 200;

/// What the engine says about the export as it is chosen now.
#[derive(Default)]
pub struct Checked {
    /// How many fonts it would write; `None` while the export as it is chosen now is still being looked at.
    pub files: Option<usize>,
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
    /// The list of the marks without a place.
    Marks,
    /// The list of the kerning pairs left out, of all these warnings.
    Kerning(Vec<String>),
}

enum Settles {
    Nothing,
    LeavingOut(String),
    PuttingBack(String),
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

/// What a warning of the engine is about where that is no glyph, and what it says in a few words. All of it stands under the
/// pointer.
pub fn short(warning: &str) -> (String, String) {
    let quoted = || warning.split('`').nth(1).unwrap_or_default().to_owned();
    let told = |name: &str, words: &str| (name.to_owned(), words.to_owned());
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
        return (quoted(), "Masters don’t match".to_owned());
    }
    if warning.contains(NOT_IN_FONT) {
        return (quoted(), "Names what the font doesn’t have".to_owned());
    }
    if warning.contains(RENAMED) {
        return told("", "Name changed in the font file");
    }
    if let Some((_, rest)) = warning.split_once("PostScript hint settings (") {
        let about = rest.split_once("): ").map_or(rest, |(_, about)| about);
        let short = if rest.contains("zones.tooTall") { "zone too large".to_owned() } else { head(about) };
        return (String::new(), format!("Hints: {short}"));
    }
    let (about, rest) = subject(warning);
    if about == AUTOHINT || rest.starts_with("the stem analysis failed") || rest.contains("cannot be used for the stem analysis") {
        let name = if about == AUTOHINT { String::new() } else { about };
        return (name, autohint(rest));
    }
    (about, head(rest))
}

const AUTOHINT: &str = "PostScript autohinting";

/// What a warning is about, when it begins with that, and what it says of it: `glyph `x`: why`, `control instructions, line 3: why`.
fn subject(warning: &str) -> (String, &str) {
    const KINDS: [&str; 5] = ["glyph ", "instance ", "master ", "feature ", ""];
    let named = KINDS.iter().find_map(|kind| {
        let (name, rest) = warning.strip_prefix(kind)?.strip_prefix('`')?.split_once('`')?;
        let rest = rest.strip_prefix(": ").or_else(|| rest.strip_prefix(' '))?;
        Some((name.to_owned(), rest))
    });
    if let Some(named) = named {
        return named;
    }
    for (kind, name) in [("control instructions", "Control instructions"), ("feature code", "Features"), (AUTOHINT, AUTOHINT)] {
        if let Some((line, rest)) = warning.strip_prefix(kind).and_then(|rest| rest.split_once(": "))
            && (line.is_empty() || line.starts_with(", line ") || line == " is not possible")
        {
            return (if line.starts_with(',') { format!("{name}{line}") } else { name.to_owned() }, rest);
        }
    }
    (String::new(), warning)
}

/// What the autohinter lacks.
fn autohint(why: &str) -> String {
    let words = [
        ("no horizontal standard stem", "no horizontal stem set"),
        ("no vertical standard stem", "no vertical stem set"),
        ("fewer than 4 BlueValues", "too few alignment zones"),
        ("alignment zones cannot be used", "alignment zones can’t be used"),
        ("standard stems cannot be used", "stem widths can’t be used"),
        ("stem analysis", "zones only"),
    ];
    let found = words.iter().find(|(part, _)| why.contains(part)).map(|(_, words)| (*words).to_owned());
    format!("Autohint: {}", found.unwrap_or_else(|| head(why)))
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
    ProblemRow { leads: true, ..row(font, false, None, "", &lost.words(), "They need glyphs that aren’t exported") }
}

fn about_glyph(glyph: Option<&str>) -> Leads {
    glyph.map_or(Leads::Nowhere, |glyph| Leads::Glyph(glyph.to_owned()))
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
    let name = match kind {
        "axis" => word(error, "axis").unwrap_or_default().to_owned(),
        "file" => word(error, "file").unwrap_or_default().to_owned(),
        "features" if code => {
            let name = error.get("entry").and_then(|entry| word(entry, "name")).filter(|name| !name.is_empty()).unwrap_or("Features");
            error.get("line").and_then(Value::as_u64).map_or_else(|| name.to_owned(), |line| format!("{name}, line {line}"))
        }
        _ => String::new(),
    };
    let mut row = row(font, true, glyph, &name, &words, &full);
    let leads = if glyph.is_none() && code { Leads::Code(error.clone()) } else { about_glyph(glyph) };
    row.leads = !matches!(leads, Leads::Nowhere);
    // One that is left out and still needed is a part of another glyph.
    let settles = match glyph.filter(|glyph| matches!(kind, "incompatible" | "codepoint" | "glyphName" | "glyph") && !without.contains(*glyph)) {
        Some(glyph) => {
            row.button = Some("Leave Out");
            Settles::LeavingOut(glyph.to_owned())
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
                out.problems.push(Problem { row, leads: Leads::Glyph(name.clone()), settles: Settles::PuttingBack(name.clone()) });
            }
            if let Some(words) = words {
                let mut row = row(font, false, None, "Features", "Older than the glyphs", &words);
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
                list(found, "warnings").filter_map(Value::as_str).partition(|warning| tells_pairs_left_out(warning));
            if let Some(lost) = Lost::of(pairs.iter().copied()) {
                let leads = Leads::Kerning(pairs.iter().map(|&warning| warning.to_owned()).collect());
                out.problems.push(Problem { row: kerning_row(font, &lost), leads, settles: Settles::Nothing });
            }
            warnings.sort_by_key(|warning| place(warning));
            for warning in warnings.into_iter().take(MOST) {
                let glyph = named(font, warning);
                // The engine looks at the drawings before it takes the left out ones away.
                if warning.contains(FOLDS) && glyph.is_some_and(|glyph| self.without.contains(glyph)) {
                    continue;
                }
                let (name, words) = short(warning);
                let mut row = row(font, false, glyph, &name, &words, &sentence(warning));
                let settles = match glyph.filter(|_| warning.contains(FOLDS)) {
                    Some(glyph) => {
                        row.button = Some("Leave Out");
                        Settles::LeavingOut(glyph.to_owned())
                    }
                    None => Settles::Nothing,
                };
                out.problems.push(Problem { row, leads: about_glyph(glyph), settles });
            }
        }
        out.problems.sort_by_key(|one| (!one.row.bad, place(&one.row.full)));
        out
    }

    pub(super) fn problems(&mut self, ui: &mut Ui, cx: &Cx<'_>, checked: &Checked) {
        if checked.problems.is_empty() {
            return;
        }
        ui.add_space(gap::l());
        let rows: Vec<ProblemRow> = checked.problems.iter().map(|one| one.row.clone()).collect();
        match ProblemRows::new(&rows).show(ui, Drawn::of(cx)) {
            None => {}
            Some(ProblemHit::Open(at)) => match checked.problems.get(at).map(|one| &one.leads) {
                Some(Leads::Glyph(name)) => self.opened.glyph(cx, name),
                Some(Leads::Code(error)) => show_code(ui, cx, error),
                Some(Leads::Empty) => *self.listed.borrow_mut() = cx.font().map(|font| Listed::empty(font, &checked.empty)),
                Some(Leads::Marks) => *self.listed.borrow_mut() = cx.font().map(|font| Listed::marks(font, &checked.marks)),
                Some(Leads::Kerning(warnings)) => {
                    let lost = Lost::of(warnings.iter().map(String::as_str));
                    *self.listed.borrow_mut() = cx.font().zip(lost).map(|(font, lost)| Listed::kerning(font, &lost));
                }
                _ => {}
            },
            Some(ProblemHit::Button(at)) => match checked.problems.get(at).map(|one| &one.settles) {
                Some(Settles::LeavingOut(name)) => {
                    self.without.insert(name.clone());
                }
                Some(Settles::PuttingBack(name)) => {
                    self.without.remove(name);
                }
                Some(Settles::Updating) => cx.run("font.features.update", json!({})),
                _ => {}
            },
        }
    }
}
