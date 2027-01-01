//! `glyph.find`: what a field in which one names a glyph lists for the words typed into it.
//!
//! The words are first read as names: characters, glyph names, code points and ranges, with spaces between them. When each
//! of them names a glyph, that is `typed`. Then the glyphs of the font and those of the glyph data are searched, by their
//! names and by what they are in plain words (`small a`, `ligature fi`, `alternate g`). When only the last word names
//! nothing, the search is for that word, and `before` has the glyphs named before it. One word also finds the ideographs
//! that are read so (`yong`, `nagai`, `영`), after the glyphs it describes and before those it is only a part of a word of.
//! `glyph.describe` says the same of glyphs named one by one.

use std::collections::{HashMap, HashSet};

use glyphcraft_features::{registry, rules};
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::{Category, GlyphData, MAX_QUERY_BYTES, items, parse_code_point_name, readings};
use serde_json::{Value, json};

use super::features_compile::snippet_of;
use super::features_rules::{lookup_users, with_sets};
use super::*;
use crate::params::Params;

/// The rows given when nothing is said of it, and the most.
const ROWS: usize = 100;
const MAX_ROWS: usize = 1000;
/// The most glyphs one text may name, ranges included.
const MAX_TYPED: usize = 1000;
/// The most glyphs described at once: as many as a font holds.
const MAX_DESCRIBED: usize = glyphcraft_model::MAX_GLYPHS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "glyph.find",
            "Find Glyphs by Words",
            [],
            None,
            "{query: string (at most 256 bytes), limit?: 1..1000 (default 100), inFont?: bool (default false: also glyphs the font doesn't have)} the glyphs a text names or describes. typed: the glyphs, when every word is a character, a glyph name, a code point (`00E9`, `U+00E9`, `uni00E9`) or a range (`A:Z`), else null. results: the glyphs whose name or description fits, such as `e acute`, `small a`, `ligature fi` or `alternate g`, the closest first; one word also finds the ideographs read so in Mandarin, Cantonese, Japanese or Korean, without tones (`yong`, `nagai`), those in common use first. When only the last word names nothing, the results are for that word and before has the glyphs named before it → {typed: null | [glyph], before: [glyph], results: [glyph], total}, each glyph {name, unicode: hex | null, what: string, when: string (when the font uses a glyph without a code point: the features that give it, else what its name says), inFont}",
            has_doc,
            find
        ),
        cmd!(
            query "glyph.describe",
            "Describe Glyphs",
            [],
            None,
            "{glyphs: [glyph names] (at most 65,535; names the font need not have)} what each glyph is, in plain words, and when the font uses it, as in glyph.find → {glyphs: [{name, unicode: hex | null, what: string, when: string, inFont}]}",
            has_doc,
            describe
        ),
    ]
}

/// Where a font uses the forms with an ending, for the endings in use.
const ENDINGS: &[(&[&str], &str)] = &[
    (&["sc", "smcp"], "in small caps"),
    (&["c2sc"], "in small caps, for capitals"),
    (&["pc", "pcap", "c2pc"], "in petite caps"),
    (&["case"], "beside capitals"),
    (&["init"], "at the start of a word"),
    (&["medi"], "inside a word"),
    (&["fina"], "at the end of a word"),
    (&["isol"], "on its own"),
    (&["sups", "sup", "superior"], "as a superscript"),
    (&["subs", "sinf", "inferior"], "as a subscript"),
    (&["numr"], "above a fraction bar"),
    (&["dnom"], "below a fraction bar"),
    (&["ordn"], "in ordinals"),
    (&["lf", "lnum"], "in lining figures"),
    (&["osf", "onum"], "in old-style figures"),
    (&["tf", "tnum"], "in tabular figures"),
    (&["pnum"], "in proportional figures"),
    (&["tosf"], "in tabular old-style figures"),
    (&["zero"], "with a slashed zero"),
    (&["swsh"], "as a swash"),
    (&["titl"], "in titles"),
    (&["hist"], "in historical text"),
    (&["ornm"], "as an ornament"),
    (&["alt", "salt"], "as an alternate"),
    (&["calt"], "beside certain letters"),
    (&["dlig"], "as an optional ligature"),
    (&["vert", "vrt2"], "in vertical text"),
    (&["half", "hwid"], "at half width"),
    (&["fwid"], "at full width"),
];

/// When a font uses a glyph without a code point, as its name says it; empty where the name says nothing.
fn when(data: &GlyphData, name: &str) -> String {
    if name.starts_with('_') {
        return "as a part of other glyphs".to_owned();
    }
    let (base, endings) = data.split_suffix(name);
    let mut said: Vec<String> = Vec::new();
    for ending in endings.into_iter().flat_map(|endings| endings.split('.')) {
        let numbered = |start: &str| ending.strip_prefix(start).and_then(|number| number.parse::<u8>().ok());
        if let Some((_, words)) = ENDINGS.iter().find(|(own, _)| own.contains(&ending)) {
            said.push((*words).to_owned());
        } else if let Some(number) = numbered("ss") {
            said.push(format!("in stylistic set {number}"));
        } else if let Some(number) = numbered("cv") {
            said.push(format!("as character variant {number}"));
        } else if ending.starts_with("locl") {
            said.push("in certain languages".to_owned());
        }
    }
    if said.is_empty()
        && let Some(parts) = data.split_ligature(base).filter(|parts| parts.len() > 1 && parts.iter().all(|part| !part.is_empty()))
    {
        said.push(format!("for {}", parts.join(" + ")));
    }
    said.join(", ")
}

/// A character's name of the glyph data in plain words: `Small e with acute`, `Greek capital alpha`.
fn plainly(description: &str) -> String {
    if description.starts_with("CJK UNIFIED") {
        return "Ideograph".to_owned();
    }
    let mut out = String::with_capacity(description.len());
    let (mut small, mut capital) = (false, false);
    for (at, word) in description.split_whitespace().enumerate() {
        let word = word.to_lowercase();
        if word == "letter" || (at == 0 && word == "latin") {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        // `e` and `ae` are letters; a longer word is the name of one.
        if capital && !small && word.len() <= 2 && word != "of" {
            out.push_str(&word.to_uppercase());
        } else {
            out.push_str(&word);
        }
        (small, capital) = (word == "small" || (small && word == "capital") || word == "petite", word == "capital");
    }
    first_large(&out)
}

fn first_large(words: &str) -> String {
    let mut rest = words.chars();
    rest.next().map(|first| first.to_uppercase().chain(rest).collect()).unwrap_or_default()
}

/// The components that sit on nodes, by the start of their names: what they are, and other words that find them.
const ON_NODES: &[(&str, &str, &str)] = &[("_corner.", "Corner Component", "serif"), ("_cap.", "Cap Component", "stroke end")];

/// The description of the glyph a form is of, as that of the form: `LATIN SMALL CAPITAL LETTER A` for that of `a.sc`.
fn of_form(description: &str, endings: &str) -> String {
    let has = |own: &[&str]| endings.split('.').any(|ending| own.contains(&ending));
    let kind = if has(&["sc", "smcp", "c2sc"]) {
        "SMALL CAPITAL"
    } else if has(&["pc", "pcap", "c2pc"]) {
        "PETITE CAPITAL"
    } else {
        return description.to_owned();
    };
    let case = ["SMALL ", "CAPITAL "].iter().find_map(|case| description.find(case).map(|at| at..at + case.len() - 1));
    match case.and_then(|case| Some((description.get(..case.start)?, description.get(case.end..)?))) {
        Some((before, after)) => format!("{before}{kind}{after}"),
        None => description.to_owned(),
    }
}

/// The names of the features that give a glyph, for those of `wanted`, in the order of the font's code. Access All Alternates
/// gives every form and says nothing about one.
fn features_with(font: &Font, data: &GlyphData, wanted: &HashSet<&str>) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    if wanted.is_empty() || font.features.features.is_empty() {
        return out;
    }
    let features = &font.features;
    let read = rules::read_all(features);
    let users = lookup_users(&read, features);
    with_sets(font, data, features, &read, |sets| {
        for (entry, all) in &read {
            let Some(snippet) = snippet_of(features, *entry).filter(|snippet| !snippet.disabled) else { continue };
            for rule in all.rules.iter().filter(|rule| !rule.is_off() && !rule.results.is_empty()) {
                let by_lookup = rule.place.lookup.as_ref().and_then(|lookup| users.get(lookup));
                let mut tags: Vec<&String> = rule.place.feature.iter().chain(by_lookup.into_iter().flatten()).filter(|tag| *tag != "aalt").collect();
                tags.dedup();
                if tags.is_empty() {
                    continue;
                }
                let names: Vec<String> = tags.into_iter().map(|tag| feature_name(font, tag)).collect();
                for item in &rule.results {
                    let given = sets.item(*entry, &snippet.code, item);
                    for glyph in given.names.iter().filter(|glyph| wanted.contains(glyph.as_str())) {
                        let own = out.entry(glyph.clone()).or_default();
                        for name in &names {
                            if !own.contains(name) {
                                own.push(name.clone());
                            }
                        }
                    }
                }
            }
        }
    });
    out
}

/// A feature by the name the font gives it, by its registered name, or by its tag.
fn feature_name(font: &Font, tag: &str) -> String {
    let own = font.features.features.iter().filter(|entry| entry.name == tag).flat_map(|entry| &entry.labels).find(|label| !label.value.is_empty());
    let own = own.map(|label| label.value.clone());
    own.or_else(|| registry::lookup(tag).map(|known| known.name.to_owned())).unwrap_or_else(|| tag.to_owned())
}

/// `used by Small Capitals and Swash`: the first two of `features`, and how many more there are.
fn used_by(features: &[String]) -> Option<String> {
    Some(match features {
        [] => return None,
        [one] => format!("used by {one}"),
        [one, two] => format!("used by {one} and {two}"),
        [one, two, rest @ ..] => format!("used by {one}, {two} and {} more", rest.len()),
    })
}

/// Whether nobody can type the glyph: it has no code point, or private ones alone, which say nothing about it.
fn unwritten(codes: &[u32]) -> bool {
    codes.iter().all(|code| matches!(code, 0xE000..=0xF8FF | 0xF_0000..=0x10_FFFF))
}

/// The description of a character, whatever the glyph is called; of a glyph without one, that of its name.
fn description(data: &GlyphData, name: &str, codes: &[u32]) -> Option<String> {
    let of_code = if unwritten(codes) { None } else { data.lookup("", codes).description };
    let words = of_code.filter(|words| !words.value.is_empty()).or_else(|| data.lookup(name, codes).description);
    words.map(|words| words.value).filter(|words| !words.is_empty())
}

/// What a glyph is, for one that may have no description of its own.
fn what(data: &GlyphData, name: &str, codes: &[u32]) -> String {
    if let Some((_, what, _)) = ON_NODES.iter().find(|(start, ..)| name.starts_with(start)) {
        return (*what).to_owned();
    }
    let info = data.lookup(name, codes);
    if let Some(description) = description(data, name, codes) {
        return plainly(&description);
    }
    let (base, endings) = data.split_suffix(name);
    if endings.is_some() && !base.is_empty() && base != name {
        // One step only: a base has no ending any more.
        if let Some(description) = data.lookup(base, &[]).description {
            return plainly(&of_form(&description.value, endings.unwrap_or_default()));
        }
    }
    if base.contains('_') && !base.starts_with('_') {
        let parts = data.split_ligature(base).unwrap_or_default();
        let is_mark = |part: &String| data.lookup(part, &[]).category.is_some_and(|c| c.value == Category::Mark);
        let mut words = parts.iter().map(|part| what(data, part, &[]));
        // A letter with its marks is described by both: `Small a, combining vertical line above`.
        if parts.len() > 1 && !parts.first().is_some_and(is_mark) && parts.iter().skip(1).all(is_mark) {
            let letter = words.next().unwrap_or_default();
            let marks: Vec<String> = words.map(|mark| mark.to_lowercase()).collect();
            return format!("{letter}, {}", marks.join(", "));
        }
        return "Ligature".to_owned();
    }
    if info.script.is_some_and(|script| script.value == "han") && info.category.as_ref().is_some_and(|category| category.value == Category::Letter) {
        return "Ideograph".to_owned();
    }
    info.category.map(|category| first_large(&category.value.as_str().to_lowercase())).unwrap_or_default()
}

/// One word of the search.
struct Term {
    /// In small letters.
    word: String,
    /// The character, when it is one.
    single: Option<char>,
    /// As the first digits of a code point.
    code: Option<String>,
}

impl Term {
    fn new(typed: &str) -> Term {
        let mut chars = typed.chars();
        let single = chars.next().filter(|_| chars.next().is_none());
        let digits = typed.strip_prefix("U+").or_else(|| typed.strip_prefix("u+")).unwrap_or(typed);
        let code = (digits.len() >= 3 && digits.chars().all(|c| c.is_ascii_hexdigit())).then(|| digits.to_ascii_uppercase());
        let word = match typed.to_lowercase().as_str() {
            "uppercase" | "cap" => "capital".to_owned(),
            "lowercase" => "small".to_owned(),
            "umlaut" | "dieresis" => "diaeresis".to_owned(),
            "hacek" | "háček" => "caron".to_owned(),
            word => word.to_owned(),
        };
        Term { word, single, code }
    }

    /// Whether `word` of a description is meant: a letter only as itself, a longer word also by its beginning.
    fn is(&self, word: &str) -> bool {
        self.word == word || (self.word.chars().count() > 1 && word.starts_with(&self.word))
    }
}

/// How well a glyph fits, the best first: the group, then what is left over in it.
type Fit = (u8, u32);

/// A search, prepared once for all glyphs.
struct Search {
    whole: String,
    whole_small: String,
    terms: Vec<Term>,
    /// A capital was typed as a word of its own, as in `E acute`.
    large: bool,
    /// The ideographs read as the one word, each with its place among them.
    read: HashMap<u32, u32>,
}

/// The group of the ideographs found by their reading.
const READ: u8 = 3;

impl Search {
    fn new(typed: &str) -> Search {
        let whole = typed.trim().to_owned();
        let terms: Vec<Term> = whole.split_whitespace().map(Term::new).collect();
        let large = terms.iter().any(|term| term.single.is_some_and(char::is_uppercase));
        let read = if terms.len() == 1 { (0..).zip(readings::read_as(&whole)).map(|(place, code)| (code, place)).collect() } else { HashMap::new() };
        Search { whole_small: whole.to_lowercase(), whole, terms, large, read }
    }

    fn fit(&self, name: &str, description: &str, when: &str, codes: &[u32]) -> Option<Fit> {
        let small = name.to_lowercase();
        if let [term] = self.terms.as_slice() {
            if name == self.whole || term.single.is_some_and(|c| codes.contains(&u32::from(c))) {
                return Some((0, 0));
            }
            if small == self.whole_small {
                return Some((0, 1));
            }
            if let Some(rest) = small.strip_prefix(&self.whole_small) {
                // Forms of the glyph come before others that begin with the same letters.
                let form = u32::from(!rest.starts_with(['.', '_', '-']));
                return Some((1, form + if name.starts_with(&self.whole) { 0 } else { 2 }));
            }
        }
        let words = self.words(&small, description, when);
        // `hang` is the beginning of thousands of `hangul`: where a word is also a reading, it has to stand in the description
        // as it is to come before the ideographs.
        let whole = || self.read.is_empty() || description.split_whitespace().any(|word| word.to_lowercase() == self.whole_small);
        if let Some(left) = words.filter(|_| whole()) {
            return Some((if left == 0 && self.terms.len() > 1 { 0 } else { 2 }, left));
        }
        if let Some(place) = codes.iter().find_map(|code| self.read.get(code)) {
            return Some((READ, *place));
        }
        if let Some(left) = words {
            return Some((4, left));
        }
        // A letter beside other words is meant as itself: `alternate g` is no `kw_alternateletterga`.
        let letters_of_it = |term: &Term| (term.single.is_none() || self.terms.len() == 1) && small.contains(&term.word);
        if self.terms.iter().all(letters_of_it) {
            return Some((5, 0));
        }
        let by_code = |term: &Term| term.code.as_ref().is_some_and(|digits| codes.iter().any(|code| hex(*code).starts_with(digits.as_str())));
        self.terms.iter().all(by_code).then_some((5, 1))
    }

    /// Whether every term is said of the glyph, and how much else is.
    fn words(&self, small_name: &str, description: &str, when: &str) -> Option<u32> {
        let description = description.to_lowercase();
        let (mut left, mut found) = (0, vec![false; self.terms.len()]);
        for word in description.split_whitespace() {
            let mut hit = false;
            for (term, found) in self.terms.iter().zip(&mut found) {
                if term.is(word) {
                    (hit, *found) = (true, true);
                }
            }
            left += match word {
                _ if hit => 0,
                "latin" | "letter" | "with" | "and" | "sign" => 0,
                "small" => u32::from(self.large),
                "capital" => u32::from(!self.large),
                _ => 1,
            };
        }
        // `ligature fi` says all there is to say of f_i, as much as the description of the glyph fi does.
        let joined = small_name.replace('_', "");
        let spelled = small_name.contains('_') && !small_name.starts_with('_') && self.terms.iter().any(|term| term.word == "ligature");
        let spelled = spelled && self.terms.iter().any(|term| term.word == joined);
        for (term, found) in self.terms.iter().zip(&mut found).filter(|(_, found)| !**found) {
            let other = match term.word.as_str() {
                // The forms a font has beside the usual one.
                "alternate" | "alternative" | "variant" => !when.is_empty() && small_name.contains('.'),
                "ligature" => small_name.contains('_') && !small_name.starts_with('_'),
                // `fi` for f_i, `dieresis` for a name with it.
                word if small_name.starts_with('_') && on_nodes(small_name, word) => true,
                word if word.chars().count() > 1 => when.split_whitespace().any(|said| term.is(said)) || small_name.replace('_', "").contains(word),
                _ => false,
            };
            if !other {
                return None;
            }
            *found = true;
            left += u32::from(!(spelled && (term.word == "ligature" || term.word == joined)));
        }
        if !when.is_empty() && !self.terms.iter().any(|term| matches!(term.word.as_str(), "alternate" | "alternative" | "variant" | "ligature")) {
            left += 1;
        }
        Some(left)
    }
}

/// Whether `word`, in small letters, names a corner or cap component. The search reads `cap` as `capital`.
fn on_nodes(name: &str, word: &str) -> bool {
    let word = if word == "capital" { "cap" } else { word };
    let known = ON_NODES.iter().find(|(start, ..)| name.starts_with(start));
    known.is_some_and(|(_, what, others)| what.to_lowercase().split(' ').chain(others.split(' ')).any(|known| known == word))
}

fn hex(code: u32) -> String {
    format!("{code:04X}")
}

/// A glyph a text names.
struct Named {
    name: String,
    code: Option<u32>,
}

/// The font and what is looked up in it again and again.
struct Fonts<'f> {
    font: &'f Font,
    data: &'f GlyphData,
    by_code: HashMap<u32, &'f str>,
}

impl<'f> Fonts<'f> {
    fn new(font: &'f Font, data: &'f GlyphData) -> Fonts<'f> {
        let mut by_code = HashMap::new();
        for glyph in font.glyphs.iter() {
            for code in &glyph.unicodes {
                by_code.entry(*code).or_insert(glyph.name.as_str());
            }
        }
        Fonts { font, data, by_code }
    }

    /// The font's own glyph where it has one for the character, whatever its name.
    fn own(&self, name: String, code: Option<u32>) -> Named {
        if self.font.glyph(&name).is_some() {
            return Named { name, code };
        }
        match code.and_then(|code| self.by_code.get(&code)) {
            Some(own) => Named { name: (*own).to_owned(), code },
            None => Named { name, code },
        }
    }

    /// The glyphs one word names, `in_font` only those of the font; `None` when it names none.
    fn named(&self, word: &str, in_font: bool) -> Option<Vec<Named>> {
        let mut named = self.read(word)?;
        if in_font {
            named.retain(|one| self.font.glyph(&one.name).is_some());
        }
        (!named.is_empty()).then_some(named)
    }

    fn read(&self, word: &str) -> Option<Vec<Named>> {
        self.read_written(word).or_else(|| self.built_as(word))
    }

    /// The font's glyph whose production name is `word`.
    fn built_as(&self, word: &str) -> Option<Vec<Named>> {
        let made = |glyph: &&std::sync::Arc<glyphcraft_model::Glyph>| match &glyph.info.production {
            Some(own) => own.as_str() == word,
            None => self.data.production_name(&glyph.name, &glyph.unicodes) == word,
        };
        let glyph = self.font.glyphs.iter().find(made)?;
        Some(vec![Named { name: glyph.name.to_string(), code: glyph.unicodes.first().copied() }])
    }

    fn read_written(&self, word: &str) -> Option<Vec<Named>> {
        if let Some(glyph) = self.font.glyph(word) {
            return Some(vec![Named { name: word.to_owned(), code: glyph.unicodes.first().copied() }]);
        }
        let digits = ["U+", "u+", "0x", "0X"].iter().find_map(|start| word.strip_prefix(start));
        // `face` and `added` are words, `00e9` is not.
        let bare = || Some(word).filter(|word| (4..=6).contains(&word.len()) && word.bytes().any(|byte| byte.is_ascii_digit()));
        if let Some(code) =
            digits.or_else(bare).and_then(|digits| u32::from_str_radix(digits, 16).ok()).filter(|code| char::from_u32(*code).is_some())
        {
            return Some(vec![self.own(self.data.nice_name(code), Some(code))]);
        }
        let parsed = items::parse(word).ok()?;
        let known = match parsed.first()? {
            items::Item::Character(_) | items::Item::Marked(_) | items::Item::CodePointName(..) | items::Item::Range(..) => true,
            items::Item::Name(name) => self.known(name),
            // One without a name of its own stands for the glyph its parts make.
            items::Item::Recipe(text) => {
                items::sum(self.data, text).is_ok_and(|sum| sum.parts.len() > 1 && sum.parts.iter().all(|part| self.known(part)))
            }
        };
        if !known {
            return None;
        }
        let found = items::resolve(self.data, &parsed, false).ok()?;
        if found.glyphs.is_empty() || found.glyphs.len() > MAX_TYPED {
            return None;
        }
        Some(found.glyphs.into_iter().map(|wanted| self.own(wanted.name, wanted.code_points.first().copied())).collect())
    }

    /// Whether the glyph data knows a name, or its base and its parts.
    fn known(&self, name: &str) -> bool {
        if self.data.contains_name(name) {
            return true;
        }
        let (base, _) = self.data.split_suffix(name);
        let there = |name: &str| self.font.glyph(name).is_some() || self.data.contains_name(name);
        !base.is_empty() && (there(base) || self.data.split_ligature(base).is_some_and(|parts| parts.iter().all(|part| there(part))))
    }

    /// The rows of `list`, each with when the font uses it: as its features say, else as its name does.
    fn rows(&self, list: &[Named]) -> Vec<Value> {
        let no_code = |one: &&Named| self.font.glyph(&one.name).is_some_and(|glyph| unwritten(&glyph.unicodes));
        let wanted: HashSet<&str> = list.iter().filter(no_code).map(|one| one.name.as_str()).collect();
        let features = features_with(self.font, self.data, &wanted);
        list.iter().map(|one| self.row(one, features.get(&one.name).map_or(&[], Vec::as_slice))).collect()
    }

    fn row(&self, named: &Named, features: &[String]) -> Value {
        let glyph = self.font.glyph(&named.name);
        let codes = glyph.map(|glyph| glyph.unicodes.clone()).unwrap_or_else(|| named.code.into_iter().collect());
        json!({
            "name": named.name,
            "unicode": codes.first().map(|code| hex(*code)),
            "what": what(self.data, &named.name, &codes),
            "when": if unwritten(&codes) { used_by(features).unwrap_or_else(|| when(self.data, &named.name)) } else { String::new() },
            "inFont": glyph.is_some(),
        })
    }

    /// The glyphs that fit, the closest first, without those in `but`; those of the font come first in each group.
    fn search(&self, typed: &str, in_font: bool, but: &HashSet<&str>) -> Vec<Named> {
        let search = Search::new(typed);
        if search.terms.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u8, bool, u32, usize, Named)> = Vec::new();
        for glyph in self.font.glyphs.iter().filter(|glyph| !but.contains(glyph.name.as_str())) {
            // An ideograph has no words of its own, and a font can have tens of thousands.
            let plain = parse_code_point_name(&glyph.name).is_some();
            let said = if plain { String::new() } else { described(self.data, &glyph.name, &glyph.unicodes) };
            let when = if plain || !unwritten(&glyph.unicodes) { String::new() } else { when(self.data, &glyph.name) };
            if let Some((group, left)) = search.fit(&glyph.name, &said, &when, &glyph.unicodes) {
                let code = glyph.unicodes.first().copied();
                found.push((group, false, left, glyph.name.len(), Named { name: glyph.name.to_string(), code }));
            }
        }
        if !in_font {
            self.data.each_described(|name, description, code| {
                let there = but.contains(name) || self.font.glyph(name).is_some() || code.is_some_and(|code| self.by_code.contains_key(&code));
                if there {
                    return;
                }
                let codes: &[u32] = code.as_ref().map_or(&[], std::slice::from_ref);
                if let Some((group, left)) = search.fit(name, description.unwrap_or_default(), "", codes) {
                    found.push((group, true, left, name.len(), Named { name: name.to_owned(), code }));
                }
            });
        }
        if !in_font {
            // `each_described` leaves the ideographs out.
            for (code, place) in search.read.iter().filter(|(code, _)| !self.by_code.contains_key(code)) {
                let name = self.data.nice_name(*code);
                if !but.contains(name.as_str()) && self.font.glyph(&name).is_none() {
                    found.push((READ, true, *place, name.len(), Named { name, code: Some(*code) }));
                }
            }
        }
        // Stable: equal ones stay in the order of the font.
        found.sort_by_key(|(group, missing, left, length, _)| (*group, *missing, *left, *length));
        found.into_iter().map(|(.., named)| named).collect()
    }
}

/// The description that is searched: that of the glyph, or of the one it is a form of.
fn described(data: &GlyphData, name: &str, codes: &[u32]) -> String {
    description(data, name, codes)
        .or_else(|| {
            let (base, endings) = data.split_suffix(name);
            endings.and_then(|endings| data.lookup(base, &[]).description.map(|words| of_form(&words.value, endings)))
        })
        .unwrap_or_default()
}

/// The names of the font's ideographs that are read as `word`. A single letter stands for itself only, except a Korean one,
/// which is a whole reading.
pub fn read_in_font(font: &Font, word: &str) -> HashSet<String> {
    let word = word.trim();
    let mut letters = word.chars();
    if letters.next().is_some_and(|first| !('가'..='힣').contains(&first)) && letters.next().is_none() {
        return HashSet::new();
    }
    let codes: HashSet<u32> = readings::read_as(word).into_iter().collect();
    if codes.is_empty() {
        return HashSet::new();
    }
    font.glyphs.iter().filter(|glyph| glyph.unicodes.iter().any(|code| codes.contains(code))).map(|glyph| glyph.name.to_string()).collect()
}

/// The names of the font's glyphs that several words describe, else of those they name.
pub fn in_font(font: &Font, data: &GlyphData, query: &str) -> HashSet<String> {
    if query.len() > MAX_QUERY_BYTES {
        return HashSet::new();
    }
    let fonts = Fonts::new(font, data);
    let mut found = fonts.search(query, true, &HashSet::new());
    if found.is_empty() {
        let read: Option<Vec<Vec<Named>>> = query.split_whitespace().map(|word| fonts.named(word, true)).collect();
        found = read.into_iter().flatten().flatten().collect();
    }
    found.into_iter().map(|one| one.name).collect()
}

fn describe(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.describe", v)?;
    let names = p.strings("glyphs")?;
    if names.len() > MAX_DESCRIBED {
        return Err(p.bad(format!("`glyphs` holds at most {MAX_DESCRIBED} names")));
    }
    let data = s.glyph_data()?;
    let fonts = Fonts::new(s.font()?, &data);
    let list: Vec<Named> = names.into_iter().map(|name| Named { name: name.to_owned(), code: None }).collect();
    Ok(json!({ "glyphs": fonts.rows(&list) }))
}

fn find(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.find", v)?;
    let query = p.str("query")?;
    if query.len() > MAX_QUERY_BYTES {
        return Err(p.bad(format!("`query` must be at most {MAX_QUERY_BYTES} bytes")));
    }
    let max = i64::try_from(MAX_ROWS).unwrap_or(i64::MAX);
    let limit = p.opt_int("limit", 1, max)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(ROWS);
    let in_font = p.bool_or("inFont", false)?;
    let data = s.glyph_data()?;
    let fonts = Fonts::new(s.font()?, &data);

    let words: Vec<&str> = query.split_whitespace().collect();
    let read: Vec<Option<Vec<Named>>> = words.iter().map(|word| fonts.named(word, in_font)).collect();
    let all = !read.is_empty() && read.iter().all(Option::is_some);
    let last = read.last().is_some_and(Option::is_none) && read.len() > 1 && read.iter().rev().skip(1).all(Option::is_some);
    let mut seen = HashSet::new();
    let mut named: Vec<Named> = read.into_iter().flatten().flatten().filter(|one| seen.insert(one.name.clone())).collect();
    named.truncate(MAX_TYPED);

    let but: HashSet<&str> = if all && words.len() == 1 { named.iter().map(|one| one.name.as_str()).collect() } else { HashSet::new() };
    let mut found = fonts.search(query, in_font, &but);
    let mut before = false;
    if found.is_empty()
        && last
        && let Some(word) = words.last()
    {
        before = true;
        found = fonts.search(word, in_font, &but);
    }
    Ok(json!({
        "typed": all.then(|| fonts.rows(&named)),
        "before": if before { fonts.rows(&named) } else { Vec::new() },
        "total": found.len(),
        "results": fonts.rows(found.get(..limit.min(found.len())).unwrap_or_default()),
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The names a query gives: what was typed, and the first of what was found.
    fn asked(query: &str) -> (Vec<String>, Vec<String>) {
        let mut font = Font::new("Test");
        // A new font has the basic Latin letters already.
        for (name, code) in [("eacute", Some(0xE9)), ("acute", Some(0xB4)), ("a.sc", None), ("g.ss01", None), ("f_i", None)] {
            font.add_glyph(name, code.into_iter().collect(), 500.0).unwrap();
        }
        let mut s = Session::new();
        s.push_document(font, None);
        let answer = find(&mut s, &json!({ "query": query, "limit": 5 })).unwrap();
        let names =
            |key: &str| -> Vec<String> { answer[key].as_array().into_iter().flatten().map(|row| row["name"].as_str().unwrap().to_owned()).collect() };
        (names("typed"), names("results"))
    }

    #[test]
    fn characters_names_codes_and_plain_words_find_the_glyph_that_is_meant() {
        // What was typed, the glyphs it names, and the first that is found beside them.
        for (query, typed, first) in [
            ("é", &["eacute"][..], None),
            ("eacute", &["eacute"], None),
            ("00E9", &["eacute"], None),
            ("U+00E9", &["eacute"], None),
            ("e acute", &["e", "acute"], Some("eacute")),
            ("E acute", &["E", "acute"], Some("Eacute")),
            ("small a", &[], Some("a")),
            ("capital a", &[], Some("A")),
            ("ligature fi", &[], Some("f_i")),
            ("alternate g", &[], Some("g.ss01")),
            ("a.sc f_i eacute", &["a.sc", "f_i", "eacute"], None),
            ("a.sc eacu", &[], Some("eacute")),
        ] {
            let (names, found) = asked(query);
            assert_eq!(names, typed, "{query}");
            if first.is_some() {
                assert_eq!(found.first().map(String::as_str), first, "{query}: {found:?}");
            }
        }
    }
}
