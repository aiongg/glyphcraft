//! What keeps the tabs in step with the document: tabs opened from its display strings when it opens, the open tabs
//! written back into them before a save (`text.displayStrings`), and glyph names that a change of the font gave or took
//! (`tabs.windowHoldsFontViewPlusEditTabs`).
//!
//! A tab is written as what it shows: its text while the canvas shows the text, else the one glyph it shows. A tab
//! that a change left without glyphs closes and is not kept for Reopen Last Closed Tab; a closed tab it left without
//! glyphs is forgotten.

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::model::{Font, param_flag};
use glyphcraft_textlayout::{Charmap, Item, MAX_ITEMS, Text, parse_prefix};

use super::picks::Picks;
use super::{DocumentTabs, EditTab, MAX_TABS, TabState, first_glyph, parked_glyph, take_live};
use crate::app::carry::{Names, moves_rows};
use crate::app::{GlyphCraftApp, ViewState};
use crate::canvas::text::TabText;
use crate::shell::kerning_tools::EditorSide;
use crate::shell::picked::row_after;
use crate::shell::text_preview::follow_styles;

/// The tab texts for a document's display strings, at most `room` of them, and a warning for each string that was
/// cut to the tab item limit or could not be read, and for the strings past `room`, which are not read.
pub fn tabs_from_display_strings(font: &Font, strings: &[String], room: usize) -> (Vec<TabText>, Vec<String>) {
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
        if let Ok(text) = TabText::of(items) {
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
    let room = MAX_TABS.saturating_sub(app.view.tabs.tabs.len());
    let (texts, warnings) = match app.session.font() {
        Ok(font) => tabs_from_display_strings(font, &font.display_strings, room),
        Err(_) => return Vec::new(),
    };
    // The tabs draw in the master Font View draws in.
    let master = app.view.layers.master.clone();
    let opened = !texts.is_empty();
    for text in texts {
        let glyph = first_glyph(&text);
        let tabs = &mut app.view.tabs;
        let id = tabs.next_id;
        tabs.next_id = tabs.next_id.saturating_add(1);
        tabs.tabs.push(EditTab { id, state: TabState { glyph, text, master: master.clone(), ..TabState::default() } });
    }
    if opened {
        app.view_changed();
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
    view.tabs
        .tabs
        .iter()
        .map(|tab| {
            if view.tabs.live == Some(tab.id) {
                let shown = crate::canvas::tools::edited_glyph(font, view);
                written(font, &view.text.text, shown)
            } else {
                let shown = parked_glyph(Some(font), &tab.state);
                written(font, &tab.state.text.text, shown.as_deref())
            }
        })
        .collect()
}

/// The display string of a tab with `text` that shows `shown`: the text while the tab shows it, else `shown` alone.
fn written(font: &Font, text: &Text, shown: Option<&str>) -> String {
    let Some(glyph) = shown.filter(|g| !shows_text(text, g)) else { return text.to_display_string(font) };
    let mut alone = Text::new();
    match alone.replace(0..0, vec![crate::canvas::text::commands::glyph_item(font, glyph)]) {
        Ok(()) => alone.to_display_string(font),
        Err(_) => text.to_display_string(font),
    }
}

/// Whether a tab with `text` shows the text around `shown` rather than `shown` alone (as `canvas::text::shown_glyphs`
/// decides).
fn shows_text(text: &Text, shown: &str) -> bool {
    text.current_glyph() == Some(shown)
        && text.items().iter().any(|item| match item {
            Item::Glyph { name, .. } => &**name == shown,
            Item::Placeholder => true,
            Item::Missing(_) | Item::LineBreak => false,
        })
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

/// Brings what is remembered of the font that changed in line with it: the tabs, Font View's selection and what is picked beside
/// them, whether its tabs show or are put away. Renamed glyphs keep their places in all of them. Removed glyphs leave the tabs, and
/// stay in Font View's selection, where Undo brings them back.
pub(crate) fn carry(app: &mut GlyphCraftApp, change: &FontChange) {
    if moves_rows(change) && app.view.tabs.document == Some(change.document) {
        follow_styles(&mut app.view.text_preview, &change.before, &change.after);
    }
    let Some(names) = Names::of(change) else { return };
    let right = app.view.kerning_tools.groups.side == EditorSide::Left;
    if app.view.tabs.document == Some(change.document) {
        let column = app.view.space_center.selected.map(|at| (at, space_columns(&app.view, &change.before)));
        let mut picks = Picks::default();
        picks.swap(&mut app.view);
        picks.carry(change, &names, right);
        picks.swap(&mut app.view);
        crate::dialogs::review_hints::carry(&mut app.view.hinting.review, change, &names);
        if !names.same_glyphs() {
            carry_shown(app, &names);
        }
        // With the names in line, which the text can ask for.
        if let Some((at, mut old)) = column {
            old.iter_mut().for_each(|glyph| names.glyph(glyph));
            app.view.space_center.selected = row_after(&old, &space_columns(&app.view, &change.after), at, false);
        }
    } else if let Some(kept) = app.view.tabs.others.get_mut(&change.document) {
        kept.picks.carry(change, &names, right);
        if !same_characters(change) {
            kept.picks.let_go_of_column();
        }
        if !names.same_glyphs() {
            carry_kept(kept, &names);
        }
    }
    app.tools.rename_remembered(change.document, &names);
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

/// The tab set that shows. While the showing tab closes because it has no glyphs left, Font View shows.
fn carry_shown(app: &mut GlyphCraftApp, names: &Names<'_>) {
    let view = &mut app.view;
    names.list(&mut view.font_view.selected);
    names.one(&mut view.font_view.anchor);
    app.tools.rename_glyph(names);
    let live = view.tabs.live;
    let mut emptied = Vec::new();
    if let Some(id) = live
        && let Some(empty) = go_along(&mut view.text.text, &mut view.glyph, &mut view.layers.layers, names)
    {
        view.text.touch();
        emptied.extend(empty.then_some(id));
    }
    let tabs = &mut view.tabs;
    emptied.extend(carry_parked(&mut tabs.tabs, &mut tabs.closed, live, names));
    for id in emptied {
        forget(app, id);
    }
    app.view_changed();
}

/// A tab set that is put away, with the state of every tab in it.
fn carry_kept(kept: &mut DocumentTabs, names: &Names<'_>) {
    names.list(&mut kept.selected);
    names.one(&mut kept.anchor);
    for id in carry_parked(&mut kept.tabs, &mut kept.closed, None, names) {
        let Some(at) = kept.tabs.iter().position(|tab| tab.id == id) else { continue };
        let tab = kept.tabs.remove(at);
        if kept.live == Some(id) {
            kept.live = None;
            kept.master = tab.state.master;
        }
        if kept.active == Some(id) {
            kept.active = None;
        }
    }
}

/// The tabs whose state is their own, all but `live`, and the closed ones, of which those left without glyphs are forgotten.
/// Returns the open ones that are left without glyphs.
fn carry_parked(tabs: &mut [EditTab], closed: &mut Vec<(usize, EditTab)>, live: Option<u64>, names: &Names<'_>) -> Vec<u64> {
    let empty = |state: &mut TabState| {
        state.selection.rename_glyph(names);
        go_along(&mut state.text.text, &mut state.glyph, &mut state.layers, names) == Some(true)
    };
    closed.retain_mut(|(_, tab)| !empty(&mut tab.state));
    tabs.iter_mut().filter(|tab| Some(tab.id) != live).filter_map(|tab| empty(&mut tab.state).then_some(tab.id)).collect()
}

/// Gives the glyphs of a tab the names they have now and drops those that are gone. A glyph shown in another layer than the tab's
/// master keeps it. `None` when the tab named none of them; else whether it is left without glyphs.
fn go_along(text: &mut Text, glyph: &mut Option<String>, layers: &mut BTreeMap<String, String>, names: &Names<'_>) -> Option<bool> {
    names.keys(layers);
    let changed = |name: &str| names.is_gone(name) || names.new_name(name).is_some();
    let in_text = names_in(text).any(changed);
    let drops = names_in(text).chain(glyph.as_deref()).any(|name| names.is_gone(name));
    let shown = glyph.as_deref().is_some_and(changed);
    if in_text {
        // A current glyph that is gone gives way to the one next to the cursor.
        let current = text.current_glyph().filter(|name| !names.is_gone(name));
        let current = current.map(|name| names.new_name(name).unwrap_or(name).to_string());
        rebuild(
            text,
            |item| match item {
                Item::Glyph { name, .. } if names.is_gone(name) => None,
                Item::Glyph { name, typed } => {
                    let name = names.new_name(name).map_or_else(|| Arc::clone(name), Arc::from);
                    Some(Item::Glyph { name, typed: *typed })
                }
                other => Some(other.clone()),
            },
            current.as_deref(),
        );
    }
    if shown {
        // A name that is not gone got another one.
        *glyph = match glyph.take().filter(|name| !names.is_gone(name)) {
            Some(name) => names.new_name(&name).map(str::to_string),
            None => text.current_glyph().map(str::to_string),
        };
    }
    (in_text || shown).then(|| drops && text.is_empty())
}

/// The glyphs `text` names, with its current one.
fn names_in(text: &Text) -> impl Iterator<Item = &str> {
    let items = text.items().iter().filter_map(|item| if let Item::Glyph { name, .. } = item { Some(&**name) } else { None });
    items.chain(text.current_glyph())
}

/// Removes tab `id` without keeping it for Reopen Last Closed Tab. While it was showing, Font View shows, in the
/// master the tab drew in.
fn forget(app: &mut GlyphCraftApp, id: u64) {
    let Some(at) = app.view.tabs.index(id) else { return };
    if app.view.tabs.live == Some(id) {
        let state = take_live(app);
        app.view.tabs.live = None;
        app.view.layers.master = state.master;
    }
    let tabs = &mut app.view.tabs;
    if at < tabs.tabs.len() {
        tabs.tabs.remove(at);
    }
    if tabs.active == Some(id) {
        tabs.active = None;
    }
}

/// Passes every item of `text` through `f`, dropping those it returns `None` for, and makes `current` the current
/// glyph. The items kept keep their own layers, and the cursor and the selection their places among them.
fn rebuild(text: &mut Text, mut f: impl FnMut(&Item) -> Option<Item>, current: Option<&str>) {
    let selection = text.selection();
    let cursor = text.cursor();
    let anchor = if cursor == selection.start { selection.end } else { selection.start };
    let (mut new_cursor, mut new_anchor) = (0, 0);
    let mut items = Vec::with_capacity(text.len());
    let mut layers = Vec::new();
    for (i, item) in text.items().iter().enumerate() {
        if let Some(kept) = f(item) {
            if let Some(layer) = text.layer(i) {
                layers.push((items.len(), layer.to_string()));
            }
            items.push(kept);
            new_cursor += usize::from(i < cursor);
            new_anchor += usize::from(i < anchor);
        }
    }
    let len = text.len();
    // `f` returns at most one item per item, so the text cannot outgrow its limit.
    if text.replace(0..len, items).is_ok() {
        for (at, layer) in &layers {
            text.set_layer(*at, Some(layer));
        }
        text.set_current_glyph(current);
        text.select(new_anchor, new_cursor);
    }
}
