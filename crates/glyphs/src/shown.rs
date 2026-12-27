//! The glyphs the view shows, in their order: what the sidebar and the search leave of the font.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use glyphcraft_kit::{Cx, Overview, Ui, Value, json};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::asked::COMPARED;

use crate::own_filters::{Filters, Left};
use crate::review;

#[derive(Default)]
pub(crate) struct List {
    pub names: Vec<String>,
    /// The place of each name in `names`, once one is looked for: most lists of a search are gone before that.
    at: OnceLock<HashMap<String, usize>>,
}

impl List {
    pub fn new(names: Vec<String>) -> List {
        List { names, at: OnceLock::new() }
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

/// The name of a script: the glyph data writes it in small letters.
pub(crate) fn capital(script: &str) -> String {
    let mut letters = script.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// What is asked of the engine for what the sidebar and the search say.
pub(crate) fn query(overview: &Overview, master: &str) -> Value {
    let mut query = json!({ "entries": overview.entries, "master": master, "knownCompatibility": true, "work": COMPARED });
    if !overview.search.is_empty()
        && let Some(map) = query.as_object_mut()
    {
        let mut search = json!({ "query": overview.search, "matchCase": overview.match_case, "regex": overview.regex });
        if let (Some(field), Some(search)) = (overview.field, search.as_object_mut()) {
            search.insert("fields".into(), json!([field]));
        }
        map.insert("search".into(), search);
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
    /// Why the search shows nothing, such as a broken expression.
    pub problem: Option<String>,
}

impl Lister {
    /// The list as last answered. It is empty until the first answer.
    pub fn list(&mut self, ui: &Ui, cx: &Cx<'_>) -> Arc<List> {
        let Some(master) = cx.master() else { return Arc::default() };
        let left = match self.filters.read(ui, cx) {
            Ok(Some(left)) => left,
            Ok(None) => return self.list.clone(),
            Err(problem) => {
                (self.problem, self.from, self.list) = (Some(problem), None, Arc::default());
                return self.list.clone();
            }
        };
        match self.asked.get(ui, cx, "fontView.queryGlyphs", &query(&cx.stand.overview, master)) {
            Some(answer) => {
                self.problem = None;
                if answer.compares_on() {
                    self.asked.ask_when_compared(ui, cx);
                }
                if self.from.as_ref().is_none_or(|(from, own)| !Rc::ptr_eq(from, &answer.value) || *own != left) {
                    let listed = answer.get("glyphs").and_then(Value::as_array);
                    let names = left.of(listed.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect());
                    if names != self.list.names {
                        self.list = Arc::new(List::new(names));
                    }
                    self.from = Some((answer.value, left));
                }
            }
            None => {
                self.problem = self.asked.refused();
                self.from = None;
                self.list = Arc::default();
            }
        }
        self.list.clone()
    }
}
