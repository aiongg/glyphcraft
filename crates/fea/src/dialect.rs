//! Code that fea-rs 1.0.0 refuses, or compiles in another way than feaLib and fea-rs's own later
//! source do (`corpus/fontc`, commit 4504578c), written so that 1.0.0 compiles the same. What the
//! text alone cannot say is put right in the tables it builds (`dialect_tables.rs`).
//!
//! | Code | What is written |
//! |---|---|
//! | `script X;` where X with the default language is in force already | the lookup flags in force again behind the first one, which 1.0.0 clears; `language dflt;` behind a later one, which 1.0.0 passes over without ending the lookup |
//! | `language L;` before any `script` | the script of the first language system before it, where 1.0.0 takes `DFLT` |
//! | `script` or `language` inside a lookup block of a feature | the block ends before the statement and another begins behind it; the last with rules has the block's name |
//! | `language A B exclude_dflt;`, the reference app's several languages in one statement | each language alone, then a tag that stands in for all of them ([`Dialect::languages`]) |
//! | `language L;` a second time in a feature block | a tag that stands in for it, so that it takes the default lookups there are by then |
//! | `lookup L useExtension {` | without the keyword, so that `aalt` and `GDEF` see the rules ([`Dialect::extensions`]) |
//! | `lookup mark {` and `lookup mark;` | the name with a `\` |
//! | a second `# Automatic Code` of a feature | a comment fea-rs does not know |
//! | `sub a by [b];` | `sub a by b;` |
//! | `sub x a' from [b c];` | `sub x a' by .notdef .notdef b c;`, which [`Dialect::alternates`] says to turn into alternates |
//! | `rsub a by b;` | `rsub a' by b;` |
//! | `sub x [a b]' by c;` whose substitutions do not all fit the in-line lookup of an earlier rule | a rule for each glyph (or ligature), for 1.0.0 applies one lookup for all of them |
//!
//! The statements of a file included in a feature block are read without the state of the block.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::alias::Rewrites;
use crate::lift::{Kind, Place, Tok, expand, include_places, next_token, split_range, word};
use crate::resolve::{Loaded, byte_order_mark, skip_comment};
use crate::splice::written;
use crate::{Diagnostic, GlyphOrder, Limits, Severity, Tag};

/// The comment that marks where a feature's generated lookups go.
const MARKER: &str = "# Automatic Code";
/// The names of the parts a lookup block is written as, a number behind it.
const PART: &str = "script_part_";
/// Most tags that stand in for languages: an `x` and three digits to the base 36.
const MAX_LANGUAGE_GROUPS: usize = 36 * 36 * 36;
/// Deepest nesting of named glyph classes that is followed.
const MAX_CLASS_DEPTH: usize = 64;

/// What the tables fea-rs builds from the written code still need.
#[derive(Debug, Default)]
pub(crate) struct Dialect {
    /// The languages each stand-in tag is for.
    pub(crate) languages: HashMap<Tag, Vec<Tag>>,
    /// The names of the lookup blocks with `useExtension`.
    pub(crate) extensions: HashSet<String>,
    /// The code has in-line alternates: one-to-many substitutions that begin with glyph 0 twice.
    pub(crate) alternates: bool,
    /// The parts of lookup blocks that have a name made here, each with the block's own.
    pub(crate) parts: HashMap<String, String>,
}

/// The rewrites of `files` (reached from `root`), and what is left to do in the tables.
pub(crate) fn settle(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits) -> Result<(Rewrites, Dialect), Vec<Diagnostic>> {
    let survey = Survey::new(root, files);
    let mut pass = Pass {
        files,
        order,
        limits,
        survey: &survey,
        classes: HashMap::new(),
        members: limits.class_members,
        sequences: limits.rules,
        room: limits.text_bytes,
        next_part: 0,
        next_language: 0,
        errors: Vec::new(),
        out: Dialect::default(),
    };
    let mut rewrites = Vec::new();
    for (path, text) in files.iter() {
        let edits = pass.file(path, text);
        if !edits.is_empty() {
            rewrites.push((path.clone(), edits));
        }
    }
    if pass.errors.is_empty() { Ok((rewrites, pass.out)) } else { Err(pass.errors) }
}

// ---------------------------------------------------------------------------------------------
// Reading the code

enum Event<'t> {
    /// A [`MARKER`] comment between statements, at this offset.
    Marker(usize),
    Include,
    /// The tokens before an opening brace.
    Open(&'t [Tok]),
    Close,
    /// The tokens between a closing brace and its semicolon.
    Label(&'t [Tok]),
    /// A statement's tokens, and the offset behind its semicolon.
    Statement(&'t [Tok], usize),
}

/// Reads the blocks and statements of `text`. Anonymous blocks are blank by now.
fn walk(text: &str, mut visit: impl FnMut(Event<'_>)) {
    let bytes = text.as_bytes();
    let mut tokens: Vec<Tok> = Vec::new();
    let mut label = false;
    let mut pos = byte_order_mark(text);
    while let Some(tok) = next_token(bytes, pos) {
        if tokens.is_empty() {
            markers(text, pos..tok.start, &mut visit);
        }
        pos = tok.end.max(pos.saturating_add(1));
        match tok.kind {
            Kind::Punct(b'{') => {
                visit(Event::Open(&tokens));
                tokens.clear();
                label = false;
            }
            Kind::Punct(b'}') => {
                visit(Event::Close);
                tokens.clear();
                label = true;
            }
            Kind::Punct(b';') => {
                visit(if label { Event::Label(&tokens) } else { Event::Statement(&tokens, tok.end) });
                tokens.clear();
                label = false;
            }
            Kind::Word if word(text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) => {
                // The path may hold any character.
                let Some(len) = bytes.get(tok.end..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { return };
                pos = tok.end.saturating_add(len).saturating_add(1);
                visit(Event::Include);
            }
            _ => tokens.push(tok),
        }
    }
}

/// The marker comments in `gap`, which holds white space and comments only.
fn markers(text: &str, gap: Range<usize>, visit: &mut impl FnMut(Event<'_>)) {
    let bytes = text.as_bytes();
    let mut at = gap.start;
    while let Some(n) = bytes.get(at..gap.end).and_then(|rest| rest.iter().position(|b| *b == b'#')) {
        let start = at.saturating_add(n);
        if text.get(start..).is_some_and(|comment| comment.starts_with(MARKER)) {
            visit(Event::Marker(start));
        }
        at = skip_comment(bytes, start).max(start.saturating_add(1));
    }
}

/// A language system: its script and language.
pub(crate) type System = (String, String);

/// The `languagesystem` statements of the code: where each stands, in order, with the first system
/// by script and language up to there.
#[derive(Default)]
pub(crate) struct Systems(Vec<(Place, System)>);

impl Systems {
    /// Those of `files`, whose texts stand at `places`.
    pub(crate) fn read(files: &Loaded, places: &HashMap<String, Place>) -> Self {
        let mut found = Vec::new();
        for (path, text) in files.iter().filter(|(_, text)| text.contains("languagesystem")) {
            let mut depth = 0usize;
            walk(text, |event| match event {
                Event::Open(_) => depth = depth.saturating_add(1),
                Event::Close => depth = depth.saturating_sub(1),
                Event::Statement(tokens, _) if depth == 0 => {
                    if let Some((at, system)) = language_system(text, tokens) {
                        found.push((place(places, path, at), system));
                    }
                }
                _ => {}
            });
        }
        found.sort();
        let mut first: Option<System> = None;
        for (_, system) in &mut found {
            if let Some(first) = first.as_ref().filter(|first| **first < *system) {
                system.clone_from(first);
            }
            first = Some(system.clone());
        }
        Self(found)
    }

    /// The first language system, by script and language, that the code declares before `place`: the
    /// one a feature block starts in.
    pub(crate) fn first_before(&self, place: &Place) -> System {
        let before = self.0.partition_point(|(at, _)| at < place);
        let first = before.checked_sub(1).and_then(|i| self.0.get(i));
        first.map_or_else(|| ("DFLT".to_string(), "dflt".to_string()), |(_, system)| system.clone())
    }
}

/// The offset and the language system of a `languagesystem` statement.
fn language_system(text: &str, tokens: &[Tok]) -> Option<(usize, System)> {
    let [keyword, script, language] = tokens else { return None };
    (word(text, *keyword) == "languagesystem").then(|| (keyword.start, (word(text, *script).to_string(), word(text, *language).to_string())))
}

/// Where byte `at` of the file `path` stands in the code.
pub(crate) fn place(places: &HashMap<String, Place>, path: &str, at: usize) -> Place {
    let mut place = places.get(path).cloned().unwrap_or_default();
    place.push(at);
    place
}

/// Where a named glyph class is defined: the file and the bytes of its value.
type ClassPlace = (String, Range<usize>);

/// What the rewrites of one file need to know of all of them.
struct Survey {
    places: HashMap<String, Place>,
    systems: Systems,
    /// The markers behind the first of their feature, by file.
    later_markers: HashMap<String, Vec<usize>>,
    /// The named glyph classes; `None` for one defined more than once.
    classes: HashMap<String, Option<ClassPlace>>,
    /// The language tags in the code.
    tags: HashSet<String>,
    /// The numbers behind [`PART`] in the code.
    parts: HashSet<usize>,
}

impl Survey {
    fn new(root: &str, files: &Loaded) -> Self {
        let places = include_places(root, files);
        let mut survey = Self {
            systems: Systems::read(files, &places),
            places,
            later_markers: HashMap::new(),
            classes: HashMap::new(),
            tags: HashSet::new(),
            parts: HashSet::new(),
        };
        // The markers of each feature: where each stands in the code, and its file and offset.
        let mut marked: HashMap<String, Vec<(Place, String, usize)>> = HashMap::new();
        for (path, text) in files.iter() {
            let numbers = text.split(PART).skip(1);
            survey.parts.extend(numbers.filter_map(|rest| rest.get(..rest.bytes().take_while(u8::is_ascii_digit).count())?.parse::<usize>().ok()));
            let mut depth = 0usize;
            let mut feature = None;
            walk(text, |event| match event {
                Event::Open(tokens) => {
                    if depth == 0 {
                        feature = match tokens {
                            [keyword, tag, ..] if word(text, *keyword) == "feature" => Some(word(text, *tag).to_string()),
                            _ => None,
                        };
                    }
                    depth = depth.saturating_add(1);
                }
                Event::Close => depth = depth.saturating_sub(1),
                Event::Marker(at) => {
                    if let Some(tag) = feature.as_ref().filter(|_| depth == 1) {
                        marked.entry(tag.clone()).or_default().push((place(&survey.places, path, at), path.clone(), at));
                    }
                }
                Event::Statement(tokens, _) => survey.statement(path, text, tokens),
                Event::Include | Event::Label(_) => {}
            });
        }
        for mut places in marked.into_values() {
            places.sort();
            for (_, path, at) in places.into_iter().skip(1) {
                survey.later_markers.entry(path).or_default().push(at);
            }
        }
        survey
    }

    fn statement(&mut self, path: &str, text: &str, tokens: &[Tok]) {
        match tokens {
            [keyword, tags @ ..] if matches!(word(text, *keyword), "language" | "languagesystem") => {
                self.tags.extend(tags.iter().map(|t| word(text, *t).to_string()))
            }
            [name, equals, first, rest @ ..] if equals.is(b'=') && word(text, *name).starts_with('@') => {
                let value = first.start..rest.last().map_or(first.end, |t| t.end);
                self.classes
                    .entry(word(text, *name).to_string())
                    .and_modify(|known| *known = None)
                    .or_insert_with(|| Some((path.to_string(), value)));
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Writing it

struct Pass<'a> {
    files: &'a Loaded,
    order: &'a GlyphOrder,
    limits: &'a Limits,
    survey: &'a Survey,
    /// The glyphs of the named classes looked up so far; `None` for one that cannot be told.
    classes: HashMap<String, Option<Rc<Vec<String>>>>,
    /// How many more glyphs classes may be expanded to.
    members: usize,
    /// How many more glyphs and sequences the in-line substitutions may make something of.
    sequences: usize,
    /// How many more bytes may be added.
    room: usize,
    next_part: usize,
    next_language: usize,
    errors: Vec<Diagnostic>,
    out: Dialect,
}

/// The file being written.
struct File<'a> {
    path: &'a str,
    text: &'a str,
    edits: Vec<Edit>,
    blocks: Vec<Block>,
    /// The state of the open feature block.
    feature: Option<Feature>,
    /// A lookup block that has just closed: the name its label is replaced by, if any.
    closed: Option<Option<String>>,
    /// The in-line substitutions of the contextual lookup so far: what each glyph or ligature
    /// becomes, by the type of the substitution.
    inline: HashMap<(Inline, String), HashSet<String>>,
}

struct Edit {
    range: Range<usize>,
    with: String,
    /// It goes before the other edits at the same place.
    first: bool,
}

enum Block {
    Feature,
    Lookup(Lookup),
    /// `rules`: an `aalt` feature, which holds substitutions.
    Other {
        rules: bool,
    },
}

#[derive(Default)]
struct Lookup {
    label: Option<Tok>,
    extension: bool,
    /// Whether each part between `script` and `language` statements has rules.
    parts: Vec<bool>,
    breaks: Vec<Break>,
}

/// A `script` or `language` statement inside a lookup block, and what goes around it.
struct Break {
    span: Range<usize>,
    before: String,
    after: String,
}

#[derive(Default)]
struct Feature {
    /// The script and language in force; `None` when an included file may have changed them.
    system: Option<System>,
    /// A `script` or `language` statement has set them.
    set: bool,
    /// The `lookupflag` statement in force, empty for none; `None` when it is not known.
    flags: Option<String>,
    /// The languages other than the default one that statements have named.
    named: HashSet<System>,
}

/// The type of an in-line substitution.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Inline {
    Single,
    Multiple,
    Ligature,
}

/// A glyph or glyph class of a rule: its tokens and whether it is marked.
struct Item {
    tokens: Range<usize>,
    marked: bool,
}

/// The glyphs and classes `tokens` consist of; `None` when there is anything else.
fn items(tokens: &[Tok]) -> Option<Vec<Item>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(first) = tokens.get(at) {
        let end = match first.kind {
            Kind::Word => at,
            Kind::Punct(b'[') => at.saturating_add(tokens.get(at..)?.iter().position(|t| t.is(b']'))?),
            _ => return None,
        };
        let end = end.saturating_add(1);
        let marked = tokens.get(end).is_some_and(|t| t.is(b'\''));
        out.push(Item { tokens: at..end, marked });
        at = end.saturating_add(usize::from(marked));
    }
    Some(out)
}

/// `names` as code.
fn joined<'n>(names: impl IntoIterator<Item = &'n String>) -> String {
    names.into_iter().map(|name| name_text(name)).collect::<Vec<_>>().join(" ")
}

fn name_text(name: &str) -> String {
    if name == "NULL" { name.to_string() } else { written(name).trim().to_string() }
}

impl File<'_> {
    fn edit(&mut self, range: Range<usize>, with: impl Into<String>) {
        self.edits.push(Edit { range, with: with.into(), first: false });
    }

    /// Writes the lookup name `label` so that fea-rs does not take it for the keyword.
    fn escape(&mut self, label: Tok) {
        if word(self.text, label) == "mark" {
            self.edit(label.start..label.start, "\\");
        }
    }

    /// The tokens as text, without the comments between them.
    fn source(&self, tokens: &[Tok]) -> String {
        tokens.iter().map(|t| self.text.get(t.start..t.end).unwrap_or("")).collect::<Vec<_>>().join(" ")
    }
}

impl Pass<'_> {
    fn error(&mut self, file: &File<'_>, span: Range<usize>, message: impl Into<String>) {
        if self.errors.len() < self.limits.diagnostics.max(1) {
            self.errors.push(Diagnostic::at(file.path, span, Severity::Error, message));
        }
    }

    /// Whether `bytes` more fit; an error when they do not.
    fn takes(&mut self, file: &File<'_>, span: Range<usize>, bytes: usize) -> bool {
        let Some(room) = self.room.checked_sub(bytes) else {
            self.error(file, span, "the feature code grows too large when its language systems, lookup blocks and in-line rules are written out");
            return false;
        };
        self.room = room;
        true
    }

    /// The edits of one file, in order.
    fn file(&mut self, path: &str, text: &str) -> Vec<(Range<usize>, String)> {
        let mut file = File { path, text, edits: Vec::new(), blocks: Vec::new(), feature: None, closed: None, inline: HashMap::new() };
        for at in self.survey.later_markers.get(path).into_iter().flatten() {
            let at = at.saturating_add(1);
            file.edit(at..at, " ");
        }
        walk(text, |event| match event {
            Event::Marker(_) => {}
            Event::Include => {
                if let Some(feature) = &mut file.feature {
                    (feature.system, feature.flags) = (None, None);
                }
            }
            Event::Open(tokens) => self.open(&mut file, tokens),
            Event::Close => {
                let block = file.blocks.pop();
                file.inline.clear();
                file.closed = match block {
                    Some(Block::Lookup(lookup)) => Some(self.finish_lookup(&mut file, lookup)),
                    _ => None,
                };
                if file.blocks.is_empty() {
                    file.feature = None;
                }
            }
            Event::Label(tokens) => match (file.closed.take(), tokens.first()) {
                (Some(Some(name)), Some(label)) => file.edit(label.start..label.end, name),
                (Some(None), Some(label)) => file.escape(*label),
                _ => {}
            },
            Event::Statement(tokens, end) => self.statement(&mut file, tokens, end),
        });
        let mut edits = file.edits;
        edits.sort_by_key(|e| (e.range.start, !e.first));
        edits.into_iter().map(|e| (e.range, e.with)).collect()
    }

    fn open(&mut self, file: &mut File<'_>, tokens: &[Tok]) {
        let text = file.text;
        let name = |i: usize| tokens.get(i).map_or("", |t| word(text, *t));
        file.inline.clear();
        let block = match (name(0), name(1)) {
            ("feature", "aalt") if file.blocks.is_empty() => Block::Other { rules: true },
            ("feature", "size") if file.blocks.is_empty() => Block::Other { rules: false },
            ("feature", _) if file.blocks.is_empty() => {
                let at = place(&self.survey.places, file.path, tokens.first().map_or(0, |t| t.start));
                let first = self.survey.systems.first_before(&at);
                file.feature = Some(Feature { system: Some(first), flags: Some(String::new()), ..Feature::default() });
                Block::Feature
            }
            ("lookup", label) => {
                let extension = tokens.iter().skip(2).find(|t| word(text, **t) == "useExtension");
                if let Some(keyword) = extension {
                    file.edit(keyword.start..keyword.end, " ".repeat(keyword.end.saturating_sub(keyword.start)));
                    self.out.extensions.insert(label.trim_start_matches('\\').to_string());
                }
                if let Some(label) = tokens.get(1) {
                    file.escape(*label);
                }
                Block::Lookup(Lookup { label: tokens.get(1).copied(), extension: extension.is_some(), parts: vec![false], breaks: Vec::new() })
            }
            _ => Block::Other { rules: false },
        };
        file.blocks.push(block);
    }

    fn statement(&mut self, file: &mut File<'_>, tokens: &[Tok], end: usize) {
        let text = file.text;
        let Some(first) = tokens.first() else { return };
        for pair in tokens.windows(2) {
            if let [keyword, label] = pair
                && word(text, *keyword) == "lookup"
            {
                file.escape(*label);
            }
        }
        match word(text, *first) {
            "script" if file.feature.is_some() => self.script(file, tokens, first.start..end),
            "language" if file.feature.is_some() => self.language(file, tokens, first.start..end),
            "lookupflag" => {
                file.inline.clear();
                let flags = file.source(tokens);
                if let Some(feature) = &mut file.feature {
                    feature.flags = Some(flags);
                }
            }
            "sub" | "substitute" | "rsub" | "reversesub" => {
                note_rule(file);
                if !matches!(file.blocks.last(), None | Some(Block::Other { rules: false })) {
                    self.substitution(file, tokens, end);
                }
            }
            "ignore" => note_rule(file),
            "pos" | "position" | "enum" | "enumerate" => {
                note_rule(file);
                file.inline.clear();
            }
            _ => {}
        }
    }

    // ---- Language systems ----

    /// The `lookupflag` statement in force, to be stated again.
    fn flags_again(&mut self, file: &File<'_>, span: Range<usize>) -> String {
        let flags = file.feature.as_ref().and_then(|f| f.flags.clone()).filter(|f| !f.is_empty());
        match flags {
            Some(flags) if self.takes(file, span, flags.len()) => format!(" {flags};"),
            _ => String::new(),
        }
    }

    fn script(&mut self, file: &mut File<'_>, tokens: &[Tok], span: Range<usize>) {
        let script = tokens.get(1).map_or("", |t| word(file.text, *t)).to_string();
        let Some(feature) = &mut file.feature else { return };
        let current = feature.system.as_ref().map(|(s, language)| *s == script && language == "dflt");
        let set = feature.set;
        if current == Some(false) {
            feature.flags = Some(String::new());
        }
        feature.system = Some((script, "dflt".to_string()));
        feature.set = true;
        let after = match current {
            Some(false) => String::new(),
            Some(true) if !set => self.flags_again(file, span.clone()),
            // Behind an included file this changes nothing when the system is another one.
            Some(true) | None => " language dflt;".to_string(),
        };
        self.system_statement(file, span, String::new(), after);
    }

    fn language(&mut self, file: &mut File<'_>, tokens: &[Tok], span: Range<usize>) {
        let text = file.text;
        let is_tag = |t: &&Tok| !matches!(word(text, **t), "exclude_dflt" | "include_dflt" | "excludeDFLT" | "includeDFLT" | "required");
        let written: Vec<&Tok> = tokens.iter().skip(1).take_while(is_tag).collect();
        let mut languages: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        languages.extend(written.iter().map(|t| word(text, **t)).filter(|l| seen.insert(*l)));
        let (Some(from), Some(to), Some(only)) = (written.first(), written.last(), languages.first().copied()) else { return };
        let tags = from.start..to.end;
        if languages.len() > 1 && seen.contains("dflt") {
            return self.error(file, span, "`dflt` stands alone in a language statement");
        }
        let options = file.source(tokens.get(written.len().saturating_add(1)..).unwrap_or_default());
        let excludes = options.starts_with("exclude");

        let flags = match &file.feature {
            Some(Feature { system: Some((script, _)), set: false, .. }) if script != "DFLT" => self.flags_again(file, span.clone()),
            _ => String::new(),
        };
        let mut before = String::new();
        let Some(feature) = &mut file.feature else { return };
        let script = feature.system.as_ref().map(|(script, _)| script.clone());
        if let Some(script) = script.as_ref().filter(|s| !feature.set && *s != "DFLT") {
            before = format!("script {script};{flags} ");
        }
        feature.set = true;
        let system = |language: &str| script.as_ref().map(|script| (script.clone(), language.to_string()));
        let repeated = only != "dflt" && !excludes && system(only).is_some_and(|s| feature.named.contains(&s));
        let mut in_force = only.to_string();
        if languages.len() > 1 || repeated {
            // Named alone first, a language takes the lookups that go to it because it is declared.
            for &language in &languages {
                if !system(language).is_some_and(|s| feature.named.contains(&s)) {
                    before.push_str(&format!("language {language} {options}; "));
                }
            }
        }
        feature.named.extend(languages.iter().filter(|l| **l != "dflt").filter_map(|l| system(*l)));
        if languages.len() > 1 || repeated {
            if !self.takes(file, span.clone(), before.len()) {
                return;
            }
            let Some(tag) = self.stand_in(&languages) else {
                return self.error(file, span, "the feature code has too many language statements that name a language again or several at once");
            };
            in_force.clone_from(&tag);
            file.edit(tags, tag);
        } else if written.len() > 1 {
            file.edit(tags, only);
        }
        if let Some(feature) = &mut file.feature {
            feature.system = script.map(|script| (script, in_force));
        }
        self.system_statement(file, span, before, String::new());
    }

    /// A tag no language of the code has, to stand in for `languages`.
    fn stand_in(&mut self, languages: &[&str]) -> Option<String> {
        let digit = |n: usize| char::from_digit(u32::try_from(n % 36).unwrap_or(0), 36).unwrap_or('0');
        while self.next_language < MAX_LANGUAGE_GROUPS {
            let n = self.next_language;
            self.next_language = n.saturating_add(1);
            let text: String = ['x', digit(n / 1_296), digit(n / 36), digit(n)].into_iter().collect();
            if self.survey.tags.contains(&text) {
                continue;
            }
            let tag = |text: &str| Tag::new_checked(text.as_bytes()).ok();
            self.out.languages.insert(tag(&text)?, languages.iter().filter_map(|l| tag(*l)).collect());
            return Some(text);
        }
        None
    }

    /// Puts `before` and `after` around a `script` or `language` statement, which ends the part of
    /// the lookup block it is in.
    fn system_statement(&mut self, file: &mut File<'_>, span: Range<usize>, before: String, after: String) {
        file.inline.clear();
        match file.blocks.as_mut_slice() {
            [Block::Feature, Block::Lookup(lookup)] => {
                lookup.breaks.push(Break { span, before, after });
                lookup.parts.push(false);
            }
            [Block::Feature] => {
                if !before.is_empty() {
                    file.edit(span.start..span.start, before);
                }
                if !after.is_empty() {
                    file.edit(span.end..span.end, after);
                }
            }
            _ => {}
        }
    }

    /// Writes a lookup block with `script` or `language` statements as one block for each part
    /// between them. The new name for its label, when the last part does not have the block's.
    fn finish_lookup(&mut self, file: &mut File<'_>, lookup: Lookup) -> Option<String> {
        let label = lookup.label.filter(|_| !lookup.breaks.is_empty())?;
        let own = word(file.text, label).trim_start_matches('\\').to_string();
        let last = lookup.parts.len().saturating_sub(1);
        // A rule that applies the lookup by its name gets its last rules.
        let named = lookup.parts.iter().rposition(|rules| *rules).unwrap_or(last);
        let size = own.len().saturating_add(PART.len()).saturating_add(32);
        if !self.takes(file, label.start..label.end, size.saturating_mul(lookup.breaks.len())) {
            return None;
        }
        let own_text = if own == "mark" { format!("\\{own}") } else { own.clone() };
        let names: Vec<String> =
            (0..lookup.parts.len()).map(|i| if i == named { own_text.clone() } else { self.part(&own, lookup.extension) }).collect();
        let name = |i: usize| names.get(i).map_or("", String::as_str);
        if named != 0 {
            file.edit(label.start..label.end, name(0));
        }
        for (i, Break { span, before, after }) in lookup.breaks.into_iter().enumerate() {
            let ends = format!("}} {}; {before}", name(i));
            let begins = format!("{after} lookup {} {{", name(i.saturating_add(1)));
            file.edits.push(Edit { range: span.start..span.start, with: ends, first: true });
            file.edits.push(Edit { range: span.end..span.end, with: begins, first: true });
        }
        (named != last).then(|| name(last).to_string())
    }

    /// A new name for a part of the lookup block `own`.
    fn part(&mut self, own: &str, extension: bool) -> String {
        while self.survey.parts.contains(&self.next_part) {
            self.next_part = self.next_part.saturating_add(1);
        }
        let name = format!("{PART}{}", self.next_part);
        self.next_part = self.next_part.saturating_add(1);
        if extension {
            self.out.extensions.insert(name.clone());
        }
        self.out.parts.insert(name.clone(), own.to_string());
        name
    }

    // ---- Substitutions ----

    fn substitution(&mut self, file: &mut File<'_>, tokens: &[Tok], end: usize) {
        let text = file.text;
        let at = |keyword: &str| tokens.iter().position(|t| word(text, *t) == keyword);
        let marked = tokens.iter().any(|t| t.is(b'\''));
        let reverse = tokens.first().is_some_and(|t| matches!(word(text, *t), "rsub" | "reversesub"));
        let by = at("by");
        if reverse || !marked {
            file.inline.clear();
        }
        if reverse && !marked {
            // fea-rs asks for the mark where the rule has no context.
            let target = by.and_then(|by| tokens.get(1..by));
            if let (Some(1), Some(last)) = (target.and_then(items).map(|i| i.len()), target.and_then(|t| t.last())) {
                file.edit(last.end..last.end, "'");
            }
        }
        if marked && !reverse {
            if let Some(from) = at("from") {
                return self.alternates(file, tokens, from);
            }
            if let Some(by) = by.filter(|_| at("lookup").is_none())
                && self.separate(file, tokens, by, end)
            {
                return;
            }
        }
        if let Some(by) = by {
            self.single_replacement(file, tokens, by);
        }
    }

    /// `by [b]` as `by b`, for fea-rs replaces a glyph by a glyph only.
    fn single_replacement(&mut self, file: &mut File<'_>, tokens: &[Tok], by: usize) {
        let Some(replacement) = tokens.get(by.saturating_add(1)..) else { return };
        let (Some(first), Some(last)) = (replacement.first(), replacement.last()) else { return };
        let one = items(replacement).is_some_and(|items| items.len() == 1);
        if !one || !(first.is(b'[') || word(file.text, *first).starts_with('@')) {
            return;
        }
        if let Some([glyph]) = self.members(file.text, replacement).as_deref() {
            file.edit(first.start..last.end, format!(" {} ", name_text(glyph)));
        }
    }

    /// An in-line alternate substitution as a one-to-many one.
    fn alternates(&mut self, file: &mut File<'_>, tokens: &[Tok], from: usize) {
        let (Some(keyword), Some(set)) = (tokens.get(from), tokens.get(from.saturating_add(1)..)) else { return };
        let (Some(first), Some(last), Some(notdef)) = (set.first(), set.last(), self.order.names().first()) else { return };
        let Some(glyphs) = self.members(file.text, set).filter(|glyphs| !glyphs.is_empty()) else { return };
        let notdef = name_text(notdef);
        let with = format!("{notdef} {notdef} {}", joined(&glyphs));
        if self.takes(file, keyword.start..last.end, with.len()) {
            file.edit(keyword.start..keyword.end, "by");
            file.edit(first.start..last.end, with);
            self.out.alternates = true;
        }
    }

    /// Writes a contextual rule with an in-line substitution as a rule for each glyph or ligature it
    /// substitutes when one of them becomes something else in an earlier rule of the lookup: fea-rs
    /// then puts them into several lookups and applies the last only. Whether it did.
    fn separate(&mut self, file: &mut File<'_>, tokens: &[Tok], by: usize, end: usize) -> bool {
        let Some((kind, substitutions)) = self.inline_substitutions(file.text, tokens, by) else { return false };
        let differs = |(target, result): &(String, String)| {
            file.inline.get(&(kind, target.clone())).is_some_and(|known| known.iter().any(|other| other != result))
        };
        let separate = substitutions.len() > 1 && substitutions.iter().any(differs);
        for (target, result) in &substitutions {
            file.inline.entry((kind, target.clone())).or_default().insert(result.clone());
        }
        if !separate {
            return false;
        }
        let marks = |t: &Tok| t.is(b'\'');
        let first_mark = tokens.iter().position(marks).unwrap_or(0);
        // The first marked glyph or class begins at the last bracket before its mark, or is one word.
        let begins = match tokens.get(first_mark.saturating_sub(1)) {
            Some(t) if t.is(b']') => tokens.get(..first_mark).and_then(|before| before.iter().rposition(|t| t.is(b'['))),
            _ => first_mark.checked_sub(1),
        };
        let (Some(keyword), Some(begins), Some(last_mark), Some(by)) =
            (tokens.first(), begins.and_then(|i| tokens.get(i)), tokens.iter().rfind(|t| marks(*t)), tokens.get(by))
        else {
            return false;
        };
        let text = file.text;
        let before = text.get(keyword.end..begins.start).unwrap_or_default();
        let after = text.get(last_mark.end..by.start).unwrap_or_default();
        let context = before.len().saturating_add(after.len()).saturating_add(16);
        let size = substitutions
            .iter()
            .fold(0usize, |n, (t, r)| n.saturating_add(context).saturating_add(t.len().saturating_mul(2)).saturating_add(r.len()));
        let span = keyword.start..end;
        if !self.takes(file, span.clone(), size) {
            return true;
        }
        let rules = substitutions.iter().map(|(target, result)| {
            let input = target.split(' ').map(|glyph| format!("{glyph}'")).collect::<Vec<_>>().join(" ");
            format!("sub{before}{input}{after}by {result};")
        });
        let rules = rules.collect::<Vec<_>>().join(" ");
        file.edit(span, rules);
        true
    }

    /// What the in-line substitution of a contextual rule makes of each glyph, or of each sequence
    /// of glyphs for a ligature; `None` when it cannot be told, or is more than fea-rs is given.
    fn inline_substitutions(&mut self, text: &str, tokens: &[Tok], by: usize) -> Option<(Inline, Vec<(String, String)>)> {
        let sequence = tokens.get(1..by)?;
        let output = tokens.get(by.saturating_add(1)..)?;
        let mut targets: Vec<Vec<String>> = Vec::new();
        let sequence_items = items(sequence)?;
        let (from, to) = (sequence_items.iter().position(|i| i.marked)?, sequence_items.iter().rposition(|i| i.marked)?);
        for item in sequence_items.get(from..=to)? {
            // fea-rs refuses an unmarked glyph between marked ones.
            let glyphs = item.marked.then(|| sequence.get(item.tokens.clone())).flatten()?;
            targets.push(self.members(text, glyphs)?);
        }
        let mut results: Vec<Vec<String>> = Vec::new();
        for item in items(output)? {
            results.push(self.members(text, output.get(item.tokens)?)?);
        }
        let sequences = targets.iter().fold(1usize, |n, glyphs| n.saturating_mul(glyphs.len()));
        if sequences > self.limits.rule_sequences || targets.len() > self.limits.ligature_components {
            return None;
        }
        self.sequences = self.sequences.checked_sub(sequences)?;
        match (targets.as_slice(), results.as_slice()) {
            ([], _) | (_, []) => None,
            ([glyphs], results) => {
                if !results.iter().all(|r| r.len() == 1 || r.len() == glyphs.len()) {
                    return None;
                }
                let kind = match results {
                    [one] if one.iter().all(|name| name != "NULL") => Inline::Single,
                    _ => Inline::Multiple,
                };
                let result = |i: usize| joined(results.iter().filter_map(|r| r.get(i).or(r.first())));
                Some((kind, glyphs.iter().enumerate().map(|(i, glyph)| (name_text(glyph), result(i))).collect()))
            }
            (glyphs, [result]) if result.len() == 1 => {
                let mut ligatures = vec![String::new()];
                for class in glyphs {
                    let longer = ligatures.iter().flat_map(|l| class.iter().map(move |glyph| format!("{l} {}", name_text(glyph))));
                    ligatures = longer.collect();
                }
                let result = joined(result);
                Some((Inline::Ligature, ligatures.into_iter().map(|l| (l.trim_start().to_string(), result.clone())).collect()))
            }
            _ => None,
        }
    }

    // ---- Glyph classes ----

    /// The glyphs a glyph, class or class name stands for, in order; `None` when it cannot be told
    /// (a predicate, a class defined twice or not at all).
    fn members(&mut self, text: &str, tokens: &[Tok]) -> Option<Vec<String>> {
        let mut out = Vec::new();
        self.collect(text, tokens, 0, &mut out)?;
        Some(out)
    }

    fn collect(&mut self, text: &str, tokens: &[Tok], depth: usize, out: &mut Vec<String>) -> Option<()> {
        let mut at = 0usize;
        while let Some(tok) = tokens.get(at).copied() {
            at = at.saturating_add(1);
            if tok.is(b'[') || tok.is(b']') {
                continue;
            }
            let name = word(text, tok);
            if name.starts_with('@') {
                let class = self.class(name, depth)?;
                self.members = self.members.checked_sub(class.len())?;
                out.extend(class.iter().cloned());
                continue;
            }
            let bare = name.strip_prefix('\\').unwrap_or(name);
            let cid = bare.len() < name.len() && bare.starts_with(|c: char| c.is_ascii_digit());
            if bare.is_empty() || bare.starts_with(['-', '$']) || cid {
                return None;
            }
            let next = |i: usize| tokens.get(i).map_or("", |t| word(text, *t));
            let range = match next(at) {
                "-" => {
                    let range = expand(bare, next(at.saturating_add(1)).trim_start_matches('\\'));
                    at = at.saturating_add(2);
                    range?
                }
                to if to.len() > 1 && to.starts_with('-') && !self.order.has_name(to) => {
                    at = at.saturating_add(1);
                    expand(bare, to.trim_start_matches('-'))?
                }
                _ if bare.contains('-') && !self.order.has_name(bare) => split_range(self.order, bare)?,
                _ => {
                    self.members = self.members.checked_sub(1)?;
                    out.push(bare.to_string());
                    continue;
                }
            };
            self.members = self.members.checked_sub(range.names.len())?;
            out.extend(range.names);
        }
        Some(())
    }

    /// The glyphs of the class `name`, which the code defines once.
    fn class(&mut self, name: &str, depth: usize) -> Option<Rc<Vec<String>>> {
        if let Some(known) = self.classes.get(name) {
            return known.clone();
        }
        if depth >= MAX_CLASS_DEPTH {
            return None;
        }
        let (files, survey) = (self.files, self.survey);
        let (path, value) = survey.classes.get(name)?.as_ref()?;
        let text = files.get(path)?;
        let mut tokens = Vec::new();
        let mut pos = value.start;
        while let Some(tok) = next_token(text.as_bytes(), pos).filter(|t| t.end <= value.end) {
            pos = tok.end.max(pos.saturating_add(1));
            tokens.push(tok);
        }
        let mut glyphs = Vec::new();
        let glyphs = self.collect(text, &tokens, depth.saturating_add(1), &mut glyphs).map(|()| Rc::new(glyphs));
        self.classes.insert(name.to_string(), glyphs.clone());
        glyphs
    }
}

/// Notes that the part of the lookup block being read has a rule.
fn note_rule(file: &mut File<'_>) {
    if let Some(Block::Lookup(lookup)) = file.blocks.last_mut()
        && let Some(rules) = lookup.parts.last_mut()
    {
        *rules = true;
    }
}
