//! The letters that stand before and after every letter of the person's texts while Space is on, so that each is judged
//! between the same ones: the two one compares with, by the script and case of the letter, or one of them on both sides.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry;
use serde_json::{Value, json};

use super::super::lay::Around;
use super::SpaceToolWords;
use super::compare::Compare;
use crate::places::shared::doc::Doc;

/// Which of the two letters one compares with stand before and after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Which {
    #[default]
    None,
    First,
    Second,
    Both,
}

impl Which {
    const ALL: [Which; 4] = [Which::None, Which::First, Which::Second, Which::Both];

    fn id(self) -> &'static str {
        match self {
            Which::None => "none",
            Which::First => "first",
            Which::Second => "second",
            Which::Both => "both",
        }
    }

    fn of([first, second]: [Arc<str>; 2], which: Which) -> Option<[Arc<str>; 2]> {
        match which {
            Which::None => None,
            Which::First => Some([Arc::clone(&first), first]),
            Which::Second => Some([Arc::clone(&second), second]),
            Which::Both => Some([first, second]),
        }
    }
}

#[derive(Default)]
pub(super) struct Between {
    which: Which,
    /// What the canvas was given; made again after a change of the choice or of the letters.
    made: Option<Around>,
}

impl Between {
    pub fn which(&self) -> Which {
        self.which
    }

    pub fn choose(&mut self, which: Which) {
        (self.which, self.made) = (which, None);
    }

    /// One of the letters one compares with changed.
    pub fn renew(&mut self) {
        self.made = None;
    }

    /// The letters for the canvas: the same ones until something changes.
    pub fn around(&mut self, compare: &Compare) -> Option<Around> {
        if self.which == Which::None {
            return None;
        }
        let which = self.which;
        let made = self.made.get_or_insert_with(|| {
            let compare = compare.clone();
            let made: Around = Rc::new(move |doc: &Doc, name: &Arc<str>| Which::of(compare.of(doc, name), which));
            made
        });
        Some(Rc::clone(made))
    }

    /// The choices, written with the letters for `name`, the letter between them as a dot.
    pub fn choices(compare: &Compare, doc: &Doc, name: &Arc<str>, words: &SpaceToolWords) -> Vec<Entry<Which>> {
        let two = compare.of(doc, name);
        let entry = |which: Which| match Which::of(two.clone(), which) {
            Some([before, after]) => Entry::new(which, format!("{}\u{b7}{}", doc.show(&before), doc.show(&after))),
            None => Entry::new(which, words.between_none.as_str().to_string()).closed_label(words.between_off.as_str().to_string()),
        };
        Which::ALL.into_iter().map(entry).collect()
    }

    pub fn save(&self) -> Value {
        json!(self.which.id())
    }

    pub fn restore(&mut self, state: Option<&Value>) {
        let id = state.and_then(Value::as_str);
        self.choose(Which::ALL.into_iter().find(|which| Some(which.id()) == id).unwrap_or_default());
    }
}
