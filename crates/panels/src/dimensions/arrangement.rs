//! How the panel is arranged: every size and order of it, in points of a panel that is [`WIDTH`] wide. A wider panel has
//! larger letters; numbers and distances stay.

/// The width the sizes are given for.
pub const WIDTH: f32 = 264.0;
/// The height of the em of the letters at [`WIDTH`].
pub const EM: f32 = 94.0;
/// The room left of the first letter of a line and right of its last.
pub const PAD: f32 = 8.0;
/// The room between two letters: a line is spread out up to the largest, and broken below the smallest.
pub const GAP: std::ops::RangeInclusive<f32> = 8.0..=34.0;
/// The room above the first line.
pub const TOP: f32 = 4.0;
/// The room below a line and its numbers.
pub const BETWEEN: f32 = 13.0;
/// The height of a line of numbers.
pub const NUMBER_LINE: f32 = 14.5;
/// The room between the numbers and the letters, where the leading lines run.
pub const LEAD: f32 = 9.0;
/// How far a leading line goes straight before it bends to its number.
pub const BEND: f32 = 7.0;
/// The least room between two numbers beside each other.
pub const APART: f32 = 6.0;
/// The size of the numbers.
pub const NUMBER: f32 = 12.5;
/// The bar of a cut, and from which height of the em it is thicker.
pub const BAR: f32 = 2.6;
pub const LARGE_BAR: (f32, f32) = (140.0, 3.2);
/// The empty or filled field of a target, below its number.
pub const TARGET: [f32; 2] = [34.0, 14.0];
/// The field in which a target is typed.
pub const FIELD: [f32; 2] = [46.0, 20.0];
/// From which height in the letter, as a share of it, the number of a level stroke stands above.
pub const ABOVE_LEVEL: f64 = 0.35;
/// Up to which height the number of an upright stroke stands below.
pub const BELOW_UPRIGHT: f64 = 0.65;
/// The scripts whose letters run from right to left.
pub const FROM_RIGHT: &[&str] = &["arabic", "hebrew", "syriac", "thaana", "nko", "adlam"];
/// The letter by which a font shows that it writes a script, in the order they are looked for.
pub const SCRIPTS: &[(char, &str)] = &[('H', "latin"), ('\u{627}', "arabic"), ('\u{6c38}', "han"), ('\u{397}', "greek"), ('\u{41d}', "cyrillic")];
