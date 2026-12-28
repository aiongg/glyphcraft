# spec/: the feature list

Everything GlyphCraft is meant to do, for a person who designs fonts, and every part of its window.

| Path | Holds |
|---|---|
| `features/*.toml` | The list, one file per area. Areas 1 to 17 are features, 18 to 24 the parts of the window |
| `status.toml` | What is built, one line per number |
| `help.toml` | The help text of each command, compiled into the app |
| `panels.toml` | The queries and commands behind each panel (`cargo xtask panels`) |

`cargo features` checks the list and the status file. How a feature behaves in detail, with sources, is in
`docs/spec/*.md`.

## Change a status

Edit the line of the number in `status.toml` in the change that builds the feature, then run `cargo features`:

```toml
"5.1.1" = { engine = "mostly", window = "none", missing = "A missing accent is not added" }
```

- `engine`: the app can do it through commands. `window`: a person can do it in the window with mouse and keys. A part of
  the window has only `window`.
- Grades: `complete` (all details), `mostly` (small details missing), `partial` (only a part works), `none`, `n/a` (nothing
  to do there). When unsure, take the lower one.
- `missing`: a few words, left out when nothing is missing.
- `old_window`: the grade of the window that is being replaced.
- A number marked `no` has no line.

## Numbers

Area, sub-group, feature, as in a book: `5.1.3`. An area without sub-groups has two levels: `8.2`. A number never changes and
is never given again, also when a feature is dropped (`when = "no"` with a `why`). A new entry takes the next free number of
its sub-group and gets a line in `status.toml`. Write number and name together: "5.1.3 Position accents".

## An entry

A feature is something a font designer gets done. Fields, keys and rules are its details.

| Field | Meaning |
|---|---|
| `id`, `name` | The number, and a name: what the user does ("Position accents") or a plain noun |
| `what` | One sentence |
| `how` | The way there: a text, or a list of steps. Required for a v1 feature |
| `when` | `v1`, `later` or `no` |
| `ref` | Where to look up the behaviour: the reference app, another app of the suite, or `ours` |
| `fix` | What is wrong in the reference and better here; only then |
| `why` | Why not, for `no` |
| `details` | One line each, the most important first. *(ours)* marks what differs from the reference |
| `open` | Pairs of a question and a suggestion: what nobody has confirmed or decided |

A part of the window (areas 18 to 24) has the same fields and:

| Field | Meaning |
|---|---|
| `serves` | The features that need the part. It stands only here, never at the feature |
| `key` | The key that opens it |
| `buttons` | The buttons of a dialog; the **bold** one is on Return |
| `kind` | `question` for a dialog that asks one thing: no title bar, it hangs in its window. Only then |
| `loses` | The button of a question that loses something: red, at the left |
| `rows` | What stands in the part, in the order on the screen |

A row is one of three: `{ label, level, key, at, serves, note, when, system }`, a section `{ heading, serves, note, when }`, or a
separator `{ line = true, level }`. `level = 1` is inside the row above. `at` is where the key works: `letter`, `line`,
`glyphs`, `code`, `select`, `pen`, `page`, `box`, `field`. `when` can only be `later`. `system = true`: macOS or Windows
expects the row, and it serves no feature.

All text is our own wording (`docs/clean-room.md`). Use the words of the app (Anchor, Component, Glyph, Node, Handle, Master).
Names of features are unique; names of parts are unique within their sub-group.
