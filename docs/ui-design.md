# UI design

What the interface is meant to look like and the rules it keeps. How the window is divided and how a
place is built is in [`ui-places.md`](ui-places.md).

## Whose look

- **The window is our own design**: places in one frame, each for one kind of work on the font
  ([`ui-places.md`](ui-places.md)). What a thing is called and what it does follow the primary reference, so its users
  find their words again; where it stands does not.
- **It is quiet.** The letters are the darkest thing in the window. Surfaces are flat and close to each other in tone,
  one accent marks what you hold, and lines separate parts, not controls. Light and dark come from the same tokens.
- **It is built on the craft framework** the sibling Crafting Apps share: its fields, menus, dialogs, focus and
  keyboard, and the top bar as the title bar on Windows and Linux.

Nothing is traced or measured from a reference's pixels; icons and cursors are original or openly
licensed, generated in code where possible (`ASSETS.md`).

## The window

[`ui-places.md`](ui-places.md) has the frame, its sizes and the contract of a place. While places are being built, the
window with panels ([`ui.md`](ui.md)) is what opens by default; it keeps every function and gets no new layout.

## Rules

- **The UI is thin.** A panel reads the session and acts through `app.run(id, params)`. If a
  control does something no command does, the command is missing: add it first.
- **State is data.** A place keeps its state in itself, one value per slot; the arrangement of the
  window is plain data that can be saved, read and set over the control channel. Document state never
  lives in the UI.
- **Tokens only.** Colours, radii, sizes and fonts come from the tokens: `places/tokens.rs` in the window with
  places, craft's theme in panels and dialogs. No colour literal anywhere else.
- **Menus come from the registry.** A command with a menu path appears in its menu, with its
  shortcut and its enabled state and the reason when it is disabled.
- **Every control has a name** that assistive technology and the control channel find it by
  (`ui.elements`, `ui.click {element}`).
- **Edit View colours carry meaning** and are configurable (`[[setting]]` rows under Appearance):
  corner nodes, smooth nodes, handles, components, guides, metric lines, selection. Smooth nodes
  are round and corners square, so the difference never depends on colour alone.
- **Text is English in code** and translated at draw time from per-language catalogues. Names that
  are user data (glyphs, masters, layers, features) are never translated. Errors and status
  messages stay English: agents and tests read them.
- **The same UI runs in the browser.** No file-system or window calls below the app crates; the
  shell hands in bytes and takes bytes out.
- **Look at what you built.** Run the frame, capture it, read the picture. A panel is not done
  until someone has seen it.

## Platform conventions

The primary reference exists only on macOS, so these are ours to define, following the siblings:

- Shortcuts are stored in Mac notation and mapped: `Cmd` → `Ctrl` on Windows and Linux; where a
  shortcut already uses `Ctrl` with `Cmd`, the row gets a documented alternative.
- macOS: native menu bar, standard window chrome. Windows and Linux: no OS decorations, the app
  bar is the title bar with its own caption buttons.
- Mac-only conveniences of the reference (system text shaping for Text Preview, the emoji picker,
  test-installing a font, system services) need cross-platform stand-ins or are left out per
  platform (open decision D10).
- Pointer, pen pressure and touch gestures: as the sibling apps handle them.

## Measuring the look

Sizes and distances are the values in `places/tokens.rs`. A picture of the running window at 1440 × 900 and
1180 × 760, light and dark, is looked at beside the design before a place counts as done.
