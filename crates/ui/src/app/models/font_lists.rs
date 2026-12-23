//! The Font tab's lists of names for axis values (`font.statLabels.list`) and Unicode variation sequences
//! (`font.variationSequences.list`).

use craft::ui::contract::PlainData;
use glyphcraft_engine::model::{Font, effective_variation_sequences};

use super::font_info::MAX_SHOWN;

/// Both lists.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct FontLists {
    pub axis_names: Vec<AxisNameRow>,
    pub sequences: Vec<SequenceRow>,
    /// Sequences past the last one shown.
    pub more_sequences: usize,
}

/// A name for a combination of axis values.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct AxisNameRow {
    pub name: String,
    /// The axis values: `Weight 700, Width 75`; empty when every axis sits at its default.
    pub place: String,
}

/// A character, a variation selector and the glyph they select.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct SequenceRow {
    /// Code points in hexadecimal, as the commands take them.
    pub base: String,
    pub selector: String,
    /// The character itself, when it can be shown.
    pub character: String,
    pub glyph: String,
    /// The glyph's name gives the sequence, so only renaming the glyph removes it.
    pub from_name: bool,
}

pub fn project(font: &Font) -> FontLists {
    let axis = |tag: &str| font.axes.iter().find(|a| a.tag == tag).map_or_else(|| tag.to_string(), |a| a.name.clone());
    let place = |location: &[(String, f64)]| location.iter().map(|(tag, value)| format!("{} {value}", axis(tag))).collect::<Vec<_>>().join(", ");
    let sequences = effective_variation_sequences(font);
    FontLists {
        axis_names: font
            .info
            .location_labels
            .iter()
            .take(MAX_SHOWN)
            .map(|l| AxisNameRow { name: l.name.clone(), place: place(&l.location) })
            .collect(),
        more_sequences: sequences.len().saturating_sub(MAX_SHOWN),
        sequences: sequences
            .into_iter()
            .take(MAX_SHOWN)
            .map(|(s, from_name)| SequenceRow {
                base: format!("{:04X}", s.base),
                selector: format!("{:04X}", s.selector),
                character: char::from_u32(s.base).filter(|c| !c.is_control()).map(String::from).unwrap_or_default(),
                glyph: s.glyph,
                from_name,
            })
            .collect(),
    }
}
