//! The second pass: every text in the sources of a crate, read with `syn`.

use std::collections::HashMap;

use proc_macro2::{Span, TokenStream, TokenTree};
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, BinOp, Block, Expr, Fields, Ident, ImplItemFn, Item, Lit, LitStr, Macro, Member, Pat, ReturnType, Signature, Stmt, Token,
    Visibility,
};

use super::english;
use super::known::{Known, Role, is_test, item_attributes, role_of, type_name};
use super::template::{self, Names, Piece, Row, Trouble, called, called_as};

/// Where a text comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A row of `craft::ui::words!`.
    Word,
    /// A name out of a table.
    Name,
    /// `#[error("…")]`.
    Error,
    /// A literal the code makes a message of.
    Message,
    /// Reads like a name of the window, but nothing says that it is drawn.
    Perhaps,
}

/// The first column of a row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Context {
    /// Looked up by its English, in the context named here.
    Plain(String),
    Plural,
    Message,
    MessagePlural,
}

/// A text and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub context: Context,
    /// The second column, not yet escaped.
    pub source: String,
    pub line: usize,
    /// The item of the file that holds it.
    pub item: String,
}

/// A text the list has no row for, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub why: Why,
    pub text: String,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    TwoCounts,
    ManyWays,
    /// A piece of a sentence that the code puts together.
    Fragment,
}

/// A text a part of the window draws itself, and no lookup in sight.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub how: How,
    /// The text, or the code that gives it.
    pub text: String,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// Written in the code: it shows in English in every language.
    Untranslated,
    /// Given as `unsorted(..)`: nobody has said yet whether it is a text of the app or a name.
    Unsorted,
    /// A value. It may be looked up where it is made, or be a name out of the font.
    Value,
}

#[derive(Debug, Default)]
pub struct Texts {
    pub found: Vec<Found>,
    pub left: Vec<Left>,
    /// Only for the window.
    pub drawn: Vec<Drawn>,
    /// The tables of words whose English the app uses too, in its status line and its messages.
    pub in_english: Vec<String>,
}

/// Reads the texts of `file`. `window` is set for the sources of the window, whose names are looked at closely.
pub fn read(krate: &str, file: &syn::File, known: &Known, window: bool) -> Texts {
    let mut reader =
        Reader { krate, known, window, role: Role::Unsaid, result: Role::Unsaid, item: String::new(), locals: Vec::new(), texts: Texts::default() };
    reader.visit_file(file);
    reader.texts
}

struct Reader<'a> {
    krate: &'a str,
    known: &'a Known,
    window: bool,
    /// What the expression being read is for.
    role: Role,
    /// What the function being read gives.
    result: Role,
    item: String,
    locals: Vec<HashMap<String, Option<Vec<Piece>>>>,
    texts: Texts,
}

/// Macros whose texts nobody sees in the window: the log, tests, what the compiler reads. `cmd` describes a command,
/// which the tables at run time have.
const UNSEEN: &[&str] = &[
    "trace",
    "debug",
    "info",
    "warn",
    "error",
    "log",
    "print",
    "println",
    "eprint",
    "eprintln",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "include_str",
    "include_bytes",
    "include",
    "env",
    "option_env",
    "matches",
    "concat",
    "stringify",
    "cfg",
    "cmd",
    "compile_error",
];

/// Functions that look for their argument in a text, or read a key.
const COMPARES: &[&str] = &[
    "contains",
    "starts_with",
    "ends_with",
    "strip_prefix",
    "strip_suffix",
    "find",
    "rfind",
    "split",
    "rsplit",
    "split_once",
    "rsplit_once",
    "splitn",
    "matches",
    "match_indices",
    "replace",
    "replacen",
    "trim_matches",
    "trim_start_matches",
    "trim_end_matches",
    "eq",
    "eq_ignore_ascii_case",
    "expect",
    "join",
    "id_source",
    "id_salt",
    "from_static",
    "unique",
    "contains_key",
    "remove",
    "entry",
];

/// Functions that take a message, whatever they call it.
const TELLS: &[&str] = &[
    "Err",
    "bad",
    "invalid",
    "ok_or",
    "ok_or_else",
    "map_err",
    "err",
    "refuse",
    "refused",
    "fail",
    "unsupported",
    "bad_request",
    "syntax",
    "unreadable",
];

/// Functions around a text that leave it what it is.
const PASSES: &[&str] =
    &["Some", "Ok", "from", "Borrowed", "Owned", "Static", "new", "into", "to_string", "to_owned", "clone", "then", "then_some", "then_with"];

/// Functions that draw a text as it is, and which of their arguments (after the receiver) it is.
const DRAWS: &[(&str, &[usize])] = &[
    // `Painter::text(pos, anchor, text, font, color)`
    ("text", &[2]),
    ("layout", &[0]),
    ("layout_no_wrap", &[0]),
    ("simple", &[0]),
    ("simple_singleline", &[0]),
    ("on_hover_text", &[0]),
    ("on_disabled_hover_text", &[0]),
    ("on_hover_text_at_pointer", &[0]),
    ("hint_text", &[0]),
    ("labeled", &[2]),
    ("selected", &[3]),
    ("slider", &[2]),
    ("label", &[0]),
    ("heading", &[0]),
];

/// Of the ones above, those other things have too: how many arguments they take here.
const COUNTED: &[(&str, usize)] =
    &[("text", 5), ("layout", 4), ("layout_no_wrap", 3), ("labeled", 3), ("selected", 4), ("slider", 3), ("label", 1), ("heading", 1)];

/// What gives a text in the language of the window, or says that it has none (`glyphcraft_kit::tongue`).
const LOOKS_UP: &[&str] =
    &["t", "told", "told_as", "ours", "own", "all_own", "fill", "count", "shown", "name", "message", "unsorted", "all_unsorted"];

/// The tables read at run time.
const TABLES: &[&str] = &["CommandSpec", "UiCommand", "CheckSpec", "ScreenDef", "SectionDef", "ToolInfo", "SettingDef", "ParamSpec", "FieldSpec"];

impl Reader<'_> {
    fn in_role<T>(&mut self, role: Role, read: impl FnOnce(&mut Self) -> T) -> T {
        let before = std::mem::replace(&mut self.role, role);
        let out = read(self);
        self.role = before;
        out
    }

    fn expr(&mut self, role: Role, expr: &Expr) {
        self.in_role(role, |r| r.visit_expr(expr));
    }

    fn pieces_of(&self, args: &[Expr]) -> Option<Vec<Piece>> {
        let consts = |name: &str| self.known.text(self.krate, name);
        template::format(args, Names { locals: &self.locals, consts: &consts }, 24)
    }

    /// Takes the message `pieces` into the list where it is one.
    fn message(&mut self, kind: Kind, pieces: &[Piece], role: Role, line: usize) {
        if role == Role::Never {
            return;
        }
        let rows = match template::rows(pieces) {
            Ok(rows) => rows,
            Err(trouble) => {
                let why = if trouble == Trouble::TwoCounts { Why::TwoCounts } else { Why::ManyWays };
                let text = first_wording(pieces);
                if is_message(&text, role) {
                    self.texts.left.push(Left { why, text, line });
                }
                return;
            }
        };
        for row in rows {
            match row {
                Row::Message(text) => {
                    for part in english::for_a_person(&text).split('\n') {
                        self.row(kind, Context::Message, part, None, role, line);
                    }
                }
                Row::Count(one, many) => {
                    let (one, many) = (english::for_a_person(&one), english::for_a_person(&many));
                    let (ones, manys): (Vec<&str>, Vec<&str>) = (one.split('\n').collect(), many.split('\n').collect());
                    if ones.len() != manys.len() {
                        continue;
                    }
                    for (one, many) in ones.into_iter().zip(manys) {
                        if one == many {
                            self.row(kind, Context::Message, one, None, role, line);
                        } else {
                            self.row(kind, Context::MessagePlural, one, Some(many), role, line);
                        }
                    }
                }
            }
        }
    }

    fn row(&mut self, kind: Kind, context: Context, text: &str, many: Option<&str>, role: Role, line: usize) {
        if !is_message(text, role) {
            return;
        }
        if is_fragment(text) {
            self.texts.left.push(Left { why: Why::Fragment, text: text.into(), line });
            return;
        }
        let source = many.map_or_else(|| text.to_owned(), |many| format!("{text}|{many}"));
        self.texts.found.push(Found { kind, context, source, line, item: self.item.clone() });
    }

    fn name(&mut self, text: &str, line: usize) {
        // One row serves a name with and without it (`Tongue::name`).
        let text = text.trim_end_matches('…');
        if has_word(text, 2) && !english::kept(text) && !is_parameters(text) {
            self.add_name(Kind::Name, text, line);
        }
    }

    fn add_name(&mut self, kind: Kind, text: &str, line: usize) {
        let found = Found { kind, context: Context::Plain(String::new()), source: text.to_owned(), line, item: self.item.clone() };
        self.texts.found.push(found);
    }

    /// A literal by itself.
    fn literal(&mut self, text: &str, line: usize) {
        match self.role {
            Role::Never => {}
            Role::Name => self.name(text, line),
            role => {
                self.message(Kind::Message, &[Piece::Text(text.to_owned())], role, line);
                let looks_drawn = self.window && role == Role::Unsaid && starts_like_a_name(text) && has_word(text, 3);
                if looks_drawn && (!is_message(text, role) || is_title(text)) && !english::kept(text) && !is_one_word_key(text) {
                    self.add_name(Kind::Perhaps, text.trim_end_matches('…'), line);
                }
            }
        }
    }

    /// Keeps the texts that the call of `name` draws without a lookup.
    fn drawn(&mut self, owner: Option<&str>, name: &str, args: &[&Expr]) {
        if matches!(name, "unsorted" | "all_unsorted") {
            if let Some(arg) = args.first() {
                self.texts.drawn.push(Drawn { how: How::Unsorted, text: code(arg), line: arg.span().start().line });
            }
            return;
        }
        let rich = [0_usize];
        let places: &[usize] = match (owner, name) {
            (Some("RichText"), "new") => &rich,
            _ if COUNTED.iter().any(|(of, count)| *of == name && *count != args.len()) => return,
            _ => match DRAWS.iter().find(|(of, _)| *of == name) {
                Some((_, places)) => places,
                None => return,
            },
        };
        for arg in places.iter().filter_map(|at| args.get(*at)) {
            let mut looked = LooksUp(false);
            looked.visit_expr(arg);
            // What a `RichText` holds counts where it is made.
            if looked.0 || is_rich(arg) {
                continue;
            }
            let line = arg.span().start().line;
            let consts = |name: &str| self.known.text(self.krate, name);
            let written = template::written(inner(arg), Names { locals: &self.locals, consts: &consts }, 24);
            let drawn = match written {
                Some(pieces) => {
                    let text = first_wording(&pieces);
                    if !has_word(&text, 2) || english::kept(&text) {
                        continue;
                    }
                    Drawn { how: How::Untranslated, text, line }
                }
                None => Drawn { how: How::Value, text: code(arg), line },
            };
            self.texts.drawn.push(drawn);
        }
    }

    fn call(&mut self, owner: Option<&str>, name: &str, args: &[&Expr]) {
        if self.window {
            self.drawn(owner, name, args);
            let role = match name {
                "t" | "ours" => Some(Role::Name),
                "from" if owner == Some("Label") => Some(Role::Name),
                "told" | "told_as" => Some(Role::Message),
                "own" | "all_own" => Some(Role::Never),
                _ => None,
            };
            if let Some(role) = role {
                args.iter().for_each(|arg| self.expr(role, arg));
                return;
            }
        }
        let known = self.known.arguments(owner, name, args.len());
        for (at, (arg, known)) in args.iter().zip(known).enumerate() {
            if (at == 0 && UNDO.contains(&name)) || (at == 1 && name == "undo_label") {
                self.step(known, arg);
                continue;
            }
            let role = match known {
                _ if COMPARES.contains(&name) => Role::Never,
                _ if TELLS.contains(&name) => Role::Message,
                _ if PASSES.contains(&name) && owner.is_none_or(|owner| matches!(owner, "String" | "Cow" | "Label" | "Arc" | "Rc" | "Box")) => {
                    self.role
                }
                known => known,
            };
            self.expr(role, arg);
        }
    }

    /// The name of an undo step, which the history shows in the words of the window: every literal `expr` can come to,
    /// through `if`, `match` and blocks. What is not a literal is read in `role`.
    fn step(&mut self, role: Role, expr: &Expr) {
        match expr {
            Expr::Lit(lit) => {
                if let Lit::Str(label) = &lit.lit {
                    self.name(&label.value(), label.span().start().line);
                }
            }
            Expr::Paren(e) => self.step(role, &e.expr),
            Expr::Group(e) => self.step(role, &e.expr),
            Expr::Reference(e) => self.step(role, &e.expr),
            Expr::Block(e) => self.step_of(role, &e.block),
            Expr::If(e) => {
                self.expr(Role::Unsaid, &e.cond);
                self.step_of(role, &e.then_branch);
                if let Some((_, other)) = &e.else_branch {
                    self.step(role, other);
                }
            }
            Expr::Match(e) => {
                self.expr(Role::Unsaid, &e.expr);
                for arm in &e.arms {
                    if let Some((_, guard)) = &arm.guard {
                        self.expr(Role::Unsaid, guard);
                    }
                    self.step(role, &arm.body);
                }
            }
            other => self.expr(role, other),
        }
    }

    fn step_of(&mut self, role: Role, block: &Block) {
        match block.stmts.as_slice() {
            [Stmt::Expr(last, None)] => self.step(role, last),
            _ => self.in_role(role, |r| r.visit_block(block)),
        }
    }

    fn macro_of(&mut self, mac: &Macro) {
        let name = mac.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        self.macro_named(&name, &mac.tokens, mac.span());
    }

    fn macro_named(&mut self, name: &str, tokens: &TokenStream, span: Span) {
        if UNSEEN.contains(&name) {
            return;
        }
        match name {
            "words" => match syn::parse2::<Words>(tokens.clone()) {
                Ok(words) => self.words(words),
                Err(_) => log(&format!("words! at line {} has a row the report cannot read", span.start().line)),
            },
            "format" | "format_args" | "write" | "writeln" => {
                let Some(args) = template::arguments(tokens.clone()) else { return self.tokens(tokens.clone()) };
                let skipped = usize::from(name.starts_with("write"));
                let args = args.get(skipped..).unwrap_or_default();
                if let Some(pieces) = self.pieces_of(args) {
                    let role = if self.role == Role::Name { Role::Message } else { self.role };
                    self.message(Kind::Message, &pieces, role, span.start().line);
                }
                for arg in args.iter().skip(1) {
                    let arg = if let Expr::Assign(a) = arg { &*a.right } else { arg };
                    // A text of the code itself is in the message already.
                    let consts = |name: &str| self.known.text(self.krate, name);
                    if template::written(arg, Names { locals: &self.locals, consts: &consts }, 24).is_none() {
                        self.expr(Role::Unsaid, arg);
                    }
                }
            }
            "json" => self.tokens(tokens.clone()),
            "fill" | "count" if self.window => self.filled(name, tokens),
            _ => match template::arguments(tokens.clone()) {
                Some(args) => args.iter().for_each(|arg| self.expr(self.role, arg)),
                None => self.tokens(tokens.clone()),
            },
        }
    }

    /// `fill!("Delete {name}", name)` and `count!(n, "{n} glyph", "{n} glyphs")`: looked up as they stand in the code.
    fn filled(&mut self, name: &str, tokens: &TokenStream) {
        let Some(args) = template::arguments(tokens.clone()) else { return };
        let mut texts = Vec::new();
        for arg in &args {
            match arg {
                Expr::Lit(syn::ExprLit { lit: Lit::Str(text), .. }) => texts.push(text),
                Expr::Assign(value) => self.expr(Role::Unsaid, &value.right),
                other => self.expr(Role::Unsaid, other),
            }
        }
        let (context, source) = match texts.as_slice() {
            [one, many] if name == "count" => (Context::Plural, format!("{}|{}", one.value(), many.value())),
            [text] if name == "fill" && has_word(&text.value(), 2) => (Context::Plain(String::new()), text.value()),
            _ => return,
        };
        let line = texts.first().map_or(0, |text| text.span().start().line);
        self.texts.found.push(Found { kind: Kind::Name, context, source, line, item: self.item.clone() });
    }

    /// Reads tokens that are no expressions, such as those of `json!`: a literal after a key, and macros in them.
    fn tokens(&mut self, tokens: TokenStream) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        let mut key: Option<String> = None;
        for (at, tree) in trees.iter().enumerate() {
            let is_punct = |at: usize, c: char| matches!(trees.get(at), Some(TokenTree::Punct(p)) if p.as_char() == c);
            match tree {
                TokenTree::Group(group) => {
                    let called =
                        at.checked_sub(2).and_then(|at| if let Some(TokenTree::Ident(name)) = trees.get(at) { Some(name.to_string()) } else { None });
                    match called.filter(|_| at.checked_sub(1).is_some_and(|at| is_punct(at, '!'))) {
                        Some(name) => {
                            let role = key.as_deref().map_or(Role::Unsaid, role_of);
                            self.in_role(role, |r| r.macro_named(&name, &group.stream(), group.span()));
                        }
                        None => self.in_role(Role::Unsaid, |r| r.tokens(group.stream())),
                    }
                }
                TokenTree::Literal(literal) => {
                    let Ok(Lit::Str(text)) = syn::parse_str::<Lit>(&literal.to_string()) else { continue };
                    if is_punct(at + 1, ':') {
                        key = Some(text.value());
                        continue;
                    }
                    let role = key.as_deref().map_or(Role::Unsaid, role_of);
                    let line = literal.span().start().line;
                    self.in_role(role, |r| r.literal(&text.value(), line));
                }
                TokenTree::Punct(p) if p.as_char() == ',' => key = None,
                TokenTree::Punct(_) | TokenTree::Ident(_) => {}
            }
        }
    }

    fn words(&mut self, words: Words) {
        self.item = words.name;
        for WordRow { context, source, line } in words.rows {
            self.texts.found.push(Found { kind: Kind::Word, context, source, line, item: self.item.clone() });
        }
    }

    /// The rows of `#[error("…")]` over `fields`.
    fn error(&mut self, attributes: &[Attribute], fields: &Fields) {
        for attribute in attributes.iter().filter(|a| a.path().is_ident("error")) {
            let Ok(ErrorText { text, args }) = attribute.parse_args() else { continue };
            let args: Vec<&Expr> = args.iter().collect();
            let pieces = template::split(&text.value(), |name, next| {
                let place = if name.is_empty() { Some(0) } else { name.parse::<usize>().ok() };
                let of = |name: String, of: String| vec![Piece::Hole(template::Hole { name, of })];
                match place {
                    Some(_) if name.is_empty() => {
                        *next += 1;
                        match args.get(*next - 1) {
                            Some(arg) => vec![Piece::Hole(template::hole(arg))],
                            None => of("value".into(), next.to_string()),
                        }
                    }
                    Some(place) => of(in_tuple(fields, place, &text.value()), name.to_owned()),
                    None => match called_as(name) {
                        limit if limit != name => {
                            self.known.text(self.krate, name).map_or_else(|| of(limit, name.to_owned()), |text| vec![Piece::Text(text)])
                        }
                        name => of(name.clone(), name),
                    },
                }
            });
            self.message(Kind::Error, &pieces, Role::Message, text.span().start().line);
        }
    }

    /// Reads a function: its last expression and what it returns are what it gives.
    fn function(&mut self, signature: &Signature, block: &Block) {
        let gives_text = match &signature.output {
            ReturnType::Type(_, ty) => {
                let ty = quote::ToTokens::to_token_stream(ty).to_string();
                ty.contains("str") || ty.contains("String") || ty.contains("Label")
            }
            ReturnType::Default => false,
        };
        let role = role_of(&signature.ident.to_string());
        let role = if gives_text && matches!(role, Role::Name | Role::Message) { role } else { Role::Unsaid };
        let (result, locals) = (std::mem::replace(&mut self.result, role), std::mem::take(&mut self.locals));
        self.in_role(role, |r| r.visit_block(block));
        self.result = result;
        self.locals = locals;
    }
}

/// Methods whose first argument is the name of an undo step.
const UNDO: &[&str] = &["edit", "edit_renaming", "edit_named", "store", "begin_change"];

fn log(text: &str) {
    eprintln!("i18n-report: {text}");
}

/// The placeholder of the field `place` of a tuple in the message `text`: by its type, and by the word before it.
fn in_tuple(fields: &Fields, place: usize, text: &str) -> String {
    const NOUNS: &[&str] = &[
        "glyph",
        "layer",
        "axis",
        "master",
        "class",
        "group",
        "table",
        "feature",
        "file",
        "path",
        "command",
        "key",
        "tag",
        "lookup",
        "instance",
        "anchor",
        "font",
        "name",
        "script",
        "language",
        "setting",
        "parameter",
        "format",
    ];
    let field = fields.iter().nth(place);
    let ty = field.and_then(|f| type_name(&f.ty)).unwrap_or_default();
    let is_source = field.is_some_and(|f| f.attrs.iter().any(|a| a.path().is_ident("from") || a.path().is_ident("source")));
    let hole = format!("{{{place}");
    let (before, after) = text.split_once(&hole).unwrap_or((text, ""));
    let word = before.trim_end_matches(['`', '\'', '"', '“', ' ']).rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_lowercase();
    let ends = after.split_once('}').is_some_and(|(_, after)| after.is_empty());
    if is_source || ty.ends_with("Error") || (ty == "String" && ends && before.ends_with(": ")) {
        "why".into()
    } else if NOUNS.contains(&word.as_str()) {
        word
    } else if matches!(ty.as_str(), "usize" | "u8" | "u16" | "u32" | "u64" | "i32" | "i64") {
        "n".into()
    } else {
        "value".into()
    }
}

/// The first wording of a message with too many.
fn first_wording(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.clone(),
            Piece::Hole(hole) => format!("{{{}}}", hole.name),
            Piece::Either(ways) => ways.first().map(|(_, pieces)| first_wording(pieces)).unwrap_or_default(),
        })
        .collect()
}

/// `text` without placeholders and without what stands in backticks or quotes.
fn bare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut until = None;
    for c in text.chars() {
        match until {
            Some(end) if c == end => until = None,
            Some(_) => {}
            None => {
                until = match c {
                    '{' => Some('}'),
                    '`' => Some('`'),
                    '"' => Some('"'),
                    '“' => Some('”'),
                    _ => None,
                };
                out.push(if until.is_some() { '\u{1}' } else { c });
            }
        }
    }
    out
}

/// Whether `text` has a word of at least `letters` letters of its own.
fn has_word(text: &str, letters: usize) -> bool {
    bare(text).split(|c: char| !c.is_alphabetic()).any(|word| word.chars().count() >= letters)
}

/// Whether `text` is a message of ours to a person. Without a role it has to read as a sentence.
pub fn is_message(text: &str, role: Role) -> bool {
    let bare = bare(text);
    let words = bare.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’' || c == '-'));
    let own = words.filter(|word| word.len() >= 2 && word.chars().all(|c| c.is_ascii_lowercase() || matches!(c, '\'' | '’' | '-'))).count();
    // `{a} and {b}` would fit the names of files and styles.
    let says = english::own_words(text) > 0;
    match role {
        Role::Never => false,
        _ if !says => false,
        Role::Message => has_word(text, 3) && !is_markup(text) && !is_parameters(text),
        _ => own >= 2 && text.contains(' ') && !is_code(text) && !is_parameters(text),
    }
}

fn is_markup(text: &str) -> bool {
    text.contains("</") || text.contains("/>") || text.starts_with('<')
}

/// Whether `text` is something a program reads: markup, feature code, a line of a file format.
fn is_code(text: &str) -> bool {
    is_markup(text)
        || ["::", "//", "=\"", "();", "\t", " = ", "#!", "<?", " -> ", "&&", "%%", ";\n"].iter().any(|sign| text.contains(sign))
        || text.starts_with(['#', '@', '/', '-', '.', '[', '<', '%', '*', '&', '|', '\\'])
        || text.trim_end().ends_with([';', '{', '\\'])
}

/// Whether `text` describes the parameters of a command to a program: `{glyphs: [names]} … → {changed}`.
fn is_parameters(text: &str) -> bool {
    let text = text.replace("{{", "{");
    text.contains("→ {")
        || text.contains("→ [")
        || text.split('{').skip(1).any(|inner| {
            let name = inner.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
            name.len() < inner.len() && (name.starts_with(": ") || name.starts_with("?: "))
        })
}

/// Whether `text` is a piece the code puts into a sentence.
fn is_fragment(text: &str) -> bool {
    text.starts_with([' ', ',', ';', ':', ')', '.']) || text.ends_with([' ', '(', ','])
}

/// `FontInfo`: the name of a type or a key.
/// `Weight`, `x-Height`.
fn starts_like_a_name(text: &str) -> bool {
    let first = text.split_once('-').filter(|(letter, _)| letter.len() == 1).map_or(text, |(_, rest)| rest);
    first.starts_with(|c: char| c.is_ascii_uppercase())
}

/// `Guides of the Font`: every longer word has a capital, so it is a name, however many small words it has.
fn is_title(text: &str) -> bool {
    text.contains(' ') && text.split_whitespace().filter(|word| word.len() > 3).all(|word| word.starts_with(|c: char| c.is_uppercase()))
}

fn is_one_word_key(text: &str) -> bool {
    !text.contains(' ') && !text.contains('-') && text.chars().skip(1).any(|c| c.is_ascii_uppercase())
}

impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if is_test(item_attributes(item)) {
            return;
        }
        let name = match item {
            Item::Const(i) => Some(i.ident.to_string()),
            Item::Enum(i) => Some(i.ident.to_string()),
            Item::Fn(i) => Some(i.sig.ident.to_string()),
            Item::Impl(i) => type_name(&i.self_ty),
            Item::Static(i) => Some(i.ident.to_string()),
            Item::Struct(i) => Some(i.ident.to_string()),
            Item::Trait(i) => Some(i.ident.to_string()),
            _ => None,
        };
        let before = self.item.clone();
        if let Some(name) = name {
            self.item = name;
        }
        self.in_role(Role::Unsaid, |r| visit::visit_item(r, item));
        self.item = before;
    }

    // Doc comments and attributes hold no text of the app; `#[error]` is read with its item.
    fn visit_attribute(&mut self, _: &'ast Attribute) {}

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        for variant in &item.variants {
            self.error(&variant.attrs, &variant.fields);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        self.error(&item.attrs, &item.fields);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.function(&item.sig, &item.block);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        if !is_test(&item.attrs) {
            self.function(&item.sig, &item.block);
        }
    }

    fn visit_block(&mut self, block: &'ast Block) {
        self.locals.push(HashMap::new());
        let role = self.role;
        let last = block.stmts.len().saturating_sub(1);
        for (at, stmt) in block.stmts.iter().enumerate() {
            let gives = at == last && matches!(stmt, Stmt::Expr(_, None) | Stmt::Macro(syn::StmtMacro { semi_token: None, .. }));
            self.in_role(if gives { role } else { Role::Unsaid }, |r| r.visit_stmt(stmt));
        }
        self.locals.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        let pat = if let Pat::Type(typed) = &local.pat { &*typed.pat } else { &local.pat };
        let name = if let Pat::Ident(name) = pat { Some(name) } else { None };
        if let Some(init) = &local.init {
            let role = name.map_or(Role::Unsaid, |name| role_of(&name.ident.to_string()));
            // `let id = …` says nothing of a text in it.
            self.expr(if role == Role::Never { Role::Unsaid } else { role }, &init.expr);
            if let Some((_, other)) = &init.diverge {
                self.expr(Role::Unsaid, other);
            }
        }
        if let Some(name) = name {
            let consts = |name: &str| self.known.text(self.krate, name);
            let names = Names { locals: &self.locals, consts: &consts };
            let text = local.init.as_ref().filter(|_| name.mutability.is_none()).and_then(|init| template::written(&init.expr, names, 24));
            if let Some(scope) = self.locals.last_mut() {
                scope.insert(name.ident.to_string(), text);
            }
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.macro_of(mac);
    }

    // The patterns of an arm are compared, not shown.
    fn visit_pat(&mut self, _: &'ast Pat) {}

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if let Some((_, guard)) = &arm.guard {
            self.expr(Role::Unsaid, guard);
        }
        self.visit_expr(&arm.body);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        let role = self.role;
        match expr {
            Expr::Lit(lit) => {
                if let Lit::Str(text) = &lit.lit {
                    self.literal(&text.value(), text.span().start().line);
                }
            }
            Expr::Macro(m) => self.macro_of(&m.mac),
            Expr::Call(c) => {
                let args: Vec<&Expr> = c.args.iter().collect();
                self.call(owner(&c.func).as_deref(), &called(&c.func), &args);
                if !matches!(&*c.func, Expr::Path(_)) {
                    self.expr(Role::Unsaid, &c.func);
                } else if let Expr::Path(path) = &*c.func
                    && called(&c.func) == "english"
                {
                    self.texts.in_english.extend(path.path.segments.iter().rev().nth(1).map(|s| s.ident.to_string()));
                }
            }
            Expr::MethodCall(m) => {
                let name = m.method.to_string();
                let passes = PASSES.contains(&name.as_str())
                    || matches!(name.as_str(), "unwrap_or" | "unwrap_or_else" | "unwrap_or_default" | "or_else" | "map" | "and_then");
                self.expr(if passes { role } else { Role::Unsaid }, &m.receiver);
                let args: Vec<&Expr> = m.args.iter().collect();
                match name.as_str() {
                    "unwrap_or" | "unwrap_or_else" | "or_else" | "map" | "and_then" | "map_or" | "map_or_else" => {
                        args.iter().for_each(|arg| self.expr(role, arg));
                    }
                    _ => self.call(None, &name, &args),
                }
            }
            Expr::Binary(b) if matches!(b.op, BinOp::Eq(_) | BinOp::Ne(_)) => {
                for side in [&b.left, &b.right] {
                    if !matches!(&**side, Expr::Lit(_)) {
                        self.expr(Role::Unsaid, side);
                    }
                }
            }
            Expr::Struct(s) => {
                if s.path.segments.last().is_some_and(|name| TABLES.contains(&name.ident.to_string().as_str())) {
                    return;
                }
                for field in &s.fields {
                    let role = match &field.member {
                        Member::Named(name) => role_of(&name.to_string()),
                        Member::Unnamed(_) => Role::Unsaid,
                    };
                    self.expr(role, &field.expr);
                }
                if let Some(rest) = &s.rest {
                    self.expr(Role::Unsaid, rest);
                }
            }
            Expr::Tuple(pair) if role == Role::Choices => {
                if let Some(name) = pair.elems.iter().nth(1) {
                    self.expr(Role::Name, name);
                }
            }
            Expr::Match(m) => {
                self.expr(Role::Unsaid, &m.expr);
                m.arms.iter().for_each(|arm| self.visit_arm(arm));
            }
            Expr::If(i) => {
                self.expr(Role::Unsaid, &i.cond);
                self.visit_block(&i.then_branch);
                if let Some((_, other)) = &i.else_branch {
                    self.visit_expr(other);
                }
            }
            Expr::Return(r) => {
                if let Some(expr) = &r.expr {
                    self.expr(self.result, expr);
                }
            }
            Expr::Index(i) => {
                self.expr(Role::Unsaid, &i.expr);
                self.expr(Role::Never, &i.index);
            }
            Expr::Closure(c) => self.visit_expr(&c.body),
            Expr::Let(l) => self.expr(Role::Unsaid, &l.expr),
            Expr::Block(_)
            | Expr::Paren(_)
            | Expr::Group(_)
            | Expr::Reference(_)
            | Expr::Array(_)
            | Expr::Tuple(_)
            | Expr::Try(_)
            | Expr::Unsafe(_) => {
                visit::visit_expr(self, expr);
            }
            other => self.in_role(Role::Unsaid, |r| visit::visit_expr(r, other)),
        }
    }
}

/// Whether an expression goes through one of [`LOOKS_UP`] anywhere.
struct LooksUp(bool);

impl<'ast> Visit<'ast> for LooksUp {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        self.0 |= LOOKS_UP.contains(&called(&call.func).as_str());
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.0 |= LOOKS_UP.contains(&call.method.to_string().as_str());
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.0 |= mac.path.segments.last().is_some_and(|name| LOOKS_UP.contains(&name.ident.to_string().as_str()));
    }
}

/// `expr` without what only turns a text into another kind of text: `"x"` of `&"x".to_owned()`.
fn inner(expr: &Expr) -> &Expr {
    match expr {
        Expr::Reference(e) => inner(&e.expr),
        Expr::Paren(e) => inner(&e.expr),
        Expr::MethodCall(m)
            if m.args.is_empty() && matches!(m.method.to_string().as_str(), "into" | "to_owned" | "to_string" | "clone" | "as_str") =>
        {
            inner(&m.receiver)
        }
        _ => expr,
    }
}

/// Whether `expr` is a `RichText::new(..)`, with its size and color or without.
fn is_rich(expr: &Expr) -> bool {
    match expr {
        Expr::MethodCall(m) => is_rich(&m.receiver),
        Expr::Call(c) => owner(&c.func).as_deref() == Some("RichText"),
        _ => false,
    }
}

/// `expr` as it stands in the code, on one line and not longer than a list needs.
fn code(expr: &Expr) -> String {
    let code = quote::ToTokens::to_token_stream(expr).to_string();
    code.chars().take(80).collect()
}

/// The type a function is called on: `Field` of `Field::text`.
fn owner(func: &Expr) -> Option<String> {
    let Expr::Path(path) = func else { return None };
    let owner = path.path.segments.iter().rev().nth(1)?.ident.to_string();
    owner.starts_with(|c: char| c.is_ascii_uppercase()).then_some(owner)
}

/// The message of `#[error("…", args)]`.
struct ErrorText {
    text: LitStr,
    args: Vec<Expr>,
}

impl Parse for ErrorText {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let text = input.parse()?;
        let mut args = Vec::new();
        while !input.is_empty() {
            input.parse::<Token![,]>()?;
            if input.is_empty() {
                break;
            }
            // `.0` and `.name` are fields of the error.
            let _ = input.parse::<Option<Token![.]>>()?;
            args.push(input.parse()?);
        }
        Ok(ErrorText { text, args })
    }
}

/// A table of `craft::ui::words!`.
struct Words {
    name: String,
    rows: Vec<WordRow>,
}

struct WordRow {
    context: Context,
    source: String,
    line: usize,
}

impl Parse for Words {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.call(Attribute::parse_outer)?;
        input.parse::<Visibility>()?;
        input.parse::<Token![struct]>()?;
        let name: Ident = input.parse()?;
        let body;
        syn::braced!(body in input);
        let mut rows = Vec::new();
        while !body.is_empty() {
            word_rows(&body, &mut rows)?;
        }
        Ok(Words { name: name.to_string(), rows })
    }
}

/// One field: `name: "id" = "English";`, or with `template`, `unit`, `count`, `array`, `context` or `plain` before it.
fn word_rows(input: ParseStream, rows: &mut Vec<WordRow>) -> syn::Result<()> {
    input.call(Attribute::parse_outer)?;
    input.parse::<Ident>()?;
    input.parse::<Token![:]>()?;
    let mut push = |context: Context, text: &LitStr, source: String| rows.push(WordRow { context, source, line: text.span().start().line });
    let plain = || Context::Plain(String::new());
    let mut context = plain();
    let mut counts = false;
    if input.peek(LitStr) {
        input.parse::<LitStr>()?;
    } else {
        let keyword: Ident = input.parse()?;
        match keyword.to_string().as_str() {
            "array" => {
                let list;
                syn::bracketed!(list in input);
                while !list.is_empty() {
                    list.parse::<LitStr>()?;
                    list.parse::<Token![=]>()?;
                    let text: LitStr = list.parse()?;
                    push(plain(), &text, text.value());
                    if !list.is_empty() {
                        list.parse::<Token![,]>()?;
                    }
                }
                input.parse::<Token![;]>()?;
                return Ok(());
            }
            "context" => context = Context::Plain(input.parse::<LitStr>()?.value()),
            "plain" => {}
            keyword => {
                counts = keyword == "count";
                input.parse::<LitStr>()?;
            }
        }
    }
    input.parse::<Token![=]>()?;
    let text: LitStr = input.parse()?;
    if counts {
        input.parse::<Token![|]>()?;
        let many: LitStr = input.parse()?;
        push(Context::Plural, &text, format!("{}|{}", text.value(), many.value()));
    } else {
        push(context, &text, text.value());
    }
    input.parse::<Token![;]>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(code: &str) -> Vec<(Kind, Context, String)> {
        let file = syn::parse_file(code).expect("code");
        let mut known = Known::default();
        known.read("kit", &file);
        read("kit", &file, &known, true).found.into_iter().map(|f| (f.kind, f.context, f.source)).collect()
    }

    /// Every way a text comes into the window, and those that never do.
    #[test]
    fn texts_are_found_by_what_they_are_for() {
        let code = r##"
            craft::ui::words! {
                /// Words.
                pub struct SomeWords {
                    a: "x.a" = "Save";
                    b: template "x.b" = "Name: {name}";
                    c: count "x.c" = "{n} glyph" | "{n} glyphs";
                    d: array ["x.d1" = "Left", "x.d2" = "Right"];
                    e: context "menu" = "Open";
                }
            }
            #[derive(thiserror::Error)]
            pub enum Fault {
                #[error("glyph `{0}` is locked: {1}")]
                Locked(String, String),
                #[error("more than {MAX_NODES} {what}")]
                Many { what: &'static str },
                #[error(transparent)]
                Other(Io),
            }
            fn button(ui: &mut Ui, label: &str, id: &str) {}
            fn stop(why: impl Into<String>) {}
            const FIELDS: &[Row] = &[Row { id: "some words here", label: "Same Width" }];
            impl Kind { pub fn label(self) -> &'static str { match self { Kind::A => "Curve", Kind::B => { return "Line"; } } } }
            pub fn f(p: &Params, n: usize) -> Result<(), String> {
                button(ui, "Add Node", "add a node");
                s.edit("Font Audit", |f| f.change().map_err(|e| p.bad(format!("`{}`: cannot change: {e}", f.name))));
                s.edit(if on { "Show Row" } else { "Hide Row" }, |f| f.change());
                s.edit(match side { Side::A => "Left Row", Side::B => { "Right Row" } }, |f| f.change());
                s.edit(&undo_label(&p, "Bend Row"), |f| f.change());
                stop("missing");
                log::warn!("the log is not shown");
                if text.contains("this is a test") || text == "this is a test" {}
                let svg = format!("<g class=\"{n}\">some text here</g>");
                let file = json!({"kind": "one", "message": format!("nothing was {}", if n == 1 { "read" } else { "read twice" })});
                let doc = "{glyphs: [names]} adds glyphs → {added}";
                text.push_str(" and some more text");
                x.ok_or("save it first, or pass force: true to go on")?;
                Err("no font".into())
            }
            #[cfg(test)]
            mod tests { fn t() { stop("a message of a test"); } }
        "##;
        let plain = |text: &str| (Context::Plain(String::new()), text.to_owned());
        let message = |text: &str| (Context::Message, text.to_owned());
        let expected: Vec<(Kind, (Context, String))> = vec![
            (Kind::Word, plain("Save")),
            (Kind::Word, plain("Name: {name}")),
            (Kind::Word, (Context::Plural, "{n} glyph|{n} glyphs".into())),
            (Kind::Word, plain("Left")),
            (Kind::Word, plain("Right")),
            (Kind::Word, (Context::Plain("menu".into()), "Open".into())),
            (Kind::Error, message("glyph `{glyph}` is locked: {why}")),
            (Kind::Error, message("more than {limit} {what}")),
            (Kind::Name, plain("Same Width")),
            (Kind::Name, plain("Curve")),
            (Kind::Name, plain("Line")),
            (Kind::Name, plain("Add Node")),
            (Kind::Name, plain("Font Audit")),
            (Kind::Message, message("`{name}`: cannot change: {e}")),
            (Kind::Name, plain("Show Row")),
            (Kind::Name, plain("Hide Row")),
            (Kind::Name, plain("Left Row")),
            (Kind::Name, plain("Right Row")),
            (Kind::Name, plain("Bend Row")),
            (Kind::Message, message("missing")),
            (Kind::Message, message("nothing was read")),
            (Kind::Message, message("nothing was read twice")),
            (Kind::Message, message("save it first")),
            (Kind::Message, message("no font")),
        ];
        let expected: Vec<_> = expected.into_iter().map(|(kind, (context, source))| (kind, context, source)).collect();
        assert_eq!(texts(code), expected);
    }

    /// What a part of the window gives to a control or looks up is in the list as it stands; what it draws by itself is named.
    #[test]
    fn a_text_drawn_without_a_lookup_is_named() {
        let code = r##"
            fn words<'l>(ui: &Ui, rect: Rect, say: impl Into<Label<'l>>, ink: Color32) {}
            fn part(ui: &mut Ui, glyph: &Glyph, n: usize) {
                words(ui, rect, "Side", ink);
                words(ui, rect, own(&glyph.name), ink);
                words(ui, rect, unsorted(&glyph.note), ink);
                words(ui, rect, fill!("Delete {name}", name = glyph.name), ink);
                words(ui, rect, fill!("{at} of {all}", at, all), ink);
                words(ui, rect, count!(n, "{n} point", "{n} points"), ink);
                ui.painter().text(at, side, t("Stop"), font, ink);
                ui.painter().text(at, side, "Pause", font, ink);
                ui.painter().text(at, side, "+", font, ink);
                ui.label(RichText::new(format!("Width {n}")));
                ui.label(t("Width"));
                response.on_hover_text(hint);
            }
        "##;
        let file = syn::parse_file(code).expect("code");
        let mut known = Known::default();
        known.read("kit", &file);
        let found = read("kit", &file, &known, true);
        let rows: Vec<(&str, &str)> = found
            .found
            .iter()
            .filter(|f| f.kind == Kind::Name)
            .map(|f| (if f.context == Context::Plural { "count" } else { "" }, f.source.as_str()))
            .collect();
        assert_eq!(
            rows,
            [("", "Side"), ("", "Delete {name}"), ("", "{at} of {all}"), ("count", "{n} point|{n} points"), ("", "Stop"), ("", "Width")]
        );
        let drawn: Vec<(How, &str)> = found.drawn.iter().map(|d| (d.how, d.text.as_str())).collect();
        assert_eq!(drawn, [(How::Unsorted, "& glyph . note"), (How::Untranslated, "Pause"), (How::Untranslated, "Width {n}"), (How::Value, "hint")]);
    }

    #[test]
    fn a_sentence_is_told_from_code() {
        for text in ["the file is empty", "{name} has no nodes", "Choose a glyph first."] {
            assert!(is_message(text, Role::Unsaid), "{text}");
        }
        for text in [
            "Save As",
            "as {what} in {names}",
            "sub {a} by {b};",
            "<path d=\"{d}\"/>",
            "layer.getById",
            "{x}: {y}",
            "{layer?: id} the first of them",
            "a = b or c",
        ] {
            assert!(!is_message(text, Role::Unsaid), "{text}");
        }
        assert!(!is_message("{a}: {b}", Role::Message));
    }
}
