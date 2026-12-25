//! The state of a window (L4): what it shows of each open font, as plain data ([`State`]), and what changes it.
//!
//! | What | Where |
//! |---|---|
//! | Of each font and side: the place on the axes, the letter, the texts of Edit, what is held in them and open inside that | [`Desk`], [`edit::Edit`], [`part::Part`] |
//! | Of each font: the tabs with their letter, master and layers, and what is selected | [`tabs::Tabs`] |
//! | What a person, a command or the window does | [`Action`] |
//! | The state after an action | [`reduce`], the only way to another state |
//! | What the state has to do with a changed font | [`Action::Changed`], for every font that is open, in front or not |
//!
//! The state has no font, no shaped text, no view and no type of a toolkit. What an action needs of these comes with it or in
//! [`Facts`]: the font it is for, what the window shows where, the letter that stands at a place. A thing of the font is named by
//! its id or name; what has neither (nodes, shapes, guides and hints, by their numbers in a layer) stands only in
//! [`tabs::Selected`], with the drawing the numbers are of. A drawing function gets `&State`: it can read all of it and
//! change none.

pub mod edit;
mod names;
pub mod part;
mod passed;
pub mod shared;
pub mod stand;
mod state;
pub mod tabs;
pub mod texts;

#[cfg(test)]
mod carry_tests;
#[cfg(test)]
mod part_tests;
#[cfg(test)]
mod random_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod tabs_tests;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod texts_tests;

pub use state::{Action, Change, Desk, DocId, DocState, Facts, Layout, Second, Shown, State, reduce};
