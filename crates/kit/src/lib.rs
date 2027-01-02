//! What every part of the window is made with. A panel, a window, a dialog, a right half of the control bar and the page
//! each depend on this crate and on nothing else of the window (`docs/window.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`part`] | [`Part`], the interface of everything the shell shows, and what the app registers |
//! | [`cx`] | [`Cx`]: what a part reads, and what it asks the shell to do |
//! | [`dialog`] | what a dialog is asked for with, and its distances |
//! | [`faces`] | the fonts for every script, and a character that stands for a glyph without a drawing |
//! | [`field`] | what every field of one line does with Return, Tab, Esc and a double-click |
//! | [`list`] | every menu row, panel, window and dialog by name and number, from `spec/features` |
//! | [`look`] | colors, distances and sizes |
//! | [`theme`] | the app's own theme, in those colors |
//! | [`controls`] | buttons, fields, rows and sections |
//! | [`menu`] | a part's context menus and the menus under its buttons |
//! | [`letters`] | drawing letters |
//! | [`icons`] | the icons |
//! | [`message`] | what the app says at a letter, at a field and in a window |
//! | [`scrub`] | the drag on the icon of a number field |
//! | [`skeleton`] | what a part shows until it is built |
//! | [`spell`] | a letter of a line as text |
//! | [`tongue`] | the language of the window: [`Label`], [`t`], `fill!`, `count!` |
//! | [`way`] | from the left or from the right |
//! | [`updates`] | the look for a new version, for a page that shows the answer |
#![forbid(unsafe_code)]

pub mod accent;
pub mod agents;
pub mod aside;
pub mod clip;
pub mod controls;
pub mod cx;
pub mod dialog;
mod every_master;
pub mod faces;
pub mod field;
pub mod fill;
pub mod handbook;
pub mod icons;
pub mod key_sets;
pub mod labels;
pub mod letters;
pub mod list;
pub mod look;
pub mod menu;
pub mod message;
pub mod part;
pub mod pointed;
pub mod scrub;
pub mod several;
pub mod skeleton;
pub mod spell;
pub mod theme;
pub mod themes;
pub mod times;
pub mod tongue;
pub mod updates;
pub mod way;
pub mod whose;

pub use cx::{
    Ask, Cx, FilePick, Held, NOT_IN_BACKGROUND, NOT_IN_MASK, Said, Slow, TWO_MASTERS, apart, give, hold, is_code_name, plain, quoted, sentence,
    take_said, why_not,
};

/// A line that is dragged by the left edge of the page onto another tab: the tab it is in, and its place there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DraggedLine(pub TabId, pub usize);

/// The glyphs that are dragged from a list onto kerning or onto the letter.
#[derive(Clone, Debug)]
pub struct Dragged(pub Vec<String>);

pub use egui::Ui;
pub use every_master::{all_masters, every_master_shown, set_all_masters, show_every_master};
pub use glyphcraft_engine as engine;
pub use glyphcraft_state as state;
pub use look::{Look, gap, size};
pub use part::{Asked, BarDef, FontsInFile, Part, PartDef, Registry, Room, RowDef, RowState};
pub use serde_json::{Value, json};
pub use several::Now;
pub use state::{Caret, Desk, Direction, Fit, Front, NoteKind, Overview, Place, Stand, TabId, Tool};
pub use tongue::{Label, all_own, all_unsorted, ours, own, t, told, told_as, unsorted};
pub use way::Way;
pub use whose::Whose;
