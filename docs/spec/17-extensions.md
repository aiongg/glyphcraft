# Extensions: behaviour notes

Source: Glyphs 4 Handbook, chapter "Extensions" (Macro Panel shortcut from "Settings › Addons").
Inventory: `spec/inventory/17-extensions.toml`.

Each section first records what the reference offers, then our proposed equivalent. The proposals
are design, not reference facts; that is why every inventory row of this chapter has
`status = "inferred"`.

Our model in one paragraph: every action is a command in one registry, reachable from the UI, the
CLI, the JSON control channel and the MCP server. Code that must run inside the app is a sandboxed
WebAssembly module: a filter, a reporter, a check or a script (decision 0005). A script is a
macro, a data file of command steps, which is also FontLab's action set (open decision D8), or a
script module, which reads the font and returns the steps. There
is no embedded Python. The M13 plan (`docs/plans/M13.md`) gives the packages and § 3 there the
decisions; the module ABI follows the sibling apps' WebAssembly plug-in ABI.

## Reference: the extension families

| Family | What it is | Where it shows up |
|---|---|---|
| Scripts | Python files run on demand | Script menu |
| Plug-ins | bundles loaded at launch, six types | View menu, Filter menu, Palette, toolbar, open/export |
| Modules | libraries scripts and plug-ins depend on (including Python itself) | Plugin Manager › Modules |

Every script and the majority of plug-ins are Python; a Python version must be set in Settings ›
Addons.

## Plugin Manager

Reference (`window.pluginManager`, Window › Plugin Manager; no shortcut given):

- Two filter groups: All / Installed / Not Installed (`pluginManager.filterByInstallState`) and
  Plugins / Scripts / Modules (`pluginManager.filterByType`).
- Search field matching name, description and vendor (`pluginManager.search`).
- Per entry: green Install button (`pluginManager.install`) or Remove button
  (`pluginManager.remove`); preview image that enlarges on click (`pluginManager.enlargePreview`);
  grey website link (`pluginManager.openWebsite`); PayPal / Ko-fi donation icons where the vendor
  accepts donations (`pluginManager.openDonationPage`).
- Plug-ins and modules need a relaunch after install; scripts only need Script › Reload Scripts.
- Installed extensions update automatically.
- Content: main public repository plus alternate repositories from Settings › Addons, the latter
  visible only to users who registered them. New public entries are added by pull request.

GlyphCraft: an Extension Manager over extension indexes (JSON files listing modules and macros),
local files and HTTPS URLs, with no main index (`docs/plans/M13.md` § 7 question 5).
Install and remove take effect immediately because modules load at run time. Each entry shows its
kind, size and checksum; updates install automatically unless the index's line starts with
`manual `. `pluginManager.list` gives the whole catalogue: links, screenshot, titles by language,
last error, and the files that could not be loaded.

A host without the window does the same work (`glyphcraft_engine::extension_sync`):

- The engine opens no connection. `sync(session, options, fetch)` takes the host's fetch, reads the
  indexes, and installs the automatic updates. `install` does one entry. `pluginManager.downloads`
  lists what to fetch, for a host that schedules its own downloads.
- Downloads are untrusted. Each has a size limit (16 MiB for an index, the entry's stated size for
  its file, 8 MiB for a screenshot), and one run downloads at most 256 files and 512 MiB. A file is
  checked against its entry's size, SHA-256, kind and id before anything is written.
- A failed download or install leaves the installed version in place.
- An index names no path to write: a module goes into the Modules folder under a free name, a macro
  into the Macros folder under its id.
- A module that is off stays off after an update.
- A macro is updated when its file differs from the index's. One the user wrote or edited is only
  offered (`edited`).
- An address with a user name and password is shown without them in the replies and errors of the extension commands and
  in the log. The settings commands give the index list as the user typed it, for a settings screen to edit.

## Scripts

Reference:

- Run from the Script menu (`script.run`); hovering an item shows its description after a moment.
- Re-run the last script: Cmd+Alt+R or the last menu item (`script.rerunLast`).
- The menu mirrors the Scripts folder; subfolders group scripts. Open the folder with Script › Open
  Scripts Folder, Cmd+Shift+Y (`script.openScriptsFolder`). Reload with Script › Reload Scripts,
  Cmd+Alt+Shift+Y, an item visible while Option is held (`script.reloadScripts`).
- A script is a `.py` file. First-line comment `# MenuTitle: Script Name` sets the menu title.
  `__doc__="Description"` below it sets the tooltip; a triple-quoted string may span lines.
- Scripts can be given shortcuts in Settings › Shortcuts.
- Some scripts need modules from the Modules tab.

GlyphCraft:

- A "script" splits into three things. A **macro** is a data file listing command invocations with
  parameters; it has a title and a description, lives in a macros folder mirrored by the Script
  menu (subfolders become submenus), is itself a command, runs as one undo group and stops at the
  first failing step. A **script module** is sandboxed WebAssembly (ABI version 2): it gets a
  summary of the font (names, code points, categories, masters, metrics, the selection), asks for
  layers over at most 16 rounds, and returns command steps that run as a macro's do
  (`script.run {module}`). It is untrusted, so it runs only commands its manifest lists and the
  user has allowed that module file (`script.allowCommands`); commands that touch files, settings, extensions or
  other documents, or run other commands, cannot be allowed. An **external program** in any
  language calls the CLI, the control channel or MCP.
- Existing Python scripts for the reference do not load. We provide a porting table from common API
  tasks to command ids and an optional Python client for the control channel
  (`script.importExistingPython`).

Without a window, `dialog.describe {command: "script.run", params: {macro}}` gives a macro's declared arguments as a
form, and `dialog.describe {command: "plugin.runFilter", params: {id}}` a filter module's parameters. Fields are keyed
`args.<name>` and `params.<name>`; `dialog.params` returns the run.

## Macro Panel

Reference: Window › Macro Panel, Cmd+Alt+M (`window.macroPanel`). The chapters read here only say
that its console receives script and plug-in log output unless
`addons.useSystemConsoleForScriptOutput` redirects it.

GlyphCraft: a Command Console. Input is a command id with JSON params (or CLI syntax), with
completion and parameter docs from the registry; output is the command log and module log.

Its macro editor holds a macro text: one step per line, written as the console's input line takes
a command. The engine reads and runs it, so any host can: `script.parseText` turns lines into steps
and lists each bad line with its number; `script.runText` runs a whole text or a range of lines as
one macro and one undo step, refusing the run before anything changes when a line does not read.
`script.readText` is the way back: a macro of the folder or a file as that text.
The window's Run All and Run Selection call `script.runText`.

## Plug-in kinds

| Kind | Suffix | Reference behaviour | GlyphCraft |
|---|---|---|---|
| Reporter | `.glyphsReporter` | draws extra information in Edit View; toggled by its Show … entry at the foot of the View menu | reporter module: read-only layer data in, drawing primitives out; a Show entry per module (`view.showReporter`) |
| Filter | `.glyphsFilter` | processes glyph layers; in the Filter menu | filter module: one layer and params in, the layer's new contents out; run by `plugin.runFilter` from the Filter menu, the CLI, MCP, macros and the Filter export parameter |
| Palette | `.glyphsPalette` | adds a section to the Palette (Window › Palette, Cmd+Shift+P) | no module kind at first; a module may declare a parameter form that the app renders as a palette section |
| File Format | `.glyphsFileFormat` | adds formats for opening and exporting | no module kind at first; external converters through the CLI |
| Tool | `.glyphsTool` | adds a toolbar tool for Edit View | not supported in the sandbox; tools are contributed to the app |
| General | `.glyphsPlugin` | anything else | no catch-all; macros, external programs, or a new narrow module kind |

Rows: `plugin.kind.*`.

## Installing and removing plug-ins

Reference:

- One click in the Plugin Manager; loaded at launch, so relaunch afterwards.
- Manual install: drop the plug-in on the app's Dock icon (`plugin.installFromFile`); the app moves
  it into the Plugins folder, which sits next to the Scripts folder.
- Do not place files in the Plugins folder by hand; it conflicts with the system's security checks.
- Remove in the Plugin Manager, or delete the file from the Plugins folder.
- Plug-ins may need modules installed separately.

GlyphCraft: a module is one self-contained `.wasm` file with a manifest, kept in a modules folder
next to the macros folder. Dropping a file or calling `plugin.installFromFile {path}` validates it
(manifest, ABI version, no imports, limits) and copies it into the folder. A file copied in by
hand is listed as new and stays off until the user turns it on. Deleting the file removes its menu
entries.

## Authoring surface

Reference:

- Plug-ins in Python or Objective-C from the open-source SDK templates (`sdk.templates`).
- Python API and Objective-C API, each with its own reference documentation (`api.python`;
  the Objective-C API has no row, since GlyphCraft loads no native code). The chapter names them but
  lists no API members.
- The SDK has means for an external application to interoperate with the app (`api.externalInterop`).
- Open Scripting Architecture support: AppleScript or JavaScript automation
  (no row: GlyphCraft has no counterpart, see below).
- Learning material: API docs, tutorials, existing scripts, forum (`extensions.authoringDocs`).

GlyphCraft:

- The scripting API is the command registry; its reference is generated from command metadata.
- The module ABI is small and versioned: data and parameters in, results out. Module templates for
  filters, reporters, checks and scripts, Rust first.
- External interoperation is the main path (control channel, MCP), not an extra.
- No OSA dictionary; the CLI and control channel cover it on all platforms.
- Sandbox: a module imports nothing (no file, network, clock or interface access), with an
  instruction budget, a memory cap and a time limit; no ABI version grants capabilities
  (`extensions.sandboxCapabilities`).

## Open questions

Answered by the M13 planning pass, each with its source; the steps to settle the rest in the
reference app are in `docs/plans/M13.md` § 8.

- **Macro Panel layout, run shortcut, tabs, persistence.** Open: not in the handbook. GlyphCraft's
  Command Console is a one-line input with history (`window.macroPanel` guesses). § 8 checks it.
- **Label of the re-run item; Reload Scripts and the Option key.** Open: the handbook gives the
  shortcut and the place (foot of the Script menu) but no label. Our label is a guess
  (`script.rerunLast`); § 8 checks both.
- **What else the Script menu shows.** Answered for GlyphCraft (ours): the macros, then Re-run Last
  Script, Record Macro, Open Scripts Folder and Reload Scripts. The reference's menu is checked in § 8.
- **Script menu order and name clashes.** Ours: by title, case-insensitive, numbers in numeric
  order, folders first (`script.menu.mirrorsFolder` guess); § 8 checks the reference.
- **Folder locations.** Ours: `Macros` and `Modules` in the per-user application data folder
  (`plugin.pluginsFolder` guess). § 8 notes the reference's path.
- **Automatic updates.** Ours: installed automatically, and only offered for an index whose line
  starts with `manual ` (`pluginManager.automaticUpdates` guess). § 8 looks for a switch in the reference.
- **What Remove does to manually installed plug-ins.** Open; § 8 checks it. GlyphCraft lists every
  module in its folder, however it got there, and Remove works on all of them.
- **What a reporter receives and when it is redrawn; a filter's dialog and export-string
  contract.** Answered from the reference's SDK documentation (GlyphsSDK, Python Templates ›
  Reporter and › Filter, Apache-2.0): a reporter draws for one layer at a time, in front of and
  behind the active glyph and the inactive glyphs, whenever the view redraws; a filter is called
  once per layer, from Edit View (with the selection), from Font View (once per selected glyph's
  layer) or at export through the `Filter` parameter, whose string is the plug-in name, optional
  `include:` and `exclude:` lists and `key:value` or bare values passed to the plug-in. GlyphCraft's
  ABI keeps that shape: reporter output is cached per layer revision and scale; filter export
  strings resolve to modules by name or id (`filter.customParameter.thirdParty`).
- **Which palette, tool and general plug-ins our kinds cannot express.** Answered (ours): tools
  and general plug-ins, which run interface code. Their rows are dropped (`docs/plans/M13.md`
  § 7 question 2). Palette needs are met by parameter forms of filter modules, and file-format
  plug-ins by format modules, which only turn bytes into native font JSON and back
  (`plugin.kind.fileFormat`).
- **Macro file format, variables, conditionals.** Answered (D8, `docs/plans/M13.md` § 3): JSON
  `.fcmacro` files with a format marker and version, title, description, declared arguments,
  `requires` and steps; placeholders fill arguments; no conditionals or loops, which belong in an
  external program.
