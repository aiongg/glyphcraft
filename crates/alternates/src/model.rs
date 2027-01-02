//! A rule as the window shows it, read from the answer of `font.features.rules`.

use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Label, Value, fill, json, ours, own};

pub const START: &str = "<start>";
pub const END: &str = "<end>";
/// The groups the window offers in every font. Each is a class with this name in the code.
const READY: [&str; 4] = ["Uppercase", "Lowercase", "Figures", "Punctuation"];

/// Which columns a rule fills: something on both sides, only before it (After) or only behind it (Before).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Form {
    #[default]
    Between,
    After,
    Before,
}

impl Form {
    pub const ALL: [Form; 3] = [Form::Between, Form::After, Form::Before];

    /// Whether the letters before the one that changes count.
    pub fn has_before(self) -> bool {
        self != Form::Before
    }

    pub fn has_after(self) -> bool {
        self != Form::After
    }
}

/// One part of a place as it is written: a glyph, a class, a condition or the edge of a word.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Member {
    pub text: String,
    /// What a group is called, in English; empty for a single glyph.
    pub group: String,
    pub glyphs: Vec<String>,
    pub count: usize,
    /// The command that makes the class a group needs, where the font lacks it.
    pub make: Option<Value>,
}

impl Member {
    pub fn glyph(name: &str) -> Member {
        Member { text: name.to_owned(), group: String::new(), glyphs: vec![name.to_owned()], count: 1, make: None }
    }

    pub fn is_glyph(&self) -> bool {
        self.group.is_empty()
    }

    pub fn is_edge(&self) -> bool {
        self.text == START || self.text == END
    }

    /// The name of a group as it shows: those of the app in the language of the window, those of the font as they are.
    pub fn name(&self) -> Label<'_> {
        let ready = self.text.strip_prefix('@').is_some_and(|class| READY.contains(&class));
        if ready || self.is_edge() { ours(&self.group) } else { own(&self.group) }
    }
}

/// What the name of a group of the code is: `@Uppercase` is Uppercase, a condition about a kerning group is its name.
pub fn group_name(text: &str) -> String {
    if text == START {
        return "Start of Word".to_owned();
    }
    if text == END {
        return "End of Word".to_owned();
    }
    if let Some(class) = text.strip_prefix('@') {
        return class.to_owned();
    }
    let inner = text.strip_prefix("$[").and_then(|rest| rest.strip_suffix(']')).unwrap_or(text);
    let quoted = inner.split('"').nth(1);
    match quoted {
        Some(name) if inner.contains("KerningGroup") => format!("@{name}"),
        Some(name) if inner.starts_with("category") || inner.starts_with("case") || inner.starts_with("script") => name.to_owned(),
        _ => inner.to_owned(),
    }
}

/// A rule of the font, or one that is only in the window yet.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Rule {
    /// `None` while it is not in the font.
    pub id: Option<String>,
    /// The name it was given.
    pub name: Option<String>,
    pub active: bool,
    pub form: Form,
    pub before: Vec<Member>,
    pub after: Vec<Member>,
    /// Each glyph that changes with what it becomes.
    pub changes: Vec<(String, Option<String>)>,
    /// Three columns can show it.
    pub fits: bool,
    /// The statement as it stands in the code.
    pub code: String,
    /// For a rule by hand: the glyphs of each place before, at and behind what changes, and what it becomes.
    pub places: [Vec<Vec<String>>; 3],
    pub results: Vec<Vec<String>>,
    /// Where it stands in the code.
    pub entry: Value,
    pub line: usize,
    pub column: usize,
    pub bytes: (usize, usize),
    /// Rules can be moved past one another only when this is the same.
    pub lookup: String,
    /// Every glyph of one side is taken by an earlier rule: the ids of those that do.
    pub never: Vec<String>,
    /// Glyphs an earlier rule takes, before and behind.
    pub taken: [Vec<String>; 2],
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn names(value: &Value, key: &str) -> Vec<String> {
    list(value, key).iter().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn members(items: &[Value]) -> Vec<Member> {
    let mut out = Vec::new();
    for item in items {
        for part in list(item, "members") {
            let text = text_of(part, "text");
            let single = part.get("class").is_none_or(Value::is_null) && !text.starts_with('$') && text != START && text != END;
            let glyphs = names(part, "glyphs");
            if single {
                out.extend(glyphs.first().map(|name| Member::glyph(name)));
            } else {
                let count = part.get("count").and_then(Value::as_u64).map_or(glyphs.len(), |n| n as usize);
                out.push(Member { text: text.to_owned(), group: group_name(text), glyphs, count, make: None });
            }
        }
    }
    out
}

fn places(value: &Value, key: &str) -> Vec<Vec<String>> {
    list(value, key).iter().map(|item| names(item, "glyphs")).collect()
}

impl Rule {
    /// A new one, with nothing in it.
    pub fn new() -> Rule {
        Rule { active: true, fits: true, ..Rule::default() }
    }

    pub fn read(value: &Value) -> Rule {
        let fits = value.get("fits").and_then(Value::as_bool).unwrap_or(false);
        let form = match text_of(value, "form") {
            "after" => Form::After,
            "before" => Form::Before,
            _ => Form::Between,
        };
        let input = places(value, "input");
        let results = places(value, "results");
        let from = input.first().cloned().unwrap_or_default();
        let to = results.first().cloned().unwrap_or_default();
        let changes =
            from.into_iter().enumerate().map(|(at, glyph)| (glyph, to.get(at).or_else(|| to.first().filter(|_| to.len() == 1)).cloned())).collect();
        let entry = value.get("entry").cloned().unwrap_or_default();
        let lookup = format!(
            "{entry} {} {} {} {} {} {}",
            value.get("lookup").unwrap_or(&Value::Null),
            value.get("script").unwrap_or(&Value::Null),
            value.get("languages").unwrap_or(&Value::Null),
            value.get("flags").unwrap_or(&Value::Null),
            value.get("condition").unwrap_or(&Value::Null),
            value.get("build").unwrap_or(&Value::Null),
        );
        let taken = value.get("taken").filter(|taken| taken.is_object());
        let by: &[Value] = taken.map_or(&[], |taken| list(taken, "by"));
        let never = taken.filter(|t| t.get("neverUsed").and_then(Value::as_bool) == Some(true));
        let never = never.map(|_| by.iter().map(|one| text_of(one, "id").to_owned()).collect()).unwrap_or_default();
        let side = |key: &str| by.iter().flat_map(|one| names(one, key)).collect::<Vec<_>>();
        let number = |key: &str| value.get(key).and_then(Value::as_u64).map_or(0, |n| n as usize);
        let range = list(value, "range");
        let byte = |at: usize| range.get(at).and_then(Value::as_u64).map_or(0, |n| n as usize);
        Rule {
            id: value.get("id").and_then(Value::as_str).map(str::to_owned),
            name: value.get("name").and_then(Value::as_str).map(str::to_owned),
            active: value.get("active").and_then(Value::as_bool).unwrap_or(true),
            form,
            before: members(list(value, "before")),
            after: members(list(value, "after")),
            changes,
            fits,
            code: text_of(value, "text").to_owned(),
            places: [places(value, "before"), input, places(value, "after")],
            results,
            entry,
            line: number("line"),
            column: number("column"),
            bytes: (byte(0), byte(1)),
            lookup,
            never,
            taken: [side("before"), side("after")],
        }
    }

    /// Whether it says enough to stand in the font: something to change, and a letter in every column it has.
    pub fn complete(&self) -> bool {
        self.changes.iter().any(|(_, to)| to.is_some())
            && (!self.form.has_before() || !self.before.is_empty())
            && (!self.form.has_after() || !self.after.is_empty())
    }

    /// `before`, `input`, `after` and `results` as the commands take them.
    pub fn parts(&self) -> Value {
        let side = |shown: bool, members: &[Member]| {
            let texts: Vec<&str> = members.iter().map(|member| member.text.as_str()).collect();
            if shown && !texts.is_empty() { json!([texts]) } else { json!([]) }
        };
        let done: Vec<(&str, &str)> = self.changes.iter().filter_map(|(from, to)| Some((from.as_str(), to.as_deref()?))).collect();
        let (from, to): (Vec<&str>, Vec<&str>) = done.iter().copied().unzip();
        let letters = |list: Vec<&str>| match list.as_slice() {
            [one] => json!([one]),
            several => json!([several]),
        };
        json!({
            "before": side(self.form.has_before(), &self.before),
            "input": letters(from),
            "after": side(self.form.has_after(), &self.after),
            "results": letters(to),
        })
    }

    /// The classes the groups of the rule need and the font lacks, as commands.
    pub fn classes(&self, font: &Font) -> Vec<Value> {
        let has = |name: &str| font.features.classes.iter().any(|class| class.name == name);
        let mut out: Vec<Value> = Vec::new();
        for member in self.before.iter().chain(&self.after) {
            if let Some(params) = &member.make
                && !params.get("name").and_then(Value::as_str).is_some_and(has)
                && !out.iter().any(|one| one.get("params") == Some(params))
            {
                out.push(json!({"command": "font.features.addClass", "params": params}));
            }
        }
        out
    }
}

/// Up to three glyphs of a list of `all`, and `…` for the rest: `) ] }…`.
fn first_three(words: impl Iterator<Item = String>, all: usize) -> String {
    let few = words.collect::<Vec<_>>().join(" ");
    if all > 3 { format!("{few}…") } else { few }
}

/// Whether the letter is written from right to left.
pub fn right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// The character of a glyph; a form such as `beh-ar.init` has that of the letter it is a form of.
pub fn character(font: &Font, name: &str) -> Option<char> {
    let own = |name: &str| font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32);
    own(name).or_else(|| own(name.split('.').next()?))
}

impl Rule {
    /// Its letters are written from right to left: what stands before in the code is at the right.
    pub fn is_rtl(&self, font: &Font) -> bool {
        let first = self.changes.iter().map(|(from, _)| from).chain(self.places[1].iter().flatten());
        first.filter_map(|name| character(font, name)).next().is_some_and(right_to_left)
    }

    /// The name it was given, or one made from what it says: `Dashes between Uppercase`.
    pub fn title(&self, font: &Font) -> Label<'_> {
        if let Some(name) = &self.name {
            return own(name);
        }
        let word =
            |glyph: &str| character(font, glyph).filter(|c| !c.is_control() && !c.is_whitespace()).map_or_else(|| glyph.to_owned(), String::from);
        if !self.fits {
            let all: Vec<String> = self.places.iter().flatten().filter_map(|place| place.first()).map(|glyph| word(glyph)).collect();
            return if all.is_empty() { "Rule by Hand".into() } else { own(all.join(" ")) };
        }
        if self.changes.is_empty() {
            return "New Rule".into();
        }
        let dashes = self.changes.iter().all(|(from, _)| character(font, from).is_some_and(|c| matches!(c, '-' | '‐'..='―')));
        let changes: Label<'_> = match self.changes.as_slice() {
            [(one, _)] => own(word(one)),
            _ if dashes => "Dashes".into(),
            more => own(first_three(more.iter().take(3).map(|(from, _)| word(from)), more.len())),
        };
        let context = |members: &[Member]| -> Label<'static> {
            let groups = members.iter().filter(|m| !m.is_glyph()).map(|m| m.name().whole());
            groups
                .reduce(|first, second| fill!("{first} and {second}", first, second))
                .unwrap_or_else(|| own(first_three(members.iter().take(3).flat_map(|m| m.glyphs.first()).map(|g| word(g)), members.len())))
        };
        if self.form != Form::After && self.after.iter().any(|m| m.text == END) && self.before.is_empty() {
            return fill!("{changes} at End of Word", changes);
        }
        // A new rule has one side filled before the other.
        let (before, after) = (context(&self.before), context(&self.after));
        match (self.form, self.before.is_empty(), self.after.is_empty()) {
            (Form::Between, true, true) | (Form::After, true, _) | (Form::Before, _, true) => changes,
            (Form::Before, _, false) | (Form::Between, true, false) => fill!("{changes} before {letters}", changes, letters = after),
            (Form::After, false, _) | (Form::Between, false, true) => fill!("{changes} after {letters}", changes, letters = before),
            (Form::Between, false, false) if self.before == self.after => fill!("{changes} between {letters}", changes, letters = before),
            (Form::Between, false, false) => fill!("{changes} beside {letters}", changes, letters = before),
        }
    }
}
