//! A message as the code writes it, turned into the templates a catalog has: placeholders named after what the code puts
//! there, one row per wording, and both sentences of a count in one row.

use std::collections::{BTreeSet, HashMap};

use quote::ToTokens;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{BinOp, Block, Expr, Lit, Member, Pat, Stmt, Token, UnOp};

/// A part of a message.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    Hole(Hole),
    /// One of several texts, which the code chooses by a condition.
    Either(Vec<(When, Vec<Piece>)>),
}

/// A value put into a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    /// The placeholder's name.
    pub name: String,
    /// The expression as it is written, to tell two values with one name apart.
    pub of: String,
}

/// When the code takes a wording: by the count of the expression it holds, or by something else.
#[derive(Clone, Debug, PartialEq)]
pub enum When {
    Zero(String),
    One(String),
    Many(String),
    Otherwise,
}

/// A row of the catalog, before it is written: `{` and `}` of the text itself are doubled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Message(String),
    /// The sentence for one and the sentence for more.
    Count(String, String),
}

/// Why a message has no row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    /// Two counts choose words in one sentence.
    TwoCounts,
    /// More wordings than [`MAX_WAYS`].
    ManyWays,
}

/// The most wordings of one message.
const MAX_WAYS: usize = 8;

/// How deep an expression is followed.
const MAX_DEPTH: usize = 24;

/// What the names in an expression stand for.
#[derive(Clone, Copy)]
pub struct Names<'a> {
    /// The texts of the local variables, the innermost scope last; `None` for one whose value only the run knows.
    pub locals: &'a [HashMap<String, Option<Vec<Piece>>>],
    /// The texts of the constants.
    pub consts: &'a dyn Fn(&str) -> Option<String>,
}

impl Names<'_> {
    fn text(&self, name: &str) -> Option<Vec<Piece>> {
        if let Some(local) = self.locals.iter().rev().find_map(|scope| scope.get(name)) {
            return local.clone();
        }
        if !is_const(name) {
            return None;
        }
        (self.consts)(name).map(|text| vec![Piece::Text(text)])
    }
}

/// `MAX_NODES`.
fn is_const(name: &str) -> bool {
    name.len() > 1 && name.chars().any(|c| c.is_ascii_uppercase()) && !name.chars().any(|c| c.is_ascii_lowercase())
}

/// The pieces of the message `expr` gives.
#[cfg(test)]
fn pieces(expr: &Expr, names: Names) -> Vec<Piece> {
    written(expr, names, MAX_DEPTH).unwrap_or_else(|| vec![Piece::Hole(hole(expr))])
}

/// The pieces of `expr` where the code has its text; `None` where only the run knows it.
pub fn written(expr: &Expr, names: Names, depth: usize) -> Option<Vec<Piece>> {
    let depth = depth.checked_sub(1)?;
    match expr {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(s) => Some(vec![Piece::Text(s.value())]),
            Lit::Int(n) => Some(vec![Piece::Text(n.base10_digits().to_owned())]),
            Lit::Char(c) => Some(vec![Piece::Text(c.value().to_string())]),
            _ => None,
        },
        Expr::Macro(m) if m.mac.path.segments.last().is_some_and(|s| s.ident == "format" || s.ident == "format_args") => {
            format(&arguments(m.mac.tokens.clone())?, names, depth)
        }
        Expr::Reference(e) => written(&e.expr, names, depth),
        Expr::Paren(e) => written(&e.expr, names, depth),
        Expr::Group(e) => written(&e.expr, names, depth),
        Expr::Block(e) => written(tail(&e.block)?, names, depth),
        Expr::If(e) => {
            let (_, other) = e.else_branch.as_ref()?;
            let (then_when, else_when) = whens(&e.cond);
            let then = written(tail(&e.then_branch)?, names, depth)?;
            Some(vec![Piece::Either(vec![(then_when, then), (else_when, written(other, names, depth)?)])])
        }
        // `glyphcraft_model::noun(n, "path", "paths")`
        Expr::Call(call) if called(&call.func) == "noun" && call.args.len() == 3 => {
            let mut args = call.args.iter();
            let of = key(args.next()?);
            let (one, many) = (written(args.next()?, names, depth)?, written(args.next()?, names, depth)?);
            Some(vec![Piece::Either(vec![(When::One(of.clone()), one), (When::Many(of), many)])])
        }
        Expr::Match(e) => {
            let of = key(&e.expr);
            let by_count = e.arms.iter().any(|arm| arm_number(&arm.pat) == Some(1));
            let ways = e.arms.iter().map(|arm| {
                let when = match arm_number(&arm.pat) {
                    _ if !by_count || arm.guard.is_some() => When::Otherwise,
                    Some(0) => When::Zero(of.clone()),
                    Some(1) => When::One(of.clone()),
                    _ => When::Many(of.clone()),
                };
                Some((when, written(&arm.body, names, depth)?))
            });
            Some(vec![Piece::Either(ways.collect::<Option<Vec<_>>>()?)])
        }
        Expr::MethodCall(e) if e.args.is_empty() && is_same_text(&e.method.to_string()) => written(&e.receiver, names, depth),
        Expr::Call(e) if e.args.len() == 1 && is_wrapper(&called(&e.func)) => written(e.args.first()?, names, depth),
        Expr::Path(e) => names.text(&e.path.get_ident()?.to_string()),
        _ => None,
    }
}

/// The number the pattern of an arm is.
fn arm_number(pat: &Pat) -> Option<u64> {
    let Pat::Lit(lit) = pat else { return None };
    let Lit::Int(n) = &lit.lit else { return None };
    n.base10_parse().ok()
}

/// The expression a block of nothing else gives.
fn tail(block: &Block) -> Option<&Expr> {
    match block.stmts.as_slice() {
        [Stmt::Expr(expr, None)] => Some(expr),
        _ => None,
    }
}

/// When the branches of an `if` with the condition `cond` are taken.
fn whens(cond: &Expr) -> (When, When) {
    let unknown = (When::Otherwise, When::Otherwise);
    let Expr::Binary(b) = cond else { return unknown };
    let Some(n) = number(&b.right) else { return unknown };
    let of = key(&b.left);
    let (one, many) = (When::One(of.clone()), When::Many(of));
    match (&b.op, n) {
        (BinOp::Eq(_), 1) | (BinOp::Lt(_), 2) | (BinOp::Le(_), 1) => (one, many),
        (BinOp::Ne(_), 1) | (BinOp::Gt(_), 1) | (BinOp::Ge(_), 2) => (many, one),
        _ => unknown,
    }
}

fn number(expr: &Expr) -> Option<u64> {
    match expr {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Int(n) => n.base10_parse().ok(),
            Lit::Float(n) => n.base10_parse::<f64>().ok().filter(|n| *n == 1.0).map(|_| 1),
            _ => None,
        },
        _ => None,
    }
}

/// The arguments of a macro that takes expressions.
pub fn arguments(tokens: proc_macro2::TokenStream) -> Option<Vec<Expr>> {
    Punctuated::<Expr, Token![,]>::parse_terminated.parse2(tokens).ok().map(|args| args.into_iter().collect())
}

/// The pieces of `format!(args)`.
pub fn format(args: &[Expr], names: Names, depth: usize) -> Option<Vec<Piece>> {
    let (Expr::Lit(first), rest) = args.split_first()? else { return None };
    let Lit::Str(text) = &first.lit else { return None };
    let mut by_place = Vec::new();
    let mut by_name = HashMap::new();
    for arg in rest {
        match arg {
            Expr::Assign(a) => {
                by_name.insert(key(&a.left), &*a.right);
            }
            other => by_place.push(other),
        }
    }
    let value = |name: &str, next: &mut usize| {
        let place = if name.is_empty() {
            *next += 1;
            Some(*next - 1)
        } else {
            name.parse::<usize>().ok()
        };
        let given = place.map_or_else(|| by_name.get(name).copied(), |at| by_place.get(at).copied());
        match given {
            Some(expr) => written(expr, names, depth).unwrap_or_else(|| vec![Piece::Hole(hole(expr))]),
            None if place.is_some() => vec![Piece::Hole(Hole { name: "value".into(), of: name.into() })],
            None => names.text(name).unwrap_or_else(|| vec![Piece::Hole(Hole { name: called_as(name), of: name.into() })]),
        }
    };
    Some(split(&text.value(), value))
}

/// The pieces of the format string `text`; `value` gives those of an argument by its name or place (empty for the next),
/// and counts the places taken.
pub fn split(text: &str, value: impl Fn(&str, &mut usize) -> Vec<Piece>) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut next = 0;
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        let (before, found) = rest.split_at_checked(at).unwrap_or((rest, ""));
        plain.push_str(before);
        if let Some(after) = found.strip_prefix("{{") {
            plain.push('{');
            rest = after;
        } else if let Some(after) = found.strip_prefix("}}") {
            plain.push('}');
            rest = after;
        } else if let Some((inner, after)) = found.strip_prefix('{').and_then(|inner| inner.split_once('}')) {
            if !plain.is_empty() {
                out.push(Piece::Text(std::mem::take(&mut plain)));
            }
            let name = inner.split_once(':').map_or(inner, |(name, _)| name).trim();
            out.extend(value(name, &mut next));
            rest = after;
        } else {
            // No format string: the brace is text.
            plain.extend(found.chars().next());
            rest = found.get(1..).unwrap_or_default();
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        out.push(Piece::Text(plain));
    }
    out
}

/// The value of `expr` as a placeholder.
pub fn hole(expr: &Expr) -> Hole {
    Hole { name: named(expr, MAX_DEPTH), of: key(expr) }
}

/// `expr` as it is written, without what only borrows or reads through it.
fn key(expr: &Expr) -> String {
    match expr {
        Expr::Reference(e) => key(&e.expr),
        Expr::Paren(e) => key(&e.expr),
        Expr::Unary(e) if matches!(e.op, UnOp::Deref(_)) => key(&e.expr),
        other => other.to_token_stream().to_string().replace(' ', ""),
    }
}

/// Methods that give the text of what they are called on.
fn is_same_text(method: &str) -> bool {
    matches!(
        method,
        "to_string"
            | "to_owned"
            | "into"
            | "clone"
            | "as_str"
            | "as_ref"
            | "as_deref"
            | "into_owned"
            | "to_string_lossy"
            | "display"
            | "trim"
            | "cloned"
            | "copied"
            | "unwrap_or_default"
            | "get"
            | "borrow"
            | "deref"
    )
}

/// Functions and constructors around the text they are given.
fn is_wrapper(name: &str) -> bool {
    matches!(
        name,
        "from" | "Some" | "Ok" | "Borrowed" | "Owned" | "format_number" | "number" | "num" | "grouped" | "quoted" | "fmt_g" | "fmt" | "new"
    )
}

/// The last name of the function `func`.
pub fn called(func: &Expr) -> String {
    match func {
        Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
        Expr::Paren(p) => called(&p.expr),
        _ => String::new(),
    }
}

/// What the placeholder for `expr` is called.
fn named(expr: &Expr, depth: usize) -> String {
    const VALUE: &str = "value";
    let Some(depth) = depth.checked_sub(1) else { return VALUE.into() };
    match expr {
        Expr::Path(p) => p.path.segments.last().map_or_else(|| VALUE.into(), |s| called_as(&s.ident.to_string())),
        Expr::Field(f) => match &f.member {
            Member::Named(name) => called_as(&name.to_string()),
            Member::Unnamed(_) => named(&f.base, depth),
        },
        Expr::MethodCall(m) => match m.method.to_string().as_str() {
            "len" | "count" => "n".into(),
            // `t.glyph.name()` is a name; the methods of a text or a list say nothing of what it is.
            method if m.args.is_empty() && !is_same_text(method) && !is_plumbing(method) => called_as(method),
            _ => named(&m.receiver, depth),
        },
        Expr::Call(c) => {
            let name = called(&c.func);
            match c.args.first() {
                Some(first) if is_wrapper(&name) || name.is_empty() => named(first, depth),
                _ => called_as(&name),
            }
        }
        Expr::Reference(e) => named(&e.expr, depth),
        Expr::Paren(e) => named(&e.expr, depth),
        Expr::Group(e) => named(&e.expr, depth),
        Expr::Unary(e) => named(&e.expr, depth),
        Expr::Cast(e) => named(&e.expr, depth),
        Expr::Try(e) => named(&e.expr, depth),
        Expr::Index(e) => named(&e.expr, depth),
        Expr::Binary(e) => match &*e.left {
            Expr::Lit(_) => named(&e.right, depth),
            left => named(left, depth),
        },
        Expr::Block(e) => tail(&e.block).map_or_else(|| VALUE.into(), |expr| named(expr, depth)),
        _ => VALUE.into(),
    }
}

/// Methods that say how a value is read, and not what it is.
fn is_plumbing(method: &str) -> bool {
    matches!(
        method,
        "iter"
            | "into_iter"
            | "chars"
            | "bytes"
            | "abs"
            | "round"
            | "floor"
            | "ceil"
            | "unwrap"
            | "first"
            | "last"
            | "to_vec"
            | "as_bytes"
            | "is_empty"
            | "rev"
            | "to_uppercase"
            | "to_lowercase"
            | "to_ascii_lowercase"
            | "to_ascii_uppercase"
            | "collect"
    )
}

/// The placeholder for something the code calls `name`.
pub fn called_as(name: &str) -> String {
    let name = name.trim_start_matches("r#").trim_start_matches('_');
    if is_const(name) {
        let has = |words: &[&str]| name.split('_').any(|part| words.contains(&part));
        return match () {
            () if has(&["MAX", "LIMIT", "MOST"]) => "limit".into(),
            () if has(&["MIN", "LEAST"]) => "min".into(),
            () => name.to_ascii_lowercase(),
        };
    }
    if name.is_empty() || name == "self" { "value".into() } else { name.into() }
}

/// A piece with every choice made.
#[derive(Clone, Debug, PartialEq)]
enum Flat {
    Text(String),
    Hole(Hole),
}

/// Which wording of a count is wanted.
#[derive(Clone, Copy, PartialEq)]
enum Count {
    Zero,
    One,
    Many,
}

/// The rows of a message: one per wording, and one for both sentences of a count.
pub fn rows(pieces: &[Piece]) -> Result<Vec<Row>, Trouble> {
    let mut counted = BTreeSet::new();
    let mut zero = false;
    counts(pieces, &mut counted, &mut zero);
    let mut counted = counted.into_iter();
    let of = counted.next();
    if counted.next().is_some() {
        return Err(Trouble::TwoCounts);
    }
    let ways = |count| ways(pieces, count).ok_or(Trouble::ManyWays);
    let Some(of) = of else { return Ok(ways(Count::Many)?.iter().map(|way| single(way)).collect()) };
    let mut out = Vec::new();
    if zero {
        out.extend(ways(Count::Zero)?.iter().map(|way| single(way)));
    }
    let (one, many) = (ways(Count::One)?, ways(Count::Many)?);
    if one.len() == many.len() {
        for (one, many) in one.into_iter().zip(many) {
            match sentences(one.clone(), &many, &of) {
                Some(row) => out.push(row),
                None => out.extend([single(&one), single(&many)]),
            }
        }
    } else {
        out.extend(one.iter().chain(&many).map(|way| single(way)));
    }
    Ok(out)
}

fn counts(pieces: &[Piece], found: &mut BTreeSet<String>, zero: &mut bool) {
    for piece in pieces {
        let Piece::Either(ways) = piece else { continue };
        for (when, pieces) in ways {
            match when {
                When::One(of) | When::Many(of) => {
                    found.insert(of.clone());
                }
                When::Zero(_) => *zero = true,
                When::Otherwise => {}
            }
            counts(pieces, found, zero);
        }
    }
}

/// Every wording of `pieces` for `count`; `None` when there are too many.
fn ways(pieces: &[Piece], count: Count) -> Option<Vec<Vec<Flat>>> {
    let mut out: Vec<Vec<Flat>> = vec![Vec::new()];
    for piece in pieces {
        let next: Vec<Vec<Flat>> = match piece {
            Piece::Text(text) => vec![vec![Flat::Text(text.clone())]],
            Piece::Hole(hole) => vec![vec![Flat::Hole(hole.clone())]],
            Piece::Either(choices) => {
                let mut next = Vec::new();
                for (when, pieces) in choices {
                    let fits = match when {
                        When::Zero(_) => count == Count::Zero,
                        When::One(_) => count == Count::One,
                        When::Many(_) => count == Count::Many,
                        When::Otherwise => true,
                    };
                    if fits {
                        next.extend(ways(pieces, count)?);
                    }
                }
                next
            }
        };
        if next.len().checked_mul(out.len()).is_none_or(|all| all > MAX_WAYS) {
            return None;
        }
        out = out.iter().flat_map(|before| next.iter().map(move |after| [before.as_slice(), after.as_slice()].concat())).collect();
    }
    Some(out)
}

/// The row with both sentences, `None` when they do not hold the same values.
fn sentences(mut one: Vec<Flat>, many: &[Flat], of: &str) -> Option<Row> {
    let has_count = |way: &[Flat]| way.iter().any(|flat| matches!(flat, Flat::Hole(hole) if hole.of == of));
    if !has_count(many) {
        return None;
    }
    if !has_count(&one) {
        // `1 link` beside `{n} links`.
        let (at, before, after) = one.iter().enumerate().find_map(|(at, flat)| match flat {
            Flat::Text(text) => a_one(text).map(|(before, after)| (at, before.to_owned(), after.to_owned())),
            Flat::Hole(_) => None,
        })?;
        let count = Flat::Hole(Hole { name: "n".into(), of: of.to_owned() });
        one.splice(at..=at, [Flat::Text(before), count, Flat::Text(after)]);
    }
    let names = names(many, Some(of));
    let known = one.iter().all(|flat| matches!(flat, Flat::Text(_)) || matches!(flat, Flat::Hole(hole) if names.contains_key(&hole.of)));
    let used =
        |way: &[Flat]| way.iter().filter_map(|flat| if let Flat::Hole(hole) = flat { Some(hole.of.clone()) } else { None }).collect::<Vec<_>>();
    let (mut first, mut second) = (used(&one), used(many));
    first.sort();
    second.sort();
    (known && first == second).then(|| Row::Count(shown(&one, &names), shown(many, &names)))
}

/// `text` before and after a 1 that stands alone.
fn a_one(text: &str) -> Option<(&str, &str)> {
    text.match_indices('1').find_map(|(at, _)| {
        let (before, rest) = text.split_at_checked(at)?;
        let after = rest.strip_prefix('1')?;
        let part = |c: char| c.is_alphanumeric() || c == '.';
        (!before.ends_with(part) && !after.starts_with(part)).then_some((before, after))
    })
}

fn single(way: &[Flat]) -> Row {
    Row::Message(shown(way, &names(way, None)))
}

/// The placeholder of each value: the count is `n`, and a second value of a name has a number behind it.
fn names(way: &[Flat], count: Option<&str>) -> HashMap<String, String> {
    let mut names: HashMap<String, String> = count.map(|of| (of.to_owned(), "n".to_owned())).into_iter().collect();
    for flat in way {
        let Flat::Hole(hole) = flat else { continue };
        if names.contains_key(&hole.of) {
            continue;
        }
        let taken: BTreeSet<&str> = names.values().map(String::as_str).collect();
        let name = std::iter::once(hole.name.clone())
            .chain((2..=way.len() + 2).map(|n| format!("{}{n}", hole.name)))
            .find(|name| !taken.contains(name.as_str()))
            .unwrap_or_else(|| hole.name.clone());
        names.insert(hole.of.clone(), name);
    }
    names
}

fn shown(way: &[Flat], names: &HashMap<String, String>) -> String {
    way.iter()
        .map(|flat| match flat {
            Flat::Text(text) => text.replace('{', "{{").replace('}', "}}"),
            Flat::Hole(hole) => format!("{{{}}}", names.get(&hole.of).unwrap_or(&hole.name)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(code: &str) -> Result<Vec<Row>, Trouble> {
        let file: Block = syn::parse_str(&format!("{{ {code} }}")).expect("code");
        let mut scope = HashMap::new();
        let mut last = None;
        for stmt in &file.stmts {
            match stmt {
                Stmt::Local(local) => {
                    let Pat::Ident(name) = &local.pat else { panic!("a plain variable") };
                    let scopes = [scope.clone()];
                    let names = Names { locals: &scopes, consts: &|_| None };
                    let init = local.init.as_ref().expect("a value");
                    scope.insert(name.ident.to_string(), written(&init.expr, names, MAX_DEPTH));
                }
                Stmt::Expr(expr, _) => last = Some(expr.clone()),
                Stmt::Macro(m) => last = Some(Expr::Macro(syn::ExprMacro { attrs: Vec::new(), mac: m.mac.clone() })),
                Stmt::Item(_) => {}
            }
        }
        let scopes = [scope];
        let consts = |name: &str| (name == "KEY").then(|| "vert".to_owned());
        rows(&pieces(&last.expect("a message"), Names { locals: &scopes, consts: &consts }))
    }

    fn message(text: &str) -> Row {
        Row::Message(text.into())
    }

    /// Placeholders have the names of the values, whatever way the code writes them.
    #[test]
    fn placeholders_are_named_after_the_expression() {
        let cases = [
            (r#"format!("glyph `{}` has no layer `{id}`", t.glyph)"#, "glyph `{glyph}` has no layer `{id}`"),
            (r#"format!("`{}`: {e}", g.name.as_str())"#, "`{name}`: {e}"),
            (r#"format!("the layer has {} shapes, not {}", layer.shapes.len(), other.len())"#, "the layer has {n} shapes, not {n2}"),
            (r#"format!("at most {MAX_NODES} nodes in `{KEY}`")"#, "at most {limit} nodes in `vert`"),
            (r#"format!("from {:.1} to {1:>4}", format_number(*min), max as f64)"#, "from {min} to {max}"),
            (r#"format!("{a} and {b} and {a}")"#, "{a} and {b} and {a}"),
            (r#"format!("{}: {}", self.0, format!("no {what}"))"#, "{value}: no {what}"),
            (r#"format!("give {{x, y}}, got {kind}", kind = kind(other))"#, "give {{x, y}}, got {kind}"),
            (r#""the point {x} is text""#, "the point {{x}} is text"),
        ];
        for (code, template) in cases {
            assert_eq!(of(code), Ok(vec![message(template)]), "{code}");
        }
    }

    #[test]
    fn a_count_gives_both_sentences() {
        let one_and_more = |one: &str, more: &str| Ok(vec![Row::Count(one.into(), more.into())]);
        for (code, expected) in [
            (
                r#"format!("the file has {count} error{}; stop", if count == 1 { "" } else { "s" })"#,
                one_and_more("the file has {n} error; stop", "the file has {n} errors; stop"),
            ),
            (
                r#"let s = if bad.len() != 1 { "s" } else { "" }; format!("{} glyph{s} of {font}", bad.len())"#,
                one_and_more("{n} glyph of {font}", "{n} glyphs of {font}"),
            ),
            (
                r#"format!("{} open {paths} left out", open.len(), paths = glyphcraft_model::noun(open.len(), "path was", "paths were"))"#,
                one_and_more("{n} open path was left out", "{n} open paths were left out"),
            ),
            (r#"if n == 1 { "1 link".to_string() } else { format!("{n} links") }"#, one_and_more("{n} link", "{n} links")),
            (
                r#"match n { 0 => "no links".into(), 1 => format!("1 link"), n => format!("{n} links") }"#,
                Ok(vec![message("no links"), Row::Count("{n} link".into(), "{n} links".into())]),
            ),
            // Sentences without the count are two messages.
            (r#"if n > 1 { "they are locked" } else { "it is locked" }"#, Ok(vec![message("it is locked"), message("they are locked")])),
            (r#"format!("{} {a} glyph{} {b} step{}", 0, if a == 1 { "" } else { "s" }, if b == 1 { "" } else { "s" })"#, Err(Trouble::TwoCounts)),
        ] {
            assert_eq!(of(code), expected, "{code}");
        }
    }

    #[test]
    fn a_choice_gives_every_wording() {
        let code = r#"let side = match s { Side::A => "left", _ => "right" }; format!("the {side} side {}moves", if ok { "" } else { "never " })"#;
        let expected = ["the left side moves", "the left side never moves", "the right side moves", "the right side never moves"];
        assert_eq!(of(code), Ok(expected.map(message).to_vec()));
        let many = r#"let a = if x { "a" } else { "b" }; let b = if y { "c" } else { "d" }; format!("{a}{b}{a}{b}")"#;
        assert_eq!(of(many), Err(Trouble::ManyWays));
    }
}
