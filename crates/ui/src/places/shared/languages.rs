//! The languages the person chose for a font, by their keys (`latin/de`): Glyphs shows them and what they lack, and the
//! words letters stand in come from them. A choice made for one font says nothing about another.

use serde_json::{Value, json};

/// Most languages chosen for one font.
pub const MAX_FOLLOWED: usize = 64;
/// Most fonts whose languages are kept.
const MAX_FONTS: usize = 32;

/// A font as its choice is kept: by its file, or while it has none by its document.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Of {
    #[default]
    None,
    File(String),
    Document(u64),
}

/// The choices, the last one made at the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    of: Of,
    /// The document `of` stands for.
    document: u64,
    fonts: Vec<(Of, Vec<String>)>,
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

    /// The choices for fonts in files.
    pub fn save(&self) -> Value {
        let kept = self.fonts.iter().filter_map(|(of, languages)| match of {
            Of::File(file) => Some(json!({ "font": file, "languages": languages })),
            _ => None,
        });
        kept.collect()
    }

    pub fn restore(&mut self, state: &Value) {
        let read = |one: &Value| {
            let languages = one.get("languages")?.as_array()?.iter().filter_map(Value::as_str).take(MAX_FOLLOWED);
            Some((Of::File(one.get("font")?.as_str()?.to_string()), languages.map(str::to_string).collect()))
        };
        let list = state.as_array().map(Vec::as_slice).unwrap_or_default();
        self.fonts = list.iter().filter_map(read).take(MAX_FONTS).collect();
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
        assert_eq!(again.save(), json!([]), "what cannot be read is left out");
    }
}
