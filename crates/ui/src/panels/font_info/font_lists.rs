//! The Font tab's Names for Axis Values and Variation Sequences sections.
//!
//! | Control | Posts |
//! |---|---|
//! | the plus of a section | the entry's dialog (`dialogs::font_info_tools`) |
//! | a name's edit button | the same dialog on that name |
//! | a name's minus | `font.statLabels.set` with `remove` |
//! | a sequence's minus | `font.variationSequences.remove`; disabled for a sequence the glyph's name gives |
//!
//! Names for Axis Values shows only in a font with axes.

use craft::ui::contract::{Props as _, Show as _, ShowContainer as _, TooltipSpec};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Row;
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
use serde_json::json;

use super::masters_tab::open_dialog;
use super::rows;
use crate::app::Msg;
use crate::app::models::font_lists::FontLists;
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::dialogs::font_info_tools::{AXIS_VALUE_NAME, VARIATION_SEQUENCE};
use crate::icons;

craft::ui::words! {
    /// The words of the two sections.
    pub struct FontListWords {
        axis_names: "glyphcraftFontLists.axisNames" = "Names for Axis Values";
        add_axis_name: "glyphcraftFontLists.addAxisName" = "Add a name for a combination of axis values";
        edit_axis_name: "glyphcraftFontLists.editAxisName" = "Edit this name and its axis values";
        remove_axis_name: "glyphcraftFontLists.removeAxisName" = "Remove this name";
        defaults: "glyphcraftFontLists.defaults" = "every axis at its default";
        sequences: "glyphcraftFontLists.sequences" = "Variation Sequences";
        add_sequence: "glyphcraftFontLists.addSequence" = "Add a variation sequence";
        remove_sequence: "glyphcraftFontLists.removeSequence" = "Remove this variation sequence";
        from_name: "glyphcraftFontLists.fromName" = "The glyph's name gives this sequence. Rename the glyph to remove it.";
        more: count "glyphcraftFontLists.more" = "+{n} more" | "+{n} more";
        none: "glyphcraftFontLists.none" = "None";
    }
}

pub fn view(ui: &mut Ui, lists: &FontLists, has_axes: bool, sent: &mut Vec<Msg>) {
    for list in FontList::ALL.into_iter().filter(|list| list.shows(has_axes)) {
        section(ui, list, lists, sent);
    }
}

/// One of the sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontList {
    AxisNames,
    Sequences,
}

impl FontList {
    pub const ALL: [FontList; 2] = [FontList::AxisNames, FontList::Sequences];

    /// The key a search goes to it by. No parameter is called so.
    pub fn key(self) -> &'static str {
        match self {
            FontList::AxisNames => "list.axisNames",
            FontList::Sequences => "list.sequences",
        }
    }

    pub fn title(self, words: &FontListWords) -> &Label {
        match self {
            FontList::AxisNames => &words.axis_names,
            FontList::Sequences => &words.sequences,
        }
    }

    /// What else one may look for it by, parted by commas.
    pub fn other_words(self) -> &'static str {
        match self {
            FontList::AxisNames => "STAT, axis value names, axis labels, style attributes, location labels",
            FontList::Sequences => "variation selector, UVS, cmap format 14, ideographic variants, emoji variants",
        }
    }

    pub fn shows(self, has_axes: bool) -> bool {
        self != FontList::AxisNames || has_axes
    }
}

pub fn section(ui: &mut Ui, list: FontList, lists: &FontLists, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<FontListWords>();
    let title = list.title(&words).clone();
    match list {
        FontList::AxisNames => {
            if rows::section(ui, "axisNames", title, words.add_axis_name.clone(), |ui| axis_names(ui, lists, &words, sent)) {
                sent.push(open_dialog(AXIS_VALUE_NAME, json!({})));
            }
        }
        FontList::Sequences => {
            if rows::section(ui, "sequences", title, words.add_sequence.clone(), |ui| sequences(ui, lists, &words, sent)) {
                sent.push(open_dialog(VARIATION_SEQUENCE, json!({})));
            }
        }
    }
}

fn axis_names(ui: &mut Ui, lists: &FontLists, words: &FontListWords, sent: &mut Vec<Msg>) {
    if lists.axis_names.is_empty() {
        Text::new(words.none.clone()).shade(Shade::Muted).show(ui);
    }
    for (at, row) in lists.axis_names.iter().enumerate() {
        Row::new().id_salt(("glyphcraftFontLists.axisName", at)).show(ui, |ui, _| {
            Text::new(row.name.clone()).show(ui);
            let place = if row.place.is_empty() { words.defaults.clone() } else { row.place.clone().into() };
            Text::new(place).shade(Shade::Muted).show(ui);
            let edit = icons::button("more").label(words.edit_axis_name.clone()).tooltip(words.edit_axis_name.clone());
            if edit.id_salt(("axisNameEdit", at)).show(ui).clicked() {
                sent.push(open_dialog(AXIS_VALUE_NAME, json!({ "name": row.name })));
            }
            let minus = icons::button("minus").label(words.remove_axis_name.clone()).tooltip(words.remove_axis_name.clone());
            if minus.id_salt(("axisNameRemove", at)).show(ui).clicked() {
                sent.push(Msg::run("font.statLabels.set", json!({ "name": row.name, "remove": true })));
            }
        });
    }
}

fn sequences(ui: &mut Ui, lists: &FontLists, words: &FontListWords, sent: &mut Vec<Msg>) {
    if lists.sequences.is_empty() {
        Text::new(words.none.clone()).shade(Shade::Muted).show(ui);
    }
    for (at, row) in lists.sequences.iter().enumerate() {
        Row::new().id_salt(("glyphcraftFontLists.sequence", at)).show(ui, |ui, _| {
            Text::new(format!("{} U+{} U+{}", row.character, row.base, row.selector).trim_start().to_string()).show(ui);
            Text::new(row.glyph.clone()).shade(Shade::Muted).show(ui);
            let tip = TooltipSpec::new(words.remove_sequence.clone()).disabled_text(words.from_name.clone());
            let minus = icons::button("minus").label(words.remove_sequence.clone()).tooltip(tip).enabled(!row.from_name);
            if minus.id_salt(("sequenceRemove", at)).show(ui).clicked() {
                sent.push(Msg::run("font.variationSequences.remove", json!({ "base": row.base, "selector": row.selector })));
            }
        });
    }
    if lists.more_sequences > 0 {
        Text::new(counted(&Tongue::of(ui), &words.more, lists.more_sequences)).shade(Shade::Muted).show(ui);
    }
}
