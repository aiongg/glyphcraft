//! One rule written, changed, moved or taken out (`featureRules.write`): every byte of the code that
//! is not the rule itself stays as it is, comments and white space included. Nothing here says
//! whether the result compiles; the caller asks the compiler.
//!
//! **Where a new rule goes** ([`add`]): between marks with its maker's name ([`super::MARK`]), in the
//! stretch of the feature that holds for its language, outside of conditions. Rules that look at
//! neighbors stand before the first rule of the stretch, others behind its last one, because a
//! general rule that comes first takes the letter away from a rule that needs it. Within one block:
//! exceptions, rules beside certain letters, ligatures, then several for one, one for one, choices;
//! of two alike the one with more letters first, and else in the order they were made. A block that
//! stands right for the new rule takes it in; else it gets a block of its own. What an exception needs
//! beyond that to hold is written by [`super::holds`], once the rule stands in the code.
//!
//! **Lookup flags.** The rules a block holds are made without flags: where flags are in force, the
//! block ends them with `lookupflag 0;` and puts them back at its end.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ops::Range;

use glyphcraft_model::Snippet;

use super::{EntryRules, Item, MARK, MARK_END, MAX_ITEMS, Made, Rule, RuleKind, Section, comments, read};
use crate::glyph_refs::{Kind, name_text, text, tokenize, writable};
use crate::source_map::{EntryKind, EntryRef};

/// Code with one rule changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    pub code: String,
    /// Where the rule stands in it.
    pub rule: Range<usize>,
}

/// The letters of a rule to write, each as feature code spells it ([`letter`], [`letters`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub before: Vec<String>,
    pub input: Vec<String>,
    pub after: Vec<String>,
    /// Empty: the letters are taken away.
    pub results: Vec<String>,
    /// The results are a choice (`from`).
    pub choice: bool,
    /// The letters stay as they are here (`ignore`).
    pub exception: bool,
}

/// What a change of a rule gives anew; `None` keeps the part as it is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub before: Option<Vec<String>>,
    pub input: Option<Vec<String>>,
    pub after: Option<Vec<String>>,
    pub results: Option<Vec<String>>,
    pub choice: Option<bool>,
}

/// Beside which rule of the entry something goes, by its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beside {
    Above(usize),
    Below(usize),
}

/// Where a new rule goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    /// To the rules of a language, in the order that works. No script: every language.
    Language {
        script: Option<&'a str>,
        language: Option<&'a str>,
    },
    Beside(Beside),
}

/// A glyph or `@Class` as a rule spells it; `None` for a glyph name feature code cannot write.
pub fn letter(name: &str) -> Option<String> {
    match name.strip_prefix('@') {
        Some(class) => writable(class).then(|| name.to_string()),
        None => writable(name).then(|| name_text(name)),
    }
}

/// Several of them as a list.
pub fn letters(names: &[String]) -> String {
    format!("[{}]", names.join(" "))
}

impl Parts {
    fn contextual(&self) -> bool {
        self.exception || !self.before.is_empty() || !self.after.is_empty()
    }

    /// The statement, or why no rule can say this.
    pub fn text(&self) -> Result<String, String> {
        self.written("sub", self.contextual())
    }

    /// The statement under `keyword`, with the letters that change marked when `marked`.
    fn written(&self, keyword: &str, marked: bool) -> Result<String, String> {
        let count = self.before.len().saturating_add(self.input.len()).saturating_add(self.after.len());
        if self.input.is_empty() {
            return Err("a rule needs at least one letter that changes".into());
        }
        if count > MAX_ITEMS || self.results.len() > MAX_ITEMS {
            return Err(format!("a rule holds at most {MAX_ITEMS} letters"));
        }
        if self.exception && (self.choice || !self.results.is_empty()) {
            return Err("an exception leaves its letters as they are: it has no results".into());
        }
        if self.exception && self.before.is_empty() && self.after.is_empty() {
            return Err("an exception needs a letter before or after the one that stays".into());
        }
        if self.choice && (self.input.len() != 1 || self.results.len() != 1) {
            return Err("a choice goes from one letter to one list of others".into());
        }
        if self.input.len() > 1 && self.results.len() != 1 && !self.exception {
            return Err("several letters can only become one: write a rule for each of them".into());
        }
        let mut words: Vec<String> = Vec::new();
        if self.exception {
            words.push("ignore".into());
        }
        words.push(keyword.into());
        words.extend(self.before.iter().cloned());
        words.push(marked_text(&self.input, marked));
        words.extend(self.after.iter().cloned());
        if !self.exception {
            words.push(if self.choice { "from" } else { "by" }.into());
            if self.results.is_empty() {
                words.push("NULL".into());
            }
            words.extend(self.results.iter().cloned());
        }
        Ok(format!("{};", words.join(" ")))
    }
}

/// The letters that change, each with its `'` when the rule looks at others.
fn marked_text(input: &[String], marked: bool) -> String {
    let mark = if marked { "'" } else { "" };
    input.iter().map(|i| format!("{i}{mark}")).collect::<Vec<_>>().join(" ")
}

/// `statement` as the reader sees it, or `None` when it does not read as a rule.
fn as_rule(statement: &str) -> Option<Rule> {
    let snippet = Snippet { code: statement.to_string(), ..Snippet::default() };
    let mut read = read(EntryRef { kind: EntryKind::Feature, index: 0 }, &snippet, "", 2).rules;
    let rule = read.pop()?;
    (read.is_empty() && rule.kind != RuleKind::Text).then_some(rule)
}

/// The place of a rule in the order that works, smallest first.
fn rank(rule: &Rule) -> (u8, Reverse<usize>) {
    let p = &rule.pattern;
    let letters = p.before.len().saturating_add(p.input.len()).saturating_add(p.after.len());
    // A replacement that is marked only to keep to an exception stands where it would without the marks.
    match super::holds::marked(rule).unwrap_or(rule.kind) {
        RuleKind::Exception => (0, Reverse(letters)),
        RuleKind::Contextual => (1, Reverse(letters)),
        RuleKind::Ligature => (2, Reverse(letters)),
        RuleKind::Multiple | RuleKind::Delete => (3, Reverse(0)),
        RuleKind::Single => (4, Reverse(0)),
        RuleKind::Alternates => (5, Reverse(0)),
        RuleKind::Position | RuleKind::Lookup | RuleKind::Text => (6, Reverse(0)),
    }
}

/// Whether the rule looks at neighbors, so that a rule before it can take its letters away.
fn looks_around(kind: RuleKind) -> bool {
    matches!(kind, RuleKind::Exception | RuleKind::Contextual)
}

// ── Text ────────────────────────────────────────────────────────────────────────────────────────

fn line_end_char(c: char) -> bool {
    matches!(c, '\n' | '\r')
}

/// The start of the line that holds `at`.
fn line_start(code: &str, at: usize) -> usize {
    code.get(..at).and_then(|t| t.rfind(line_end_char)).map_or(0, |i| i + 1)
}

/// The end of the line that holds `at`, before its line break.
fn line_end(code: &str, at: usize) -> usize {
    code.get(at..).and_then(|t| t.find(line_end_char)).map_or(code.len(), |i| at + i)
}

/// Behind the line break at `end`, the end of a line.
fn next_line(code: &str, end: usize) -> usize {
    let rest = code.get(end..).unwrap_or_default();
    let size = if rest.starts_with("\r\n") { 2 } else { usize::from(rest.starts_with(line_end_char)) };
    end.saturating_add(size)
}

fn blank(code: &str, range: Range<usize>) -> bool {
    code.get(range).is_some_and(|t| t.trim().is_empty())
}

/// The white space the line that holds `at` starts with.
fn indent(code: &str, at: usize) -> &str {
    let line = code.get(line_start(code, at)..at).unwrap_or_default();
    line.get(..line.len().saturating_sub(line.trim_start().len())).unwrap_or_default()
}

fn line_break(code: &str) -> &'static str {
    if code.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Where a line above the statement at `start` goes: above the comments that stand right over it,
/// but not above `floor`.
fn above(code: &str, start: usize, floor: usize) -> usize {
    let mut at = line_start(code, start);
    if at < floor || !blank(code, at..start) {
        return start;
    }
    while at > floor {
        let before = code.get(..at).unwrap_or_default();
        let end = before.strip_suffix("\r\n").or_else(|| before.strip_suffix(line_end_char)).map_or(0, str::len);
        let from = line_start(code, end);
        let line = code.get(from..end).unwrap_or_default().trim();
        let own = line.starts_with(MARK) || line == MARK_END || ["#ifdef", "#ifndef", "#endif"].iter().any(|d| line.starts_with(*d));
        if from < floor || from >= at || !line.starts_with('#') || own {
            break;
        }
        at = from;
    }
    at
}

/// Where a line below the statement that ends at `end` goes: behind the comment on its line.
fn below(code: &str, end: usize) -> usize {
    let last = line_end(code, end);
    let rest = code.get(end..last).unwrap_or_default().trim_start();
    if rest.is_empty() || rest.starts_with('#') { last } else { end }
}

/// `code` with the lines `lines` put in at `at`, and where they start.
fn put(code: &str, at: usize, lines: &str) -> Option<(String, usize)> {
    let (head, tail) = (code.get(..at)?, code.get(at..)?);
    let end = line_break(code);
    let fresh = head.is_empty() || head.ends_with(line_end_char);
    let lead = if fresh { "" } else { end };
    let close = match fresh {
        true if code.is_empty() => "",
        true => end,
        false if tail.is_empty() || tail.starts_with(line_end_char) => "",
        false => end,
    };
    Some((format!("{head}{lead}{lines}{close}{tail}"), at.checked_add(lead.len())?))
}

/// The lines of a rule at `indent`, between the marks of `maker` when it has one, with `lead` lines
/// before them; where the rule starts in the text.
fn block(statement: &str, maker: Option<&str>, flags: &str, lead: &[String], indent: &str, line_break: &str) -> (String, usize) {
    let mut out = String::new();
    let mut rule = 0;
    let mut line = |text: &str, is_rule: bool| {
        if !out.is_empty() {
            out.push_str(line_break);
        }
        out.push_str(indent);
        if is_rule {
            rule = out.len();
        }
        out.push_str(text);
    };
    for text in lead {
        line(text, false);
    }
    match maker {
        Some(maker) => {
            line(&format!("{MARK} {maker}"), false);
            if !flags.is_empty() {
                line("lookupflag 0;", false);
            }
            line(statement, true);
            if !flags.is_empty() {
                line(&format!("lookupflag {flags};"), false);
            }
            line(MARK_END, false);
        }
        None => line(statement, true),
    }
    (out, rule)
}

const GONE: &str = "the rule is no longer where it was read";

/// Puts `statement` at `at` of `code`, as [`block`] writes it.
fn put_rule(code: &str, at: usize, statement: &str, maker: Option<&str>, flags: &str, lead: &[String], indent: &str) -> Result<Edited, String> {
    let (lines, rule) = block(statement, maker, flags, lead, indent, line_break(code));
    let (code, start) = put(code, at, &lines).ok_or(GONE)?;
    let from = start.saturating_add(rule);
    Ok(Edited { code, rule: from..from.saturating_add(statement.len()) })
}

// ── Adding ──────────────────────────────────────────────────────────────────────────────────────

/// `code`, an entry that [`read`] read as `rules`, with the rule `parts` in it, made by `maker`.
pub fn add(code: &str, rules: &EntryRules, parts: &Parts, target: &Target, maker: &str) -> Result<Edited, String> {
    let statement = parts.text()?;
    let rule = as_rule(&statement).ok_or_else(|| format!("`{statement}` does not read as a rule"))?;
    match target {
        Target::Beside(beside) => put_beside(code, rules, *beside, &statement, Some(maker)),
        Target::Language { script, language } => match section_of(rules, *script, *language) {
            Some(index) => add_to_section(code, rules, index, &statement, &rule, maker),
            None => add_section(code, rules, *script, *language, &statement, maker),
        },
    }
}

/// The stretch of the entry whose rules are for this language, outside of conditions.
fn section_of(rules: &EntryRules, script: Option<&str>, language: Option<&str>) -> Option<usize> {
    rules.sections.iter().position(|s| {
        let same = match language {
            None => s.languages.is_empty(),
            Some(tag) => s.languages.len() == 1 && s.languages.first().is_some_and(|l| l == tag),
        };
        same && s.script.as_deref() == script && s.condition.is_none()
    })
}

fn add_to_section(code: &str, rules: &EntryRules, index: usize, statement: &str, rule: &Rule, maker: &str) -> Result<Edited, String> {
    let section = rules.sections.get(index).ok_or(GONE)?;
    let around = looks_around(rule.kind);
    // The maker's block that stands right for this rule.
    let own = rules.made.iter().find(|m| {
        let of = |range: Range<usize>| rules.rules.get(range).unwrap_or_default();
        let inside = of(m.rules.clone());
        let plain = |r: &Rule| r.place.flags.is_empty() && r.place.lookup.is_none();
        let right = if around {
            of(0..m.rules.start).iter().filter(|r| r.section == index).all(|r| looks_around(r.kind) || r.kind == RuleKind::Position)
        } else {
            of(m.rules.end..rules.rules.len()).iter().all(|r| r.section != index || r.maker.is_some())
        };
        m.outside && m.section == index && m.maker == maker && right && !inside.is_empty() && inside.iter().all(plain)
    });
    if let Some(own) = own {
        let mine = rank(rule);
        let next = own.rules.clone().find(|i| rules.rules.get(*i).is_some_and(|r| rank(r) > mine));
        let beside = next.map_or(Beside::Below(own.rules.end.saturating_sub(1)), Beside::Above);
        return put_beside(code, rules, beside, statement, Some(maker));
    }
    match &section.first {
        Some((first, flags)) if around => {
            let at = above(code, *first, section.start);
            put_rule(code, at, statement, Some(maker), flags, &[], indent(code, *first))
        }
        _ => {
            let at = section_end(code, rules, section);
            put_rule(code, at, statement, Some(maker), &section.flags, &[], indent(code, section.end))
        }
    }
}

/// Behind the last statement of `section`.
fn section_end(code: &str, rules: &EntryRules, section: &Section) -> usize {
    // An entry that holds comments only: behind them.
    if section.end == 0 && rules.sections.len() == 1 { code.len() } else { below(code, section.end) }
}

/// Starts the language: behind the last rules of its script, or at the end of the entry.
fn add_section(code: &str, rules: &EntryRules, script: Option<&str>, language: Option<&str>, statement: &str, maker: &str) -> Result<Edited, String> {
    let same_script = rules.sections.iter().rfind(|s| s.script.is_some() && s.script.as_deref() == script);
    let behind = same_script.or(rules.sections.last()).ok_or(GONE)?;
    let mut lead = Vec::new();
    if behind.condition.is_some() {
        lead.push("condition;".to_string());
    }
    // Without a language the script itself is started again, which ends the languages before it.
    let restart = same_script.is_none() || language.is_none();
    if restart && let Some(script) = script {
        lead.push(format!("script {script};"));
    }
    if let Some(language) = language {
        lead.push(format!("language {language};"));
    }
    let flags = if restart { "" } else { behind.flags.as_str() };
    let at = section_end(code, rules, behind);
    put_rule(code, at, statement, Some(maker), flags, &lead, "")
}

/// Puts a rule beside another one, in the block of `maker` when that rule stands in one, and never
/// into the block of someone else.
pub(super) fn put_beside(code: &str, rules: &EntryRules, beside: Beside, statement: &str, maker: Option<&str>) -> Result<Edited, String> {
    let (index, over) = match beside {
        Beside::Above(index) => (index, true),
        Beside::Below(index) => (index, false),
    };
    let rule = rules.rules.get(index).ok_or(GONE)?;
    let made = made_with(rules, index);
    let own = made.is_some_and(|m| Some(m.maker.as_str()) == maker);
    let span = made.filter(|_| !own).map_or(&rule.span, |m| &m.span);
    let at = if over { above(code, span.start, 0) } else { below(code, span.end) };
    put_rule(code, at, statement, maker.filter(|_| !own), "", &[], indent(code, span.start))
}

fn made_with(rules: &EntryRules, index: usize) -> Option<&Made> {
    rules.made.iter().find(|m| m.rules.contains(&index))
}

// ── Changing ────────────────────────────────────────────────────────────────────────────────────

/// `code` with `rule` changed. A part that is not given keeps its text; the statement is written
/// anew only when it gains or loses a kind of part (letters around it, results).
pub fn change(code: &str, rule: &Rule, change: &Change) -> Result<Edited, String> {
    match rule.kind {
        // `ignore pos` too.
        _ if rule.position.is_some() => return Err("moving and spacing rules can't be changed here yet: change it in the code".into()),
        RuleKind::Lookup => return Err("this rule runs a named lookup: change the rules of the lookup, or the code".into()),
        RuleKind::Text => return Err("this part of the code can't be read as a rule: change it in the code".into()),
        _ => {}
    }
    if !rule.also.is_empty() {
        return Err("this rule lists several exceptions: change it in the code".into());
    }
    let exception = rule.kind == RuleKind::Exception;
    let runs = !exception && rule.kind == RuleKind::Contextual && rule.change.is_none();
    if runs && (change.input.is_some() || change.results.is_some() || change.choice.is_some()) {
        return Err("this rule runs named lookups on its letters: change the lookups, or the code".into());
    }
    let written = |items: &[Item]| -> Vec<String> { items.iter().map(|i| code.get(i.span.clone()).unwrap_or_default().to_string()).collect() };
    let kept = |new: &Option<Vec<String>>, old: &[Item]| new.clone().unwrap_or_else(|| written(old));
    let was_choice = rule.kind == RuleKind::Alternates || rule.change == Some(RuleKind::Alternates);
    let was_marked = looks_around(rule.kind);
    let parts = Parts {
        before: kept(&change.before, &rule.pattern.before),
        input: kept(&change.input, &rule.pattern.input),
        after: kept(&change.after, &rule.pattern.after),
        results: kept(&change.results, &rule.results),
        choice: change.choice.unwrap_or(was_choice),
        exception,
    };
    let marked = if change.before.is_none() && change.after.is_none() { was_marked } else { parts.contextual() };
    let whole = if runs { String::new() } else { parts.written(if rule.reverse { "rsub" } else { "sub" }, marked)? };

    let given = [
        (&change.before, &rule.pattern.before),
        (&change.input, &rule.pattern.input),
        (&change.after, &rule.pattern.after),
        (&change.results, &rule.results),
    ];
    let in_place = marked == was_marked
        && parts.choice == was_choice
        && given.iter().all(|(new, old)| match new {
            Some(new) => !new.is_empty() && !old.is_empty(),
            None => true,
        });
    let statement = if in_place {
        let mut out = String::new();
        let mut copied = rule.span.start;
        for (n, (new, old)) in given.into_iter().enumerate() {
            let (Some(new), Some(first), Some(last)) = (new, old.first(), old.last()) else { continue };
            let text = if n == 1 { marked_text(new, marked) } else { new.join(" ") };
            out.push_str(code.get(copied..first.span.start).ok_or(GONE)?);
            out.push_str(&text);
            copied = last.end;
        }
        out.push_str(code.get(copied..rule.span.end).ok_or(GONE)?);
        out
    } else {
        let old = code.get(rule.span.clone()).ok_or(GONE)?;
        if runs {
            return Err("this rule runs named lookups on its letters: change it in the code".into());
        }
        if !comments(old, &tokenize(old)).is_empty() {
            return Err("the rule has a comment inside it, which would be lost: change it in the code".into());
        }
        whole
    };
    if as_rule(&statement).is_none() {
        return Err(format!("`{statement}` does not read as a rule"));
    }
    let (head, tail) = (code.get(..rule.span.start).ok_or(GONE)?, code.get(rule.span.end..).ok_or(GONE)?);
    let end = rule.span.start.saturating_add(statement.len());
    Ok(Edited { code: format!("{head}{statement}{tail}"), rule: rule.span.start..end })
}

// ── Taking out, moving ──────────────────────────────────────────────────────────────────────────

/// `code` without the rules at `indexes`. A line that holds nothing else goes too; comments stay. The
/// marks around rules the app made go with the last of them.
pub fn remove(code: &str, rules: &EntryRules, indexes: &BTreeSet<usize>) -> Result<String, String> {
    let mut cuts: Vec<Range<usize>> = Vec::new();
    let mut with_block: BTreeSet<usize> = BTreeSet::new();
    for made in &rules.made {
        let all = !made.rules.is_empty() && made.rules.clone().all(|i| indexes.contains(&i));
        if all && only_rules(code, rules, made) {
            with_block.extend(made.rules.clone());
            cuts.push(whole_lines(code, made.span.clone()));
        }
    }
    for index in indexes.iter().filter(|i| !with_block.contains(i)) {
        let rule = rules.rules.get(*index).ok_or(GONE)?;
        cuts.push(whole_lines(code, rule.span.clone()));
    }
    cuts.sort_by_key(|c| c.start);
    let mut out = String::with_capacity(code.len());
    let mut copied = 0usize;
    for cut in cuts {
        if cut.start > copied {
            out.push_str(code.get(copied..cut.start).ok_or(GONE)?);
        }
        copied = copied.max(cut.end);
    }
    out.push_str(code.get(copied..).ok_or(GONE)?);
    Ok(out)
}

/// Whether nothing but its rules and lookup flags stands between the marks of `made`.
fn only_rules(code: &str, rules: &EntryRules, made: &Made) -> bool {
    let mut inside = String::new();
    let end = made.span.end.saturating_sub(MARK_END.len());
    let mut copied = line_end(code, made.span.start);
    for rule in rules.rules.get(made.rules.clone()).unwrap_or_default() {
        inside.push_str(code.get(copied..rule.span.start).unwrap_or_default());
        copied = rule.span.end;
    }
    inside.push_str(code.get(copied..end).unwrap_or_default());
    let toks = tokenize(&inside);
    let flags = toks.split(|t| t.kind == Kind::Punct(b';')).all(|s| s.first().is_none_or(|t| text(&inside, t) == "lookupflag"));
    flags && comments(&inside, &toks).is_empty()
}

/// `span` with the rest of its lines when they hold nothing else, or with the spaces beside it.
fn whole_lines(code: &str, span: Range<usize>) -> Range<usize> {
    let (from, to) = (line_start(code, span.start), line_end(code, span.end));
    let (clear_before, clear_after) = (blank(code, from..span.start), blank(code, span.end..to));
    let spaces = |c: char| c == ' ' || c == '\t';
    if clear_before && clear_after {
        from..next_line(code, to)
    } else if clear_before {
        let rest = code.get(span.end..to).unwrap_or_default();
        span.start..span.end.saturating_add(rest.len().saturating_sub(rest.trim_start_matches(spaces).len()))
    } else {
        let head = code.get(from..span.start).unwrap_or_default();
        span.start.saturating_sub(head.len().saturating_sub(head.trim_end_matches(spaces).len()))..span.end
    }
}

/// `snippet`'s code, which [`read`] read as `rules`, with the rule at `index` put beside another one.
/// Both must stand in the same lookup, language, flags and condition.
pub fn move_rule(entry: EntryRef, snippet: &Snippet, rules: &EntryRules, index: usize, beside: Beside) -> Result<Edited, String> {
    let code = snippet.code.as_str();
    let to = match beside {
        Beside::Above(to) | Beside::Below(to) => to,
    };
    let (rule, other) = (rules.rules.get(index).ok_or(GONE)?, rules.rules.get(to).ok_or(GONE)?);
    if index == to {
        return Err("a rule can't be moved beside itself".into());
    }
    if rule.place != other.place || rule.section != other.section {
        return Err("the two rules hold for different lookups, languages, flags or conditions: take the rule out and add it there".into());
    }
    let statement = code.get(rule.span.clone()).ok_or(GONE)?;
    let without = Snippet { code: remove(code, rules, &BTreeSet::from([index]))?, ..snippet.clone() };
    let left = read(entry, &without, "", super::MAX_RULES);
    // Taking one out leaves the others in their order.
    let to = if index < to { to.saturating_sub(1) } else { to };
    let beside = match beside {
        Beside::Above(_) => Beside::Above(to),
        Beside::Below(_) => Beside::Below(to),
    };
    put_beside(&without.code, &left, beside, statement, rule.maker.as_deref())
}
