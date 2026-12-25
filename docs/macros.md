# Macros

A macro is a JSON file that lists command steps. Running it runs the steps in order, as one
undo step. Macros are GlyphCraft's scripts: they appear in the Script menu, run from the command
line, MCP and the control channel, and can be recorded from what you do in the app.

A macro has no conditions, loops or variables beyond its arguments. Work that needs logic runs
as a program outside the app that sends commands over the control channel or MCP
([`control-protocol.md`](control-protocol.md), [`mcp.md`](mcp.md)); work on one layer's outline
can be a filter module ([`plugins.md`](plugins.md)).

## A first macro

Save this as `Clean Up Outlines.fcmacro` in the Macros folder:

```json
{
  "format": "glyphcraft.macro",
  "version": 1,
  "title": "Clean Up Outlines",
  "description": "Removes overlaps, corrects path directions, adds nodes at extremes\nand rounds coordinates, on the selected glyphs.",
  "steps": [
    { "command": "path.removeOverlap", "params": { "glyphs": { "$arg": "glyphs" } } },
    { "command": "path.correctPathDirection", "params": { "glyphs": { "$arg": "glyphs" } } },
    { "command": "path.addExtremes", "params": { "glyphs": { "$arg": "glyphs" } } },
    { "command": "path.roundCoordinates", "params": { "glyphs": { "$arg": "glyphs" } } }
  ]
}
```

It appears in the Script menu as "Clean Up Outlines", with the description as its tooltip.
Choosing it runs the four commands on the glyphs selected in Font View, or on the glyph being
edited. The same file runs from the command line, named by its path:

```sh
glyphcraft-cli run --in MyFont.glyphs \
  --cmd script.run --params '{"macro": "Clean Up Outlines.fcmacro", "glyphs": ["a", "b", "c"]}' \
  --save MyFont.glyphs
```

## The file format

A macro file is UTF-8 JSON of at most 4 MiB, with the extension `.fcmacro`.

| Key | Required | What it holds |
|---|---|---|
| `format` | yes | `"glyphcraft.macro"` |
| `version` | yes | `1`; `2` for a macro that uses [step results](#step-results); `3` for one that names [what is chosen](#what-is-chosen). A newer version is refused with a message, so an older GlyphCraft never runs a macro it might misread |
| `title` | no | the Script menu label; the file name when empty |
| `description` | no | the menu tooltip and the text agents read; may hold line breaks |
| `args` | no | the arguments the macro takes (below) |
| `requires` | no | ids of the modules the steps use. Running without one of them installed fails before any step runs, with a message naming it |
| `scope` | no | the letters and drawings an [action set](#action-sets) runs on |
| `steps` | yes | `[{"command": id, "params": object}]`, run in order. `params` may be left out |

Each step is a command with the parameters it takes anywhere else. `commands.list` (or
`glyphcraft-cli commands`) lists every command with its parameters.

These commands cannot be steps: `edit.undo`, `edit.redo`, `edit.clearHistory`, `script.recordMacro`,
`script.rerunLast`, `script.repeatLastAction` and `script.allowCommands`. The first three act on
history outside the macro's own undo step, only the user allows a script module its commands, and
the others would make a macro depend on what ran before it.

In the app a step cannot be a command that the window runs itself: a tab, the master or layer it shows, a preview, the
zoom, a panel or dialog, or the tab that shows (`editView.setText` and the like without a `tab`, `preview.render` without a
text or a master, `view.getDisplayOptions`). A run with such a step, also in a macro or batch that it runs, is refused
before anything changes, and the error names the step. When the step only shows during the run (an earlier step's result
names it, an earlier step writes the macro, or a script module inside the run gives it), the run stops there and is
undone. The command-line tools run the engine's own of these.

## Arguments

`args` declares the values a run can pass in. A value `{"$arg": "name"}` anywhere in a step's
parameters is replaced by that argument before the step runs.

```json
{
  "format": "glyphcraft.macro",
  "version": 1,
  "title": "Mark for Review",
  "description": "Gives the selected glyphs a colour label and a tag.",
  "args": {
    "color": { "type": "choice", "options": ["red", "orange", "yellow"], "default": "orange" },
    "tag": { "type": "string", "default": "review" }
  },
  "steps": [
    { "command": "glyph.setColorLabel", "params": { "glyphs": { "$arg": "glyphs" }, "color": { "$arg": "color" } } },
    { "command": "glyph.addTag", "params": { "glyphs": { "$arg": "glyphs" }, "tag": { "$arg": "tag" } } }
  ]
}
```

| `type` | Keys | Accepts |
|---|---|---|
| `number` | `min`, `max`, `default` (all optional) | a finite number in range |
| `int` | `min`, `max`, `default` | a whole number in range |
| `bool` | `default` | `true` or `false` |
| `choice` | `options`, `default` | one of the options |
| `string` | `default` | text of at most 4,096 bytes |

A declaration without `type` accepts any JSON value. An argument that a step uses must be given
or have a default; otherwise the run stops before any step, naming the argument and the step.
At most 64 arguments are declared.

Two arguments are built in and need no declaration:

| Argument | Filled with |
|---|---|
| `glyphs` | the chosen glyphs (selected in Font View or in the text, else the glyph being edited) when the macro runs from the menu; the `glyphs` parameter of `script.run` otherwise |
| `layers` | the layers those glyphs are chosen in when the macro runs from the menu; the `layers` parameter of `script.run` otherwise: layer ids, or `"active"`, `"visible"` or `"masters"` |

## What is chosen

In format version 3 a parameter `{"$chosen": word}` is what is chosen as the macro runs. It stands for a whole
parameter of a step, or of a step of its `command.batch`:

```json
{
  "format": "glyphcraft.macro",
  "version": 3,
  "title": "Mirror",
  "steps": [
    { "command": "transform.mirrorHorizontal", "params": { "glyph": { "$chosen": "glyph" }, "layer": { "$chosen": "layer" } } }
  ]
}
```

| Word | Stands for |
|---|---|
| `glyph` | a chosen glyph; the step runs once for each |
| `glyphs` | the chosen glyphs; the step runs once for each layer they are chosen in |
| `layer`, `layers` | the layer they are chosen in |
| `master` | its master |
| `points`, `segments`, `shapes`, `anchors`, `guides`, `annotations`, `hints`, `corners`, `caps`, `segmentComponents`, `brushes`, `extraNodes`, `image`, `side` | what is chosen in the glyph being edited, as the command takes it from the menu |
| `chosen` | all of it, for the `chosen` parameter of a step that runs another macro |

- With no glyph chosen the run stops before any step and says so. The same goes for a step on points or other parts
  when none are chosen.
- `script.run` takes what is chosen as `chosen`, in the keys of `commands.resolveTargets`. Without it `glyphs` and
  `layers` stand for the chosen glyphs and their layers: `{"macro": "Mirror", "glyphs": ["L", "H"]}`.

## Step results

In format version 2 a value `{"$step": n, "pointer": "/json/pointer"}` in a step's parameters
takes what step `n` returned. Steps are counted from 1, and `n` is an earlier step. `pointer` is a
[JSON pointer](https://www.rfc-editor.org/rfc/rfc6901) into the result; without it the value is the
whole result. Each command's result is listed by `commands.list`.

```json
{
  "format": "glyphcraft.macro",
  "version": 2,
  "title": "Add a Narrow Glyph",
  "steps": [
    { "command": "glyph.newGlyph" },
    { "command": "spacing.setWidth", "params": { "glyphs": [{ "$step": 1, "pointer": "/name" }], "value": 320 } }
  ]
}
```

- Every reference is checked before any step runs, and filled in just before its own step.
- A result with nothing at the pointer fails that step, so the macro changes nothing.
- `dryRun` shows the references as written.
- References inside a macro given to a step belong to that macro and count its steps.
- An argument's value is never read as a reference.
- One run copies at most 64 MiB of results into later steps.
- The results a run keeps hold at most 10,000,000 JSON values, a text counting once more for every
  32 bytes; a run that goes past that fails as a whole.
- In a version 1 file `{"$step": …}` is an ordinary object.

A macro given as an object to `script.run` without a `version`, and lines of macro text, may use
references. In macro text `n` counts the steps of the lines run.

## Running a macro

`script.run` takes the macro in one of three forms:

| `macro` | Example |
|---|---|
| a macro of the Macros folder: its path there, with or without `.fcmacro`, or its title | `{"macro": "Cleanup/Clean Up Outlines"}` |
| the path of a `.fcmacro` file | `{"macro": "/work/macros/mark.fcmacro"}` |
| the macro itself, where `format` and `version` may be left out | `{"macro": {"steps": [{"command": "glyph.setTags", "params": {"glyphs": ["a"], "tags": ["done"]}}]}}` |

Its other parameters are `args` (an object of argument values), `glyphs`, `layers`, `chosen`
([what is chosen](#what-is-chosen)) and `dryRun`. With `dryRun: true` it returns the steps with every argument filled in and runs
nothing.

What a run does:

1. It checks every step first: each command id exists and may be a step, and each placeholder
   names a declared or built-in argument with a value. An unknown command or argument changes
   nothing.
2. It runs the steps in order as one transaction. If a step fails, none of the steps takes
   effect, and the error names the failing step, counted from 1.
3. The changes are one undo step, labelled with the macro's title.

The reply holds `changed` (whether the font did). For a macro whose steps name glyphs themselves it also holds `named`,
the ones of them it changed; the app shows them, since they may be others than the chosen ones.

A macro may run another macro with a `script.run` step, up to 8 levels deep. A macro that would
run itself, directly or through others, is refused.

`script.rerunLast` runs the last macro (or script module) again with the same arguments; `chosen`, or `glyphs` and
`layers`, given to it replace the ones of the last run. From the menu it runs on what is chosen now. `script.repeatLastAction` does the same.

## Action sets

Action sets are macros: `script.runActionSet` runs one as `script.run` does, and
`script.saveActionSet` writes a list of steps as a macro file.

A set saved from the Actions window keeps the glyphs and layers chosen there as its `scope`:

```json
"scope": { "glyphs": "category", "category": "Letter", "layers": "masters" }
```

| Key | Values |
|---|---|
| `glyphs` | `shown` (the glyph being edited, else the first chosen one), `selection` (the chosen glyphs; the default), `category`, `font` |
| `category` | the category of `glyphs: "category"` |
| `layers` | `active` (the layer in hand; the default), `visible` (that and every visible layer of those glyphs), `masters` |

A run takes its `glyphs` and `layers` parameters first, then the scope, then what is chosen.

## Recording

`script.recordMacro {"action": "start"}` records every command that changes a font and succeeds,
from any surface: the menus, the Command Console, MCP, the control channel. Queries, interface
and view commands, undo and redo are left out.

`script.recordMacro {"action": "stop", "name": "My Steps"}` ends the recording and writes it as
`My Steps.fcmacro` in the Macros folder; without `name` it returns the macro without writing it.
`{"action": "cancel"}` drops the recording.

A target that was the current choice as its command ran (the chosen glyphs, the layer and weight in hand, the chosen
points and other parts) is recorded as [what is chosen](#what-is-chosen), so the macro works on what is chosen as it
runs. These stay names:

- a target that was not the choice, such as a glyph typed in a dialog;
- one of several chosen glyphs, when the command changed that one alone;
- a glyph the recorded steps make;
- the targets of commands from MCP, the control channel and the command line, which know no choice.

In the app, typing into the text of a tab and moving the cursor there are not recorded. `stop` counts them in `leftOut`.

The number this session gave an open document or project means nothing in another session. A step whose command named the
document or project that was active as it ran is recorded without the number, and works on the active one. A command for
any other document or project is not recorded, also when it is one step of a batch or macro: the app says so as it
runs, and `stop` counts it in `leftOut` with a message. The numbers are left out of the command log as well. Positions,
titles and paths of documents stay in both.

A recording holds at most 100,000 steps and 64 MiB of step parameters. Past either limit it
stops taking steps, and `stop` reports `full: true` with a message; the steps it has are kept.

## The Macros folder

The Macros folder is beside the Modules folder in the settings folder:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/GlyphCraft/Macros` |
| Windows | `%APPDATA%\GlyphCraft\Macros` |
| Linux and others | `$XDG_CONFIG_HOME/glyphcraft/Macros` (`~/.config/glyphcraft/Macros`) |

`GLYPHCRAFT_SETTINGS_DIR` replaces the settings folder. `script.openScriptsFolder` creates the
folder when it is missing and shows it.

- The Script menu lists the folder: subfolders first, as submenus (up to 8 levels), then the
  macros by title, in natural order (`Step 2` before `Step 10`), ignoring case.
- A file that cannot be read appears greyed out; `script.reloadScripts` returns its error.
- The app checks the folder when it gains focus and every 5 seconds while it has focus.
  `script.reloadScripts` reads it again at once. No relaunch is needed.
- `plugin.installFromFile` with a `.fcmacro` file copies it into the folder. A request that is limited to automation
  roots cannot install a macro ([control protocol](control-protocol.md)).

## Modules in macros

A macro runs a filter module with a `plugin.runFilter` step, and names the module in `requires`:

```json
{
  "format": "glyphcraft.macro",
  "version": 1,
  "title": "Shift Right",
  "description": "Moves the selected glyphs' outlines 20 units to the right.",
  "requires": ["org.example.shift"],
  "steps": [
    { "command": "plugin.runFilter", "params": { "id": "org.example.shift", "glyphs": { "$arg": "glyphs" }, "params": { "dx": 20, "dy": 0 } } }
  ]
}
```

A `script.run {"module": id}` step runs a script module. The user has to have allowed the module
its commands before the macro runs; a macro cannot allow them.

## Renamed commands

When a command id or parameter name changes, the old name keeps working in macros: the run
resolves it to the new one. For example, a macro that names `collab.showServerInfo` runs
`app.info`.

## Limits

| What | Limit |
|---|---|
| Macro file | 4 MiB |
| Steps in one macro | 100,000 |
| Steps in one run, nested macros included | 1,000,000 |
| Macro files read in one run | 256 MiB |
| Nesting | 8 levels |
| Declared arguments | 64 |
| Placeholder depth in a step's parameters | 32 |
| Required modules | 256 |
| Text arguments, names and paths | 4,096 bytes |
| Recording | 100,000 steps; 64 MiB of parameters |

While the control channel or MCP confines file access to a root folder, macros are refused:
their steps cannot be checked against the root before they run.
