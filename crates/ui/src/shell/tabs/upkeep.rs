//! What keeps the tabs in step with the document: tabs opened from its display strings when it opens, the open tabs
//! written back into them before a save (`text.displayStrings`), and what is picked beside the tabs as a change of the font gave
//! or took names (`tabs.windowHoldsFontViewPlusEditTabs`). The tabs themselves go along in the state of the window
//! (`glyphcraft_window::Action::Changed`).
//!
//! A tab is written as what it shows: its text while the canvas shows the text, else the one glyph it shows.

use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::model::{Font, param_flag};
use glyphcraft_textlayout::{Charmap, MAX_ITEMS, Text, parse_prefix};
use glyphcraft_window::tabs::{Tab, TabAct};

use super::picks::Picks;
use super::{MAX_TABS, ids};
use crate::app::carry::{Names, moves_rows};
use crate::app::{GlyphCraftApp, ViewState};
use crate::canvas::text::text_of;
use crate::shell::kerning_tools::EditorSide;
use crate::shell::picked::row_after;
use crate::shell::text_preview::follow_styles;

/// The tab texts for a document's display strings, at most `room` of them, and a warning for each string that was
/// cut to the tab item limit or could not be read, and for the strings past `room`, which are not read.
pub fn tabs_from_display_strings(font: &Font, strings: &[String], room: usize) -> (Vec<Text>, Vec<String>) {
    let map = Charmap::new(font);
    let mut texts = Vec::new();
    let mut warnings = Vec::new();
    for (number, s) in (1usize..).zip(strings.iter().take(room)) {
        let items = match parse_prefix(&map, s, MAX_ITEMS) {
            Ok((items, false)) => items,
            Ok((items, true)) => {
                warnings.push(format!("display string {number} holds more than {MAX_ITEMS} items; its tab shows the first {MAX_ITEMS}"));
                items
            }
            Err(e) => {
                warnings.push(format!("display string {number} cannot be read and opens no tab: {e}"));
                continue;
            }
        };
        if let Ok(text) = text_of(items) {
            texts.push(text);
        }
    }
    if strings.len() > room {
        warnings.push(format!("the document has {} display strings; only the first {room} open as tabs", strings.len()));
    }
    (texts, warnings)
}

/// Opens one Edit View tab per display string of the active document, after the open tabs and up to [`MAX_TABS`];
/// the showing tab, or Font View, stays showing. Returns the warnings, which also go to the log.
pub(crate) fn open_display_strings(app: &mut GlyphCraftApp) -> Vec<String> {
    let room = MAX_TABS.saturating_sub(app.view.tabs().tabs().len());
    let (texts, warnings) = match app.session.font() {
        Ok(font) => tabs_from_display_strings(font, &font.display_strings, room),
        Err(_) => return Vec::new(),
    };
    // The tabs draw in the master Font View draws in.
    if !texts.is_empty() {
        app.tab(TabAct::All(texts.into_iter().map(|text| TabAct::New { text, shows: false }).collect()));
    }
    for w in &warnings {
        log::warn!("{w}");
    }
    warnings
}

/// The display strings for the active document's open tabs, in strip order; none when the font's
/// `Write DisplayStrings` parameter is off.
pub fn display_strings(font: &Font, view: &ViewState) -> Vec<String> {
    if font.info.params.get("Write DisplayStrings").and_then(param_flag) == Some(false) {
        return Vec::new();
    }
    view.tabs().tabs().iter().map(|tab| written(font, tab)).collect()
}

/// The display string of a tab: its text while the tab shows that, else the glyph it shows alone.
fn written(font: &Font, tab: &Tab) -> String {
    let shown = tab.shown_glyph(font).filter(|_| !tab.shows_text(font));
    let Some(glyph) = shown else { return tab.text.to_display_string(font) };
    let mut alone = Text::new();
    match alone.replace(0..0, vec![crate::canvas::text::commands::glyph_item(font, &glyph.name)]) {
        Ok(()) => alone.to_display_string(font),
        Err(_) => tab.text.to_display_string(font),
    }
}

/// Writes the active document's open tabs into its display strings, before a save. It makes no undo step and does
/// not mark the document modified.
pub(crate) fn store_display_strings(app: &mut GlyphCraftApp) {
    let Ok(font) = app.session.font() else { return };
    let strings = display_strings(font, &app.view);
    if let Err(e) = app.session.set_display_strings(strings) {
        log::warn!("cannot store the tabs' texts in the document: {e}");
    }
}

/// The column selected in the Space Center and what stood in each: asked before the tabs follow `change`, whose text it can be.
pub(crate) fn column(view: &ViewState, change: &FontChange) -> Option<(usize, Vec<String>)> {
    let at = view.space_center.selected.filter(|_| view.tab_views.document == Some(change.document))?;
    Some((at, space_columns(view, &change.before)))
}

/// Brings in line what is remembered beside the tabs of the font that changed, whether they show or not: the selections in them and what
/// is picked in panels and windows. The tabs have followed `change` already; `column` was asked before.
pub(crate) fn carry(app: &mut GlyphCraftApp, change: &FontChange, names: Option<&Names<'_>>, column: Option<(usize, Vec<String>)>) {
    let shows = app.view.tab_views.document == Some(change.document);
    if moves_rows(change) && shows {
        follow_styles(&mut app.view.text_preview, &change.before, &change.after);
    }
    let Some(names) = names else { return };
    let right = app.view.kerning_tools.groups.side == EditorSide::Left;
    if shows {
        let mut picks = Picks::default();
        picks.swap(&mut app.view);
        picks.carry(change, names, right);
        picks.swap(&mut app.view);
        crate::dialogs::review_hints::carry(&mut app.view.hinting.review, change, names);
        if let Some((at, mut old)) = column {
            old.iter_mut().for_each(|glyph| names.glyph(glyph));
            app.view.space_center.selected = row_after(&old, &space_columns(&app.view, &change.after), at, false);
        }
    } else if let Some(picks) = app.view.tab_views.picks.get_mut(&change.document) {
        picks.carry(change, names, right);
        if !same_characters(change) {
            picks.let_go_of_column();
        }
    }
    if !names.same_glyphs() {
        if shows {
            app.tools.rename_glyph(names);
        }
        let views = &mut app.view.tab_views.views;
        for id in app.view.state.doc(change.document).into_iter().flat_map(|doc| ids(doc.tabs())) {
            if let Some(view) = views.get_mut(&id) {
                view.past.rename_glyph(|name| names.new_name(name).map(str::to_string));
            }
        }
        app.view_changed();
    }
    app.tools.rename_remembered(change.document, names);
}

/// The glyphs in the columns of the Space Center, as its text is set in `font`.
fn space_columns(view: &ViewState, font: &Font) -> Vec<String> {
    let set = crate::shell::space_center::resolved(font, view, &view.space_center);
    set.map(|(_, set)| set.columns.into_iter().map(|column| column.glyph).collect()).unwrap_or_default()
}

/// Whether every character of a text is set as before, by as many glyphs.
fn same_characters(change: &FontChange) -> bool {
    let (old, new) = (change.before.glyphs.as_arcs(), change.after.glyphs.as_arcs());
    std::ptr::eq(old, new) || (old.len() == new.len() && old.iter().zip(new).all(|(old, new)| old.name == new.name && old.unicodes == new.unicodes))
}
