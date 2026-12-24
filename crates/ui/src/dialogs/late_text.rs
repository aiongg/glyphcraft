//! The text of a field that is applied by a command as one types, in a dialog whose model follows a frame or more later.
//!
//! craft ends the typing in a field whose value is not the one it gave last. A field over such a model is given the text
//! from before the last letters, and they are lost or land in the wrong order. [`LateText`] keeps what was typed until the
//! model has caught up. A field that applies its text when it is entered needs none of this.

use std::collections::VecDeque;

/// Most texts that wait for the model. A command that was refused leaves its text here for good.
const MOST: usize = 256;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LateText {
    text: String,
    /// The model's text, as last seen.
    model: String,
    /// What was sent and has not come back.
    sent: VecDeque<String>,
}

impl LateText {
    /// The text to edit in this pass, while the model holds `model`: what was typed, or the model's text when something
    /// else than the field changed it.
    pub fn over(&mut self, model: &str) -> String {
        if model != self.model {
            self.model = model.to_string();
            match self.sent.iter().position(|text| text == model) {
                Some(at) => drop(self.sent.drain(..=at)),
                None => {
                    self.sent.clear();
                    self.text = self.model.clone();
                }
            }
        }
        self.text.clone()
    }

    /// After the field: `text` is what it holds now. Returns it when it is to be sent.
    pub fn typed(&mut self, text: String) -> Option<String> {
        if text == self.text {
            return None;
        }
        self.text = text;
        if self.sent.len() >= MOST {
            self.sent.pop_front();
        }
        self.sent.push_back(self.text.clone());
        Some(self.text.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::LateText;

    /// Types `letters`, one a pass, over a model that is `late` passes behind, and returns the field's and the model's text.
    fn type_over(late: usize, letters: &str) -> (String, String) {
        let mut field = LateText::default();
        let mut on_the_way: Vec<Option<String>> = vec![None; late];
        let mut model = String::new();
        for letter in letters.chars().map(Some).chain(std::iter::repeat_n(None, late + 1)) {
            if let Some(text) = on_the_way.remove(0) {
                model = text;
            }
            let mut text = field.over(&model);
            match letter {
                Some('<') => _ = text.pop(),
                Some(letter) => text.push(letter),
                None => {}
            }
            on_the_way.push(field.typed(text));
        }
        (field.over(&model), model)
    }

    #[test]
    fn what_is_typed_stays_while_the_model_is_behind() {
        for late in 1..4 {
            for (letters, text) in [("round corners", "round corners"), ("aa<a", "aa"), ("ab<<", ""), ("a<a<a", "a")] {
                assert_eq!(type_over(late, letters), (text.to_string(), text.to_string()), "{letters}, {late} behind");
            }
        }
    }

    #[test]
    fn a_text_from_elsewhere_takes_the_place_of_what_was_typed() {
        let mut field = LateText::default();
        assert_eq!(field.over("kept"), "kept");
        assert_eq!(field.typed("kept".into()), None);
        assert_eq!(field.typed("keptx".into()).as_deref(), Some("keptx"));
        assert_eq!(field.over("kept"), "keptx");
        assert_eq!(field.over("set by a command"), "set by a command");
        // What was typed before does not come back.
        assert_eq!(field.over("keptx"), "keptx");
        assert_eq!(field.typed("keptx".into()), None);
    }
}
