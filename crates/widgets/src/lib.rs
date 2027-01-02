//! Parts that several panels and windows are made of. They are built from `kit::controls` and craft's own, and none of them
//! changes the font: what a person did comes back as a value.
//!
//! | Module | Holds |
//! |---|---|
//! | [`blocks`] | what dialogs are put together from: tabs, a list to pick from, letters side by side, the state of a glyph |
//! | [`acting`] | the glyphs a row, menu or dialog acts on, and the glyphs that use them |
//! | [`form`] | rows with a name at the left, sections with a **+** in their heading, a sentence under a field, the list of a dialog |
//! | [`fields`] | fields for words and numbers that can show a value from elsewhere in gray, or several values |
//! | [`glyph_cell`] | the cell of one glyph: its drawing, its name and its signs |
//! | [`missing_cell`] | the pale cell of a glyph of a set that the font lacks |
//! | [`part_picture`] | the pictures of the components of Han characters |
//! | [`picture_file`] | an image file as a texture, read on a thread of its own |
//! | [`links`] | the image files of the font: Relink, and a picture shown in the window Links |
//! | [`name_field`] | the field in which one names a glyph, with the list of what fits, and putting glyphs into the line |
//! | [`finder`] | the search behind a **+**: names at the left, what the chosen one does at the right |
//! | [`grip`] | rows of a form that are dragged to another place |
//! | [`keyed`] | the field for a side or a width: a number, or a link such as `=n` |
//! | [`choose`] | a menu of choices with pictures or a key, some of them gray |
//! | [`color_rows`] | the rows of the menu Color Label |
//! | [`color_letters`] | the color letters of a finished line, in one of the font's palettes |
//! | [`color_paint`] | a color drawing as it looks: fills, gradients and strokes |
//! | [`color_pick`] | the color picker at a swatch |
//! | [`code_place`] | opening the feature code at the place of an error |
//! | [`composite`] | building letters of their parts |
//! | [`nine`] | the nine points of a box |
//! | [`rules`] | rules that say which glyphs a filter, a guide or a metric line is for |
//! | [`pair_context`] | the kerning of a pair beside certain letters |
//! | [`page_tabs`] | the names of the pages at the top of a window |
//! | [`side_list`] | a list with a small letter in each row, **+** and **−** at its foot, rows to drag |
//! | [`sample_word`] | the word that shows what a style looks like |
//! | [`styled`] | the letters of a preview: at a master, an instance, in every instance or where sliders stand, and how they look |
//! | [`print`] | the dialog that prints a PDF |
//! | [`asked`] | what an engine query answers, asked again when the font has changed |
//! | [`changed_glyphs`] | the triangle for glyphs that changed since the features were updated |
//! | [`kern_pairs`] | the sides of a kerning pair, the pairs selected in the panel, renamed groups and pasted pairs |
//! | [`forms`] | the submenu Add Form and the glyphs it makes |
//! | [`copied_glyphs`] | the glyphs on the clipboard, and pasting those whose names the font has |
//! | [`gripped`] | the handles that the panel Curves and the open letter show each other |
//! | [`beside`] | longer work on a copy of the font, on a thread of its own |
#![forbid(unsafe_code)]

pub mod acting;
pub mod adjustments;
pub mod asked;
pub mod beside;
pub mod blocks;
pub mod changed_glyphs;
pub mod character_square;
pub mod choose;
pub mod code_place;
pub mod color_letters;
pub mod color_paint;
pub mod color_pick;
pub mod color_rows;
pub mod composite;
pub mod copied_glyphs;
pub mod cursor;
pub mod ending;
pub mod fields;
pub mod files_in;
pub mod finder;
pub mod form;
pub mod forms;
pub mod glyph_cell;
pub mod glyph_menu;
pub mod grip;
pub mod gripped;
pub mod handle;
pub mod isolate;
pub mod kern_pairs;
pub mod keyed;
pub mod linked;
pub mod links;
pub mod missing_cell;
pub mod name_field;
pub mod nine;
pub mod now_to;
pub mod offer;
pub mod page_tabs;
pub mod pair_context;
pub mod part_picture;
pub mod picture_file;
pub mod pixels;
pub mod print;
pub mod rules;
pub mod sample_word;
pub mod scans;
pub mod shape_menu;
pub mod side_list;
pub mod styled;
pub mod traced_numbers;
pub mod unsaved;

pub use asked::{Answer, Asked};
pub use beside::Beside;
pub use changed_glyphs::{ChangedGlyphs, changed_sign};
pub use glyph_cell::{GlyphCell, Marks, Signs, is_changed};
pub use keyed::{Entered, Keyed};
pub use name_field::{NameButton, NameField, Named, about_glyph};
pub use offer::Offer;
