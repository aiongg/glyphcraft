# Writing modules

A module is a WebAssembly file that adds a filter, a reporter, a check, a script or a file format to
GlyphCraft. It gets JSON and returns JSON (a file format also reads and writes its own bytes). It runs in a sandbox: it cannot read files, use the network,
read the clock or draw interface, and every run has an instruction, memory and time budget.

Modules are one of two ways to extend GlyphCraft. The other is macros: JSON files of command
steps, described in [`macros.md`](macros.md). Anything that needs files, the network or a
language runtime runs outside the app and drives it over the control channel, MCP or the
command line ([`control-protocol.md`](control-protocol.md), [`mcp.md`](mcp.md)). Authors coming
from the reference app's Python API will find their usual tasks in [`porting.md`](porting.md).

[Decision 0005](decisions/0005-extensions.md) explains why extensions take this form.

## Quick start

1. Copy a template from [`examples/module-template/`](../examples/module-template/): `filter/`,
   `reporter/`, `check/` or `script/`.
2. Edit `manifest.json` (your id, name and parameters) and the logic in `src/lib.rs`.
3. Build it:

   ```sh
   rustup target add wasm32-unknown-unknown
   cargo build --release --target wasm32-unknown-unknown
   ```

4. Install the `.wasm` file: drop it on the app window, open it with File › Open, or run
   `plugin.installFromFile {"path": "…/my_module.wasm"}`. No relaunch is needed.
5. Run it: a filter from the Filter menu or `plugin.runFilter`, a reporter from the View menu or
   `view.showReporter`, a check with `audit.run`, a script with `script.run {"module": id}`.

## Kinds of module

| Kind | Input | Output | Where it appears | Command |
|---|---|---|---|---|
| `filter` | one layer, the parameters, the Edit View selection | the layer's new shapes, anchors and width, log lines | Filter menu (below a separator), a Palette section when it has parameters, the `Filter` and `PreFilter` export parameters, macros | `plugin.runFilter` |
| `reporter` | one layer, the parameters, the view scale, whether the glyph is being edited | drawing primitives behind and in front of the outline | a Show entry in the View menu, drawn on the canvas | `view.showReporter` |
| `check` | one layer, the parameters | findings with a name, severity, message and position | the audit's results and the canvas markers | `audit.run` |
| `script` (ABI version 2) | a summary of the font and the layers it asks for, the parameters | command steps, log lines | the Script menu (`menus.dynamicRows`), keyboard shortcuts, macros | `script.run` |
| `format` (ABI version 2) | a file's bytes, or a native font file's JSON | the reverse | File › Open and File › Export | `file.open`, `file.exportWithModule` |

A module never adds a command id. The menus list the installed modules as items that call these
commands with the module's id, so the list of commands stays the same whatever is installed.

## The ABI

A module exports a memory and four functions. It must import nothing: a module with any import
is refused when it loads.

| Export | Signature | What it does |
|---|---|---|
| `memory` | linear memory | where the host writes the input and reads the output |
| `fc_abi_version` | `() -> i32` | returns the ABI version: `2` for a script or a format, `1` or `2` for the other kinds |
| `fc_manifest` | `() -> i64` | returns the manifest JSON, packed (below) |
| `fc_alloc` | `(size: i32) -> i32` | returns the address of a free block of `size` bytes, or `0` when there is no memory |
| `fc_run` | `(input: i32, input_len: i32, params: i32, params_len: i32) -> i64` | runs once and returns the output JSON, packed; a negative value is an error code |

**Packed results.** An `i64` result holds the byte length of the output (UTF-8 JSON, except for a
format's [export](#formats)) in its high 32 bits and
its address in the module's memory in its low 32 bits: `(len << 32) | address`.

**What happens when.**

1. Loading: the host checks the size and the binary, refuses imports, calls `fc_abi_version`
   and `fc_manifest` once, and checks the manifest.
2. Each run: the host makes a fresh instance, calls `fc_alloc` twice and copies the input and
   the parameters into the two blocks, calls `fc_run` with their addresses and lengths, and
   reads the output it returns.
3. The instance is then thrown away. Nothing survives between runs, so a module need not free
   memory, and it cannot keep state from one run to the next.

**Errors.** A module that cannot do its work returns `{"error": "message"}` as its output; the
message reaches the user. A negative `fc_run` result, a trap (a Rust panic is one) or a broken
output also fails the run. In every case nothing changes in the font.

The Rust templates implement the ABI in `src/abi.rs`; copy that file unchanged.

## The manifest

`fc_manifest` returns a JSON object of at most 64 KiB:

```json
{
  "id": "org.example.shift",
  "name": "Shift Outline",
  "version": "0.1.0",
  "kind": "filter",
  "author": "Your Name",
  "description": "Moves the outline by a distance.",
  "params": {
    "dx": { "type": "number", "min": -1000, "max": 1000, "default": 10 },
    "mode": { "type": "choice", "options": ["all", "outline only"], "default": "all" }
  },
  "capabilities": []
}
```

| Key | Required | Rule |
|---|---|---|
| `id` | yes | 1 to 64 characters from `A-Z a-z 0-9 . _ -`; a reverse domain name is recommended. It names the module in commands, export parameters, macros and check ids, so keep it stable across versions |
| `name` | yes | 1 to 64 printable characters; the menu label |
| `kind` | yes | `filter`, `reporter`, `check`, `script` or `format` |
| `version` | no | at most 32 bytes; shown in the module list and compared by extension indexes |
| `author` | no | at most 128 bytes |
| `description` | no | at most 1,024 bytes; shown as the menu tooltip and in the module list |
| `params` | no | the parameters, in the order the form shows them (below) |
| `capabilities` | no | must be empty: no ABI version grants any |
| `commands` | no | scripts only: the ids of the commands the steps may run, at most 256 (see [Scripts](#scripts)) |
| `extensions` | for `format` | formats only: the extensions of its files (see [Formats](#formats)) |
| `modes` | no | formats only: `open`, `export` or both, the default |
| `scope` | no | check modules only: `layer` (default), `source`, `binary` or `family` ([Checks](#checks)) |
| `checks` | for `source`, `binary` and `family` | check modules only: `[{"name", "description"?}]`, at most 256. A finding with another name fails the module. A layer module may leave it out and report any name |
| `tables` | no | `binary` and `family` only: up to 64 table tags whose bytes the module receives |

### Parameters

`params` maps each parameter's name to its type. Names are 1 to 64 characters of letters, digits
and `_`, do not start with `_`, and are not `id`, `ids`, `params`, `preview`, `glyphs` or
`layers`. A manifest holds at most 64 parameters.

| `type` | Keys | The form shows | Example |
|---|---|---|---|
| `number` | `min`, `max`, `default` (all required, finite, `min ≤ default ≤ max`) | a number field | `{"type": "number", "min": 0, "max": 100, "default": 50}` |
| `int` | `min`, `max`, `default` (defaults `-1000000`, `1000000`, `0`; within ±2⁵³) | a whole-number field | `{"type": "int", "min": 1, "max": 10, "default": 2}` |
| `bool` | `default` (default `false`) | a checkbox | `{"type": "bool", "default": true}` |
| `choice` | `options` (1 to 64 strings of at most 64 bytes), `default` (one of them; the first when left out) | a pop-up menu | `{"type": "choice", "options": ["soft", "hard"]}` |

The module always receives a complete parameter object. The host fills in defaults for missing
parameters, clamps numbers into their range, rounds whole numbers and drops unknown keys. A value
of the wrong type (text for a number, a choice that is not an option) is refused before the
module runs. The Command Console, MCP and `plugin.info` show the parameters in the same short
form as command parameters: `{dx: -1000..1000 (10), mode: "all"|"outline only" (all)}`.

## The input

Every kind receives one JSON object per run:

| Key | Type | What it holds |
|---|---|---|
| `glyph` | string | the glyph's name |
| `unicodes` | [number] | the glyph's code points |
| `layer` | object | the layer in GlyphCraft's native layer form (below) |
| `metrics` | {kind: number} | the positions of the layer's master's metrics: `ascender`, `cap height`, `x-height`, `baseline`, `descender`, `italic angle`, and any other metric kind the font defines |
| `selection` | [{shape, node}] | filters run from Edit View: the selected nodes, as indexes into `layer.shapes` and that path's `nodes`. Left out when nothing is selected |
| `scale` | number | reporters: the view scale in screen pixels per font unit |
| `active` | bool | reporters: whether this glyph is the one being edited |

### The layer form

The layer is the same JSON the native `.glyphcraft` format stores. Empty lists, `false` flags and
default values are left out, so read every key as optional.

```json
{
  "id": "m01",
  "master": "m01",
  "width": 600,
  "shapes": [
    { "path": { "nodes": [
        { "x": 100, "y": 0, "type": "line" },
        { "x": 100, "y": 300, "type": "offcurve" },
        { "x": 200, "y": 400, "type": "offcurve" },
        { "x": 300, "y": 400, "type": "curve", "smooth": true }
    ] } },
    { "component": { "glyph": "acutecomb", "transform": { "decomposed": {
        "pos": [150, 0], "scale": [1, 1], "angle": 0, "slant": [0, 0] } } } }
  ],
  "anchors": [ { "name": "top", "x": 300, "y": 700 } ]
}
```

| Item | Keys |
|---|---|
| shape | one of `{"path": …}`, `{"component": …}`, `{"image": …}`, `{"raw": …}`. Images and raw shapes (data GlyphCraft keeps as it was read) are best returned unchanged |
| path | `nodes`; `closed` (left out when `true`); `info` (lock, attributes, identifier) |
| node | `x`, `y`, `type` (`line`, `curve`, `qcurve`, `offcurve`); `smooth`, `super_smooth`, `locked`, `name` and others when set. Off-curve nodes come before the on-curve node that ends their segment; in a closed path the first segment wraps around from the last nodes |
| component | `glyph`; `transform`, either `{"decomposed": {"pos", "scale", "angle", "slant"}}` (angle and slant in degrees) or `{"matrix": [xx, yx, xy, yy, dx, dy]}`, and left out when it is the identity; `info` |
| anchor | `name`, `x`, `y`; `info` |
| layer | `id`, `master`, `width`, `shapes`, `anchors`; `info` holds the layer's name, guides, hints, background and other data. The place of an intermediate layer (`info.attrs.coordinates`) and the ranges of an alternate one (`info.attrs.axis_rules`) are lists in the order of the font's axes |

A node with `super_smooth` stands where it was drawn, and the outline passes it elsewhere: on the line between its two
handles, where the curvature of both curves is equal. Reporters, checks and filters at export get such nodes as ordinary
ones, where the outline passes them; filters run in the editor get them as they are drawn.

Locked and hidden paths are passed to filters like the others, and a filter may change them. A
locked glyph is never passed to a module: given as `glyph` it is refused before any module runs,
and among `glyphs` it is skipped and listed in `skipped`.

## The output

Every kind may return `{"error": "message"}` instead of its output. The message is shown to the
user and nothing changes.

### Filters

```json
{ "shapes": [ … ], "anchors": [ … ], "width": 620, "log": ["moved 12 nodes"] }
```

| Key | Required | Meaning |
|---|---|---|
| `shapes` | yes | the layer's new shapes, in the layer form. They replace every shape of the layer, so return the shapes you do not change as you received them |
| `anchors` | no | the layer's new anchors; left out, the layer keeps its own |
| `width` | no | the new advance width; left out, the layer keeps its own |
| `log` | no | lines for the Command Console: at most 1,000 lines, each cut at 1,000 characters |

Other keys are ignored, so a filter may return the `layer` object it was given, changed. Every
value is checked against the model's limits (node and element counts, coordinates within
±1,000,000, finite numbers, name lengths) before anything changes. `plugin.runFilter` runs the
module on every target layer first and then applies all the results as one undo step; if one
layer fails, no layer changes.

`plugin.runFilter` with `selectionOnly: true` keeps the result only for the paths that hold a
selected node. The module must then return the layer's shapes in their order.

### Reporters

```json
{
  "background": [ { "type": "line", "from": [0, 500], "to": [600, 500], "stroke": { "color": [0, 0, 255, 90], "width": 1 } } ],
  "foreground": [ { "type": "circle", "center": [100, 0], "radius": 4, "fill": [0, 0, 255, 255] } ]
}
```

`background` is drawn behind the outline, `foreground` in front of it. Coordinates and radii
are font units in the layer's space. Stroke widths and text sizes are screen pixels from 0 to
1,000; a size that should look the same at every zoom is divided by `scale` when it becomes font
units. Colours are `[red, green, blue, alpha]`, each 0 to 255.

| `type` | Keys |
|---|---|
| `path` | `commands`: a list of `{"op": "moveTo", "to": [x, y]}`, `{"op": "lineTo", "to"}`, `{"op": "quadTo", "c", "to"}`, `{"op": "curveTo", "c1", "c2", "to"}`, `{"op": "close"}`; `fill` and/or `stroke` |
| `line` | `from`, `to`, `stroke` |
| `circle` | `center`, `radius`; `fill` and/or `stroke` |
| `text` | `at`, `text` (at most 1,000 characters), `color`, `size` |

A stroke is `{"color": [r, g, b, a], "width": pixels}`. A drawing holds at most 100,000 items,
where each primitive and each step of a path counts as one.

The app runs a reporter again only when the layer, the module, its parameters or the zoom
changes; between those it draws the stored result. A reporter's time budget is 5 seconds.

### Checks

The manifest's `scope` says what a check module reads:

| `scope` | Runs | Input |
|---|---|---|
| `layer` | once per examined layer | the layer input filters get |
| `source` | once per source | `{"familyName", "unitsPerEm", "versionMajor", "versionMinor", "info", "masters": [{"id", "name"}], "glyphs": [{"name", "unicodes", "export"}]}` |
| `binary` | once per compiled font (a source is compiled in memory) | `{"font", "tables": {tag: length}, "data": {tag: base64}, "names": [{"nameId", "platformId", "encodingId", "languageId", "value"}], "os2": {…} or null, "cmap": [[codePoint, glyphId]]}` |
| `family` | once, with two or more compiled fonts | `{"fonts": [binary input, …]}` |

`data` holds the tables named in the manifest's `tables` that the font has; a module cannot ask
for more while it runs. `names` holds the Unicode, Windows Unicode and Macintosh Roman records.
`os2` has `version`, `xAvgCharWidth`, `weightClass`, `widthClass`, `fsType`, `fsSelection`,
`vendorId`, `typoAscender`, `typoDescender`, `typoLineGap`, `winAscent`, `winDescent`, `xHeight`,
`capHeight`, `unicodeRanges` and `codePageRanges`. One call takes at most 32 MiB of table data,
16,384 name records with 4 MiB of name text, and 1,114,112 `cmap` entries, and the whole input
must fit in half of the module's memory; past a limit the module fails.

```json
{ "findings": [ { "name": "openPath", "severity": "warning", "message": "path 0 is open", "position": [100, 0] } ] }
```

| Key | Rule |
|---|---|
| `name` | the problem's name, 1 to 64 characters from `A-Z a-z 0-9 . _ -`. The audit shows the finding under the check id `check.plugin.<module id>.<name>` |
| `severity` | `info`, `warning` or `error` |
| `message` | 1 to 1,000 characters |
| `position` | optional `[x, y]` in font units; the canvas marks it |
| `table`, `nameId` | optional: the table, and the name ID, a `binary` or `family` finding is about |
| `font` | optional, `family` only: the index in `fonts` of the font at fault |
| `glyph` | optional, `source` only: the glyph at fault |

A check returns at most 10,000 findings per call. Turned-on check modules run in `audit.run`
next to the built-in checks of their scope, under any profile that has checks of that scope
(a `layer` or `source` module: any check of the source; `binary` and `family`: the same). An audit profile can leave a module check out (`exclude`), run it
whatever its other checks are (`checks`) and change its severity (`overrides`), by its id or a
`check.plugin.…*` pattern (`overrides` takes ids only). Their results are in the group `plugin`
and have no automatic fix. A check module that fails is listed
once among the checks with status `error` and its message.

### Scripts

A script changes the font only by returning commands. It returns `2` from `fc_abi_version`, and its
manifest lists the ids of the commands its steps may run:

```json
{"id": "org.example.smallcaps", "name": "Add Small Caps", "kind": "script",
 "commands": ["glyph.newGlyph"]}
```

**Permission.** The user allows the listed commands once, with
`script.allowCommands {"module": "org.example.smallcaps"}`; until then `script.run` refuses and
names what is missing. The permission is for the installed file: every new version has to be allowed
again. Some commands can never be allowed: those that only read, that read or write files, that
change settings, extensions, other documents or only what the app shows, and that run other commands.

**Input.** Each call gets:

```json
{"round": 1,
 "font": {"familyName": "…", "unitsPerEm": 1000,
          "axes": [{"tag": "wght", "name": "Weight"}],
          "masters": [{"id": "m01", "name": "Regular", "location": [400.0], "metrics": {"x-height": 500.0}}],
          "glyphs": [{"name": "a", "unicodes": [97], "export": true, "locked": false,
                      "category": "Letter", "case": "lower", "script": "latin"}],
          "selection": {"glyphs": ["a"], "layers": null}},
 "layers": []}
```

`category`, `subCategory`, `case` and `script` are left out when a glyph has none. `selection` holds
the `glyphs` and `layers` given to `script.run`.

**Output.** One of:

- `{"layers": [{"glyph": "a"}, {"glyph": "b", "layer": "…id…"}]}` asks for layers; without `layer`,
  every master layer of the glyph. The script is called again with `round` one higher and `layers`
  holding everything asked for so far, each in the form of [The input](#the-input). A round that
  asks for nothing new fails the run.
- `{"steps": [{"command": "glyph.newGlyph", "params": {"name": "a.sc"}}]}` ends the run.
- `{"error": "message"}` fails it.

Each may add `log`, a list of lines. Every call is a fresh instance, so decide what to do from
`round` and `layers`. The steps run in order as one undo step; if one fails, none takes effect. The
script does not see their results. `script.run` with `dryRun: true` returns the steps without
running them.

**Where it appears.** `menus.dynamicRows` lists each script in the Script menu after the macros,
greyed out with the reason while it cannot run. A script can have a keyboard shortcut
(`settings.setShortcut` with `params: {"module": id}`), `script.rerunLast` runs the last one again
with the same parameters, and `pluginManager.list {"type": "script"}` lists scripts alone. An
extension index offers one with `"kind": "script"`.

**Writing one.** Start from [`examples/module-template/script/`](../examples/module-template/script/).

- Ask only for the layers you need: every round's input counts against the input limit.
- Decide from `round` and `layers` what to do next; nothing else survives between calls.
- List the fewest commands you can. The user sees the list and allows it.
- Check what you return with `dryRun` before running it on a real font.

### Formats

A format module adds a file format. It returns `2` from `fc_abi_version`, and its manifest lists
the extensions of its files:

```json
{"id": "org.example.toy", "name": "Toy Font", "kind": "format",
 "extensions": ["toy"], "modes": ["open", "export"]}
```

`extensions` holds 1 to 16 names of 1 to 16 characters from a-z and 0-9, without the dot. A module
cannot take an extension GlyphCraft reads or writes itself, such as `glyphs` or `ttf`. `modes` may
be left out for both directions.

**Input.** The parameters block of `fc_run` is
`{"action": "open" | "export", "fileName": "Font.toy", "params": {…}}`, keys in that order, and
`params` holds the module's own parameters. The input is not JSON by itself:

- `open`: the input is the file's bytes. Return the JSON of a native font file, as
  `file.saveAs` writes a `.glyphcraft` file, uncompressed, or `{"error": "message"}`.
- `export`: the input is the JSON of a native font file. Return the bytes of your file; they need
  not be text. A negative `fc_run` result fails the export.

The host reads and writes the files. What `open` returns is read as a native file is, so it passes
the same checks.

**Where it appears.** `file.open` uses the module for a path with one of its extensions, or when
`module` names it. The document is view-only for Save; `file.exportWithModule` writes it back.
`menus.dynamicRows` gives each exporting module an `export` row, and the file pickers offer its
extensions.

## Limits

A module that goes past a limit fails with a message naming the limit, and changes nothing.
`app.info` returns the current values under `limits`.

| What | Limit |
|---|---|
| Module file | 32 MiB |
| Manifest | 64 KiB; 64 parameters |
| Installed modules | 256 per session |
| Instructions per run | 50,000,000 plus 4,000 per byte of input |
| Memory | 512 MiB (256 MiB in the web app); the input and parameters may use half |
| Time per run | 60 s for filters, checks, formats and scripts (all rounds together), 5 s for reporters (the desktop app and the command line; the web app has the instruction budget only) |
| Call depth | 1,024 nested calls |
| Output | 64 MiB |
| Filter output | the model's limits per layer; 1,000 log lines of 1,000 characters |
| Reporter output | 100,000 items; text 1,000 characters; widths and sizes 0 to 1,000 pixels |
| Check output | 10,000 findings; messages 1,000 characters |
| Script run | 16 rounds; 128 MiB of input over all rounds; 100,000 steps or layer requests per output; 2,000,000 JSON values in the steps |
| `Filter` export string | 4,096 bytes; 256 parts |

## Installing and running

### In the desktop app

- **Install**: drop the `.wasm` file on the window, open it with File › Open, or run
  `plugin.installFromFile`. The module is checked first (ABI version, imports, manifest, limits);
  a module that fails the check is not copied anywhere. It is then copied into the Modules folder
  and turned on, with no relaunch.
- **The Modules folder** is in the settings folder:

  | System | Folder |
  |---|---|
  | macOS | `~/Library/Application Support/GlyphCraft/Modules` |
  | Windows | `%APPDATA%\GlyphCraft\Modules` |
  | Linux and others | `$XDG_CONFIG_HOME/glyphcraft/Modules` (`~/.config/glyphcraft/Modules`) |

  `GLYPHCRAFT_SETTINGS_DIR` replaces the settings folder. The app checks the folder when it gains
  focus and every 5 seconds while it has focus. A module copied into the folder by hand is listed
  as new and stays off until you turn it on (`plugin.setEnabled`, or `plugin.installFromFile`
  with its file `name`).
- **Replace**: install a module with the same id and `replace: true`.
- **Remove**: `pluginManager.remove {"id"}`. The file moves to the Removed folder beside the
  Modules folder, so you can take it back by hand.
- **Safe mode**: start with `glyphcraft --safe-mode`, or hold Alt and Shift while the window
  opens. Modules are listed but none runs; Help › Load Extensions (`app.loadExtensions`) turns
  them on for the session.

### From the command line, MCP and the control channel

A session without a Modules folder (the command line, headless MCP, the web app) keeps an
installed module for that session only. `plugin.installFromFile` also takes the file as
`dataBase64`, for clients that cannot share a path with the app.

```sh
glyphcraft-cli run --in MyFont.glyphs \
  --cmd plugin.installFromFile --params '{"path": "shift.wasm"}' \
  --cmd plugin.runFilter --params '{"id": "org.example.shift", "glyphs": ["A", "B"], "params": {"dx": 20}}' \
  --save Shifted.glyphs
```

| Command | Use |
|---|---|
| `plugin.installFromFile` | install or replace a module (or a macro, unless automation roots are set) from a path or base64 |
| `pluginManager.list` | the installed modules, the macros and what the extension indexes offer |
| `pluginManager.downloads` | the files a host has to download: indexes, updates, an entry's file or screenshot |
| `plugin.info` | one module's manifest, parameters, defaults, size, SHA-256, switch and last error |
| `plugin.setEnabled` | turn a module on or off |
| `pluginManager.remove` | uninstall a module |
| `plugin.runFilter` | run a filter on glyphs and layers, with parameters and an optional node selection |
| `view.showReporter` | show or hide a reporter (`{"id", "on": true}`) |
| `audit.run` | run the checks, check modules included |
| `app.info` | the installed modules, the ones that failed to load, the folders, safe mode and the limits |
| `app.loadExtensions` | leave safe mode for the session |

### In export parameters

A font's `Filter` and `PreFilter` export parameters can name a filter module by its id or its
name: `org.example.shift; dx:20; include:A,B`. `key:value` parts set parameters by name; bare
values set them by position, in the manifest's order; `include:` and `exclude:` choose the
glyphs and are not passed to the module. A document that names a module keeps the name when the
module is not installed, and its export then fails with a message naming the module. The same
module gives the same outline from the Filter menu and at export.

### In macros

A macro that runs a module lists its id in `requires`; running the macro without that module
installed fails before any step runs, with a message naming the module. See
[`macros.md`](macros.md).

## Debugging

- **Test the logic natively.** Keep the module's work in a function from input bytes to output
  bytes, as the templates do, and call it from `cargo test` on your own machine with layer JSON
  you write by hand.
- **See a real input.** `layer.inspect` shows a layer's shapes and nodes; the native `.glyphcraft`
  file holds layers in exactly the form a module receives.
- **Log lines** from a filter's `log` appear in the Command Console with the command that ran.
- **The last error** of each module is in `plugin.info` under `lastError`.

The error message says where the problem is:

| Message begins | Meaning |
|---|---|
| `not a valid module:` | not WebAssembly, malformed, too large, or the module imports something |
| `module ABI:` | an export is missing or has the wrong type, `fc_abi_version` is not a version the host implements, or an address points outside memory |
| `module manifest:` | the manifest is not JSON, too long, or breaks a rule above |
| `module trapped:` | the module hit a trap (a Rust panic, an out-of-bounds access, a division by zero) |
| `module exceeded its` | the instruction, memory, time, call-depth or output budget ran out |
| `module parameters:` | a parameter has the wrong type |
| `module output:` | the output is not the JSON its kind expects, or breaks a model limit |
| `module failed:` | the module returned `{"error": …}`, a negative code, or `fc_alloc` returned 0 |

## Other languages

Any language that compiles to WebAssembly without imports can produce a module: C, C++, Zig,
AssemblyScript, TinyGo and others, as long as the build

- targets bare WebAssembly (`wasm32-unknown-unknown`, `wasm32-freestanding` or the language's
  equivalent), not WASI, which imports functions from the host;
- exports the memory as `memory` and the four functions with the names and types above;
- keeps the input and the output in the module's own memory.

[`crates/plugins/src/wat.rs`](../crates/plugins/src/wat.rs) has small modules written by hand in
WebAssembly text: a filter that shifts every node, a reporter that draws the bounding box and a
check that flags every path. They show the ABI without any language's runtime.

## Versions

The host implements ABI versions 1 and 2. Version 2 adds scripts and formats and changes nothing for the other
kinds, so a version 1 module runs unchanged. The host refuses a module whose `fc_abi_version` it does
not implement, with a message naming the version. The manifest's
`version` is the module's own version; the host shows it and extension indexes compare it to
offer updates, but it does not affect loading.
