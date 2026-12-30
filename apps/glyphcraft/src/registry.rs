//! What stands in the window. A new panel, window, dialog, menu row or half of the control bar is one line here
//! (`docs/window.md`).

use glyphcraft_kit::Registry;
use glyphcraft_kit::list;

/// The rows with a check mark that are on in a new window.
const ON_AT_START: &[&str] = &[
    "view.show-metrics",
    "view.show-guides",
    "view.show-background",
    "view.show-notes",
    "view.show-image",
    "view.show-mistakes",
    glyphcraft_canvas::ANCHORS,
    glyphcraft_canvas::CHARACTER_SQUARE,
    glyphcraft_canvas::SELECTION_BOX,
];

pub fn registry() -> Registry {
    glyphcraft_glyphs::offer_menu();
    let mut registry = Registry {
        on_at_start: ON_AT_START.to_vec(),
        follow: Some(glyphcraft_panels::follow),
        letter_bar: Some(glyphcraft_bars::letter),
        canvas: Some(glyphcraft_canvas::part),
        glyphs: Some(glyphcraft_glyphs::part),
        sidebar: Some(glyphcraft_glyphs::sidebar),
        beside: vec![glyphcraft_canvas::read_features],
        begin: vec![glyphcraft_dialogs::filters_from_settings],
        look_out: Some(glyphcraft_dialogs::look_for_updates),
        asked: Some(glyphcraft_dialogs::asked),
        fonts_in_file: Some(glyphcraft_dialogs::fonts_in_file),
        ..Registry::default()
    };
    registry.parts.extend(glyphcraft_panels::PARTS);
    registry.parts.extend(glyphcraft_font_info::PARTS);
    glyphcraft_kit::updates::set_look(glyphcraft_dialogs::look_now);
    registry.parts.extend(glyphcraft_dialogs::PARTS);
    registry.parts.extend(glyphcraft_windows::PARTS);
    registry.parts.extend(glyphcraft_alternates::PARTS);
    registry.parts.extend(glyphcraft_trace_pages::PARTS);
    registry.bars.extend(glyphcraft_bars::BARS);
    registry.parts.extend(glyphcraft_canvas::PARTS);
    registry.rows.extend(glyphcraft_canvas::ROWS);
    registry.rows.extend(glyphcraft_windows::ROWS);
    registry.rows.extend(glyphcraft_trace_pages::ROWS);
    registry.rows.extend(glyphcraft_canvas::edit::ROWS);
    registry.rows.extend(glyphcraft_glyphs::ROWS);
    registry.rows.extend(glyphcraft_widgets::forms::ROWS);
    registry.rows.extend(glyphcraft_bars::ROWS);
    registry.rows.extend(glyphcraft_dialogs::rows());
    for row in registry.rows.iter().map(|def| def.row).chain(registry.on_at_start.iter().copied()) {
        if !list::rows().contains_key(row) {
            eprintln!("registry: the list has no menu row {row}");
        }
    }
    registry
}
