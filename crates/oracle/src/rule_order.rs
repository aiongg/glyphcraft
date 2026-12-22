//! Whether two orders of one lookup's rules can shape text differently.
//!
//! A shaper applies the first rule of a lookup that matches, so the order of two rules counts
//! exactly when one run of glyphs can match both of them: `sub f f by f_f;` ahead of
//! `sub f f i by f_f_i;` keeps the second from ever applying, while two rules about different
//! glyphs may stand in any order. The rules are read from the feature code [`crate::layout`]
//! compares. Pair adjustments are left out: their subtables decide more than their order does,
//! and [`crate::evaluate::kerning`] works out what they give.

use std::collections::{BTreeSet, HashMap, VecDeque};

/// Most rule pairs and class members looked at for one lookup.
const MAX_WORK: usize = 20_000_000;

/// How two orders of the same rules relate.
#[derive(Debug, PartialEq)]
pub(crate) enum Order {
    /// No run of glyphs matches two rules that changed places.
    Equivalent,
    /// Two rules that can match the same glyphs, in the first list's order.
    Conflict(String, String),
    /// The rules took more than [`MAX_WORK`] steps.
    TooMany,
}

/// What a rule matches.
struct Rule<'a> {
    /// The glyphs of each position, the context before the input included.
    items: Vec<BTreeSet<&'a str>>,
    /// The position of the first input glyph.
    first: usize,
    /// How many input glyphs a contextual rule has; 0 for a rule without context marks.
    inputs: usize,
    /// The lookups a contextual rule calls, by position after `first`.
    calls: Vec<(usize, &'a str)>,
    /// The rule states its result itself (a replacement or a value).
    states_result: bool,
}

/// The text after a `<…>` value that `text` starts with, nested ones included.
fn after_value(text: &str) -> Option<&str> {
    let mut depth = 0usize;
    for (i, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return text.get(i + 1..);
                }
            }
            _ => {}
        }
    }
    None
}

/// Reads one rule; `None` for a line that is no rule, or an attachment rule (its mark class
/// names its subtable, so another subtable order changes the line itself).
fn rule(line: &str) -> Option<Rule<'_>> {
    let body = line.trim_start_matches(['#', ' ']).trim_end_matches(';');
    let body = body.strip_prefix("ignore ").unwrap_or(body);
    let body = ["sub ", "pos ", "rsub "].iter().find_map(|k| body.strip_prefix(k))?;
    if ["base ", "mark ", "ligature "].iter().any(|k| body.starts_with(k)) {
        return None;
    }
    let mut rest = body.strip_prefix("cursive ").unwrap_or(body).trim_start();
    let mut out = Rule { items: Vec::new(), first: 0, inputs: 0, calls: Vec::new(), states_result: false };
    while !rest.is_empty() {
        let glyphs: BTreeSet<&str> = if let Some(after) = rest.strip_prefix('[') {
            let (class, tail) = after.split_once(']')?;
            rest = tail;
            class.split_whitespace().collect()
        } else if rest.starts_with('<') {
            rest = after_value(rest)?.trim_start();
            out.states_result = true;
            continue;
        } else {
            let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '\'' | '[' | '<')).unwrap_or(rest.len());
            let (word, tail) = rest.split_at(end);
            rest = tail.trim_start_matches(' ');
            match word {
                "" => return None,
                "by" | "from" => {
                    out.states_result = true;
                    break;
                }
                "lookup" => {
                    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    let (name, tail) = rest.split_at(end);
                    out.calls.push((out.items.len().checked_sub(1)?, name));
                    rest = tail.trim_start();
                    continue;
                }
                word if word.parse::<i64>().is_ok() => {
                    out.states_result = true;
                    continue;
                }
                word => {
                    if let Some(marked) = tail.strip_prefix('\'') {
                        rest = marked;
                        if out.inputs == 0 {
                            out.first = out.items.len();
                        }
                        out.inputs += 1;
                    }
                    out.items.push([word].into());
                    rest = rest.trim_start();
                    continue;
                }
            }
        };
        if let Some(marked) = rest.strip_prefix('\'') {
            rest = marked;
            if out.inputs == 0 {
                out.first = out.items.len();
            }
            out.inputs += 1;
        }
        out.items.push(glyphs);
        rest = rest.trim_start();
    }
    let first = out.first;
    for (at, _) in &mut out.calls {
        *at = at.checked_sub(first)?;
    }
    (!out.items.is_empty()).then_some(out)
}

/// Whether some run of glyphs matches both rules and the two do different things to it.
fn conflict(a: &Rule, b: &Rule) -> bool {
    let contextual = a.inputs > 0 && b.inputs > 0 && !a.states_result && !b.states_result;
    if contextual && a.inputs == b.inputs && a.calls == b.calls {
        return false;
    }
    // The rules aligned at their first input glyph, over the positions both of them name.
    let before = a.first.min(b.first);
    let x = a.items.iter().skip(a.first.saturating_sub(before));
    let y = b.items.iter().skip(b.first.saturating_sub(before));
    x.zip(y).all(|(p, q)| !p.is_disjoint(q))
}

/// Whether `line` adjusts a pair of glyphs without context.
pub(crate) fn is_pair(line: &str) -> bool {
    line.starts_with("pos ") && !line.starts_with("pos cursive ") && rule(line).is_some_and(|r| r.inputs == 0 && r.items.len() == 2)
}

/// Compares the order of `ours` with that of `theirs`, which hold the same lines.
pub(crate) fn compare(ours: &[String], theirs: &[String]) -> Order {
    if ours == theirs {
        return Order::Equivalent;
    }
    let mut places: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (i, line) in theirs.iter().enumerate() {
        places.entry(line).or_default().push_back(i);
    }
    let mut work = 0usize;
    // The rules read so far: their place in `theirs`, and which of them start with each glyph.
    let mut read: Vec<(usize, &str, Rule)> = Vec::new();
    let mut starting: HashMap<&str, Vec<usize>> = HashMap::new();
    for line in ours {
        let Some(place) = places.get_mut(line.as_str()).and_then(VecDeque::pop_front) else { continue };
        if is_pair(line) {
            continue;
        }
        let Some(r) = rule(line) else { continue };
        let Some(glyphs) = r.items.get(r.first).cloned() else { continue };
        for g in &glyphs {
            let earlier = starting.entry(*g).or_default();
            for (their_place, text, other) in earlier.iter().filter_map(|&i| read.get(i)) {
                work += 1;
                if *their_place > place && conflict(other, &r) {
                    return Order::Conflict((*text).to_string(), line.clone());
                }
            }
            earlier.push(read.len());
            work += 1;
            if work > MAX_WORK {
                return Order::TooMany;
            }
        }
        read.push((place, line.as_str(), r));
    }
    Order::Equivalent
}

#[cfg(test)]
mod tests {
    use super::{Order, compare, is_pair};

    fn order(a: &[&str], b: &[&str]) -> Order {
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<String>>();
        compare(&own(a), &own(b))
    }

    #[test]
    fn only_rules_that_can_match_the_same_glyphs_conflict() {
        let swapped = |a: &str, b: &str| order(&[a, b], &[b, a]);
        for (a, b, conflicts) in [
            ("sub f f i by f_f_i;", "sub f f by f_f;", true),
            ("sub f i by f_i;", "sub f l by f_l;", false),
            ("sub a by b;", "sub a by c;", true),
            ("ignore sub x a' b;", "sub a' lookup L0;", true),
            ("ignore sub x a' b;", "sub y a' lookup L0;", false),
            ("sub [a b]' lookup L0 c;", "sub b' lookup L1 [c d];", true),
            ("sub [a b]' lookup L0 c;", "sub b' lookup L1 d;", false),
            // The same call on the same input: whichever comes first does the same.
            ("sub a' lookup L0 c;", "sub a' lookup L0 [c d];", false),
            ("sub a' lookup L0 b' c;", "sub a' lookup L0 [c b];", true),
            ("pos A 10;", "pos [A B] <0 5 0 0 <device NULL> <device 11 1> <device NULL> <device NULL>>;", true),
            ("pos cursive A <anchor 1 2> <anchor NULL>;", "pos cursive B <anchor 1 2> <anchor NULL>;", false),
            ("rsub a [b c]' by [d e];", "rsub [a x] [c]' by [f];", true),
        ] {
            let got = swapped(a, b);
            assert_eq!(matches!(got, Order::Conflict(..)), conflicts, "{a} / {b}: {got:?}");
        }
        assert_eq!(order(&["sub a by b;", "sub a by c;"], &["sub a by b;", "sub a by c;"]), Order::Equivalent);
    }

    #[test]
    fn pairs_are_told_from_other_rules() {
        assert!(is_pair("pos A V -40;"));
        assert!(is_pair("pos [A B] <0 0 -10 5> [V] <0 0 0 0>;"));
        for other in ["pos A 20;", "pos A' lookup L0 V;", "pos base A <anchor 0 0> mark @x;", "sub f i by f_i;", "lookupflag IgnoreMarks;"] {
            assert!(!is_pair(other), "{other}");
        }
    }
}
