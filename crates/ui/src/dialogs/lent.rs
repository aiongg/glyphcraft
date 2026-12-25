//! What a confined request put into a form that the person can finish.
//!
//! A value a request gave stays the request's until the person changes that value: the preview, the lists and OK then run with
//! the rights of who gave it ([`Lent::scope`]), whoever pressed OK and also when the agent has gone. So no request reaches a
//! file outside its folders by leaving its path for the person to confirm.

use std::collections::BTreeMap;

use glyphcraft_engine::file_access::{self, AutomationRoots, Reader, Scope};
use serde_json::{Map, Value};

/// The values confined requests gave, by the tab of the form and the key of the field, and who gave each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lent {
    values: BTreeMap<(String, String), Reader>,
    /// Everybody who chose what no field shows, such as the glyphs the command acts on. The person can't change it in the form.
    beyond: Vec<Reader>,
}

impl Lent {
    /// The value of `key` in `tab` was given by the one this thread works for. `before` and `after` are all values of the tab:
    /// what a request's value changed beside it is the request's too, and what the person's changed stays whose it was, for it
    /// may still hold part of that.
    pub fn given(&mut self, tab: &str, key: &str, before: &Map<String, Value>, after: &Map<String, Value>) {
        let here = Reader::here();
        if here.is_free() {
            self.free(tab, key);
            return;
        }
        let changed = after.iter().filter(|(k, value)| before.get(*k) != Some(*value)).map(|(k, _)| k.as_str());
        for key in changed.chain([key]) {
            self.values.insert((tab.to_string(), key.to_string()), here.clone());
        }
    }

    /// The value of `key` in `tab` is the person's.
    pub fn free(&mut self, tab: &str, key: &str) {
        self.values.remove(&(tab.to_string(), key.to_string()));
    }

    /// What no field shows was given by the one this thread works for.
    pub fn given_beyond(&mut self) {
        let here = Reader::here();
        if !here.is_free() && !self.beyond.contains(&here) {
            self.beyond.push(here);
        }
    }

    /// The tab `to` shows for the first time, with the values of `from`.
    pub fn carry(&mut self, from: &str, to: &str) {
        let carried: Vec<_> = self.values.iter().filter(|((tab, _), _)| tab == from).map(|((_, key), of)| (key.clone(), of.clone())).collect();
        self.values.extend(carried.into_iter().map(|(key, of)| ((to.to_string(), key), of)));
    }

    /// The keys of `tab` whose values are a request's.
    pub fn keys<'a>(&'a self, tab: &'a str) -> impl Iterator<Item = &'a str> {
        self.values.keys().filter(move |(of, _)| of == tab).map(|(_, key)| key.as_str())
    }

    pub fn is_beyond(&self) -> bool {
        !self.beyond.is_empty()
    }

    /// With whose rights `tab` runs, as far as the fields `counts` takes go; `None` when all of it is the person's.
    pub fn reader(&self, tab: &str, counts: impl Fn(&str) -> bool) -> Option<Reader> {
        let mut readers = self.values.iter().filter(|((of, key), _)| of == tab && counts(key)).map(|(_, reader)| reader).chain(&self.beyond);
        let first = readers.next()?;
        if readers.all(|reader| reader == first) {
            return Some(first.clone());
        }
        // Agents with other folders filled it in together: what each may do is not what the other may.
        Some(nobody().unwrap_or_else(|| first.clone()))
    }

    /// The scope in which `tab` runs for the one this thread works for: a confined request always runs with its own rights, and
    /// the person with those of who gave the values.
    pub fn scope(&self, tab: &str, counts: impl Fn(&str) -> bool) -> Scope {
        match self.reader(tab, counts).filter(|_| Reader::here().is_free()) {
            Some(reader) => reader.scope(),
            None => file_access::scope(),
        }
    }
}

/// Somebody who may use no folder: for what an agent left of whom no more is known.
pub fn nobody() -> Option<Reader> {
    AutomationRoots::for_agents(None, None, None).ok().map(|roots| Reader::of(&Scope::request(Some(roots))))
}

/// `error` of something that ran with `rights`; when those were an agent's and not the ones of who asked for it, with `why`.
pub fn because(error: String, rights: &Scope, why: &str) -> String {
    if file_access::is_refusal(&error) && *rights != file_access::scope() { format!("{error}. {why}") } else { error }
}

/// `error` of a form that ran with the rights of an agent, for the person who pressed OK: which `labels` hold what the agent
/// gave, and what to do about it.
pub fn explained(error: &str, labels: &[String], beyond: bool) -> String {
    if beyond {
        return format!(
            "{error}. An agent chose what this dialog works on, so it reaches only the agent's folders: cancel it, choose that yourself and open it again"
        );
    }
    format!("{error}. An agent filled in {}, so this reaches only the agent's folders: change it yourself to use yours", labels.join(", "))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;

    fn values(path: &str, format: &str) -> Map<String, Value> {
        Map::from_iter([("path".to_string(), json!(path)), ("format".to_string(), json!(format))])
    }

    /// A request's value stays its own through what the person changes beside it, in every tab it was carried to, and is the
    /// person's once they give it.
    #[test]
    fn a_value_is_whose_gave_it_last() {
        let roots = AutomationRoots::for_agents(None, None, None).unwrap();
        let other = AutomationRoots::for_agents(None, None, None).unwrap();
        let by = |roots: &Arc<AutomationRoots>, f: &mut dyn FnMut()| file_access::confine(Some(roots), f);
        let all = |_: &str| true;
        let mut lent = Lent::default();
        assert_eq!(lent.reader("a", all), None);

        by(&roots, &mut || lent.given("a", "path", &values("", "ufo"), &values("/x.ufo", "ufo")));
        let agent = by_reader(&roots);
        assert_eq!(lent.reader("a", all), Some(agent.clone()));
        assert_eq!((lent.reader("b", all), lent.reader("a", |key| key != "path")), (None, None));

        // The person's format gave the agent's path another ending.
        lent.given("a", "format", &values("/x.ufo", "ufo"), &values("/x.otf", "otf"));
        lent.carry("a", "b");
        assert_eq!(lent.keys("b").collect::<Vec<_>>(), ["path"]);
        lent.given("b", "path", &values("/x.otf", "otf"), &values("/mine.otf", "otf"));
        assert_eq!((lent.reader("a", all), lent.reader("b", all)), (Some(agent.clone()), None));
        assert!(lent.scope("a", all).is_request() && !lent.scope("b", all).is_request());

        // Two agents: neither reaches the other's folders.
        by(&other, &mut || lent.given("a", "format", &values("", "otf"), &values("", "ufo")));
        let both = lent.reader("a", all).unwrap();
        assert!(both != agent && both != by_reader(&other) && !both.is_free());
    }

    fn by_reader(roots: &Arc<AutomationRoots>) -> Reader {
        file_access::confine(Some(roots), Reader::here)
    }
}
