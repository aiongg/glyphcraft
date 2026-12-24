# The window with places

A *place* is one kind of work on the font (Draw, Space, Kern …). It fills the window except the bars, which are the
same everywhere. The code is in `crates/ui/src/places/`. Start it with `glyphcraft --new-window`, the setting
`appearance.newWindow`, or the shell command `window.newWindow {on}`; the window with panels is the default.

The first cut has Start, Glyphs, Draw, Space, Kern, Weights, Features, Proof and Release. Everything else of the window
with panels stays reachable through the font menu and Search (Ctrl K).

## Build a place

1. Work in `places/<id>/`. Every place of the first cut has that folder with a quiet page: replace what is in it.
2. `pub const DEF: PlaceDef` says its id, title, plain key, group in the bar, and which fonts show it.
3. Implement `Place` (`places/mod.rs` documents each method). Only `middle` is required:

| Method | Gives |
|---|---|
| `options`, `left`, `middle`, `right` | what stands in the options row, the panes and the middle; `parts` turns them off |
| `weight_note` | the words beside each weight in the row |
| `keys`, `key` | the line at the bottom, and what a plain key does here |
| `open` | going to a thing of this place, from `cx.go("space", json!({"glyph": "n", "side": "left"}))` |
| `settle` | committing the drag you have open |
| `save`, `restore` | what is kept of this place between runs |

`space/` is the worked example of a new place, `draw/` and `glyphs/` of today's canvas and panels in the frame.

## Rules

- **State lives in your struct**, one value per slot of the window. No globals, no fixed egui ids: start ids from
  `cx.slot`. Letter and weight are `cx.focus`; change the letter with `cx.hold(name)`.
- **Read through `cx.view`**: `get(name)` is the letter at the held weight, `at(i)` the font at another weight, `doc`
  the font with its weights, order and facts. A letter between two drawings arrives one pass later, so ask
  `doc.font.glyph(name)` whether it exists.
- **Change through commands**: `cx.run(id, params)` or `cx.edit(command)` is one undo step. A drag is `cx.begin`,
  `cx.preview` (each states the whole change from the start), then `cx.commit` or `cx.cancel`. The engine allows one
  open drag at a time, so implement `settle`: the window calls it before an undo, a save, a menu or a control request.
- **Moving a side** goes through `space::links::shift`, which also updates the letters that follow it.
- **Compute nothing over all letters in a pass.** Keep it by `Arc::ptr_eq` on the font, and draw only what is visible.
  Cap every count and text from outside with a named limit.
- **Reuse today's panels and dialogs** where they do the job: `cx.old_window()` lends the app, and
  `uses_old_models` returns `true` so that its view models follow the font. A dialog opens with `cx.fire(command)`.
- **If the engine lacks something, leave the control out** and note it.

## Shared pieces

Ask their owner for changes; don't make a second one.

| Piece | Use |
|---|---|
| `tokens.rs` | `Look::of(ui)` for colours (light and dark), `gap`, `size`, `font`, `bold`. No literal colour elsewhere |
| `kit/` | buttons, segments, lists, slider, fields, chips, words. The name you give a control is how tests and agents find it |
| `shared/line.rs` | a line of letters with kerning: draw it, and ask which letter or side a point is on. It does not shape |
| `shared/letters.rs` | the list of letters on the left |
| `cx.ink.letter(…)` | fills a letter at any size and keeps the fill |
| `cx.section(…)` | a section of the right pane that folds |

You own your folder and nothing else. `spec/inventory`, `cmd/mod.rs` and `shell/commands.rs` take added lines from
everybody. `places/mod.rs`, `tokens.rs`, `theme.rs`, `kit/`, `shared/` and `frame/` have one owner.

## Test it and look at it

- `places/tests.rs` shows behaviour tests: `TestApp`, `places.go`, `ui.key`, `ui.click`, then look at the font.
- While you work: `cargo check -p glyphcraft-ui` and one named test.
- Pictures: run with `--new-window --control 7985` and send `places.go`, then `ui.resize` and `ui.screenshot {path}`
  ([`control-protocol.md`](control-protocol.md)). Look at 1440 × 900, 1180 × 760 and dark.

## Known limits

- **Only one Draw can be live.** Canvas, tools and text line read one `ViewState`. A second one needs camera, edited
  glyph, selection, tool and gesture in one value per slot.
- **A second place beside the first** and arrangements kept under a name exist as data (`frame/arrange.rs`,
  `places.go {second}`, `places.arrange`), without controls in the window.
