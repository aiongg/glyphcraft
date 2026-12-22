//! The `fea-kern` format, read: the `kern` (or `dist`) and `vkrn` features of a feature file as
//! kerning groups and pairs. It reads what `file.exportFeatures {format: "fea-kern"}` writes and the same
//! shapes written by hand. Row `fea-kern` in `spec/inventory/30-formats.toml`.
//!
//! Read:
//! - class definitions `@name = [glyph … @other …];` (a class inside a class is expanded);
//! - inside `feature kern { … } kern;`, `feature dist { … } dist;` or `feature vkrn { … } vkrn;`,
//!   directly or in nested `lookup name { … } name;` blocks: `pos a b 10;`, `enum pos @a b 10;`,
//!   `pos @a @b <10 0 10 0>;`. The value of a value record is its x advance, in `vkrn` its y
//!   advance; a lone number is that advance too, as the feature-file specification has it.
//! - A rule in `vkrn` is vertical. Any other is right to left when its lookup holds
//!   `lookupflag RightToLeft;` or its name (`kern_rtl`) says `rtl`, else left to right.
//!
//! A class becomes a group on the side that faces the pair where the class stands in a rule
//! ([`facing`]). The name loses an `MMK_L_`, `MMK_R_`, `MMK_T_` or `MMK_B_` prefix; a class with
//! such a prefix is also a group when no rule uses it. Anything else (contextual rules, single adjustments, cursive and
//! mark rules, inline classes `[a b]`, glyph ranges, other features, lookups referenced by name,
//! value records that name a record or hold device tables) is skipped and counted in
//! [`FeaKern::skipped`].
//!
//! Untrusted input: the text, the classes, their members and the pairs are capped
//! ([`MAX_TEXT_BYTES`], [`MAX_CLASSES`], [`MAX_GROUP_MEMBERS`], [`MAX_PAIRS`]); a block may nest
//! [`MAX_DEPTH`] deep; values must be whole and in range. An error names the line (from 1).

use std::collections::{HashMap, HashSet};

use crate::kerning::pairs::NewPair;
use crate::kerning::{Direction, GroupSide, Position, Side, facing};
pub use crate::kerning_text::{GroupLine, MAX_GROUP_MEMBERS, MAX_PAIRS, MAX_TEXT_BYTES, VALUE_RANGE};

/// Most class definitions one file may hold.
pub const MAX_CLASSES: usize = glyphcraft_model::MAX_GLYPHS;
/// Deepest nesting of `{ }` blocks read.
pub const MAX_DEPTH: usize = 8;

/// What the kerning features give.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeaKern {
    /// One entry per group and side, in the order of the class definitions.
    pub groups: Vec<GroupLine>,
    /// Left-to-right pairs, in file order.
    pub ltr: Vec<NewPair>,
    /// Right-to-left pairs, in file order.
    pub rtl: Vec<NewPair>,
    /// Vertical pairs, the upper glyph first, in file order.
    pub vertical: Vec<NewPair>,
    /// What was not read, with a count each, as sentences.
    pub skipped: Vec<String>,
}

impl FeaKern {
    fn pairs_mut(&mut self, direction: Direction) -> &mut Vec<NewPair> {
        match direction {
            Direction::Ltr => &mut self.ltr,
            Direction::Rtl => &mut self.rtl,
            Direction::Vertical => &mut self.vertical,
        }
    }

    fn pair_count(&self) -> usize {
        self.ltr.len() + self.rtl.len() + self.vertical.len()
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ReadError {
    #[error("the feature file is {0} bytes long; the limit is {MAX_TEXT_BYTES}")]
    TooLarge(usize),
    #[error("line {line}: {message}")]
    Bad { line: usize, message: String },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Word,
    Punct,
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
    line: usize,
}

impl Token<'_> {
    fn is(&self, text: &str) -> bool {
        self.text == text
    }
}

fn is_punct(c: char) -> bool {
    "[]{};=<>".contains(c)
}

/// Splits `text` into words and punctuation; `#` starts a comment that runs to the line end.
fn tokenize(text: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut line = 1usize;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '\n' {
            line += 1;
        } else if c.is_whitespace() {
        } else if c == '#' {
            while let Some((_, n)) = chars.peek() {
                if *n == '\n' {
                    break;
                }
                chars.next();
            }
        } else if is_punct(c) {
            tokens.push(Token { kind: Kind::Punct, text: text.get(at..at + c.len_utf8()).unwrap_or(""), line });
        } else {
            let mut end = at + c.len_utf8();
            while let Some((i, n)) = chars.peek() {
                if n.is_whitespace() || is_punct(*n) || *n == '#' {
                    break;
                }
                end = i + n.len_utf8();
                chars.next();
            }
            tokens.push(Token { kind: Kind::Word, text: text.get(at..end).unwrap_or(""), line });
        }
    }
    tokens
}

/// A class definition: its members in order.
struct Class {
    members: Vec<String>,
}

struct Reader<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    classes: HashMap<String, Class>,
    /// Class names in definition order.
    class_order: Vec<String>,
    members: usize,
    out: FeaKern,
    /// The groups rules use: (side, class name) in first-use order.
    used: Vec<(GroupSide, String)>,
    used_set: HashSet<(GroupSide, String)>,
    skips: HashMap<&'static str, usize>,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<Token<'a>> {
        let t = self.peek();
        if t.is_some() {
            self.at += 1;
        }
        t
    }

    fn line(&self) -> usize {
        self.peek().or_else(|| self.tokens.last().copied()).map_or(1, |t| t.line)
    }

    fn bad(&self, message: impl Into<String>) -> ReadError {
        ReadError::Bad { line: self.line(), message: message.into() }
    }

    fn skip(&mut self, what: &'static str) {
        *self.skips.entry(what).or_insert(0) += 1;
    }

    /// Consumes tokens up to and including the next `;` outside braces; a `{ … }` block with the
    /// closing name and `;` that follows it counts as one statement.
    fn skip_statement(&mut self, depth: usize) -> Result<(), ReadError> {
        while let Some(t) = self.next() {
            if t.is(";") {
                return Ok(());
            }
            if t.is("{") {
                self.skip_block(depth + 1)?;
                // The block's closing name and `;`.
                if self.peek().is_some_and(|n| n.kind == Kind::Word) {
                    self.next();
                }
                if self.peek().is_some_and(|n| n.is(";")) {
                    self.next();
                }
                return Ok(());
            }
            if t.is("}") {
                // Leave the closing brace to the caller.
                self.at -= 1;
                return Ok(());
            }
        }
        Ok(())
    }

    /// Consumes up to and including the `}` that closes a block whose `{` was read.
    fn skip_block(&mut self, depth: usize) -> Result<(), ReadError> {
        if depth > MAX_DEPTH {
            return Err(self.bad(format!("blocks nest more than {MAX_DEPTH} deep")));
        }
        while let Some(t) = self.next() {
            if t.is("{") {
                self.skip_block(depth + 1)?;
            } else if t.is("}") {
                return Ok(());
            }
        }
        Err(self.bad("a block is not closed"))
    }

    fn read_all(&mut self) -> Result<(), ReadError> {
        while let Some(t) = self.next() {
            if t.kind == Kind::Word && t.text.starts_with('@') {
                self.at -= 1;
                self.class_definition()?;
            } else if t.is("feature") {
                let tag = self.next().filter(|n| n.kind == Kind::Word);
                let opens = self.peek().is_some_and(|n| n.is("{"));
                match tag {
                    Some(tag) if opens && (tag.is("kern") || tag.is("dist") || tag.is("vkrn")) => {
                        self.next();
                        self.body(1, if tag.is("vkrn") { Direction::Vertical } else { Direction::Ltr })?;
                        self.end_block();
                    }
                    Some(_) if opens => {
                        self.next();
                        self.skip_block(1)?;
                        self.end_block();
                        self.skip("features other than kern, dist and vkrn");
                    }
                    _ => self.skip_statement(0)?,
                }
            } else if !t.is("}") && !t.is(";") {
                self.at -= 1;
                self.skip_statement(0)?;
                self.skip("statements outside a kerning feature");
            }
        }
        Ok(())
    }

    /// The name and `;` after a block's `}`.
    fn end_block(&mut self) {
        if self.peek().is_some_and(|n| n.kind == Kind::Word) {
            self.next();
        }
        if self.peek().is_some_and(|n| n.is(";")) {
            self.next();
        }
    }

    fn class_definition(&mut self) -> Result<(), ReadError> {
        let Some(name) = self.next() else { return Ok(()) };
        let name = name.text.trim_start_matches('@').to_string();
        if !self.peek().is_some_and(|t| t.is("=")) || !self.tokens.get(self.at + 1).is_some_and(|t| t.is("[")) {
            self.skip_statement(0)?;
            self.skip("class definitions that are not a list in brackets");
            return Ok(());
        }
        self.at += 2;
        if self.classes.len() >= MAX_CLASSES && !self.classes.contains_key(&name) {
            return Err(self.bad(format!("more than {MAX_CLASSES} classes")));
        }
        let mut members: Vec<String> = Vec::new();
        loop {
            let Some(t) = self.next() else { return Err(self.bad("a class is not closed")) };
            if t.is("]") {
                break;
            }
            if t.kind == Kind::Punct {
                return Err(ReadError::Bad { line: t.line, message: format!("`{}` is not a glyph or class inside a class", t.text) });
            }
            if t.is("-") {
                return Err(ReadError::Bad { line: t.line, message: "glyph ranges in a class are not read; name each glyph".into() });
            }
            if let Some(other) = t.text.strip_prefix('@') {
                let Some(class) = self.classes.get(other) else {
                    return Err(ReadError::Bad { line: t.line, message: format!("the class @{other} is used before it is defined") });
                };
                self.members += class.members.len();
                members.extend(class.members.iter().cloned());
            } else {
                self.members += 1;
                members.push(t.text.strip_prefix('\\').unwrap_or(t.text).to_string());
            }
            if self.members > MAX_GROUP_MEMBERS {
                return Err(ReadError::Bad { line: t.line, message: format!("more than {MAX_GROUP_MEMBERS} class members") });
            }
        }
        if !self.peek().is_some_and(|t| t.is(";")) {
            return Err(self.bad("a class definition must end in `;`"));
        }
        self.next();
        for m in &members {
            Side::parse(m).map_err(|e| ReadError::Bad { line: self.line(), message: format!("class member `{}`: {e}", clip(m)) })?;
        }
        if self.classes.insert(name.clone(), Class { members }).is_none() {
            self.class_order.push(name);
        }
        Ok(())
    }

    /// The statements of a `feature` or `lookup` block whose `{` was read, up to its `}`. Its rules
    /// have `direction`; the right-to-left marks turn horizontal rules only.
    fn body(&mut self, depth: usize, direction: Direction) -> Result<(), ReadError> {
        if depth > MAX_DEPTH {
            return Err(self.bad(format!("blocks nest more than {MAX_DEPTH} deep")));
        }
        let mut direction = direction;
        loop {
            let Some(t) = self.next() else { return Err(self.bad("a block is not closed")) };
            if t.is("}") {
                return Ok(());
            }
            if t.is("lookupflag") {
                let mut flag = false;
                while let Some(n) = self.next() {
                    if n.is(";") {
                        break;
                    }
                    if n.is("RightToLeft") || n.text.parse::<u32>().is_ok_and(|v| v & 1 == 1) {
                        flag = true;
                    }
                }
                if direction != Direction::Vertical {
                    direction = if flag { Direction::Rtl } else { Direction::Ltr };
                }
            } else if t.is("lookup") {
                let name = self.next();
                match (name, self.peek()) {
                    (Some(name), Some(open)) if open.is("{") => {
                        self.next();
                        let named_rtl = direction == Direction::Ltr && name.text.to_ascii_lowercase().contains("rtl");
                        let inner = if named_rtl { Direction::Rtl } else { direction };
                        self.body(depth + 1, inner)?;
                        self.end_block();
                    }
                    _ => {
                        self.skip_statement(depth)?;
                        self.skip("lookups called by name");
                    }
                }
            } else if t.is("pos") || t.is("position") || t.is("enum") || t.is("enumerate") {
                self.at -= 1;
                self.rule(direction)?;
            } else if !t.is(";") {
                self.at -= 1;
                self.skip_statement(depth)?;
            }
        }
    }

    /// One `[enum] pos x y value;` statement, from its first keyword.
    fn rule(&mut self, direction: Direction) -> Result<(), ReadError> {
        let first_line = self.line();
        let mut words: Vec<Token<'a>> = Vec::new();
        let mut value: Option<i64> = None;
        let mut unsupported: Option<&'static str> = None;
        let mut ended = false;
        while let Some(t) = self.next() {
            if t.is(";") {
                ended = true;
                break;
            }
            if t.is("}") {
                self.at -= 1;
                break;
            }
            if t.is("<") {
                // A value record: placement x, y, advance x, y; the advance along the text is the value.
                let mut numbers = Vec::new();
                let mut closed = false;
                while let Some(n) = self.next() {
                    if n.is(">") {
                        closed = true;
                        break;
                    }
                    if n.is(";") || n.is("}") {
                        self.at -= 1;
                        break;
                    }
                    numbers.push(n);
                }
                if !closed {
                    return Err(ReadError::Bad { line: t.line, message: "a value record is not closed with `>`".into() });
                }
                match numbers.as_slice() {
                    [a, b, c, d] if [a, b, c, d].iter().all(|n| n.text.parse::<i64>().is_ok()) => {
                        let advance = if direction == Direction::Vertical { d } else { c };
                        value = Some(advance.text.parse::<i64>().unwrap_or(0));
                    }
                    _ => unsupported = Some("value records that are not four whole numbers"),
                }
            } else if t.is("[") {
                unsupported = Some("rules with an inline class in brackets");
                while let Some(n) = self.next() {
                    if n.is("]") {
                        break;
                    }
                    if n.is(";") {
                        self.at -= 1;
                        break;
                    }
                }
            } else if t.kind == Kind::Punct {
                unsupported = Some("rules with unknown punctuation");
            } else if matches!(t.text, "pos" | "position" | "enum" | "enumerate") {
            } else {
                words.push(t);
            }
        }
        if !ended && self.peek().is_none() {
            return Err(ReadError::Bad { line: first_line, message: "a rule must end in `;`".into() });
        }
        if let Some(what) = unsupported {
            self.skip(what);
            return Ok(());
        }
        // Operands are glyph and class names; a number last is the value.
        if value.is_none()
            && let Some(last) = words.last()
            && let Some(v) = whole(last.text)
        {
            value = Some(v);
            words.pop();
        }
        if words.iter().any(|w| whole(w.text).is_some()) {
            self.skip("rules that are not a pair with a value");
            return Ok(());
        }
        let (Some(value), [left, right]) = (value, words.as_slice()) else {
            self.skip("rules that are not a pair with a value");
            return Ok(());
        };
        if matches!(left.text, "cursive" | "mark" | "base" | "ligature") {
            self.skip("cursive and mark rules");
            return Ok(());
        }
        let value = value as f64;
        if !VALUE_RANGE.contains(&value) {
            return Err(ReadError::Bad { line: left.line, message: format!("the value {value} is outside -32768 to 32767") });
        }
        let mut sides = Vec::with_capacity(2);
        for (tok, position) in [(left, Position::First), (right, Position::Second)] {
            let side = self.rule_side(tok, direction, position)?;
            sides.push(side);
        }
        let (Some(l), Some(r)) = (sides.first().cloned(), sides.get(1).cloned()) else { return Ok(()) };
        if self.out.pair_count() >= MAX_PAIRS {
            return Err(ReadError::Bad { line: left.line, message: format!("more than {MAX_PAIRS} pairs") });
        }
        self.out.pairs_mut(direction).push(NewPair { left: l, right: r, value });
        Ok(())
    }

    fn rule_side(&mut self, tok: &Token<'a>, direction: Direction, position: Position) -> Result<Side, ReadError> {
        let bad = |message: String| ReadError::Bad { line: tok.line, message };
        match tok.text.strip_prefix('@') {
            Some(class) => {
                let name = group_name(class);
                let side = facing(direction, position);
                if self.used_set.insert((side, class.to_string())) {
                    self.used.push((side, class.to_string()));
                }
                Side::parse(&format!("@{name}")).map_err(|e| bad(format!("class @{}: {e}", clip(class))))
            }
            None => Side::parse(tok.text.strip_prefix('\\').unwrap_or(tok.text)).map_err(|e| bad(format!("glyph `{}`: {e}", clip(tok.text)))),
        }
    }
}

/// A whole number as feature code spells it.
fn whole(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if digits.is_empty() || digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The class-name prefix of each group side, naming where the glyphs stand in the pair:
/// `MMK_L_` is the right side of the glyphs on the left, `MMK_T_` the bottom side of the upper
/// glyphs.
const PREFIXES: [(&str, GroupSide); 4] =
    [("MMK_L_", GroupSide::Right), ("MMK_R_", GroupSide::Left), ("MMK_T_", GroupSide::Bottom), ("MMK_B_", GroupSide::Top)];

/// The class name of a group on `side`, without the `@`.
pub fn class_name(side: GroupSide, group: &str) -> String {
    let prefix = PREFIXES.iter().find(|(_, s)| *s == side).map_or("", |(p, _)| p);
    format!("{prefix}{group}")
}

/// The group a class name stands for: without its side prefix.
fn group_name(class: &str) -> &str {
    PREFIXES.iter().find_map(|(p, _)| class.strip_prefix(*p)).unwrap_or(class)
}

/// The side a prefixed class name says.
fn named_side(class: &str) -> Option<GroupSide> {
    PREFIXES.iter().find(|(p, _)| class.starts_with(*p)).map(|(_, side)| *side)
}

fn clip(text: &str) -> String {
    text.chars().take(40).collect()
}

/// Reads the kerning of a feature file.
pub fn read(text: &str) -> Result<FeaKern, ReadError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(ReadError::TooLarge(text.len()));
    }
    let mut r = Reader {
        tokens: tokenize(text.strip_prefix('\u{feff}').unwrap_or(text)),
        at: 0,
        classes: HashMap::new(),
        class_order: Vec::new(),
        members: 0,
        out: FeaKern::default(),
        used: Vec::new(),
        used_set: HashSet::new(),
        skips: HashMap::new(),
    };
    r.read_all()?;
    // Groups: every class a rule uses, on the side where it stood, and every prefixed class on
    // the side its name says.
    let mut wanted: Vec<(GroupSide, String)> = Vec::new();
    let mut seen: HashSet<(GroupSide, String)> = HashSet::new();
    for class in &r.class_order {
        if let Some(side) = named_side(class)
            && seen.insert((side, class.clone()))
        {
            wanted.push((side, class.clone()));
        }
        for (side, used) in &r.used {
            if used == class && seen.insert((*side, class.clone())) {
                wanted.push((*side, class.clone()));
            }
        }
    }
    let mut at: HashMap<(GroupSide, String), usize> = HashMap::new();
    for (side, class) in wanted {
        let Some(def) = r.classes.get(&class) else { continue };
        let name = group_name(&class).to_string();
        let gi = *at.entry((side, name.clone())).or_insert_with(|| {
            r.out.groups.push(GroupLine { side, name: name.clone(), members: Vec::new() });
            r.out.groups.len() - 1
        });
        if let Some(g) = r.out.groups.get_mut(gi) {
            for m in &def.members {
                if !g.members.contains(m) {
                    g.members.push(m.clone());
                }
            }
        }
    }
    let mut skips: Vec<(&str, usize)> = r.skips.iter().map(|(k, v)| (*k, *v)).collect();
    skips.sort();
    r.out.skipped = skips.into_iter().map(|(what, n)| format!("{n} {what} were not read")).collect();
    Ok(r.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPORT: &str = "@MMK_L_O = [O Q];\n@MMK_R_V = [V W];\n@MMK_R_A = [A];\n\nfeature kern {\nlookup kern_ltr {\n    pos A V -50;\n    enum pos A @MMK_R_V -40;\n    enum pos @MMK_L_O V -30;\n    pos @MMK_L_O @MMK_R_A -20;\n} kern_ltr;\n\nlookup kern_rtl {\n    pos alef lam <-12 0 -12 0>;\n} kern_rtl;\n} kern;\n";

    fn glyph(n: &str) -> Side {
        Side::Glyph(n.into())
    }

    fn group(n: &str) -> Side {
        Side::Group(n.into())
    }

    #[test]
    fn reads_exported_shape() {
        let doc = read(EXPORT).unwrap();
        let pair = |l: Side, r: Side, v: f64| NewPair { left: l, right: r, value: v };
        assert_eq!(
            doc.ltr,
            vec![
                pair(glyph("A"), glyph("V"), -50.0),
                pair(glyph("A"), group("V"), -40.0),
                pair(group("O"), glyph("V"), -30.0),
                pair(group("O"), group("A"), -20.0),
            ]
        );
        assert_eq!(doc.rtl, vec![pair(glyph("alef"), glyph("lam"), -12.0)]);
        let side = |s: GroupSide, n: &str| doc.groups.iter().find(|g| g.side == s && g.name == n).map(|g| g.members.clone());
        assert_eq!(side(GroupSide::Right, "O"), Some(vec!["O".to_string(), "Q".to_string()]));
        assert_eq!(side(GroupSide::Left, "V"), Some(vec!["V".to_string(), "W".to_string()]));
        assert_eq!(side(GroupSide::Left, "A"), Some(vec!["A".to_string()]));
        assert!(doc.skipped.is_empty(), "{:?}", doc.skipped);
    }

    #[test]
    fn rtl_group_stands_on_the_facing_side() {
        // In a right-to-left rule the first glyph faces the pair with its left side.
        let doc = read("@MMK_R_x = [a];\n@MMK_L_y = [b];\nfeature kern { lookupflag RightToLeft; pos @MMK_R_x @MMK_L_y -5; } kern;").unwrap();
        assert_eq!(doc.rtl.len(), 1);
        let sides: Vec<_> = doc.groups.iter().map(|g| (g.side, g.name.as_str())).collect();
        assert_eq!(sides, vec![(GroupSide::Left, "x"), (GroupSide::Right, "y")]);
    }

    #[test]
    fn vkrn_rules_are_vertical_pairs_with_top_and_bottom_groups() {
        let text = "@MMK_T_o = [A];\n@MMK_B_o = [T];\n@MMK_B_spare = [V];\nfeature kern { pos A T -80; } kern;\nfeature vkrn {\n  lookupflag RightToLeft;\n  lookup v_rtl { pos A T <1 2 3 -12>; } v_rtl;\n  pos T A 7;\n  enum pos A @MMK_B_o 5;\n  pos @MMK_T_o @MMK_B_o <0 0 0 -30>;\n} vkrn;\n";
        let doc = read(text).unwrap();
        let pair = |l: Side, r: Side, v: f64| NewPair { left: l, right: r, value: v };
        assert_eq!(doc.ltr, vec![pair(glyph("A"), glyph("T"), -80.0)]);
        assert!(doc.rtl.is_empty(), "a right-to-left mark does not turn a vertical rule");
        assert_eq!(
            doc.vertical,
            vec![
                pair(glyph("A"), glyph("T"), -12.0),
                pair(glyph("T"), glyph("A"), 7.0),
                pair(glyph("A"), group("o"), 5.0),
                pair(group("o"), group("o"), -30.0),
            ]
        );
        let sides: Vec<_> = doc.groups.iter().map(|g| (g.side, g.name.as_str(), g.members.join(" "))).collect();
        assert_eq!(
            sides,
            vec![(GroupSide::Bottom, "o", "A".to_string()), (GroupSide::Top, "o", "T".to_string()), (GroupSide::Top, "spare", "V".to_string())]
        );
        assert!(doc.skipped.is_empty(), "{:?}", doc.skipped);
        assert!(read("feature vkrn { pos A V <0 0 0 40000>; } vkrn;").unwrap_err().to_string().contains("outside"));
        // The limit is over the pairs of every direction.
        let halves =
            |n: usize| format!("feature kern {{ {} }} kern; feature vkrn {{ {} }} vkrn;", "pos A V 1;".repeat(MAX_PAIRS / 2), "pos A V 1;".repeat(n));
        assert!(read(&halves(MAX_PAIRS - MAX_PAIRS / 2)).is_ok());
        assert!(read(&halves(MAX_PAIRS - MAX_PAIRS / 2 + 1)).unwrap_err().to_string().contains("pairs"));
    }

    #[test]
    fn skips_what_it_does_not_read() {
        let text = "languagesystem DFLT dflt;\nfeature liga { sub f i by f_i; } liga;\nfeature kern { pos A <1 2 3 4> -5; pos [A B] V -4; pos A 7; pos A V 3; } kern;";
        let doc = read(text).unwrap();
        assert_eq!(doc.ltr.len(), 1);
        assert!(doc.skipped.iter().any(|s| s.contains("features other than kern")));
        assert!(doc.skipped.iter().any(|s| s.contains("inline class")));
    }

    #[test]
    fn hostile_input_is_refused() {
        let many: String = (0..MAX_CLASSES + 1).map(|i| format!("@c{i} = [a];\n")).collect();
        assert!(read(&many).unwrap_err().to_string().contains("classes"));
        assert!(read("feature kern { pos A V 40000; } kern;").is_err());
        assert!(read("feature kern { pos A V 1.5; } kern;").is_ok());
        assert!(read("@a = [b -").is_err());
        let deep = format!("feature kern {{ {}", "lookup l { ".repeat(MAX_DEPTH + 2));
        assert!(read(&deep).is_err());
        assert!(read("feature kern { pos A V -5;").is_err());
    }
}
