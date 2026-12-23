# 0009: Framework gaps are staged in GlyphCraft, shaped for craft-libs

**Status:** accepted 2026-11-20 (owner's direction). Review when GlyphCraft moves into the storytold
organisation.

## Context

The window (`crates/ui`) is built on the craft framework from craft-libs, pinned to one commit
(`8f2543c6`). The port keeps finding pieces the framework does not have: a strikethrough list row, edit
commands (copy, paste) reaching a focused list, a highlight hook and caret access on text fields, an
Up/Down stepper on number fields, open-URL and reveal-in-file-manager calls,
alternate menu rows, an app-level paste event, modifiers on context-menu requests, a mixed mark on menu
entries, a danger tone, and some icons.

craft-libs is not taking outside changes at this stage, and GlyphCraft cannot wait for them.

## Decision

1. **One staging crate, `crates/craft-ext`** (package `glyphcraft-craft-ext`, library `craft_ext`),
   holds every framework piece GlyphCraft needs and craft lacks. It is L6 (it depends on egui).
2. **Nothing GlyphCraft-specific goes in it.** It depends only on craft, egui and general-purpose
   crates craft already uses; never on a `glyphcraft-*` crate. Words, tokens and tests follow craft's
   conventions, so the code reads as if it were part of craft.
3. **Its modules follow craft's layout.** `craft_ext::ui::widgets::list`, `craft_ext::platform::open`
   and so on, mirroring where the piece belongs in craft-libs. Each module's doc names the craft crate
   and file it is meant for.
4. **Extend from outside where craft allows it:** extension traits on craft types, wrappers that
   compose craft components, functions over craft's public API. Where craft's internals block that, the
   piece is a small component of its own, built the way craft builds its components (Props, Bind,
   events, tokens), not a copy of a craft component with one change.
5. **`crates/ui` uses the staged pieces through `craft_ext`**, never by reaching into craft internals.
   When a piece moves into craft-libs, the call sites change their import path and nothing else.
6. **No repin for these pieces.** The craft pin moves only when GlyphCraft needs a change craft itself
   has made.

## Consequences

- Moving into craft-libs later is mostly moving files: each module already sits at its target path
  and depends on nothing of GlyphCraft's.
- Some pieces exist twice for a while (a staged list row beside craft's). The module doc says which
  craft piece it extends or stands in for.
- Pieces that need changes deep inside craft (for example, the shell delivering a paste event) may need
  a narrower stand-in here; the module doc records what the full version in craft would do.

## The app runner

`craft_ext::ui::shell::app::run` stands in for craft's `app::run`. craft takes the window services before eframe's window
exists, so its runner cannot be given the ones that list the monitors (`embed::listed_monitors`), and floating dock
windows are placed against no monitor; it also keeps the renderer's adapter to itself, which About GlyphCraft names. The
staged runner calls craft's own pieces (`native_options`, `restore_position_with_defaults`, `embed`) with both. In craft,
`app::run` would list the monitors and hand the app the adapter.

## Craft bugs GlyphCraft cannot work around

Some defects sit inside craft components with no public hook before them, so a staged piece cannot
fix them. They wait for craft-libs.

| Bug | Where in craft | Effect in GlyphCraft | Test |
|---|---|---|---|
| A text part that inserts Tab keeps only Tab from the focus service: `keys_of` chooses `KeepKeys::Tab` in place of `BlockArrows` (multi-line) or the base keys, so the arrows, with Shift or without, move focus instead of the caret | `ui-contract/src/primitives/text_adapter.rs` (`keys_of`) | The macro editor of the Command Console does not insert Tab, so its arrows move the caret and Shift with them selects; Tab leaves the field | `panels::command_console::tests::shift_arrow_over_the_control_channel_selects_in_the_macro_editor` fails with `tab_inserts(true)` |
| A multi-line text part centres its text vertically: the egui `TextEdit` under it gets `min_size` of the part's rect and `Align2::LEFT_CENTER` (`RIGHT_CENTER` right to left) whether it is multi-line or not, so egui places a galley shorter than the rect in its middle. `TextField::lines` has no option that changes the alignment, and the edit is internal to craft | `ui-contract/src/runtime/egui/text_edit.rs` (`show`, the `.align(…)` of the edit) | The macro editor of the Command Console (ten lines) draws a short macro in the middle of its box, not at the top; a longer text fills it from the top | none: the field's own alignment is not reachable from GlyphCraft |
| A wrapping `Row` keeps a checkbox on the line it starts when only its least width fits there: the label then wraps in the room left, one or two letters a line, and the line grows as tall as that column | `ui-contract/src/layout/body.rs` (the wrapped row's placement; `Checkbox` has no option that keeps its label on one line) | The find bar of the feature code editor ended its one wrapping row with Regular Expression at the panel's default width and pushed the code out of the window. The bar is three rows, each narrower than the pane at that width; a narrower window still squeezes the last checkbox | `panels::font_info::tabs_tests::the_find_bar_and_the_code_field_fit_the_panels_default_size` (the layout that avoids it) |
