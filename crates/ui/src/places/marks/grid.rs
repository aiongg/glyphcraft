//! The rows and columns of the sheet: letters down, marks across.
//!
//! They come from the font: its letters of one script, and the marks that belong to the script or find a place there. A
//! language narrows them to what it writes, as CLDR lists it. A row may be a letter that carries a mark already; its
//! cells have one more.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::cmd::text_preview_lines::LineText;
use glyphcraft_engine::language_list::Entry;
use glyphcraft_model::glyphdata::sets::Language;
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData};

use super::known::{Known, partner_named};
use super::ready::{apart, general, takes_general};
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;

/// Most rows and columns of a sheet.
const MAX_ROWS: usize = 20_000;
const MAX_COLUMNS: usize = 400;
/// What makes the letters beside it join.
const JOINER: char = '\u{200D}';

/// One letter or mark as it is typed: a character the font may lack, or a glyph.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sign {
    pub code: Option<u32>,
    pub glyph: Option<Arc<str>>,
}

impl Sign {
    pub fn typed(doc: &Doc, code: u32) -> Sign {
        Sign { code: Some(code), glyph: char::from_u32(code).and_then(|c| doc.letter(c)).cloned() }
    }

    pub fn char(&self) -> Option<char> {
        self.code.and_then(char::from_u32)
    }
}

/// How a letter of a script that joins stands in a word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Joint {
    #[default]
    Alone,
    Start,
    Middle,
    End,
}

/// `signs` as a line to lay out. Glyphs that are not typed are asked for by name and stand alone.
pub fn text(signs: &[Sign], joint: Joint) -> LineText {
    let glyphs: Option<Vec<String>> = signs.iter().map(|s| s.glyph.as_ref().map(|g| g.to_string())).collect();
    if signs.iter().any(|s| s.char().is_none())
        && let Some(glyphs) = glyphs
    {
        return LineText::Glyphs(glyphs);
    }
    let mut out = String::new();
    if matches!(joint, Joint::Middle | Joint::End) {
        out.push(JOINER);
    }
    out.extend(signs.iter().filter_map(Sign::char));
    if matches!(joint, Joint::Start | Joint::Middle) {
        out.push(JOINER);
    }
    LineText::Text(out)
}

/// What a sheet is asked to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    /// The id of a language; `None` for all the font has.
    pub language: Option<String>,
    /// The script shown while no language is chosen; the one with the most letters without it.
    pub script: Option<String>,
    /// A person chose the script: it is shown even when no mark goes with it.
    pub chosen: bool,
    /// Capitals, in a script that has them.
    pub upper: bool,
    /// The mark every letter carries already.
    pub first: Option<Sign>,
}

#[derive(Debug, Default)]
pub struct Grid {
    /// A letter, or a letter with the marks it carries already.
    pub rows: Vec<Vec<Sign>>,
    pub columns: Vec<Sign>,
    /// The cells a language writes, by row and column; `None`: every one.
    pub used: Option<HashSet<(usize, usize)>>,
    /// The scripts of the font's letters, the one with the most first.
    pub scripts: Vec<String>,
    pub script: Option<String>,
    /// It has capitals and others.
    pub cases: bool,
    /// Its letters have forms for the places in a word.
    pub joins: bool,
    /// Any letter can carry any of the marks, so that a first one can be chosen for all.
    pub free: bool,
}

impl Grid {
    /// `language` is the one `ask` names, if there is such a language.
    pub fn of(known: &Known, doc: &Doc, ask: &Ask, language: Option<&Language>) -> Grid {
        let mut grid = match language {
            Some(language) => written(known, doc, ask, language),
            None => whole(known, doc, ask),
        };
        let forms = ["init", "medi", "fina"];
        let mut letters = grid.rows.iter().filter_map(|r| r.first()?.glyph.as_ref());
        grid.joins = letters.any(|n| forms.iter().any(|f| known.font.glyph(&format!("{n}.{f}")).is_some()));
        grid
    }

    /// Whether the cell is one to look at. Column 0 is the letter by itself.
    pub fn wants(&self, (row, column): (usize, usize)) -> bool {
        match (&self.used, column.checked_sub(1)) {
            (Some(used), Some(mark)) => used.contains(&(row, mark)),
            _ => row < self.rows.len() && column <= self.columns.len(),
        }
    }

    /// What stands in a cell.
    pub fn signs(&self, (row, column): (usize, usize)) -> Vec<Sign> {
        let mut signs = self.rows.get(row).cloned().unwrap_or_default();
        signs.extend(column.checked_sub(1).and_then(|mark| self.columns.get(mark)).cloned());
        signs
    }

    /// The cell of `signs`, else that of its letter.
    pub fn find(&self, signs: &[Sign]) -> Option<(usize, usize)> {
        let row = |signs: &[Sign]| self.rows.iter().position(|r| r.as_slice() == signs);
        let whole = || {
            let (last, rest) = signs.split_last()?;
            Some((row(rest)?, self.columns.iter().position(|c| c == last)? + 1))
        };
        whole().or_else(|| Some((row(signs)?, 0))).or_else(|| Some((row(signs.get(..1)?)?, 0)))
    }
}

/// How a language is named in what is kept: `latin/de`.
pub fn key(language: &Language) -> String {
    format!("{}/{}", language.script, language.id)
}

fn is_mark(data: &GlyphData, code: u32) -> bool {
    matches!(data.general_category(code), GeneralCategory::Mn | GeneralCategory::Mc | GeneralCategory::Me)
}

/// Puts each letter's rows below it: the letter, then the letter with marks another one goes on.
fn rows(letters: Vec<Sign>, stacked: &HashMap<Sign, BTreeSet<Vec<Sign>>>, first: Option<&Sign>) -> Vec<Vec<Sign>> {
    let mut out = Vec::new();
    for letter in letters {
        if let Some(first) = first {
            out.push(vec![letter, first.clone()]);
            continue;
        }
        let more = stacked.get(&letter).into_iter().flatten().cloned();
        out.push(vec![letter.clone()]);
        out.extend(more);
        if out.len() >= MAX_ROWS {
            break;
        }
    }
    out.truncate(MAX_ROWS);
    out
}

/// The marks of a script, and those no script owns where they are at home and find a place on one of `letters`. The ones
/// that sit nowhere come last.
fn across(known: &Known, script: Option<&str>, letters: &[&str]) -> Vec<Sign> {
    let places: HashSet<Arc<str>> = letters.iter().flat_map(|name| known.places(name)).collect();
    let sits = |name: &str| {
        let own = known.places(name);
        places.iter().any(|at| partner_named(&own, at))
    };
    let mut own: Vec<(bool, Sign)> = Vec::new();
    let mut any: Vec<(bool, Sign)> = Vec::new();
    for entry in known.marks.iter().filter_map(|m| known.order.entry(m)).filter(|e| known.typed_after(&e.name)) {
        let Some(code) = entry.code else { continue };
        let sign = Sign { code: Some(code), glyph: Some(Arc::clone(&entry.name)) };
        let here = sits(&entry.name);
        if general(code) {
            if here {
                any.push((false, sign));
            }
        } else if known.script(&entry.name).as_deref() == script {
            own.push((!here && known.stands_on(&entry.name), sign));
        }
    }
    if own.is_empty() || script.is_some_and(|s| takes_general(&known.data, s)) {
        own.extend(any);
    }
    own.sort();
    own.dedup();
    own.truncate(MAX_COLUMNS);
    own.into_iter().map(|(_, sign)| sign).collect()
}

/// All letters of a script with all its marks.
fn whole(known: &Known, doc: &Doc, ask: &Ask) -> Grid {
    let letters: Vec<_> = known.order.entries.iter().filter(|e| e.code.is_some() && e.kind != Kind::Alternate && known.letter(e)).collect();
    let of: Vec<Option<String>> = letters.iter().map(|e| known.script(&e.name)).collect();
    let mut count: HashMap<&String, usize> = HashMap::new();
    of.iter().flatten().for_each(|s| *count.entry(s).or_default() += 1);
    let mut scripts: Vec<String> = count.keys().map(|s| (*s).clone()).collect();
    scripts.sort_by(|a, b| count.get(b).cmp(&count.get(a)).then_with(|| a.cmp(b)));
    let mut script = ask.script.clone().filter(|s| scripts.contains(s)).or_else(|| scripts.first().cloned());
    let of_script = |script: &Option<String>| {
        let names: Vec<&str> = letters.iter().zip(&of).filter(|(_, s)| *s == script).map(|(e, _)| &*e.name).collect();
        across(known, script.as_deref(), &names)
    };
    let mut columns = of_script(&script);
    if columns.is_empty() && !ask.chosen {
        // The letters one came with take no marks: the first script that does.
        for other in &scripts {
            let theirs = of_script(&Some(other.clone()));
            if !theirs.is_empty() {
                (script, columns) = (Some(other.clone()), theirs);
                break;
            }
        }
    }
    let here = || letters.iter().zip(&of).filter(|(_, s)| **s == script).map(|(e, _)| *e);

    let upper = here().any(|e| e.kind.plain() == Kind::Upper);
    let cases = upper && here().any(|e| e.kind.plain() != Kind::Upper);
    let mut shown: Vec<_> = here().filter(|e| !cases || (e.kind.plain() == Kind::Upper) == ask.upper).collect();
    // Letters without case go by their codes, which follow the alphabet: a font may have them in any order.
    let section = |kind: Kind| known.order.sections.iter().position(|(k, _)| *k == kind);
    shown.sort_by_key(|e| (section(e.kind), e.code.filter(|_| e.kind == Kind::Letter)));

    // Letters with two marks and more that have a code of their own give a row with the marks before the last.
    let mut stacked: HashMap<Sign, BTreeSet<Vec<Sign>>> = HashMap::new();
    for code in known.order.entries.iter().filter_map(|e| e.code) {
        if let Some((_, before)) = apart(&known.data, code).and_then(<[u32]>::split_last)
            && before.len() > 1
        {
            let signs: Vec<Sign> = before.iter().map(|c| Sign::typed(doc, *c)).collect();
            if let Some(letter) = signs.first().filter(|_| signs.iter().all(|s| s.glyph.is_some())) {
                stacked.entry(letter.clone()).or_default().insert(signs);
            }
        }
    }
    let first = ask.first.as_ref().filter(|f| columns.contains(f));
    let letters = shown.iter().filter_map(|e| Some(Sign::typed(doc, e.code?))).collect();
    Grid { rows: rows(letters, &stacked, first), columns, used: None, scripts, script, cases, joins: false, free: true }
}

/// What a language writes.
fn written(known: &Known, doc: &Doc, ask: &Ask, language: &Language) -> Grid {
    let data = &known.data;
    let combined = combinations(data, language);
    let capital = |c: u32| char::from_u32(c).is_some_and(char::is_uppercase);
    let letters: BTreeSet<u32> = plain(data, language).chain(combined.iter().filter_map(|c| c.first().copied())).collect();
    let cases = letters.iter().any(|c| capital(*c)) && letters.iter().any(|c| char::from_u32(*c).is_some_and(char::is_lowercase));
    let shown = |c: u32| !cases || capital(c) == ask.upper;
    let free = free(data, language);
    let combined: Vec<Vec<Sign>> = combined
        .into_iter()
        .filter(|c| c.first().is_some_and(|c| shown(*c)))
        .map(|codes| codes.into_iter().map(|c| Sign::typed(doc, c)).collect())
        .collect();
    let mut columns: Vec<Sign> = combined.iter().filter_map(|c| c.last().cloned()).collect();
    columns.extend(free.iter().map(|c| Sign::typed(doc, *c)));
    columns.sort();
    columns.dedup();
    columns.truncate(MAX_COLUMNS);

    let mut stacked: HashMap<Sign, BTreeSet<Vec<Sign>>> = HashMap::new();
    let mut with: HashSet<&Sign> = HashSet::new();
    for signs in &combined {
        let Some(letter) = signs.first() else { continue };
        with.insert(letter);
        if let Some((_, before)) = signs.split_last()
            && before.len() > 1
        {
            stacked.entry(letter.clone()).or_default().insert(before.to_vec());
        }
    }
    let letters = letters.into_iter().filter(|c| shown(*c)).map(|c| Sign::typed(doc, c)).filter(|s| !free.is_empty() || with.contains(s)).collect();
    let first = ask.first.as_ref().filter(|f| !free.is_empty() && columns.contains(f));
    let mut grid = Grid {
        rows: rows(letters, &stacked, first),
        columns,
        script: Some(language.script.clone()),
        cases,
        free: !free.is_empty(),
        ..Grid::default()
    };
    let mut used: HashSet<(usize, usize)> =
        combined.iter().filter_map(|signs| grid.find(signs)).filter_map(|(r, c)| Some((r, c.checked_sub(1)?))).collect();
    let every: Vec<usize> = grid.columns.iter().enumerate().filter(|(_, s)| s.code.is_some_and(|c| free.contains(&c))).map(|(i, _)| i).collect();
    used.extend((0..grid.rows.len()).flat_map(|row| every.iter().map(move |column| (row, *column))));
    grid.used = Some(used);
    grid
}

/// The letters a language writes, without those that have a mark.
fn plain<'l>(data: &'l GlyphData, language: &'l Language) -> impl Iterator<Item = u32> + 'l {
    use GeneralCategory as G;
    let letter = |category: G| matches!(category, G::Lu | G::Ll | G::Lt | G::Lo);
    language.characters.iter().copied().filter(move |c| letter(data.general_category(*c)) && apart(data, *c).is_none())
}

/// `code` as a letter and its marks, or by itself.
fn taken(data: &GlyphData, code: u32) -> Vec<u32> {
    apart(data, code).map_or_else(|| vec![code], <[u32]>::to_vec)
}

/// The letters with marks a language writes, each taken apart.
fn combinations(data: &GlyphData, language: &Language) -> Vec<Vec<u32>> {
    let single = language.characters.iter().filter_map(|c| apart(data, *c).map(<[u32]>::to_vec));
    let several = language.sequences.iter().map(|s| {
        let mut codes: Vec<u32> = s.chars().flat_map(|c| taken(data, u32::from(c))).collect();
        // `ó` with dots below has its accent before the dots until the marks stand in Unicode's order.
        let class = |c: &u32| data.canonical_combining_class(*c);
        codes.chunk_by_mut(|a, b| class(a) > 0 && class(b) > 0).for_each(|marks| marks.sort_by_key(class));
        codes
    });
    let marked =
        |codes: &Vec<u32>| codes.len() > 1 && codes.first().is_some_and(|c| !is_mark(data, *c)) && codes.iter().skip(1).all(|c| is_mark(data, *c));
    let all: BTreeSet<Vec<u32>> = single.chain(several).filter(marked).collect();
    all.into_iter().collect()
}

/// The marks a language lists by themselves: they go on any letter. A vowel sign with room of its own does too, unless
/// it is only listed with a letter.
fn free(data: &GlyphData, language: &Language) -> BTreeSet<u32> {
    let bound: HashSet<u32> = language.sequences.iter().flat_map(|s| s.chars()).flat_map(|c| taken(data, u32::from(c))).collect();
    let beside = |c: &u32| data.general_category(*c) == GeneralCategory::Mc && !bound.contains(c);
    language.free_marks.iter().copied().chain(language.characters.iter().copied().filter(beside)).collect()
}

/// A language that writes letters with marks.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub key: String,
    pub name: String,
    /// Its name in the language itself; may be empty.
    pub own_name: String,
    /// How many of its characters the font lacks.
    pub lack: usize,
}

/// Those of `all` that write marks: the ones the font has every character of, then the others, by name.
pub fn languages(all: &[Entry], data: &GlyphData, doc: &Doc) -> Rc<Vec<Listed>> {
    let marks = |l: &&Entry| {
        !l.free_marks.is_empty() || !l.sequences.is_empty() || l.characters.iter().any(|c| apart(data, *c).is_some() || is_mark(data, *c))
    };
    let lacks = |c: &&u32| char::from_u32(**c).is_some_and(|c| !c.is_whitespace() && !c.is_control() && doc.letter(c).is_none());
    let mut list: Vec<Listed> = all
        .iter()
        .filter(marks)
        .map(|l| Listed { key: key(l), name: l.name.clone(), own_name: l.own_name.clone(), lack: l.characters.iter().filter(lacks).count() })
        .collect();
    list.sort_by(|a, b| (a.lack > 0).cmp(&(b.lack > 0)).then_with(|| a.name.cmp(&b.name)));
    Rc::new(list)
}
