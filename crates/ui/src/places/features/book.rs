//! The rules of the chosen entry as the engine reads them (`font.features.rules`), a page at a time.
//!
//! A page is asked for when a row of it comes into view, one per pass, and the pages far from it go. All are read again
//! when the feature code or the letters of the font change.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::Features;
use serde_json::{Value, json};

use crate::places::PlaceCx;
use crate::places::shared::order::{Flow, Order};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// Rules on a page, pages kept, and pages one looks through for a certain rule.
const PAGE: usize = 200;
const MAX_PAGES: usize = 12;
const SEARCHED: usize = 25;
/// Glyphs of a set a row knows, and those of a set one opens or changes: what the engine gives at most.
const FEW: usize = 6;
const WHOLE: usize = 5_000;

const RULES: &str = "font.features.rules";

/// The parts of a rule, in the order they are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Part {
    Before,
    #[default]
    Input,
    After,
    Results,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Before, Part::Input, Part::After, Part::Results];

    /// What the commands call it.
    pub fn key(self) -> &'static str {
        match self {
            Part::Before => "before",
            Part::Input => "input",
            Part::After => "after",
            Part::Results => "results",
        }
    }
}

/// A letter of a rule, or several of which one stands there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Set {
    /// As the code writes it.
    pub text: String,
    pub class: Option<String>,
    /// The first of its glyphs.
    pub glyphs: Vec<Arc<str>>,
    /// All of them.
    pub count: usize,
}

impl Set {
    fn read(v: &Value) -> Set {
        let glyphs: Vec<Arc<str>> = list(v, "glyphs").iter().filter_map(Value::as_str).map(Arc::from).collect();
        let count = v.get("count").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(glyphs.len());
        Set { text: text(v, "text"), class: optional(v, "class"), count, glyphs }
    }

    /// The set in words: the names of its first glyphs and how many more there are, or the name of its class.
    pub fn says(&self) -> String {
        const NAMED: usize = 3;
        if let Some(class) = &self.class {
            return format!("@{class}");
        }
        if self.glyphs.is_empty() {
            return self.text.clone();
        }
        let names: Vec<&str> = self.glyphs.iter().take(NAMED).map(|n| &**n).collect();
        let more = self.count.saturating_sub(names.len());
        if more > 0 { format!("{} +{more}", names.join(" ")) } else { names.join(" ") }
    }
}

/// What a rule does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// A letter gets another form.
    Form,
    /// Several letters become one.
    Join,
    /// One letter becomes several.
    Split,
    /// A choice of forms.
    Choice,
    /// The letters go away.
    Gone,
    /// The letters stay as they are here.
    Not,
    /// The letters are changed by rules that have a name.
    Named,
    /// Letters move or stand wider.
    Moves,
    /// The rules of a name run here.
    Runs,
    /// Code that is no rule one could show.
    Code,
}

/// Where a rule holds. Two rules can change places only where all of it is the same.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Holds {
    pub lookup: Option<String>,
    pub script: Option<String>,
    pub languages: Vec<String>,
    pub flags: String,
    pub condition: Option<String>,
    build: Option<String>,
}

/// Why a rule can't be changed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuck {
    /// It stands in a file the font includes, or was read together with one.
    File,
    Moves,
    Named,
    Runs,
    Several,
    Code,
}

/// A rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub id: String,
    pub entry: EntryKey,
    pub does: Does,
    pub before: Vec<Set>,
    pub input: Vec<Set>,
    pub after: Vec<Set>,
    pub results: Vec<Set>,
    /// It lists several exceptions; the first one is shown.
    several: bool,
    /// The amounts of a moving rule, as the code writes them.
    pub amounts: String,
    /// The name of the rules it runs.
    pub runs: Option<String>,
    /// The app wrote it and would write it anew.
    pub generated: bool,
    /// It is an exception without effect; whether `font.features.holdException` can mend that.
    pub idle: Option<bool>,
    /// Its entry was read with included files in it: its places are none in the code of the font.
    pub included: bool,
    pub holds: Holds,
    /// Its bytes in the code of its entry.
    pub range: (usize, usize),
    pub text: String,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn optional(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn list<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

impl Rule {
    /// A rule of the engine's reply.
    pub fn read(v: &Value) -> Option<Rule> {
        let sets = |key: &str| -> Vec<Set> { list(v, key).iter().map(Set::read).collect() };
        let kind = text(v, "kind");
        let change = v.get("change").and_then(Value::as_str);
        let does = match (kind.as_str(), change) {
            ("exception", _) => Does::Not,
            ("position", _) => Does::Moves,
            ("lookup", _) => Does::Runs,
            ("contextual", None) if v.get("position").is_some_and(Value::is_string) => Does::Moves,
            ("contextual", None) => Does::Named,
            ("single", _) | ("contextual", Some("single")) => Does::Form,
            ("ligature", _) | ("contextual", Some("ligature")) => Does::Join,
            ("multiple", _) | ("contextual", Some("multiple")) => Does::Split,
            ("alternates", _) | ("contextual", Some("alternates")) => Does::Choice,
            ("delete", _) | ("contextual", Some("delete")) => Does::Gone,
            _ => Does::Code,
        };
        let byte = |at: usize| list(v, "range").get(at).and_then(Value::as_u64).and_then(|b| usize::try_from(b).ok());
        let amounts: Vec<&str> = list(v, "amounts").iter().filter_map(|a| a.get("text")?.as_str()).collect();
        Some(Rule {
            id: v.get("id")?.as_str()?.to_string(),
            entry: EntryKey::from_json(v.get("entry")?)?,
            does,
            before: sets("before"),
            input: sets("input"),
            after: sets("after"),
            results: sets("results"),
            several: !list(v, "also").is_empty(),
            amounts: amounts.join("  "),
            runs: optional(v, "runs"),
            generated: v.get("origin").and_then(Value::as_str) == Some("generated"),
            included: v.get("included").and_then(Value::as_bool).unwrap_or(false),
            idle: v.get("idle").and_then(|i| i.get("repair")).and_then(Value::as_bool),
            holds: Holds {
                lookup: optional(v, "lookup"),
                script: optional(v, "script"),
                languages: list(v, "languages").iter().filter_map(Value::as_str).map(str::to_string).collect(),
                flags: text(v, "flags"),
                condition: optional(v, "condition"),
                build: optional(v, "build"),
            },
            range: (byte(0)?, byte(1)?),
            text: text(v, "text"),
        })
    }

    pub fn part(&self, part: Part) -> &[Set] {
        match part {
            Part::Before => &self.before,
            Part::Input => &self.input,
            Part::After => &self.after,
            Part::Results => &self.results,
        }
    }

    /// Why its letters can't be changed here; `None` when they can.
    pub fn stuck(&self) -> Option<Stuck> {
        match self.does {
            _ if self.included => Some(Stuck::File),
            Does::Moves => Some(Stuck::Moves),
            Does::Named => Some(Stuck::Named),
            Does::Runs => Some(Stuck::Runs),
            Does::Code => Some(Stuck::Code),
            _ if self.several => Some(Stuck::Several),
            _ => None,
        }
    }

    /// Whether it can be taken out or moved here.
    pub fn is_rule(&self) -> bool {
        self.does != Does::Code && !self.included
    }

    /// Whether the two can change places.
    pub fn beside(&self, other: &Rule) -> bool {
        self.is_rule() && other.is_rule() && self.entry == other.entry && self.holds == other.holds
    }

    /// Whether its letters are read from right to left.
    pub fn to_left(&self, order: &Order) -> bool {
        let sets = self.input.iter().chain(&self.before).chain(&self.after).chain(&self.results);
        order.to_left && sets.filter_map(|s| s.glyphs.first()).any(|n| order.flow(n) == Flow::ToLeft)
    }

    /// The rule in the names of its letters: `f i → f_i`.
    pub fn says(&self) -> String {
        if matches!(self.does, Does::Code | Does::Runs) {
            return self.text.clone();
        }
        let of = |sets: &[Set]| sets.iter().map(Set::says).collect::<Vec<_>>().join(" ");
        let mut out = of(&self.input);
        if !self.before.is_empty() || !self.after.is_empty() {
            out = format!("{} ({out}) {}", of(&self.before), of(&self.after)).trim().to_string();
        }
        match self.does {
            Does::Not => format!("{out} ="),
            Does::Moves => format!("{out} {}", self.amounts),
            Does::Named => format!("{out} …"),
            _ => format!("{out} → {}", of(&self.results)).trim_end().to_string(),
        }
    }
}

/// What the pages were read from.
struct Key {
    features: Arc<Features>,
    order: Rc<Order>,
    entry: EntryKey,
    /// The feature stands in no entry, and this counts the readings of the included files.
    filed: Option<u64>,
}

/// What is known of a feature that is no entry, beside its rules.
#[derive(Default)]
pub struct Beyond {
    /// The file that holds it, from the font's folder.
    pub file: Option<String>,
    pub code: String,
    /// Why it can't be read, in the words of the engine.
    pub refused: Option<String>,
}

/// The rules of one entry.
#[derive(Default)]
pub struct Book {
    key: Option<Key>,
    pages: BTreeMap<usize, Vec<Rc<Rule>>>,
    /// How many rules there are.
    pub total: usize,
    /// The font holds more rules than are read.
    pub cut: bool,
    pub beyond: Beyond,
    want: Option<usize>,
    /// The page seen last.
    last: usize,
}

impl Book {
    /// Reads what is wanted of `entry`, or of the feature of that name that stands in no entry; whether the rules may be
    /// others than before. `filed`: how often the included files were read, for a feature that is no entry.
    pub fn sync(&mut self, entry: &EntryKey, filed: Option<u64>, cx: &mut PlaceCx<'_>) -> bool {
        let (features, order) = (Arc::clone(&cx.view.doc.font.features), Rc::clone(&cx.view.doc.order));
        let same = self
            .key
            .as_ref()
            .is_some_and(|k| Arc::ptr_eq(&k.features, &features) && Rc::ptr_eq(&k.order, &order) && k.entry == *entry && k.filed == filed);
        if same {
            if let Some(page) = self.want.take() {
                self.fetch(page, cx);
            }
            return false;
        }
        let stays = self.key.as_ref().is_some_and(|k| k.entry == *entry && k.filed.is_some() == filed.is_some());
        self.key = Some(Key { features, order, entry: entry.clone(), filed });
        self.beyond = Beyond::default();
        self.pages.clear();
        self.want = None;
        self.total = 0;
        let page = if stays { self.last } else { 0 };
        self.last = page;
        self.fetch(page, cx);
        if page > 0 && page * PAGE >= self.total {
            self.last = 0;
            self.fetch(0, cx);
        }
        true
    }

    /// Whether a page waits to be read.
    pub fn waits(&self) -> bool {
        self.want.is_some()
    }

    fn fetch(&mut self, page: usize, cx: &mut PlaceCx<'_>) {
        let Some(key) = &self.key else { return };
        let of = [("from", json!(page.saturating_mul(PAGE))), ("limit", json!(PAGE)), ("glyphs", json!(FEW))];
        let mut params: serde_json::Map<String, Value> = of.into_iter().map(|(key, value)| (key.to_string(), value)).collect();
        match key.entry.kind {
            EntryKind::Feature => params.extend([("feature".to_string(), json!(key.entry.name))]),
            EntryKind::Prefix => params.extend(key.entry.params()),
            EntryKind::Class => return,
        }
        if key.filed.is_some() {
            params.insert("included".to_string(), json!(true));
        }
        // What cannot be read is an empty page, so that it is not asked for in every pass.
        let reply = cx.query(RULES, &Value::Object(params));
        if key.filed.is_some() {
            self.beyond = match &reply {
                Ok(reply) => Beyond { file: optional(reply, "file"), code: text(reply, "code"), refused: None },
                Err(message) => Beyond { refused: Some(message.to_string()), ..Beyond::default() },
            };
        }
        let reply = reply.unwrap_or_default();
        self.total = reply.get("total").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        self.cut = reply.get("truncated").and_then(Value::as_bool).unwrap_or(false);
        self.pages.insert(page, list(&reply, "rules").iter().filter_map(Rule::read).map(Rc::new).collect());
        while self.pages.len() > MAX_PAGES {
            let far = self.pages.keys().copied().max_by_key(|p| p.abs_diff(page));
            if let Some(far) = far {
                self.pages.remove(&far);
            }
        }
    }

    /// The rule at `index`; `None` until its page was read, which happens in the next pass.
    pub fn rule(&mut self, index: usize) -> Option<Rc<Rule>> {
        let page = index / PAGE;
        self.last = page;
        match self.pages.get(&page) {
            Some(rules) => rules.get(index % PAGE).cloned(),
            None => {
                self.want = Some(page);
                None
            }
        }
    }

    /// The glyphs that the rules of the pages at hand give, each once.
    pub fn gives(&self) -> Vec<Arc<str>> {
        let mut known = HashSet::new();
        let all = self.pages.values().flatten().flat_map(|rule| &rule.results).flat_map(|set| &set.glyphs);
        all.filter(|name| known.insert(Arc::clone(name))).cloned().collect()
    }

    /// The first rule that `is`, looked for in the pages that are there and, when `deep`, in those at the front.
    pub fn find(&mut self, cx: &mut PlaceCx<'_>, deep: bool, is: impl Fn(&Rule) -> bool) -> Option<(usize, Rc<Rule>)> {
        let look = |rules: &[Rc<Rule>], page: usize| {
            let at = rules.iter().position(|r| is(r))?;
            Some((page * PAGE + at, Rc::clone(rules.get(at)?)))
        };
        if let Some(found) = self.pages.iter().find_map(|(page, rules)| look(rules, *page)) {
            return Some(found);
        }
        if !deep {
            return None;
        }
        for page in 0..self.total.div_ceil(PAGE).min(SEARCHED) {
            if !self.pages.contains_key(&page) {
                self.fetch(page, cx);
                if let Some(found) = self.pages.get(&page).and_then(|rules| look(rules, page)) {
                    return Some(found);
                }
            }
        }
        None
    }
}

/// `rule` with every glyph of its sets.
pub fn whole(cx: &mut PlaceCx<'_>, rule: &Rule) -> Option<Rule> {
    by_id(cx, &rule.id, rule.included)
}

/// The rule of the font with `id`, its sets whole.
pub fn by_id(cx: &mut PlaceCx<'_>, id: &str, included: bool) -> Option<Rule> {
    let reply = cx.query(RULES, &json!({ "ids": [id], "glyphs": WHOLE, "included": included })).ok()?;
    list(&reply, "rules").first().and_then(Rule::read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_is_read_with_what_it_does_and_said_in_letters() {
        let set =
            |names: &[&str]| json!({"text": names.join(" "), "class": null, "glyphs": names, "count": names.len(), "complete": true, "lookups": []});
        let mut v = json!({
            "id": "feature:calt:1", "entry": {"kind": "feature", "name": "calt", "index": 0}, "kind": "contextual", "change": "single",
            "position": null, "before": [set(&["a", "b", "c", "d"])], "input": [set(&["n"])], "after": [], "results": [set(&["n.alt"])],
            "also": [], "amounts": [], "runs": null, "origin": "hand", "range": [4, 30], "text": "sub …;", "languages": [], "flags": "",
        });
        let rule = Rule::read(&v).unwrap();
        assert_eq!((rule.does, rule.stuck()), (Does::Form, None));
        assert_eq!(rule.says(), "a b c +1 (n) → n.alt");
        v["change"] = Value::Null;
        assert_eq!(Rule::read(&v).unwrap().stuck(), Some(Stuck::Named));
        v["kind"] = json!("text");
        assert_eq!(Rule::read(&v).unwrap().says(), "sub …;");
    }
}
