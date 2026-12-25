//! What every place shares: the font as a place reads it ([`doc`]), letters at a weight ([`store`]), lines of letters
//! ([`line`]), their drawing ([`ink`], in a list [`cell`]) and the list of letters ([`letters`]).
//!
//! | Module | Holds |
//! |---|---|
//! | [`cell`] | a letter in a cell of a list, pale or by its name while nothing of it is drawn |
//! | [`doc`] | what is worked out of the font once per change: the weights, the sections of letters, who is made of whom |
//! | [`heading`] | the letter one holds, its code and its mark, at the top of a pane |
//! | [`axis_names`] | what an axis of the font is called |
//! | [`weights`] | the row of weights: which there are, which are drawn, how one blends out of the masters |
//! | [`order`] | the letters in the order lists show them, by kind; sets and search |
//! | [`stand`] | a place on the axes, the weight like any other axis |
//! | [`rows`] | the font at such a place, with its row of weights, kept for the whole window |
//! | [`store`] | a letter's outline, width and sides at a weight, kept until the letter changes; [`store::View`] |
//! | [`line`] | a line of letters with kerning: where each stands, what a point hits |
//! | [`ink`] | filling letters, kept as meshes |
//! | [`grid`] | where the cells of a grid of glyphs stand |
//! | [`labels`] | the five color labels of a glyph: their colors, their dots and what they are called |
//! | [`language_list`] | the one list of languages every place shows: its order, "More languages", the search |
//! | [`languages`] | the languages the person chose for each font, and the ones used last |
//! | [`letters`] | the list of letters of the left pane, which draws only what is in view |
//! | [`pan`] | moving and zooming the letters on the paper by hand |
//! | [`missing`] | the styles a glyph has no picture for since its masters don't match, why, and what puts it right |
//! | [`part_names`] | what the parts of a glyph are called in a sentence: the accent, the letter, the hole |
//! | [`mine`] | what a person made, in this font or on this computer: reading, changing, and the choice between the two |
//! | [`ready_sets`] | the ready-made sets of letters by script, for the lists of Start and Glyphs |
//! | [`rulers`] | the rulers at the top and the left of a paper, in font units |
//! | [`scripts`] | the script of a letter and of a font, and the plain letters of a script |
//! | [`words`] | real words that hold a letter or a pair, and the choice of the list they come from |

pub mod axis_names;
pub mod cell;
pub mod doc;
pub mod grid;
pub mod heading;
pub mod ink;
pub mod labels;
pub mod language_list;
pub mod languages;
pub mod letters;
pub mod line;
pub mod mine;
pub mod missing;
pub mod order;
pub mod pan;
pub mod part_names;
pub mod ready_sets;
pub mod rows;
pub mod rulers;
pub mod scripts;
pub mod stand;
pub mod store;
pub mod turned;
pub mod weights;
pub mod words;
