//! The start and the end of a word as a place beside a letter ([`Edges`]).
//!
//! Feature code has no word for "no letter here": the end of the text cannot be matched. It is written the other way
//! round, the letter stays as it is where a letter follows, and then changes everywhere else. `ignore` ends the search
//! of its whole lookup, so in the lookup of the other rules it would keep the letter from every rule below it. Each such
//! rule therefore stands in a named lookup of its own:
//!
//! ```text
//! lookup wordEdge1 {
//!     lookupflag IgnoreMarks;
//!     sub f' [b h k l] by f.short;
//!     ignore sub f' @WordLetters, f' @InsideWord @WordLetters;
//!     sub f' by f.short;
//!     lookupflag 0;
//! } wordEdge1;
//! ```
//!
//! This is "f before b, h, k, l or at the end of a word". The reader gives the block as one rule. It writes the block
//! anew from what it read and compares: a block that somebody changed by hand in another way reads as the single rules it
//! holds.
//!
//! **What counts as a letter** is said by two classes, which Update keeps up to date:
//! - [`LETTERS`]: letters of every script and figures. `f2` and `2f` are one word, as in Unicode's word boundaries; raised
//!   figures (`f²`) and fractions are not part of it.
//! - [`INSIDE`]: the same with the apostrophe (`'`, `’`) and the middle dot (`·`), which belong to a word between two
//!   letters: the t of `don’t` starts no word, the s of `dogs’ ` ends one.
//!
//! A hyphen, a period and every other sign end a word. Marks are passed over, unless the rule names one itself.
//! A class of that name that the user wrote is left as it is and counts.

use glyphcraft_model::Features;

use super::edit::Parts;
use super::{Item, Pattern, Rule, RuleKind};
use crate::glyph_refs::{Kind, text, tokenize};

/// The class of what a word is made of.
pub const LETTERS: &str = "WordLetters";
/// The class of what a word has between its letters, the letters included.
pub const INSIDE: &str = "InsideWord";
/// The start of a word among the letters before the one that changes.
pub const START: &str = "<start>";
/// The end of a word among those after it.
pub const END: &str = "<end>";

/// What the names of the lookups begin with.
const LOOKUP: &str = "wordEdge";
const SKIP_MARKS: &str = "IgnoreMarks";

/// The places at the start and end of a word a rule holds for, beside its letters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub start: bool,
    pub end: bool,
    /// Marks between the letters are passed over.
    pub skips_marks: bool,
}

impl Edges {
    pub fn any(self) -> bool {
        self.start || self.end
    }
}

/// A name for the lookup of a new rule that no lookup of the font has.
pub fn free_name(features: &Features) -> String {
    let mut most = 0u32;
    for entry in features.prefixes.iter().chain(&features.features) {
        for (at, _) in entry.code.match_indices(LOOKUP) {
            let rest = entry.code.get(at.saturating_add(LOOKUP.len())..).unwrap_or_default();
            let digits = rest.get(..rest.bytes().take_while(u8::is_ascii_digit).count()).unwrap_or_default();
            most = most.max(digits.parse().unwrap_or(0));
        }
    }
    format!("{LOOKUP}{}", most.saturating_add(1))
}

/// The lookup that `parts` is written as, its lines divided by `\n`.
pub(super) fn written(parts: &Parts) -> Result<String, String> {
    let Edges { start, end, skips_marks } = parts.edges;
    if parts.exception {
        return Err("an exception can't stand at the start or end of a word: write a rule for the letters that change there".into());
    }
    if (start && parts.before.len() > 1) || (end && parts.after.len() > 1) {
        return Err("the start or end of a word stands for one place: put it into one list with the letters that do as well".into());
    }
    let input = parts.input.iter().map(|i| format!("{i}'")).collect::<Vec<_>>().join(" ");
    let sub = |before: &[String], after: &[String]| -> Result<String, String> {
        let one = Parts { before: before.to_vec(), after: after.to_vec(), edges: Edges::default(), ..parts.clone() };
        Ok(format!("    {}", one.statement("sub", true)?))
    };
    // The lines for the letters after it, with `before` in front of it.
    let to_the_right = |before: &[String], out: &mut Vec<String>| -> Result<(), String> {
        if end {
            if !parts.after.is_empty() {
                out.push(sub(before, &parts.after)?);
            }
            let front: String = before.iter().map(|b| format!("{b} ")).collect();
            out.push(format!("    ignore sub {front}{input} @{LETTERS}, {front}{input} @{INSIDE} @{LETTERS};"));
            out.push(sub(before, &[])?);
        } else {
            out.push(sub(before, &parts.after)?);
        }
        Ok(())
    };
    let mut lines = vec![format!("lookup {} {{", parts.lookup)];
    if skips_marks {
        lines.push(format!("    lookupflag {SKIP_MARKS};"));
    }
    if start {
        if !parts.before.is_empty() {
            to_the_right(&parts.before, &mut lines)?;
        }
        lines.push(format!("    ignore sub @{LETTERS} {input}, @{LETTERS} @{INSIDE} {input};"));
        to_the_right(&[], &mut lines)?;
    } else {
        to_the_right(&parts.before, &mut lines)?;
    }
    if skips_marks {
        lines.push(format!("    lookupflag {};", if parts.flags.is_empty() { "0" } else { &parts.flags }));
    }
    lines.push(format!("}} {};", parts.lookup));
    Ok(lines.join("\n"))
}

/// A lookup read as one rule.
pub(super) struct Folded {
    pub lookup: String,
    pub pattern: Pattern,
    pub change: Option<RuleKind>,
    pub results: Vec<Item>,
    pub edges: Edges,
}

/// The rule that the lookup `block` of `code` says with `inner`, the rules in it, when [`written`] writes it just so.
pub(super) fn fold(code: &str, block: std::ops::Range<usize>, inner: &[Rule]) -> Option<Folded> {
    let said = code.get(block)?;
    if !said.contains(LETTERS) {
        return None;
    }
    let plain = |r: &Rule| {
        let letters = || r.pattern.before.iter().chain(&r.pattern.input).chain(&r.pattern.after);
        r.position.is_none() && !r.reverse && letters().all(|i| i.lookups.is_empty()) && matches!(r.kind, RuleKind::Contextual | RuleKind::Exception)
    };
    if !inner.iter().all(plain) {
        return None;
    }
    let is_letters = |items: &[Item]| matches!(items, [one] if one.class.as_deref() == Some(LETTERS));
    let exception = |r: &Rule| r.kind == RuleKind::Exception;
    let keeps_start = |r: &Rule| exception(r) && is_letters(&r.pattern.before) && r.pattern.after.is_empty();
    let start = inner.iter().any(keeps_start);
    let end = inner.iter().any(|r| exception(r) && is_letters(&r.pattern.after));
    let (first, last) = (inner.first()?, inner.last()?);
    let before = if keeps_start(first) { Vec::new() } else { first.pattern.before.clone() };
    let with_after = inner.iter().find(|r| !exception(r) && !r.pattern.after.is_empty());
    let after = with_after.map(|r| r.pattern.after.clone()).unwrap_or_default();

    let toks = tokenize(said);
    let words: Vec<&str> = toks.iter().map(|t| text(said, t)).collect();
    let flags: Vec<String> = toks
        .split(|t| matches!(t.kind, Kind::Punct(b';' | b'{')))
        .filter(|s| s.first().is_some_and(|t| text(said, t) == "lookupflag"))
        .map(|s| s.iter().skip(1).map(|t| text(said, t)).collect::<Vec<_>>().join(" "))
        .collect();
    let skips_marks = flags.first().is_some_and(|f| f == SKIP_MARKS);
    let edges = Edges { start, end, skips_marks };
    if !edges.any() {
        return None;
    }
    let spelled = |items: &[Item]| -> Vec<String> { items.iter().map(|i| code.get(i.span.clone()).unwrap_or_default().to_string()).collect() };
    let lookup = (*words.get(1)?).to_string();
    let parts = Parts {
        before: spelled(&before),
        input: spelled(&last.pattern.input),
        after: spelled(&after),
        results: spelled(&last.results),
        choice: last.change == Some(RuleKind::Alternates),
        edges,
        lookup: lookup.clone(),
        flags: flags.last().filter(|f| *f != "0").cloned().unwrap_or_default(),
        ..Parts::default()
    };
    let anew = written(&parts).ok()?;
    let same = tokenize(&anew).iter().map(|t| text(&anew, t)).eq(words.iter().copied());
    same.then(|| Folded {
        lookup,
        pattern: Pattern { before, input: last.pattern.input.clone(), after },
        change: last.change,
        results: last.results.clone(),
        edges,
    })
}
