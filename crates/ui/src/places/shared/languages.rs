//! The languages the person chose for a font, by their keys (`latin/de`): Glyphs shows them and what they lack, and the
//! words letters stand in come from them. A choice made for one font says nothing about another. The languages a person
//! worked with last, in any font, stand at the top of every list ([`super::language_list`]).

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::language_list::Entry;
use serde_json::{Value, json};

use super::doc::Doc;
use super::language_list::Listing;
use super::order::Order;
use crate::app::tongue::Tongue;

/// Most languages chosen for one font.
pub const MAX_FOLLOWED: usize = 64;
/// Most fonts whose languages are kept.
const MAX_FONTS: usize = 32;
/// How many of the languages used last are kept.
const MAX_USED: usize = 6;

/// A font as its choice is kept: by its file, or while it has none by its document.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Of {
    #[default]
    None,
    File(String),
    Document(u64),
}

/// The languages that begin a list, by their keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct First {
    /// The last one used first.
    pub used: Vec<String>,
    pub chosen: Vec<String>,
}

/// The list as it was made last.
struct Kept {
    order: Rc<Order>,
    first: First,
    /// The language its names are in.
    tongue: Option<u64>,
    list: Arc<Listing>,
}

/// The choices, the last one made at the end.
#[derive(Default)]
pub struct Chosen {
    of: Of,
    /// The document `of` stands for.
    document: u64,
    fonts: Vec<(Of, Vec<String>)>,
    /// The languages used last, in any font, the last one first.
    used: Vec<String>,
    /// What the lists begin with now. It stays while one works in a list, so that no row moves under the pointer.
    first: First,
    kept: Option<Kept>,
}

impl Chosen {
    /// The font shown now. A document that is saved to another file keeps its choice there.
    pub fn show(&mut self, document: u64, file: Option<String>) {
        let of = file.map_or(Of::Document(document), Of::File);
        if self.of == of && self.document == document {
            return;
        }
        let saved = self.document == document && self.of != Of::None;
        let choice = if saved { self.now().map(<[String]>::to_vec) } else { None };
        self.of = of;
        self.document = document;
        if let Some(choice) = choice {
            self.choose(choice);
        }
        self.renew();
    }

    /// Notes that the person picked a language to work with. The lists have it at the top the next time one comes to them.
    pub fn used(&mut self, key: &str) {
        self.used.retain(|k| k != key);
        self.used.insert(0, key.to_string());
        self.used.truncate(MAX_USED);
    }

    /// Lets the lists begin with what was used and chosen up to now.
    pub fn renew(&mut self) {
        self.first = First { used: self.used.clone(), chosen: self.now().map(<[String]>::to_vec).unwrap_or_default() };
    }

    /// What the lists begin with.
    pub fn first(&self) -> &First {
        &self.first
    }

    /// `all` in the order of the lists, for the font of `doc`, named in the language of `t`; the same one until its letters or the languages change.
    pub fn list(&mut self, t: &Tongue, all: Arc<Vec<Entry>>, doc: &Doc) -> Arc<Listing> {
        if let Some(kept) = &self.kept
            && Rc::ptr_eq(&kept.order, &doc.order)
            && Arc::ptr_eq(&kept.list.all, &all)
            && kept.first == self.first
            && kept.tongue == t.generation()
        {
            return Arc::clone(&kept.list);
        }
        let list = Arc::new(Listing::of_in(t, all, |c| doc.letter(c).is_some(), &self.first));
        self.kept = Some(Kept { order: Rc::clone(&doc.order), first: self.first.clone(), tongue: t.generation(), list: Arc::clone(&list) });
        list
    }

    /// What was chosen for the font shown; `None` before anything was.
    pub fn now(&self) -> Option<&[String]> {
        self.fonts.iter().find(|(of, _)| *of == self.of).map(|(_, languages)| languages.as_slice())
    }

    pub fn choose(&mut self, mut languages: Vec<String>) {
        languages.truncate(MAX_FOLLOWED);
        self.fonts.retain(|(of, _)| *of != self.of);
        self.fonts.push((self.of.clone(), languages));
        let over = self.fonts.len().saturating_sub(MAX_FONTS);
        self.fonts.drain(..over);
    }

    /// The choices for fonts in files, and the languages used last.
    pub fn save(&self) -> Value {
        let kept = self.fonts.iter().filter_map(|(of, languages)| match of {
            Of::File(file) => Some(json!({ "font": file, "languages": languages })),
            _ => None,
        });
        json!({ "fonts": kept.collect::<Vec<Value>>(), "used": self.used })
    }

    pub fn restore(&mut self, state: &Value) {
        let read = |one: &Value| {
            let languages = one.get("languages")?.as_array()?.iter().filter_map(Value::as_str).take(MAX_FOLLOWED);
            Some((Of::File(one.get("font")?.as_str()?.to_string()), languages.map(str::to_string).collect()))
        };
        let list = |state: Option<&Value>| state.and_then(Value::as_array).cloned().unwrap_or_default();
        // Windows kept before the last used languages were are the list of the fonts alone.
        let fonts = if state.is_array() { list(Some(state)) } else { list(state.get("fonts")) };
        self.fonts = fonts.iter().filter_map(read).take(MAX_FONTS).collect();
        self.used = list(state.get("used")).iter().filter_map(Value::as_str).take(MAX_USED).map(str::to_string).collect();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Chosen;

    #[test]
    fn a_choice_stays_with_its_font() {
        let list = |l: &[&str]| l.iter().map(|k| (*k).to_string()).collect::<Vec<String>>();
        let file = |name: &str| Some(name.to_string());
        let mut chosen = Chosen::default();
        chosen.show(1, None);
        assert_eq!(chosen.now(), None);
        chosen.choose(list(&["thai/th"]));
        chosen.show(2, file("/b"));
        assert_eq!(chosen.now(), None, "another font has no choice yet");
        chosen.choose(Vec::new());
        chosen.show(1, None);
        assert_eq!(chosen.now(), Some(list(&["thai/th"]).as_slice()));
        chosen.show(1, file("/a"));
        assert_eq!(chosen.now(), Some(list(&["thai/th"]).as_slice()), "saving keeps it");

        let mut again = Chosen::default();
        again.restore(&chosen.save());
        for (font, languages) in [("/a", Some(list(&["thai/th"]))), ("/b", Some(Vec::new())), ("/c", None)] {
            again.show(7, None);
            again.show(8, file(font));
            assert_eq!(again.now().map(<[String]>::to_vec), languages, "{font}");
        }
        again.restore(&json!(["latin/xx", 3, {"font": 1}]));
        assert_eq!(again.save()["fonts"], json!([]), "what cannot be read is left out");
    }

    #[test]
    fn the_languages_used_last_are_kept_and_lists_begin_with_them_the_next_time() {
        let mut chosen = Chosen::default();
        chosen.show(1, Some("/a".into()));
        for key in ["a", "b", "c", "d", "e", "f", "g", "b"] {
            chosen.used(key);
        }
        assert!(chosen.first().used.is_empty(), "the list one works in stays as it is");
        chosen.renew();
        assert_eq!(chosen.first().used, ["b", "g", "f", "e", "d", "c"]);
        let mut again = Chosen::default();
        again.restore(&chosen.save());
        again.show(2, None);
        assert_eq!(again.first().used, chosen.first().used, "in another font too");
    }
}
