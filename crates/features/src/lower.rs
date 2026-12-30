//! The reference's additions to the feature language, rewritten to standard syntax (M8.4;
//! `docs/spec/12-feature-code.md` § 4).
//!
//! Rows: `featureCode.delete`, `.deleteContextual`, `.deleteLowering`, `.standaloneLookup`,
//! `.standaloneRedundant`, `.standaloneLowering`, `.optionalLookupEndName`,
//! `.multipleLanguages`, `.multipleLanguagesCompiler`, `.multipleSubstitutionClasses`,
//! `.multipleSubstitutionSingletons`, `.lookupflagReplaces`, `.emptyLookupflag`; the static
//! half of `featureCode.ifdefVariable` and `.ifndefVariable`.
//!
//! One pass over the text, without recursion, braces and brackets at most
//! [`glyphcraft_fea::MAX_NESTING_DEPTH`] deep. For a static target `#ifdef VARIABLE` blocks are
//! removed and `#ifndef VARIABLE` blocks kept; for the variable target the reverse. Any other
//! symbol, `#else`, a nested block or a stray `#endif` is an error at the directive. A block
//! without `#endif` ends where its enclosing block closes, or at the end of the code. Runs after
//! token expansion.
//!
//! What each extension becomes:
//!
//! | Written | Lowered |
//! |---|---|
//! | `delete g;`, `del g' ctx;` | `sub g by NULL;`, `sub g' ctx by NULL;` |
//! | `lookup n { … };` | `lookup n { … } n;` |
//! | `lookupflag;` | `lookupflag 0;` |
//! | `standalone lookup n { … } n;` in a feature block | the feature block closed before the lookup and reopened after it, with its `script`, `language` and `lookupflag` statements repeated |
//! | the same in a feature block with a `condition`, or with a `language` after the lookup that inherits the rules before it | the lookup moved before the feature block, which stays whole |
//! | `standalone lookup …` outside any block | the keyword dropped |
//! | `sub @A by @B [x];`, `sub @A by @B @One;` | the one-member class written as its glyph, so it repeats |
//! | `language A B C;` and the statements up to the next `script`, `language` or the block's end | the statement and the statements once per tag; a named lookup block is written once and referred to by name after that, and a class definition is written once unless it changes a class, a `markClass` statement always; the rules before a named block are written for every tag before the block is, and the first tag's `language` statement again after them, so the lookups keep their order; each repeat starts under the `condition` and with the lookup flags of the place it repeats, and a repeated reference is followed by the flags its block sets |
//! | a standalone lookup moved before the feature block, when a rule or an included file stands before it in the block | a lookup block without rules in its place, which ends the lookup before it as the block did |
//! | `sub @A by @B @C;` | unchanged: the compiler reads it |
//!
//! A feature entry is lowered with its `feature tag { … } tag;` wrapper: the `standalone`
//! lowering closes and reopens that block, so it needs the tag. Outside every block `standalone`
//! is redundant (a prefix's lookups) and is dropped.
//!
//! An anonymous block's text passes through as it is, whatever its braces and quotes.
//!
//! A one-member class is known from its definition in the same text or in a text lowered before
//! it with the same [`FileState`]; a member with a hyphen is a glyph when the font has it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use glyphcraft_fea::{Diagnostic, MAX_DIAGNOSTICS, MAX_NESTING_DEPTH, Severity, lookup_break};

use crate::source_map::OffsetMap;

/// Most bytes of code one call lowers, and most bytes the lowered text may grow to (the
/// assembled text's cap).
pub const MAX_LOWER_BYTES: usize = 16 << 20;

/// What the texts of one feature file lowered so far leave for the next one: the one-member classes
/// and the language system a feature block starts in.
#[derive(Clone, Debug, Default)]
pub struct FileState {
    /// Class name (with its `@`) to glyph.
    classes: HashMap<String, String>,
    /// The font's glyph names with a hyphen, which would read as ranges without this.
    hyphenated: HashSet<String>,
    /// The first of the `languagesystem` statements by script and language; `None` without any, which
    /// is `DFLT dflt`.
    first_system: Option<(String, String)>,
    breaks: Breaks,
    /// Class name (with its `@`) to its last definition, as lowered.
    definitions: HashMap<String, String>,
}

/// The names of the lookup blocks without rules ([`lookup_break`]) that stand for a standalone lookup
/// the lowering took out of a feature block: without them the rules on both sides could share a
/// lookup, in which only one of them applies to a glyph.
#[derive(Clone, Debug, Default)]
struct Breaks {
    /// More underscores than follow [`BREAK`] anywhere in the code so far.
    underscores: usize,
    written: usize,
}

/// How the names of [`Breaks`] begin.
const BREAK: &str = "gcLookupBreak";

impl Breaks {
    /// Keeps the names out of the way of those in `code`.
    fn avoid(&mut self, code: &str) {
        for (at, _) in code.match_indices(BREAK) {
            let behind = code.as_bytes().get(at.saturating_add(BREAK.len())..).unwrap_or_default();
            let run = behind.iter().take_while(|b| **b == b'_').count();
            self.underscores = self.underscores.max(run.saturating_add(1));
        }
    }

    fn write(&mut self) -> String {
        let name = format!("{BREAK}{}{}", "_".repeat(self.underscores), self.written);
        self.written = self.written.saturating_add(1);
        lookup_break(&name)
    }
}

impl FileState {
    /// For a feature file of a font with `glyphs`.
    pub fn new<'n>(glyphs: impl IntoIterator<Item = &'n str>) -> Self {
        Self {
            classes: HashMap::new(),
            first_system: None,
            breaks: Breaks::default(),
            definitions: HashMap::new(),
            hyphenated: glyphs.into_iter().filter(|g| g.contains('-')).map(str::to_string).collect(),
        }
    }

    /// Notes `code`, another text of the file, whose lookup names the lowered texts must not take.
    pub(crate) fn avoid_names(&mut self, code: &str) {
        self.breaks.avoid(code);
    }
}

/// `code` with the extensions lowered, and the map from the result back to `code`. Diagnostics
/// have no file; their spans are in `code`.
pub fn lower(code: &str, variable: bool) -> Result<(String, OffsetMap), Vec<Diagnostic>> {
    lower_after(code, variable, &mut FileState::default())
}

/// [`lower`] for one text of a feature file: `state` is what the texts before it leave, and gets
/// what `code` adds.
pub fn lower_after(code: &str, variable: bool, state: &mut FileState) -> Result<(String, OffsetMap), Vec<Diagnostic>> {
    if code.len() > MAX_LOWER_BYTES {
        return Err(vec![error(0..0, format!("the feature code is larger than {} MB", MAX_LOWER_BYTES >> 20))]);
    }
    let first_system = state.first_system.clone();
    let (text, map) = Lowering::new(code, variable, state).run()?;
    state.breaks.avoid(&text);
    match split_languages(&text, first_system, &mut state.breaks, &mut state.definitions) {
        Ok(None) => Ok((text, map)),
        Ok(Some((split, split_map))) => Ok((split, OffsetMap::compose(&map, &split_map))),
        Err(found) => Err(found.into_iter().map(|d| Diagnostic { span: map.source_range(d.span.clone()), ..d }).collect()),
    }
}

fn error(span: Range<usize>, message: impl Into<String>) -> Diagnostic {
    Diagnostic::at("", span, Severity::Error, message)
}

// ---------------------------------------------------------------------------------------------
// Tokens

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Str,
    Comment,
    /// The file name of `include( … )`, which may hold any character but `)`.
    Path,
    Punct(u8),
}

#[derive(Clone, Copy, Debug)]
struct Tok {
    kind: Kind,
    start: usize,
    end: usize,
}

impl Tok {
    fn range(self) -> Range<usize> {
        self.start..self.end
    }

    fn is(self, byte: u8) -> bool {
        self.kind == Kind::Punct(byte)
    }
}

const fn is_punct(b: u8) -> bool {
    matches!(b, b'{' | b'}' | b'[' | b']' | b'(' | b')' | b';' | b'\'' | b',' | b'<' | b'>' | b'=')
}

/// The bytes a word goes on over. The code of a large font is a megabyte and is split several times.
static IN_WORD: [bool; 256] = {
    let mut table = [true; 256];
    let mut rest: &mut [bool] = &mut table;
    let mut b = 0u8;
    while let Some((slot, after)) = rest.split_first_mut() {
        *slot = !(b.is_ascii_whitespace() || is_punct(b) || matches!(b, b'#' | b'"'));
        rest = after;
        b = b.wrapping_add(1);
    }
    table
};

fn in_word(b: u8) -> bool {
    IN_WORD.get(usize::from(b)).copied().unwrap_or(true)
}

/// A lexer that is cheap to clone, so the pass can look ahead a statement.
#[derive(Clone)]
struct Lexer<'a> {
    code: &'a str,
    pos: usize,
    /// The last token was the word `include`.
    include: bool,
    /// The last token was the `(` of an include statement.
    path: bool,
}

impl<'a> Lexer<'a> {
    fn new(code: &'a str) -> Self {
        Self { code, pos: 0, include: false, path: false }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.code.as_bytes().get(at).copied()
    }

    fn eat_while(&mut self, keep: impl Fn(u8) -> bool) {
        let rest = self.code.as_bytes().get(self.pos..).unwrap_or_default();
        self.pos += rest.iter().position(|b| !keep(*b)).unwrap_or(rest.len());
    }

    fn text(&self, tok: Tok) -> &'a str {
        self.code.get(tok.range()).unwrap_or("")
    }

    /// Continues at `pos`, a token boundary.
    fn reset(&mut self, pos: usize) {
        self.pos = pos;
        self.include = false;
        self.path = false;
    }

    fn next_tok(&mut self) -> Option<Tok> {
        self.eat_while(|b| b.is_ascii_whitespace());
        let start = self.pos;
        let first = self.byte(start)?;
        if std::mem::take(&mut self.path) && first != b')' {
            self.eat_while(|b| b != b')');
            return Some(Tok { kind: Kind::Path, start, end: self.pos });
        }
        let kind = match first {
            b'#' => {
                self.eat_while(|b| b != b'\n' && b != b'\r');
                Kind::Comment
            }
            b'"' => {
                self.pos += 1;
                self.eat_while(|b| b != b'"');
                if self.byte(self.pos).is_some() {
                    self.pos += 1;
                }
                Kind::Str
            }
            b if is_punct(b) => {
                self.pos += 1;
                Kind::Punct(b)
            }
            _ => {
                self.eat_while(in_word);
                Kind::Word
            }
        };
        let tok = Tok { kind, start, end: self.pos };
        match kind {
            Kind::Comment => {}
            Kind::Punct(b'(') => self.path = std::mem::take(&mut self.include),
            Kind::Word => self.include = self.text(tok) == "include",
            _ => self.include = false,
        }
        Some(tok)
    }

    fn next_significant(&mut self) -> Option<Tok> {
        loop {
            let tok = self.next_tok()?;
            if tok.kind != Kind::Comment {
                return Some(tok);
            }
        }
    }
}

enum Directive<'a> {
    /// `#ifdef` (kept for the variable target) or `#ifndef` (kept for static targets).
    Open {
        keep_if_variable: bool,
        symbol: Option<&'a str>,
    },
    Else,
    Endif,
}

fn directive(comment: &str) -> Option<Directive<'_>> {
    let rest = comment.strip_prefix('#')?;
    let len = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
    let word = rest.get(..len)?;
    let symbol = rest.get(len..).and_then(|tail| tail.split_whitespace().next());
    match word {
        "ifdef" => Some(Directive::Open { keep_if_variable: true, symbol }),
        "ifndef" => Some(Directive::Open { keep_if_variable: false, symbol }),
        "else" | "elif" => Some(Directive::Else),
        "endif" => Some(Directive::Endif),
        _ => None,
    }
}

/// Where the anonymous block starting at `tok` ends: its text is not feature code and passes
/// through as it is. `tried` is set when a block has no end, so the code is searched once.
fn anonymous_end(code: &str, tok: Tok, tried: &mut bool) -> Option<usize> {
    if *tried || tok.kind != Kind::Word || !matches!(code.get(tok.range()), Some("anon" | "anonymous")) {
        return None;
    }
    // A label of that name after a block's closing brace.
    if code.get(tok.end..).is_some_and(|rest| rest.trim_start().starts_with(';')) {
        return None;
    }
    let end = glyphcraft_fea::anonymous_block(code, tok.start).map(|span| span.end);
    *tried = end.is_none();
    end
}

// ---------------------------------------------------------------------------------------------
// Output and its offset map

struct Out<'a> {
    code: &'a str,
    text: String,
    segments: Vec<(Range<usize>, Range<usize>)>,
    /// Input bytes up to here are in `text` or were dropped.
    copied: usize,
    /// Where the current stretch of copied text starts, in the output and in the input.
    run_out: usize,
    run_in: usize,
    changed: bool,
}

impl<'a> Out<'a> {
    fn new(code: &'a str) -> Self {
        Self { code, text: String::with_capacity(code.len()), segments: Vec::new(), copied: 0, run_out: 0, run_in: 0, changed: false }
    }

    fn copy_to(&mut self, pos: usize) {
        if pos > self.copied
            && let Some(s) = self.code.get(self.copied..pos)
        {
            self.text.push_str(s);
            self.copied = pos;
        }
    }

    fn flush(&mut self) {
        if self.text.len() > self.run_out {
            self.segments.push((self.run_out..self.text.len(), self.run_in..self.copied));
        }
    }

    fn restart(&mut self, input: usize) {
        self.copied = self.copied.max(input);
        self.run_out = self.text.len();
        self.run_in = self.copied;
        self.changed = true;
    }

    /// Writes `with` in place of `range` of the input (empty for an insertion).
    fn replace(&mut self, range: Range<usize>, with: &str) {
        self.copy_to(range.start);
        self.flush();
        let start = self.text.len();
        self.text.push_str(with);
        if !with.is_empty() {
            self.segments.push((start..self.text.len(), range.clone()));
        }
        self.restart(range.end);
    }

    /// Copies up to `input` and ends the segment there: the output offset. Nothing written later
    /// shares a segment with what is before it.
    fn cut(&mut self, input: usize) -> usize {
        self.copy_to(input);
        self.flush();
        self.restart(input);
        self.text.len()
    }

    /// Moves the output `ranges` (ascending, each starting and ending at a [`Out::cut`]) to `to`,
    /// an earlier cut, each on lines of its own.
    fn hoist(&mut self, to: usize, ranges: &[Range<usize>]) {
        if ranges.is_empty() || !self.text.is_char_boundary(to) {
            return;
        }
        self.flush();
        let tail = self.text.split_off(to);
        let first = self.segments.partition_point(|(out, _)| out.start < to);
        let segments = self.segments.split_off(first.min(self.segments.len()));
        let mut rest = Vec::with_capacity(ranges.len().saturating_add(1));
        let mut at = to;
        for range in ranges {
            rest.push(at..range.start);
            at = range.end;
        }
        rest.push(at..to.saturating_add(tail.len()));
        for (piece, moved) in ranges.iter().map(|r| (r, true)).chain(rest.iter().map(|r| (r, false))) {
            let start = self.text.len();
            self.text.push_str(tail.get(piece.start.saturating_sub(to)..piece.end.saturating_sub(to)).unwrap_or(""));
            let from = segments.partition_point(|(out, _)| out.start < piece.start);
            for (out, input) in segments.iter().skip(from).take_while(|(out, _)| out.end <= piece.end) {
                let begin = start.saturating_add(out.start.saturating_sub(piece.start));
                self.segments.push((begin..begin.saturating_add(out.len()), input.clone()));
            }
            if moved {
                self.text.push('\n');
            }
        }
        self.restart(self.copied);
    }

    /// Leaves out the input up to `end`.
    fn skip_to(&mut self, end: usize) {
        self.copy_to(self.copied);
        self.flush();
        self.restart(end);
    }

    fn too_long(&self) -> bool {
        self.text.len() > MAX_LOWER_BYTES
    }

    fn finish(mut self) -> (String, OffsetMap) {
        self.copy_to(self.code.len());
        if !self.changed {
            return (self.text, OffsetMap::identity());
        }
        self.flush();
        let mut map = OffsetMap::identity();
        for (output, input) in self.segments {
            map.push(output, input);
        }
        (self.text, map)
    }
}

// ---------------------------------------------------------------------------------------------
// The pass

/// What fea-rs carries from one statement of a feature block to the next, as the statements
/// that set it. A `standalone` split repeats them when it reopens the block.
#[derive(Default)]
struct FeatureState {
    tag: String,
    use_extension: bool,
    /// The script and language in force; of several languages in a statement the first.
    system: (String, String),
    /// The statements that set them: none for the language system the block starts in.
    script: Option<String>,
    language: Option<String>,
    lookupflag: Option<String>,
    /// Where the block starts in the output, when its standalone lookups are moved before it
    /// instead of splitting it ([`hoists_standalone`]).
    hoist_to: Option<usize>,
    /// The output ranges of those lookups.
    hoisted: Vec<Range<usize>>,
}

enum Frame {
    Feature,
    Lookup { name: String, reopen: bool },
    Block,
    Bracket,
}

#[derive(Default)]
enum Pending {
    #[default]
    None,
    Feature {
        tag: Option<String>,
        use_extension: bool,
        hoist_to: Option<usize>,
    },
    Lookup {
        name: Option<String>,
        split: bool,
    },
}

#[derive(Clone, Copy)]
enum RecordKind {
    System,
    Script,
    Language,
    Lookupflag,
}

/// After a block's closing brace: its end name, then `;`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tail {
    None,
    Name,
    Semi,
}

struct Lowering<'a> {
    code: &'a str,
    variable: bool,
    out: Out<'a>,
    errors: Vec<Diagnostic>,
    fatal: bool,
    stack: Vec<Frame>,
    feature: Option<FeatureState>,
    pending: Pending,
    stmt_start: bool,
    tail: Tail,
    /// The text that reopens the feature block after a standalone lookup's closing statement.
    reopen: Option<String>,
    /// `standalone` was lowered by closing the feature; the `lookup` that follows reopens it.
    split_next: bool,
    /// The standalone lookup being moved before its feature: where it starts in the output, and
    /// the feature's flags there.
    hoisting: Option<(usize, Option<String>)>,
    delete_pending: bool,
    /// Inside a `lookupflag` statement; whether it named any flag.
    lookupflag: Option<bool>,
    recording: Option<(RecordKind, Vec<&'a str>)>,
    /// Rewrites planned for the current substitution, last first.
    rewrites: Vec<(Range<usize>, String)>,
    skip_until: usize,
    state: &'a mut FileState,
    /// The brace depth of the open `#ifdef`/`#ifndef` block whose contents are kept.
    open_if: Option<usize>,
}

impl<'a> Lowering<'a> {
    fn new(code: &'a str, variable: bool, state: &'a mut FileState) -> Self {
        Self {
            code,
            variable,
            out: Out::new(code),
            errors: Vec::new(),
            fatal: false,
            stack: Vec::new(),
            feature: None,
            pending: Pending::None,
            stmt_start: true,
            tail: Tail::None,
            reopen: None,
            split_next: false,
            hoisting: None,
            delete_pending: false,
            lookupflag: None,
            recording: None,
            rewrites: Vec::new(),
            skip_until: 0,
            state,
            open_if: None,
        }
    }

    fn text(&self, tok: Tok) -> &'a str {
        self.code.get(tok.range()).unwrap_or("")
    }

    fn error(&mut self, span: Range<usize>, message: impl Into<String>) {
        if self.errors.len() < MAX_DIAGNOSTICS {
            self.errors.push(error(span, message));
        }
    }

    fn replace(&mut self, range: Range<usize>, with: &str) {
        self.out.replace(range.clone(), with);
        if self.out.too_long() && !self.fatal {
            self.fatal = true;
            self.error(range, format!("the feature code grows past {} MB when its syntax extensions are rewritten", MAX_LOWER_BYTES >> 20));
        }
    }

    fn insert(&mut self, at: usize, with: &str) {
        self.replace(at..at, with);
    }

    fn run(mut self) -> Result<(String, OffsetMap), Vec<Diagnostic>> {
        let mut lexer = Lexer::new(self.code);
        let mut no_anonymous = false;
        while !self.fatal {
            let Some(tok) = lexer.next_tok() else { break };
            if tok.start < self.skip_until {
                continue;
            }
            if self.stmt_start
                && self.stack.is_empty()
                && let Some(end) = anonymous_end(self.code, tok, &mut no_anonymous)
            {
                lexer.reset(end);
            } else if tok.kind == Kind::Comment {
                self.comment(tok, &mut lexer);
            } else {
                self.significant(tok, &lexer);
            }
        }
        self.end_standalone(self.code.len());
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        Ok(self.out.finish())
    }

    fn comment(&mut self, tok: Tok, lexer: &mut Lexer<'a>) {
        let Some(found) = directive(self.text(tok)) else { return };
        match found {
            Directive::Open { keep_if_variable, symbol } => {
                if symbol != Some("VARIABLE") {
                    self.error(tok.range(), "`#ifdef` and `#ifndef` take only the symbol VARIABLE");
                } else if self.open_if.is_some() {
                    self.error(tok.range(), "`#ifdef` and `#ifndef` blocks cannot be nested");
                } else if keep_if_variable == self.variable {
                    self.open_if = Some(self.stack.len());
                } else {
                    self.remove_block(tok, lexer);
                }
            }
            Directive::Else => self.error(
                tok.range(),
                "`#else` is not supported: end the block with `#endif` and write the other branch in its own `#ifdef VARIABLE` or `#ifndef VARIABLE` block",
            ),
            Directive::Endif => {
                if self.open_if.take().is_none() {
                    self.error(tok.range(), "`#endif` without an opening `#ifdef VARIABLE` or `#ifndef VARIABLE`");
                }
            }
        }
    }

    /// Drops a block that does not apply to this target: from its directive through `#endif`,
    /// or up to the brace that closes the enclosing block, or to the end of the code.
    fn remove_block(&mut self, open: Tok, lexer: &mut Lexer<'a>) {
        let mut scan = lexer.clone();
        let mut depth = 0usize;
        let mut end = self.code.len();
        while let Some(tok) = scan.next_tok() {
            match tok.kind {
                Kind::Comment => match directive(self.text(tok)) {
                    Some(Directive::Endif) => {
                        end = tok.end;
                        break;
                    }
                    Some(Directive::Open { .. }) => self.error(tok.range(), "`#ifdef` and `#ifndef` blocks cannot be nested"),
                    Some(Directive::Else) => self.error(tok.range(), "`#else` is not supported"),
                    None => {}
                },
                Kind::Punct(b'{') => depth = depth.saturating_add(1),
                Kind::Punct(b'}') => {
                    if depth == 0 {
                        end = tok.start;
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        self.out.copy_to(open.start);
        self.out.skip_to(end);
        lexer.reset(end);
    }

    fn significant(&mut self, tok: Tok, lexer: &Lexer<'a>) {
        if self.rewrites.last().is_some_and(|(range, _)| range.start == tok.start) {
            if let Some((range, with)) = self.rewrites.pop() {
                self.skip_until = range.end;
                self.replace(range, &with);
            }
            return;
        }
        if self.tail != Tail::None && !tok.is(b';') {
            if self.tail == Tail::Name && tok.kind == Kind::Word {
                self.tail = Tail::Semi;
                return;
            }
            self.tail = Tail::None;
            self.end_standalone(tok.start);
        }
        match tok.kind {
            Kind::Punct(b';') => self.semicolon(tok),
            Kind::Punct(b'{') => self.open_brace(tok),
            Kind::Punct(b'}') => self.close_brace(tok, lexer),
            Kind::Punct(b'[') => {
                if self.push(Frame::Bracket, tok) {
                    self.note(tok);
                }
            }
            Kind::Punct(b']') => {
                if matches!(self.stack.last(), Some(Frame::Bracket)) {
                    self.stack.pop();
                }
                self.note(tok);
            }
            Kind::Word if self.stmt_start => self.statement(tok, lexer),
            _ => self.note(tok),
        }
    }

    fn push(&mut self, frame: Frame, tok: Tok) -> bool {
        if self.stack.len() >= MAX_NESTING_DEPTH {
            self.error(tok.range(), format!("braces and brackets are nested more than {MAX_NESTING_DEPTH} deep"));
            self.fatal = true;
            return false;
        }
        self.stack.push(frame);
        true
    }

    /// A token inside a statement.
    fn note(&mut self, tok: Tok) {
        self.stmt_start = false;
        let text = self.text(tok);
        if let Some((_, words)) = &mut self.recording {
            words.push(text);
        }
        if let Some(named) = &mut self.lookupflag {
            *named = true;
        }
        if tok.kind != Kind::Word {
            return;
        }
        match &mut self.pending {
            Pending::Feature { tag, use_extension, .. } => {
                if tag.is_none() {
                    *tag = Some(text.to_string());
                } else if text == "useExtension" {
                    *use_extension = true;
                }
            }
            Pending::Lookup { name, .. } => {
                if name.is_none() {
                    *name = Some(text.to_string());
                }
            }
            Pending::None => {}
        }
    }

    /// The first word of a statement.
    fn statement(&mut self, tok: Tok, lexer: &Lexer<'a>) {
        self.stmt_start = false;
        let text = self.text(tok);
        // Also in a lookup block: what is behind the statement goes on in a lookup of its own.
        let in_feature_block = self.feature.is_some() && matches!(self.stack.last(), Some(Frame::Feature | Frame::Lookup { .. }));
        match text {
            "feature" => {
                let hoist_to = (self.stack.is_empty() && hoists_standalone(lexer)).then(|| self.out.cut(tok.start));
                self.pending = Pending::Feature { tag: None, use_extension: false, hoist_to };
            }
            "lookup" => self.pending = Pending::Lookup { name: None, split: std::mem::take(&mut self.split_next) },
            "standalone" => self.standalone(tok, lexer),
            "delete" | "del" => self.delete(tok, lexer),
            "lookupflag" => {
                self.lookupflag = Some(false);
                if self.feature.is_some() {
                    self.recording = Some((RecordKind::Lookupflag, vec![text]));
                }
            }
            "languagesystem" if self.stack.is_empty() => self.recording = Some((RecordKind::System, vec![text])),
            "script" if in_feature_block => self.recording = Some((RecordKind::Script, vec![text])),
            "language" if in_feature_block => self.recording = Some((RecordKind::Language, vec![text])),
            "sub" | "substitute" => self.plan_singletons(lexer),
            name if name.starts_with('@') => self.class_definition(name, lexer),
            _ => {}
        }
    }

    fn standalone(&mut self, tok: Tok, lexer: &Lexer<'a>) {
        let mut peek = lexer.clone();
        let words: Vec<Option<Tok>> = (0..4).map(|_| peek.next_significant()).collect();
        let word = |i: usize| words.get(i).copied().flatten();
        let is_word = |t: Option<Tok>, w: &str| t.is_some_and(|t| t.kind == Kind::Word && self.text(t) == w);
        let block = word(1).is_some_and(|t| t.kind == Kind::Word)
            && (word(2).is_some_and(|t| t.is(b'{')) || (is_word(word(2), "useExtension") && word(3).is_some_and(|t| t.is(b'{'))));
        let Some(lookup) = word(0).filter(|t| is_word(Some(*t), "lookup") && block) else {
            self.error(tok.range(), "`standalone` must come before a lookup block: `standalone lookup name { … } name;`");
            return;
        };
        match (&self.feature, self.stack.last()) {
            (Some(feature), Some(Frame::Feature)) if feature.hoist_to.is_some() => {
                let flags = feature.lookupflag.clone();
                self.replace(tok.start..lookup.start, "");
                self.hoisting = Some((self.out.cut(lookup.start), flags));
                self.split_next = true;
            }
            (Some(feature), Some(Frame::Feature)) => {
                let close = format!("}} {};\n", feature.tag);
                self.replace(tok.start..lookup.start, &close);
                self.split_next = true;
            }
            (_, None) => self.replace(tok.start..lookup.start, ""),
            _ => self.error(tok.range(), "a standalone lookup belongs directly in a feature block, or outside every block"),
        }
        self.stmt_start = true;
    }

    /// After a standalone lookup's closing statement, which ends at `at`: reopens the feature
    /// block, or notes the lookup for the move before it.
    fn end_standalone(&mut self, at: usize) {
        if let Some(reopen) = self.reopen.take() {
            self.insert(at, &reopen);
        }
        if self.split_next || matches!(self.stack.last(), Some(Frame::Lookup { .. })) {
            return;
        }
        let Some((from, flags)) = self.hoisting.take() else { return };
        let to = self.out.cut(at);
        let Some(feature) = &mut self.feature else { return };
        feature.hoisted.push(from..to);
        let now = feature.lookupflag.clone().filter(|now| Some(now) != flags.as_ref());
        self.insert(at, TAKEN);
        // Flags the lookup set stay in effect after it.
        if let Some(now) = now {
            self.insert(at, &format!(" {now}"));
        }
    }

    fn delete(&mut self, tok: Tok, lexer: &Lexer<'a>) {
        let mut peek = lexer.clone();
        if peek.next_significant().is_none_or(|t| t.is(b';') || t.is(b'{') || t.is(b'}')) {
            self.error(tok.range(), "`delete` needs the glyph to remove: `delete glyph;` or `delete glyph' context;`");
            return;
        }
        self.replace(tok.range(), "sub");
        self.delete_pending = true;
    }

    /// Records `@Name = [glyph];`, so a multiple substitution can repeat the glyph.
    fn class_definition(&mut self, name: &'a str, lexer: &Lexer<'a>) {
        let mut peek = lexer.clone();
        if !peek.next_significant().is_some_and(|t| t.is(b'=')) {
            return;
        }
        let toks: Vec<Option<Tok>> = (0..4).map(|_| peek.next_significant()).collect();
        let member = match toks.as_slice() {
            [Some(open), Some(member), Some(close), Some(semi)] if open.is(b'[') && close.is(b']') && semi.is(b';') => Some(*member),
            [Some(alias), Some(semi), ..] if semi.is(b';') && self.text(*alias).starts_with('@') => Some(*alias),
            _ => None,
        };
        match member.and_then(|m| self.single_member(m)) {
            Some(glyph) => self.state.classes.insert(name.to_string(), glyph),
            None => self.state.classes.remove(name),
        };
    }

    /// The glyph `member` stands for: a glyph name, or a class known to have one member.
    fn single_member(&self, member: Tok) -> Option<String> {
        let text = self.text(member);
        match member.kind {
            Kind::Word if text.starts_with('@') => self.state.classes.get(text).cloned(),
            Kind::Word => Some(text.to_string()).filter(|g| single_glyph(g) || self.state.hyphenated.contains(g)),
            _ => None,
        }
    }

    /// In a one-to-many substitution, plans a rewrite of each one-member class after `by` to its
    /// glyph, which the compiler repeats for every member of the other classes.
    fn plan_singletons(&mut self, lexer: &Lexer<'a>) {
        enum Item {
            Other,
            Class(Tok),
            Group { range: Range<usize>, first: Option<Tok>, count: usize },
        }
        let mut peek = lexer.clone();
        let mut after_by = false;
        let mut depth = 0usize;
        let mut items: Vec<Item> = Vec::new();
        let mut group: Option<(usize, Option<Tok>, usize)> = None;
        while let Some(tok) = peek.next_significant() {
            if tok.is(b';') || tok.is(b'{') || tok.is(b'}') {
                break;
            }
            match tok.kind {
                Kind::Punct(b'[') => {
                    if depth == 0 {
                        group = Some((tok.start, None, 0));
                    }
                    depth = depth.saturating_add(1);
                }
                Kind::Punct(b']') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0
                        && after_by
                        && let Some((start, first, count)) = group.take()
                    {
                        items.push(Item::Group { range: start..tok.end, first, count });
                    }
                }
                _ if depth > 0 => {
                    if let Some((_, first, count)) = &mut group {
                        first.get_or_insert(tok);
                        *count = count.saturating_add(1);
                    }
                }
                Kind::Word if !after_by => after_by = self.text(tok) == "by",
                Kind::Word if self.text(tok).starts_with('@') => items.push(Item::Class(tok)),
                _ if after_by => items.push(Item::Other),
                _ => {}
            }
        }
        if items.len() < 2 {
            return;
        }
        let mut rewrites = Vec::new();
        for item in items {
            let (range, member) = match item {
                Item::Class(tok) => (tok.range(), Some(tok)),
                Item::Group { range, first, count: 1 } => (range, first),
                _ => continue,
            };
            if let Some(glyph) = member.and_then(|m| self.single_member(m)) {
                rewrites.push((range, glyph));
            }
        }
        rewrites.reverse();
        self.rewrites = rewrites;
    }

    fn end_statement(&mut self) {
        self.pending = Pending::None;
        self.stmt_start = true;
        self.delete_pending = false;
        self.lookupflag = None;
        self.recording = None;
        self.rewrites.clear();
    }

    fn semicolon(&mut self, tok: Tok) {
        if self.delete_pending {
            self.insert(tok.start, " by NULL");
        }
        if self.lookupflag == Some(false) {
            self.insert(tok.start, " 0");
            if let Some((_, words)) = &mut self.recording {
                words.push("0");
            }
        }
        if let Some((kind, words)) = self.recording.take() {
            self.record(kind, &words);
        }
        self.end_statement();
        if self.tail != Tail::None {
            self.tail = Tail::None;
            self.end_standalone(tok.end);
        }
    }

    fn record(&mut self, kind: RecordKind, words: &[&str]) {
        let tag = |i: usize| words.get(i).map(|w| tag_text(w)).unwrap_or_default();
        if let RecordKind::System = kind {
            let system = (tag(1), tag(2));
            if self.state.first_system.as_ref().is_none_or(|first| system < *first) {
                self.state.first_system = Some(system);
            }
            return;
        }
        let Some(feature) = &mut self.feature else { return };
        let statement = format!("{};", words.join(" "));
        match kind {
            RecordKind::Script => {
                // A script statement clears the lookup flags, but not one that names the script in
                // force with the default language.
                let system = (tag(1), "dflt".to_string());
                if feature.system != system {
                    feature.lookupflag = None;
                }
                feature.system = system;
                feature.script = Some(statement);
                feature.language = None;
            }
            RecordKind::Language => {
                feature.system.1 = tag(1);
                feature.language = Some(statement);
            }
            RecordKind::System => {}
            RecordKind::Lookupflag => feature.lookupflag = Some(statement),
        }
    }

    fn open_brace(&mut self, tok: Tok) {
        let frame = match std::mem::take(&mut self.pending) {
            Pending::Feature { tag: Some(tag), use_extension, hoist_to } => {
                let system = self.state.first_system.clone().unwrap_or_else(|| ("DFLT".to_string(), "dflt".to_string()));
                self.feature = Some(FeatureState { tag, use_extension, system, hoist_to, ..FeatureState::default() });
                Frame::Feature
            }
            Pending::Lookup { name: Some(name), split } => {
                // Inside a feature block a lookup starts with the block's flags; at the top
                // level with none, so the split lookup states them.
                if split && let Some(flags) = self.feature.as_ref().and_then(|f| f.lookupflag.clone()) {
                    self.insert(tok.end, &format!(" {flags}"));
                }
                Frame::Lookup { name, reopen: split }
            }
            _ => Frame::Block,
        };
        self.push(frame, tok);
        self.end_statement();
    }

    fn close_brace(&mut self, tok: Tok, lexer: &Lexer<'a>) {
        while matches!(self.stack.last(), Some(Frame::Bracket)) {
            self.stack.pop();
        }
        match self.stack.pop() {
            Some(Frame::Feature) => {
                if let Some(FeatureState { hoist_to: Some(to), hoisted, .. }) = self.feature.take() {
                    self.out.cut(tok.start);
                    self.out.hoist(to, &hoisted);
                }
                self.tail = Tail::Name;
            }
            Some(Frame::Lookup { name, reopen }) => {
                let mut peek = lexer.clone();
                if peek.next_significant().is_some_and(|t| t.is(b';')) {
                    self.insert(tok.end, &format!(" {name}"));
                }
                if reopen && self.hoisting.is_none() {
                    self.reopen = Some(self.reopen_text());
                }
                self.tail = Tail::Name;
            }
            Some(Frame::Block) => self.tail = Tail::Name,
            Some(Frame::Bracket) | None => {}
        }
        if self.open_if.is_some_and(|depth| depth > self.stack.len()) {
            self.open_if = None;
        }
        self.end_statement();
    }

    fn reopen_text(&self) -> String {
        let Some(feature) = &self.feature else { return String::new() };
        let mut text = format!("\nfeature {}{} {{", feature.tag, if feature.use_extension { " useExtension" } else { "" });
        for statement in [&feature.script, &feature.language, &feature.lookupflag].into_iter().flatten() {
            text.push(' ');
            text.push_str(statement);
        }
        text
    }
}

/// What the first pass leaves in a feature block where it took a standalone lookup out, for the second
/// to take away again ([`split_languages`]). As written code the first pass refuses it.
const TAKEN: &str = "standalone;";

/// Whether the feature block after `lexer` (which has read the word `feature`) needs its
/// standalone lookups moved before it: splitting the block at the lookup would take the rules
/// before it away from a `language` after it that inherits them, and keep `condition` regions
/// on the two sides from being combined.
fn hoists_standalone(lexer: &Lexer<'_>) -> bool {
    let mut scan = lexer.clone();
    loop {
        match scan.next_significant() {
            Some(t) if t.is(b'{') => break,
            Some(t) if t.is(b';') || t.is(b'}') => return false,
            Some(_) => {}
            None => return false,
        }
    }
    let (mut depth, mut start) = (0usize, true);
    let (mut standalone, mut condition, mut inherits) = (false, false, false);
    while let Some(tok) = scan.next_significant() {
        match tok.kind {
            Kind::Punct(b'{') => {
                depth = depth.saturating_add(1);
                start = true;
            }
            Kind::Punct(b'}') if depth == 0 => break,
            Kind::Punct(b'}') => {
                depth -= 1;
                // The name after a closing brace is no statement.
                start = false;
            }
            Kind::Punct(b';') => start = true,
            Kind::Word if start => {
                start = false;
                match scan.text(tok) {
                    "standalone" if depth == 0 => standalone = true,
                    "condition" if depth == 0 => condition = true,
                    "language" if depth == 0 && standalone => {
                        let mut ahead = scan.clone();
                        let words: Vec<&str> = std::iter::from_fn(|| ahead.next_significant().filter(|t| t.kind == Kind::Word))
                            .take(MAX_LANGUAGE_WORDS)
                            .map(|t| scan.text(t))
                            .collect();
                        inherits |= words != ["dflt"] && !words.iter().any(|w| matches!(*w, "exclude_dflt" | "excludeDFLT"));
                    }
                    _ => {}
                }
            }
            _ => start = false,
        }
    }
    standalone && (condition || inherits)
}

/// Words of a `language` statement looked at for `exclude_dflt`.
const MAX_LANGUAGE_WORDS: usize = 1_024;

/// A glyph name that cannot be a range (`a-z`) or a class.
fn single_glyph(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('@') && !name.contains('-')
}

// ---------------------------------------------------------------------------------------------
// Several languages in one statement

/// Words that may follow the tags of a `language` statement.
const LANGUAGE_OPTIONS: &[&str] = &["exclude_dflt", "include_dflt", "excludeDFLT", "includeDFLT", "required"];

/// A `language` statement with several tags in a feature block, and the statements after it, or a
/// further stretch of them ([`split_languages`]). The first language is written when it opens.
struct LanguageSection<'t> {
    /// The statement as written, which messages point at.
    statement: Range<usize>,
    tags: Vec<String>,
    options: String,
    /// The `condition` statement in effect at the `language` statement (`condition;` for none).
    condition: &'t str,
    /// Where the stretch starts.
    start: usize,
    /// The `condition` statement in effect there, and the lookup flags.
    start_condition: &'t str,
    flags: Flags<'t>,
    /// What is written for the first language only.
    once: Vec<Once<'t>>,
    /// The offset behind each statement of the stretch that sets the flags, and the flags.
    flag_changes: Vec<(usize, &'t str)>,
    /// The `condition` statements in the stretch.
    conditions: Vec<Range<usize>>,
    /// A rule outside lookup blocks, or an included file that may have some, stands in the stretch.
    ruled: bool,
    /// The classes the stretch defines.
    defined: HashSet<&'t str>,
    /// Those of them that have other members ahead of a definition: the repeats define them again.
    redefined: HashSet<&'t str>,
    /// The definitions that give such classes the members they have at the stretch's start.
    restore: String,
}

/// A part of a section that its repeats don't have.
struct Once<'t> {
    range: Range<usize>,
    /// What they have in its place.
    with: String,
    /// The lookup before it ends there ([`Breaks`]).
    breaks: bool,
    /// The class it defines: one that is defined again stays in the repeats.
    class: Option<&'t str>,
}

/// The `lookupflag` statement without flags.
const NO_FLAGS: &str = "lookupflag 0;";
/// Most conditions the flags are followed under: more than a feature block may have
/// (`fea_variable.rs`).
const MAX_FLAG_CONDITIONS: usize = 4_096;

/// The lookup flags in force in a feature block. A font has the rules of a `condition`, and the
/// flags set there, or not, by its location; what follows needs the statements of both cases.
#[derive(Clone, PartialEq, Eq)]
struct Flags<'t> {
    /// The last `lookupflag` statement outside conditions, then the last under each condition since,
    /// in order: (`condition` statement, `lookupflag` statement).
    set: Vec<(&'t str, &'t str)>,
}

impl<'t> Flags<'t> {
    fn new() -> Self {
        Self { set: vec![(BARE_CONDITION, NO_FLAGS)] }
    }

    /// `statement` sets the flags under `condition`.
    fn state(&mut self, condition: &'t str, statement: &'t str) {
        if condition == BARE_CONDITION {
            self.set.clear();
        } else {
            self.set.retain(|(known, _)| *known != condition);
            if self.set.len() > MAX_FLAG_CONDITIONS {
                self.set.remove(1);
            }
        }
        self.set.push((condition, statement));
    }
}

/// The second pass over already lowered text: `language A B C;` and the statements that follow
/// it, up to the next `script` or `language` statement or the end of the feature block, become
/// `language A;` with the statements, then the same for B and C. A named lookup block is
/// written once, and the repeats refer to it by name; so is a class definition, which holds from
/// there to the end of the text, unless the class has other members ahead of it: then each repeat starts
/// with those and defines the class again in its place. The rules of a repeat have the lookup flags they have for the first
/// language. A feature block starts in `first_system`, or an earlier one the text declares before it.
/// The rules of a `condition` in the section are repeated with the others.
///
/// Lookups apply in the order of their blocks and rules in the text, wherever a feature names them. So
/// the rules before a named block are written for every language before the block is: they are a
/// stretch of their own, and `language A;` goes on with the block, for a language that is named again
/// keeps what it has.
///
/// Where the first pass took a block away ([`TAKEN`]), the lookup before it ends as it did there. `None`
/// when the text has neither.
fn split_languages(
    text: &str,
    mut first_system: Option<(String, String)>,
    breaks: &mut Breaks,
    definitions: &mut HashMap<String, String>,
) -> Result<Option<(String, OffsetMap)>, Vec<Diagnostic>> {
    let mut out = Out::new(text);
    let mut lexer = Lexer::new(text);
    // For each open brace: whether it opened a feature block.
    let mut stack: Vec<bool> = Vec::new();
    let mut stmt_start = true;
    let mut feature_pending = false;
    let mut section: Option<LanguageSection<'_>> = None;
    let mut grown = text.len();
    let mut no_anonymous = false;
    let mut condition = BARE_CONDITION;
    let mut flags = Flags::new();
    // The script and language in force in the feature block.
    let mut system = (String::new(), String::new());
    // Whether the feature block has a rule outside lookup blocks so far, or an included file.
    let mut ruled = false;
    while let Some(tok) = lexer.next_significant() {
        if stmt_start
            && stack.is_empty()
            && let Some(end) = anonymous_end(text, tok, &mut no_anonymous)
        {
            lexer.reset(end);
            continue;
        }
        let in_feature = stack.last() == Some(&true);
        match tok.kind {
            Kind::Punct(b';') => {
                stmt_start = true;
                feature_pending = false;
                continue;
            }
            Kind::Punct(b'{') => {
                if stack.len() >= MAX_NESTING_DEPTH {
                    return Err(vec![error(tok.range(), format!("blocks nest more than {MAX_NESTING_DEPTH} deep"))]);
                }
                if feature_pending {
                    flags = Flags::new();
                    system = first_system.clone().unwrap_or_else(|| ("DFLT".to_string(), "dflt".to_string()));
                    ruled = false;
                }
                stack.push(std::mem::take(&mut feature_pending));
                stmt_start = true;
                continue;
            }
            Kind::Punct(b'}') => {
                if stack.pop() == Some(true) {
                    if let Some(open) = section.take() {
                        close_section(&mut out, text, &open, tok.start, &mut grown, &flags, breaks)?;
                    }
                    condition = BARE_CONDITION;
                }
                stmt_start = true;
                continue;
            }
            _ => {}
        }
        let at_start = std::mem::replace(&mut stmt_start, false);
        if !at_start || tok.kind != Kind::Word {
            continue;
        }
        match lexer.text(tok) {
            "feature" => feature_pending = true,
            "script" | "language" if in_feature => {
                if let Some(open) = section.take() {
                    close_section(&mut out, text, &open, tok.start, &mut grown, &flags, breaks)?;
                }
                if lexer.text(tok) == "script" {
                    if clears_flags(&lexer, &mut system) {
                        flags.state(condition, NO_FLAGS);
                    }
                    continue;
                }
                let mut ahead = lexer.clone();
                let mut tags = Vec::new();
                let mut options = String::new();
                let end = loop {
                    let Some(next) = ahead.next_significant() else { break None };
                    match next.kind {
                        Kind::Punct(b';') => break Some(next.end),
                        Kind::Word if LANGUAGE_OPTIONS.contains(&ahead.text(next)) || !options.is_empty() => {
                            options.push(' ');
                            options.push_str(ahead.text(next));
                        }
                        Kind::Word => tags.push(ahead.text(next).to_string()),
                        _ => break None,
                    }
                };
                if let Some(last) = tags.last() {
                    system.1.clone_from(last);
                }
                if let Some(end) = end
                    && let [first, _, ..] = tags.as_slice()
                {
                    out.replace(tok.start..end, &format!("language {first}{options};"));
                    section = Some(LanguageSection {
                        statement: tok.start..end,
                        tags,
                        options,
                        condition,
                        start: end,
                        start_condition: condition,
                        flags: flags.clone(),
                        once: Vec::new(),
                        flag_changes: Vec::new(),
                        conditions: Vec::new(),
                        ruled: false,
                        defined: HashSet::new(),
                        redefined: HashSet::new(),
                        restore: String::new(),
                    });
                }
            }
            "languagesystem" if stack.is_empty() => {
                let mut ahead = lexer.clone();
                let mut tag = || ahead.next_significant().map(|t| tag_text(ahead.text(t)));
                if let (Some(script), Some(language)) = (tag(), tag()) {
                    let declared = (script, language);
                    if first_system.as_ref().is_none_or(|first| declared < *first) {
                        first_system = Some(declared);
                    }
                }
            }
            // In a lookup block of the feature too: a `script` statement behind it clears the flags
            // unless this one left the default language.
            "language" if stack.first() == Some(&true) => {
                let mut ahead = lexer.clone();
                if let Some(tag) = ahead.next_significant() {
                    system.1 = tag_text(ahead.text(tag));
                }
            }
            // In a lookup block of the feature too: the flags hold behind it.
            word @ ("lookupflag" | "script") if stack.first() == Some(&true) => {
                let mut ahead = lexer.clone();
                let end = loop {
                    match ahead.next_significant() {
                        Some(t) if t.is(b';') => break Some(t.end),
                        Some(t) if !t.is(b'{') && !t.is(b'}') => {}
                        _ => break None,
                    }
                };
                let Some(end) = end else { continue };
                let statement = match word {
                    "script" if !clears_flags(&lexer, &mut system) => continue,
                    "script" => NO_FLAGS,
                    _ => text.get(tok.start..end).unwrap_or(NO_FLAGS),
                };
                flags.state(condition, statement);
                if let Some(open) = section.as_mut() {
                    open.flag_changes.push((end, statement));
                }
            }
            "condition" if in_feature => {
                let mut ahead = lexer.clone();
                let mut end = tok.end;
                let mut bare = true;
                while let Some(next) = ahead.next_significant() {
                    if next.is(b'{') || next.is(b'}') {
                        break;
                    }
                    end = next.end;
                    if next.is(b';') {
                        break;
                    }
                    bare = false;
                }
                if end.saturating_sub(tok.start) > MAX_CONDITION_BYTES {
                    return Err(vec![error(tok.start..end, format!("a `condition` statement is longer than {MAX_CONDITION_BYTES} bytes"))]);
                }
                condition = if bare { BARE_CONDITION } else { text.get(tok.start..end).unwrap_or(BARE_CONDITION) };
                if let Some(open) = section.as_mut() {
                    open.conditions.push(tok.start..end);
                }
            }
            "lookup" if in_feature => {
                // A named block: `lookup name [useExtension] {` … `} name;`.
                if section.is_none() {
                    continue;
                }
                let mut ahead = lexer.clone();
                let Some(name) = ahead.next_significant().filter(|t| t.kind == Kind::Word) else { continue };
                let mut brace = ahead.next_significant();
                if brace.is_some_and(|t| ahead.text(t) == "useExtension") {
                    brace = ahead.next_significant();
                }
                if !brace.is_some_and(|t| t.is(b'{')) {
                    continue;
                }
                // The block's end: its closing brace, the end name and `;`.
                let mut depth = 0usize;
                let mut scan = ahead.clone();
                let mut close = None;
                while let Some(t) = scan.next_significant() {
                    if t.is(b'{') {
                        depth += 1;
                    } else if t.is(b'}') {
                        if depth == 0 {
                            close = Some(t);
                            break;
                        }
                        depth -= 1;
                    }
                }
                let Some(close) = close else { continue };
                let mut end = close.end;
                let after_name = scan.next_significant();
                if let Some(t) = after_name.filter(|t| t.kind == Kind::Word) {
                    end = t.end;
                    if let Some(semi) = scan.next_significant().filter(|t| t.is(b';')) {
                        end = semi.end;
                    }
                }
                if let Some(open) = section.take_if(|open| open.ruled) {
                    close_section(&mut out, text, &open, tok.start, &mut grown, &flags, breaks)?;
                    section = Some(next_stretch(&mut out, open, tok.start, condition, flags.clone()));
                }
                let Some(open) = section.as_mut() else { continue };
                open.once.push(Once { range: tok.start..end, with: format!("lookup {};", lexer.text(name)), breaks: false, class: None });
            }
            "standalone" if in_feature => {
                let mut ahead = lexer.clone();
                let Some(end) = ahead.next_significant().filter(|t| t.is(b';')) else { continue };
                let range = tok.start..end.end;
                if let Some(open) = section.as_mut() {
                    open.once.push(Once { range: range.clone(), with: String::new(), breaks: open.ruled, class: None });
                }
                // Also where the rules around it could not share a lookup: the break adds none.
                let with = if ruled { breaks.write() } else { String::new() };
                out.replace(range, &with);
            }
            "sub" | "substitute" | "rsub" | "reversesub" | "pos" | "position" | "enum" | "enumerate" | "ignore" | "include" if in_feature => {
                ruled = true;
                if let Some(open) = section.as_mut() {
                    open.ruled = true;
                }
            }
            // The compiler refuses one behind a rule that uses a mark class, and it holds for the whole file.
            "markClass" if in_feature => {
                let Some(open) = section.as_mut() else { continue };
                let mut ahead = lexer.clone();
                let end = std::iter::from_fn(|| ahead.next_significant()).find(|t| matches!(t.kind, Kind::Punct(b';' | b'{' | b'}')));
                if let Some(end) = end.filter(|t| t.is(b';')) {
                    open.once.push(Once { range: tok.start..end.end, with: String::new(), breaks: false, class: None });
                }
            }
            // In lookup blocks and outside features too: it holds for the rules behind it.
            word if word.starts_with('@') => {
                let mut ahead = lexer.clone();
                if !ahead.next_significant().is_some_and(|t| t.is(b'=')) {
                    continue;
                }
                let end = loop {
                    match ahead.next_significant() {
                        Some(t) if t.is(b';') => break Some(t.end),
                        Some(t) if t.is(b'{') || t.is(b'}') => break None,
                        Some(_) => {}
                        None => break None,
                    }
                };
                let Some(end) = end else { continue };
                let before = definitions.insert(word.to_string(), text.get(tok.start..end).unwrap_or_default().to_string());
                let Some(open) = section.as_mut().filter(|_| in_feature) else { continue };
                if !open.defined.insert(word) {
                    open.redefined.insert(word);
                } else if let Some(before) = before.filter(|_| open.ruled) {
                    open.redefined.insert(word);
                    // One made of other classes may have other members by now.
                    if !before.get(word.len()..).unwrap_or_default().contains('@') {
                        open.restore.push_str(&format!("\n{before}"));
                    }
                }
                open.once.push(Once { range: tok.start..end, with: String::new(), breaks: false, class: Some(word) });
            }
            _ => {}
        }
    }
    if let Some(open) = section.take() {
        close_section(&mut out, text, &open, text.len(), &mut grown, &flags, breaks)?;
    }
    if !out.changed {
        return Ok(None);
    }
    Ok(Some(out.finish()))
}

/// A script or language tag as [`FileState`] keeps it.
fn tag_text(word: &str) -> String {
    word.trim_matches('"').trim_end().to_string()
}

/// Whether the `script` statement whose keyword `lexer` has read clears the lookup flags: not when it
/// names the script in force with the default language. `system` becomes the one it sets.
fn clears_flags(lexer: &Lexer<'_>, system: &mut (String, String)) -> bool {
    let mut ahead = lexer.clone();
    let script = ahead.next_significant().map(|t| tag_text(ahead.text(t))).unwrap_or_default();
    let named = (script, "dflt".to_string());
    let clears = *system != named;
    *system = named;
    clears
}

/// What the code of a prefix writes at its top level that Update would otherwise add.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TopLevel {
    /// The tags of the feature blocks.
    pub features: std::collections::BTreeSet<String>,
    /// Whether there is a `languagesystem` statement.
    pub languagesystem: bool,
}

/// Reads [`TopLevel`]; comments, strings and anonymous blocks do not count.
pub(crate) fn top_level(code: &str) -> TopLevel {
    let mut found = TopLevel::default();
    let mut lexer = Lexer::new(code);
    let mut depth = 0usize;
    let mut stmt_start = true;
    let mut no_anonymous = false;
    while let Some(tok) = lexer.next_significant() {
        if stmt_start
            && depth == 0
            && let Some(end) = anonymous_end(code, tok, &mut no_anonymous)
        {
            lexer.reset(end);
            continue;
        }
        let at_start = std::mem::replace(&mut stmt_start, matches!(tok.kind, Kind::Punct(b';' | b'{' | b'}')));
        match tok.kind {
            Kind::Punct(b'{') => depth += 1,
            Kind::Punct(b'}') => depth = depth.saturating_sub(1),
            Kind::Word if at_start && depth == 0 => match lexer.text(tok) {
                "languagesystem" => found.languagesystem = true,
                "feature" => {
                    let mut ahead = lexer.clone();
                    let Some(tag) = ahead.next_significant().filter(|t| t.kind == Kind::Word) else { continue };
                    let mut brace = ahead.next_significant();
                    if brace.is_some_and(|t| ahead.text(t) == "useExtension") {
                        brace = ahead.next_significant();
                    }
                    if brace.is_some_and(|t| t.is(b'{')) {
                        found.features.insert(ahead.text(tag).to_string());
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    found
}

/// The statement that returns to unconditional rules.
const BARE_CONDITION: &str = "condition;";
/// Longest `condition` statement read when languages are written out.
const MAX_CONDITION_BYTES: usize = 4_096;

/// Opens the stretch of `open`, which is closed, that goes on at `at` under `condition` and with `flags`,
/// and writes the first language there.
fn next_stretch<'t>(out: &mut Out<'_>, open: LanguageSection<'t>, at: usize, condition: &'t str, flags: Flags<'t>) -> LanguageSection<'t> {
    let mut again = String::new();
    if open.condition != condition {
        again.push_str(&format!("\n{}", open.condition));
    }
    again.push_str(&format!("\nlanguage {}{};\n", open.tags.first().map(String::as_str).unwrap_or_default(), open.options));
    if open.condition != condition {
        again.push_str(&format!("{condition}\n"));
    }
    out.replace(at..at, &again);
    LanguageSection {
        start: at,
        start_condition: condition,
        flags,
        once: Vec::new(),
        flag_changes: Vec::new(),
        conditions: Vec::new(),
        ruled: false,
        defined: HashSet::new(),
        redefined: HashSet::new(),
        restore: String::new(),
        ..open
    }
}

/// Writes the repeats of `section`, a stretch that ends at `end`, where the lookup flags are `flags`.
fn close_section(
    out: &mut Out<'_>,
    text: &str,
    section: &LanguageSection<'_>,
    end: usize,
    grown: &mut usize,
    flags: &Flags<'_>,
    breaks: &mut Breaks,
) -> Result<(), Vec<Diagnostic>> {
    let rules = text.get(section.start..end).unwrap_or_default();
    // A repeat, cut where it gets a break, which has another name in each.
    let mut pieces: Vec<String> = Vec::new();
    let mut repeat = String::with_capacity(rules.len());
    let mut copied = section.start;
    for Once { range, with, breaks, class } in &section.once {
        // A lookup or class definition inside rules left out, or a class the repeats define again.
        if range.start < copied || class.is_some_and(|class| section.redefined.contains(class)) {
            continue;
        }
        repeat.push_str(text.get(copied..range.start).unwrap_or_default());
        if *breaks {
            pieces.push(std::mem::take(&mut repeat));
        }
        repeat.push_str(with);
        // The flags a lookup block sets hold behind it.
        let changes = section.flag_changes.partition_point(|(at, _)| *at <= range.end);
        if !with.is_empty()
            && let Some((_, statement)) = changes.checked_sub(1).and_then(|i| section.flag_changes.get(i)).filter(|(at, _)| *at > range.start)
        {
            repeat.push(' ');
            repeat.push_str(statement);
        }
        copied = range.end;
    }
    repeat.push_str(text.get(copied..end).unwrap_or_default());
    pieces.push(repeat);
    // The `language` statement of each repeat stands under the condition of the one written, and the
    // rules start under the condition they started under; the last condition of the stretch holds
    // after it.
    let moved = section.condition != section.start_condition;
    let after = match section.conditions.last() {
        Some(last) => format!("\n{}", text.get(last.clone()).unwrap_or(BARE_CONDITION)),
        None => String::new(),
    };
    let reset = if moved || !section.conditions.is_empty() { format!("\n{}", section.condition) } else { String::new() };
    let restart = match moved {
        true => format!("\n{}\n", section.start_condition),
        // A further stretch starts at its lookup block, without the line end behind the statement.
        false if section.start > section.statement.end => "\n".to_string(),
        false => String::new(),
    };
    // The flags in force behind the `condition` statement of a repeat, and what sets those of the
    // stretch's start.
    let unchanged = section.flags.set == flags.set;
    let (reset, flags_again) = match section.flags.set.as_slice() {
        _ if unchanged => (reset, String::new()),
        [(_, statement)] if !moved => (reset, format!(" {statement}")),
        [.., (condition, statement)] if !moved && *condition == section.condition => (reset, format!(" {statement}")),
        // Set under other conditions, which the location may or may not meet.
        set => {
            let size = set.iter().fold(0usize, |n, (condition, statement)| n.saturating_add(condition.len()).saturating_add(statement.len()));
            if size > MAX_LOWER_BYTES.saturating_sub(*grown) {
                return Err(vec![too_large(section.statement.clone())]);
            }
            let mut again = String::with_capacity(size);
            for (condition, statement) in set {
                again.push_str(&format!("\n{condition}\n{statement}"));
            }
            (format!("{again}\n{}", section.condition), String::new())
        }
    };
    // A break holds its name twice, with at most twenty digits.
    let break_len = lookup_break(BREAK).len().saturating_add(breaks.underscores.saturating_add(20).saturating_mul(2));
    let repeat_len = pieces.iter().fold(0usize, |n, piece| n.saturating_add(piece.len()).saturating_add(break_len));
    // The conditions are written once more for the first language of the next stretch, as the tags are.
    let per_language = [repeat_len, flags_again.len(), reset.len(), restart.len(), after.len(), section.options.len(), section.restore.len(), 32]
        .into_iter()
        .chain([section.condition.len(), section.start_condition.len()])
        .fold(0usize, usize::saturating_add);
    let tags_len = section.tags.iter().fold(0usize, |n, tag| n.saturating_add(tag.len()));
    *grown = grown.saturating_add(per_language.saturating_mul(section.tags.len())).saturating_add(tags_len.saturating_mul(2));
    if *grown > MAX_LOWER_BYTES {
        return Err(vec![too_large(section.statement.clone())]);
    }
    let mut inserted = String::new();
    for tag in section.tags.iter().skip(1) {
        inserted.push_str(&reset);
        inserted.push_str(&format!("\nlanguage {tag}{};", section.options));
        inserted.push_str(&flags_again);
        inserted.push_str(&section.restore);
        inserted.push_str(&restart);
        for (n, piece) in pieces.iter().enumerate() {
            if n > 0 {
                inserted.push_str(&breaks.write());
            }
            inserted.push_str(piece);
        }
    }
    inserted.push_str(&after);
    out.replace(end..end, &inserted);
    Ok(())
}

fn too_large(statement: Range<usize>) -> Diagnostic {
    error(statement, format!("the feature code grows past {} MB when its languages are written out one by one", MAX_LOWER_BYTES >> 20))
}

#[cfg(test)]
#[path = "lower_tests.rs"]
mod tests;
