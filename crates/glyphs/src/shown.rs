//! The glyphs the view shows, in their order: what the sidebar and the search leave of the font.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use glyphcraft_kit::engine::glyph_data::builtin;
use glyphcraft_kit::tongue::{Label, ours, own};
use glyphcraft_kit::{Cx, Overview, Ui, Value, json};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::asked::COMPARED;

use crate::own_filters::{Filters, Left};
use crate::review;

#[derive(Default)]
pub(crate) struct List {
    pub names: Vec<String>,
    /// The groups of glyphs under headings: the title and the place of the first one.
    pub groups: Vec<(String, usize)>,
    /// What an answer about one set says besides the names.
    pub set: Set,
    /// The place of each name in `names`, once one is looked for: most lists of a search are gone before that.
    at: OnceLock<HashMap<String, usize>>,
}

impl List {
    pub fn new(names: Vec<String>) -> List {
        List { names, groups: Vec::new(), set: Set::default(), at: OnceLock::new() }
    }

    pub fn place(&self, name: &str) -> Option<usize> {
        let at = self.at.get_or_init(|| self.names.iter().enumerate().map(|(at, name)| (name.clone(), at)).collect());
        at.get(name).copied()
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// The names from one place to another, both included.
    pub fn between(&self, a: usize, b: usize) -> impl Iterator<Item = &String> {
        self.names.iter().skip(a.min(b)).take(a.abs_diff(b).saturating_add(1))
    }
}

/// What the list of one set holds besides glyphs of the font.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Set {
    /// The names among the list that the font lacks, each with its code point.
    pub missing: HashMap<String, Option<u32>>,
    /// Of the set Components.
    pub components: Option<Components>,
    /// Of the set Strokes, whose cells say what each stroke is called: how many are drawn, and how many there are.
    pub strokes: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Components {
    pub drawn: u64,
    pub total: u64,
    pub enough_for: u64,
    pub characters: u64,
    /// They are syllables, and the components the letters of an alphabet, in its order.
    pub syllables: bool,
    /// How many characters each is in, by name.
    pub uses: HashMap<String, u64>,
}

fn set_of(answer: &Value) -> Set {
    let missing = answer.get("missing").and_then(Value::as_array).into_iter().flatten().filter_map(|one| {
        let code = one.get("codePoint").and_then(Value::as_u64).and_then(|code| u32::try_from(code).ok());
        Some((one.get("glyph")?.as_str()?.to_owned(), code))
    });
    let components = answer.get("components").map(|of| {
        let number = |key| of.get(key).and_then(Value::as_u64).unwrap_or(0);
        let uses = of.get("uses").and_then(Value::as_object).into_iter().flatten();
        Components {
            drawn: number("drawn"),
            total: number("total"),
            enough_for: number("enoughFor"),
            characters: number("characters"),
            syllables: of.get("syllables").and_then(Value::as_bool) == Some(true),
            uses: uses.filter_map(|(name, count)| Some((name.clone(), count.as_u64()?))).collect(),
        }
    });
    let strokes = answer.get("strokes").map(|of| {
        let number = |key| of.get(key).and_then(Value::as_u64).unwrap_or(0);
        (number("drawn"), number("total"))
    });
    Set { missing: missing.collect(), components, strokes }
}

/// The name of a script: the glyph data writes it in small letters.
pub(crate) fn capital(script: &str) -> String {
    let mut letters = script.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// A script under the name the lists of scripts have for it, in the language of the window.
pub(crate) fn script(id: &str) -> Label<'static> {
    thread_local! {
        /// By the name in the glyph data, in English.
        static NAMES: RefCell<HashMap<String, String>> = RefCell::default();
    }
    if id.is_empty() {
        return own("");
    }
    ours(NAMES.with_borrow_mut(|names| {
        if let Some(name) = names.get(id) {
            return name.clone();
        }
        let name = builtin().map_or_else(|_| capital(id), |data| data.script_display_name(id));
        names.insert(id.to_owned(), name.clone());
        name
    }))
}

/// What is searched, in the words of the query.
pub(crate) fn search(overview: &Overview) -> Value {
    let mut search = json!({ "query": overview.search, "matchCase": overview.match_case, "regex": overview.regex });
    if let (Some(field), Some(search)) = (overview.field, search.as_object_mut()) {
        search.insert("fields".into(), json!([field]));
    }
    search
}

/// What is asked of the engine for what the sidebar and the search say.
pub(crate) fn query(overview: &Overview, master: &str) -> Value {
    let mut query = json!({ "entries": overview.entries, "master": master, "knownCompatibility": true, "work": COMPARED });
    if !overview.search.is_empty()
        && let Some(map) = query.as_object_mut()
    {
        map.insert("search".into(), search(overview));
    }
    let tags = overview.tags.iter().map(|tag| json!({ "property": "tags", "op": "is", "value": tag }));
    let rules: Vec<Value> = tags.chain(overview.to_review.then(review::rule)).collect();
    if !rules.is_empty()
        && let Some(map) = query.as_object_mut()
    {
        map.insert("rules".into(), json!({ "all": rules }));
    }
    query
}

#[derive(Default)]
pub(crate) struct Lister {
    asked: Asked,
    filters: Filters,
    /// The answer the list was read from, and what the window's own filters left of it.
    from: Option<(Rc<Value>, Left)>,
    list: Arc<List>,
    /// The view can show glyphs the font lacks: the cells can, the table can't.
    pub with_missing: bool,
    /// Why the search shows nothing, such as a broken expression.
    pub problem: Option<String>,
    /// The list answers what the sidebar and the search say now, for the font as it is now.
    pub current: bool,
}

impl Lister {
    /// The list as last answered. It is empty until the first answer.
    pub fn list(&mut self, ui: &Ui, cx: &Cx<'_>) -> Arc<List> {
        self.current = false;
        let Some(master) = cx.master() else { return Arc::default() };
        let left = match self.filters.read(ui, cx) {
            Ok(Some(left)) => left,
            Ok(None) => return self.list.clone(),
            Err(problem) => {
                (self.problem, self.from, self.list) = (Some(problem), None, Arc::default());
                self.current = true;
                return self.list.clone();
            }
        };
        let mut asked = query(&cx.stand.overview, master);
        if let Some(asked) = asked.as_object_mut() {
            asked.insert("headings".into(), json!(true));
            asked.insert("withMissing".into(), json!(self.with_missing));
        }
        match self.asked.get(ui, cx, "fontView.queryGlyphs", &asked) {
            Some(answer) => {
                (self.problem, self.current) = (None, self.asked.is_current());
                if answer.compares_on() {
                    self.asked.ask_when_compared(ui, cx);
                }
                if self.from.as_ref().is_none_or(|(from, own)| !Rc::ptr_eq(from, &answer.value) || *own != left) {
                    let listed = answer.get("glyphs").and_then(Value::as_array);
                    let all = listed.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
                    let (names, groups) = if left.orders() { (left.of(all), Vec::new()) } else { cut(all, headings(&answer), &left) };
                    let set = set_of(&answer);
                    if names != self.list.names || groups != self.list.groups || set != self.list.set {
                        self.list = Arc::new(List { groups, set, ..List::new(names) });
                    }
                    self.from = Some((answer.value, left));
                }
            }
            None => {
                self.problem = self.asked.refused();
                self.current = self.problem.is_some();
                self.from = None;
                self.list = Arc::default();
            }
        }
        self.list.clone()
    }
}

/// The headings of an answer: each title with the place of its first glyph.
fn headings(answer: &Value) -> Vec<(String, usize)> {
    let sections = answer.get("sections").and_then(Value::as_array).into_iter().flatten();
    let one = |section: &Value| Some((section.get("title")?.as_str()?.to_owned(), usize::try_from(section.get("at")?.as_u64()?).ok()?));
    sections.filter_map(one).collect()
}

/// What the window's own filters leave of `all`, group by group, with where each group begins then.
fn cut(mut all: Vec<String>, headings: Vec<(String, usize)>, left: &Left) -> (Vec<String>, Vec<(String, usize)>) {
    if headings.is_empty() {
        return (left.of(all), Vec::new());
    }
    // Taken off the end, the last group first.
    let mut parts: Vec<(String, Vec<String>)> = Vec::with_capacity(headings.len() + 1);
    for (title, at) in headings.into_iter().rev() {
        parts.push((title, all.split_off(at.min(all.len()))));
    }
    // What stands before the first heading.
    parts.push((String::new(), all));
    let (mut names, mut groups) = (Vec::new(), Vec::new());
    for (title, part) in parts.into_iter().rev() {
        let kept = left.of(part);
        if !kept.is_empty() {
            groups.push((title, names.len()));
            names.extend(kept);
        }
    }
    (names, groups)
}
