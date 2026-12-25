# MCP server

An AI agent (Claude, or any program that speaks MCP) can work in GlyphCraft with you: it reads and changes the font you
have open, looks at the window and exports. [Let an agent work in the open window](#let-an-agent-work-in-the-open-window)
says how to set that up; the rest of this page is the reference.

## Let an agent work in the open window

1. In GlyphCraft open Settings › AI Agents and turn on **Let AI agents use this window**. It is off until you do. (No such
   page? It is in the new window: Settings › Appearance › New Window Design, then OK.) The line below the
   switch says when agents can connect, or why they can't.
2. Give your agent program this command, once. It needs no port and no password:

   | System | The command line tool |
   |---|---|
   | macOS | `/Applications/GlyphCraft.app/Contents/MacOS/glyphcraft-cli` |
   | Windows | `glyphcraft-cli.exe` in the folder of `glyphcraft.exe` |
   | Linux | `glyphcraft-cli` |

   In Claude Code:

   ```sh
   claude mcp add glyphcraft -- /Applications/GlyphCraft.app/Contents/MacOS/glyphcraft-cli mcp
   ```

   Other programs have a settings file for it:

   ```json
   {"mcpServers": {"glyphcraft": {"command": "/Applications/GlyphCraft.app/Contents/MacOS/glyphcraft-cli", "args": ["mcp"]}}}
   ```

3. Put the fonts the agent should open by itself into `Documents/ArtCraft/Agents/GlyphCraft`. It saves and exports there
   too. Settings › AI Agents has both folders, if you want others.

Then ask for something, such as "add the glyphs for Polish to the open font and show me the result".

**If the agent works, but nothing happens in your window,** its program was started before you turned the switch on. It then
works on a font of its own, without a window, until you restart it (or reconnect GlyphCraft in it).

What to know:

- **You see everything it does, and can undo it.** Each change to a font is a step in Edit › Undo, as if you had made it. Files
  it saved or exported stay as they are.
- **It sees what the window shows,** as pictures and as text. That includes feature code your font takes from files outside
  the agent's folders.
- **It works in the fonts you have open,** wherever they are stored. It opens, saves and exports only in the folders on the
  page, so it can't save such a font in its place: you do that.
- **It leaves alone what you are typing.** Feature code that is still only in its field is not saved by the agent, and the
  agent is told so. It can close the font or quit over it only by saying that it gives the text up, as with unsaved changes.
- **It can't change these settings,** and it can't run or install macros or open recent files. While Settings are open it can't press or
  type anything in the window, and it can't close Settings that you opened or used.
- **What it filled in stays its own until you change it.** When you press OK, Run or Export on a path, option or script of the
  agent's, that reaches only the agent's folders, and a message says what to change to use yours.
- **Turning the switch off stops it at once.** Any other GlyphCraft window stops too, within about a second or
  when the agent next asks it something after that. Closing the window stops it too. Cancel in Settings puts the switch back
  to how it was when you opened them.
- **While GlyphCraft is closed,** the page decides: open GlyphCraft (the usual choice), work without a window in the same
  folders, or have the agent ask you to open it.

If the ArtCraft Launcher looks after AI agents on your computer, the page says so and the switch is in the launcher.

## Ways to run it

`glyphcraft-cli mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server on
stdio (or over HTTP: [HTTP transport](#http-transport)): newline-delimited JSON-RPC 2.0, protocol revision `2025-06-18` (`2024-11-05` is also accepted; `initialize` answers with the one
the client asked for when it is one of the two, else with the newest). Logs go
to stderr; stdout carries only protocol messages.

| Mode | How | What works |
|---|---|---|
| **Open window** | `glyphcraft-cli mcp`, while Settings › AI Agents lets agents in | Everything, in the window the person works in, inside the folders chosen there |
| **Attached** | `glyphcraft-cli mcp --connect 127.0.0.1:7985` (the app must run with `glyphcraft --control 7985`) | Everything: calls are forwarded over the [control protocol](control-protocol.md), and you see the app change. The [window tools](#window-tools) are listed too |
| **Headless** | `glyphcraft-cli mcp --headless` | An engine session inside the process, starting with a new font. Everything except window and view commands and the window tools, which answer that they need the running app |

With no flag the server looks at the settings when it starts:

- Agents are let in: it works in the open window. It looks for the window before each call, so GlyphCraft may be closed and
  opened again meanwhile. While it is closed, the choice on the page decides, or `--when-closed launch|headless|error` in its
  place. `launch` finds the app beside the command line tool, as the packages install the two. A session that began without a
  window stays without one, so that its fonts don't move. In this mode an app started with `glyphcraft --control 7985` is not
  looked for: name it with `--connect`.
- They are not: it tries `127.0.0.1:7985` and falls back to headless, with no folders to keep to. It stays so when agents are
  let in later. With `--when-closed` given it never does this: every call is refused until agents are let in.

When agents are turned off while a server works in the window or in the folders of the page, its calls are refused from then
on; it does not go on without folders.

A headless session reads the app's settings folder, as the window does: the user's settings, the
custom glyph data in `Info/GlyphData*.xml` and the groups in `Info/Groups*.plist` apply (with those
of the system-wide folder, `docs/spec/05-font-view.md` § 6.5, under them), and a
setting an agent changes is written back to `config.toml` after the command. `--settings-dir DIR`
(or `GLYPHCRAFT_SETTINGS_DIR`) names another folder; an empty `DIR` keeps the settings in memory.
With `--connect` the running app uses its own folder, and `--settings-dir` is refused.

## Register a build of your own

```sh
cargo build --release -p glyphcraft-cli
claude mcp add glyphcraft -- "$PWD/target/release/glyphcraft-cli" mcp
```

Other clients take the same command in their configuration:

```json
{"mcpServers": {"glyphcraft": {"command": "/abs/path/target/release/glyphcraft-cli", "args": ["mcp"]}}}
```

## Tools

| Tool | Arguments | Returns |
|---|---|---|
| `list_commands` | `{pattern?, detail?}` | every command (or those whose id or label contains `pattern`): id, label, menu path, shortcut, a description of its parameters and result, whether it is enabled. With `detail: true` each entry also has `paramKeys`, `resultKeys` and `inputSchema` (JSON Schema for the parameters); the resource `glyphcraft://command/{id}` always has them |
| `run_command` | `{command, params?}` | the command's JSON result. A failed command is a result with `isError: true` and the reason; it changes nothing |
| `inspect_document` | `{}` | the open fonts: title, path, unsaved changes, revision, family name, glyph count, masters, undo and redo steps |
| `list_events` | `{since?, kinds?, document?, limit?}` | `{events, last, dropped, more}`: what happened after sequence number `since` (default 0), oldest first: commands run, documents opened, saved and closed, refused requests; only the `kinds` named, only events about the `document` with that id, at most `limit` (1 to 1,000; `more: true` says the page was cut and `last` is its last event). Pass `last` as `since` next time. Headless, the session keeps the ring; attached, the app's `events.list` answers (`docs/control-protocol.md`, Events) |
| `agent_folders` | `{}` | `{read_folder, write_folder}`: where files are opened and saved for the agent; `null` for one there is not. `unrestricted: true` when files are not kept to folders |
| `run_queries` | `{queries: [{command, params?}]}` | up to 64 read-only queries from one state, in order: `{revision, document, results: [{ok: true, result} \| {ok: false, error}]}`, where `document` is the active document's index and `revision` its revision. A failing query, one the server's restrictions refuse, or a command that changes something fails in its own result; the others still run |
| `interaction_begin` | `{label}` | headless only: starts a live preview on the active document, as a dialog or a drag does; `label` names the undo step. Every interaction tool's reply holds `running`, `label`, and the active document's index and `revision` |
| `interaction_preview` | `{command, params?}` | runs an editing command on the font as it was at `interaction_begin`, replacing the previous preview, with no undo step: `{result}`. The restrictions check the command as for `run_command` |
| `interaction_commit` | `{}` | keeps the last preview as one undo step: `{changed, result?}`, `result` as in `docs/control-protocol.md` |
| `interaction_cancel` | `{}` | puts the font back as it was at `interaction_begin`. A read-only server neither lists nor runs the interaction tools; attached to the app they answer that the window drives its own previews (`docs/control-protocol.md`, Live previews without a window) |

### Task tools

Four tools cover the common command sequences. Each is one undo step and one transaction: when a
step fails, nothing changed. Each runs the same commands as `run_command`, so the command
policy, the automation roots and the event log apply as they do there. An unknown argument is
refused.

| Tool | Arguments | Runs | Returns |
|---|---|---|---|
| `open_font` | `{path, face?, keepGlyphNames?}` | `file.open` | its result |
| `draw_path` | `{glyph, nodes, closed?}` or `{glyph, paths: [{nodes, closed?}]}`, with `layer?, side?` | `path.addPath` for each path, in one `command.batch` | `{paths: [result of each path]}` |
| `set_metrics` | `{unitsPerEm?, master?, metrics?}`; `metrics` is `{name: number \| {position?, zone?}}`, `master` an id, name or index (default the first master) | `font.info.set` and `font.master.set`, in one `command.batch` | `{results}` |
| `export_font` | `{destination, outlines?, containers?, instances?, removeOverlap?, autohint?, timestamp?}` | `file.exportStatic` | its result |

An agent's first call is `list_commands`; every command documents its own parameters. Example:

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"run_command","arguments":{"command":"path.addPath","params":{"glyph":"A","nodes":[{"x":60,"y":0},{"x":560,"y":0},{"x":310,"y":700}]}}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"run_command","arguments":{"command":"file.exportStatic","params":{"destination":"demo.ttf"}}}}' \
  | glyphcraft-cli mcp --headless
```

### Window tools

Attached to the app, `tools/list` also offers tools that show and drive its window. Each calls
one [control method](control-protocol.md#methods-today) and passes on only the arguments listed
here. Headless, they are not listed, and a call answers that the tool needs the running app; only
`render` is offered there too, drawn by the same engine commands.

A headless server (`mcp --headless`) offers six tools that drive the pointer tools without a window. Each calls
the `edit.*` method of [the same name](control-protocol.md#editing-without-a-window): `edit_tool_select`
`{tool}`, `edit_tool_list` `{}`, `edit_pointer` `{events}`, `edit_key` `{key, mods?, action?, menuShortcuts?}` and
`edit_selection` `{glyph?, layer?, master?, side?, selection?, clear?}` and `edit_command` `{id, params?}` (select all,
next, previous, in a region, recall, path focus). Under `--read-only`, `--allow` or
`--deny`, `edit_pointer` and `edit_key` are not listed and are refused, for the reason `pointer` and `key` are.

| Tool | Arguments | Control method | Returns |
|---|---|---|---|
| `screenshot` | `{}` | `ui.screenshot` | the window as a PNG image, then `{width, height, pixelsPerPoint}` as text |
| `render` | `{glyphs?, text?, master?, layer?, layers?, instance?, location?, features?, script?, language?, direction?, color?, palette?, showNodes?, invert?, compare?, size?, scale?}` | `ui.render` | the glyphs as a PNG image, then the size, the glyphs drawn and warnings as text; with `compare`, the changed glyphs ([below](#render)) |
| `elements` | `{prefix?, role?, window?, offset?, limit?}` | `ui.elements` | what the windows show: `{elements, total, truncated}` |
| `pointer` | `{events}` | `ui.pointer` | the active tool's state, selection and errors |
| `click` | `{id}`; or `{element}` or `{x, y}`, with `button?, count?, mods?, shift?, alt?, cmd?, ctrl?` | `ui.click` | a dialog control's result, or `{queued, window}` for a window click |
| `set` | `{element, value}` | `ui.set` | `{changed, queued?, window?}`, and the `value` a slider reached |
| `key` | `{key, shift?, alt?, cmd?, ctrl?, action?}` | `ui.key` | whether anything took the key; the command and result of a menu shortcut |
| `text` | `{text}` | `ui.text` | `{field}`, or `{keys, handled}` |
| `menu` | `{}` | `ui.menu.list` | the menu tree |
| `menu` | `{command, params?}` | `ui.menu.invoke` | the item's result; a follow-up question opens as a dialog |
| `dialog_inspect` | `{}` | `ui.dialog.inspect` | the open dialog, or `{open: false}` |
| `dialog_set` | `{field, value}` | `ui.dialog.set` | the dialog after the change |
| `dialog_confirm` | `{}` | `ui.dialog.confirm` | the confirmed command and its parameters |
| `dialog_cancel` | `{}` | `ui.dialog.cancel` | `{cancelled}` |

- An image is MCP `image` content (`mimeType: image/png`, base64 `data`). `screenshot` and
  `render` take no `path`: the server writes no file.
- A window click is handed to the window over the next frames. Take a `screenshot` to see the
  result.
- `elements` gives the ids that `click` and `set` take; [Control protocol](control-protocol.md#elements)
  has the fields of an element and what each kind of element takes.
- Open a dialog with `run_command` and `dialog.open`. Without the app the engine keeps the dialog: go on with
  `run_command` and `dialog.set`, `dialog.confirm` or `dialog.cancel`. Under `--allow` or `--deny`, `dialog.open` is
  refused when any command the dialog can run is.
- Under `--read-only`, `--allow` or `--deny` the server cannot see in advance which command a
  click or key will run. So `pointer`, `click`, `set`, `key` and `text` are not listed and are refused.
  `menu` checks its command, and `dialog_set` and `dialog_confirm` check the open dialog's
  command and parameters, before they act; a dialog that names no command is refused.
  `screenshot`, `render`, `elements`, `dialog_inspect` and `dialog_cancel` always run.

### Render

`render` draws through the query commands `preview.render` and `preview.compare`, attached or
headless, so both give the same image for the same arguments.

- The place: `master` (default: the window's, headless the first), `instance` (a static instance),
  `location` (`{"wght": 600}`, internal values) or `layer` of the one glyph named; `layers` picks
  the layers of single glyphs at a master.
- `features` (substitution features), `script` and `language` shape the line as Edit View does; a
  document whose feature code does not compile is drawn unshaped, with a warning.
- `color` draws colour layers (in `palette`) or a layered font's masters; `showNodes` marks nodes.
- `compare: {"revision": n}` takes a revision `inspect_document` gave before the edits;
  `{"steps": 1}` counts undo steps back. Each glyph stands in a slot of its own, the earlier state
  in red under the current in blue, unchanged drawings in grey; the text lists `changed` (the
  glyphs whose data differs). Without `glyphs` and `text` the changed glyphs are drawn; when
  nothing differs the reply is text only.
- Limits: 1,000 glyphs, 16,384 pixels a side, 16 megapixels, 50,000 shown nodes, 64 pixels per unit.

## Permissions

| Option | Effect |
|---|---|
| `--automation-read-root DIR` | Every file a command reads must lie inside DIR. Given once |
| `--automation-write-root DIR` | Every file a command writes must lie inside DIR. Given once |
| `--read-only` | Only commands that read (`query: true` in the catalogue) and write no files run |
| `--allow PATTERN` | Only commands whose id matches a pattern run. Repeatable |
| `--deny PATTERN` | Commands whose id matches are refused, even when an allow pattern matches. Repeatable |

In the open window, and in a session without a window that takes its place, the folders of Settings › AI Agents hold as if
they were given as roots, and the options for roots are not used. Files are opened from both folders and saved to the second.

Without any of these options nothing else is restricted: a headless server that nobody let in through the settings reads and
writes anywhere and runs macros.

### Confining file access

```sh
glyphcraft-cli mcp --automation-read-root /work/fonts --automation-write-root /work/fonts/build
```

```json
{"mcpServers": {"glyphcraft": {"command": "/abs/path/target/release/glyphcraft-cli",
  "args": ["mcp", "--automation-read-root", "/work/fonts", "--automation-write-root", "/work/fonts/build"]}}}
```

- Read and write access are granted separately. To let an agent read and write one folder, give
  it to both flags. A root left out grants none of its access: with only a read root, nothing can
  be written to disk. Save and export commands without a path still return the bytes.
- Each root must be an existing folder; a missing one, or a file, stops the server with an error.
  Each flag is given once, as `--flag DIR` or `--flag=DIR`.
- The roots confine the headless server and imply `--headless`. With `--connect` they are an
  error: a running app confines itself. Let agents in through Settings › AI Agents, or start it as `glyphcraft --control 7985
  --automation-read-root DIR --automation-write-root DIR`. There the roots also hold for what a
  request presses in the window (see
  [Control protocol](control-protocol.md#confining-file-access)).
- What is checked:
  - Each command declares the parameters that name files (`file_params` in the catalogue: name,
    `read` or `write`, and form) and whether it writes to disk (`writes_files`). A `read`
    parameter must lie inside the read root, a `write` parameter inside the write root.
  - Form `path`: a path or a list of paths. Form `tables`: `"TAG"`, `"TAG=FILE"` (several
    comma-separated in one string) or `{tag, file?, from?: {font}}`; the file parts are checked.
    Form `document`: an open document's title, path or reference (`document:<id>`) is left as it is; anything else is checked
    as a path. Form `pathOrInline`: a path, or the data inline as a list of objects, which hold
    no path and are left as they are. `keywords` are values that are not paths (`"nice"` for a
    list of names).
  - A source a command reads may read other files in turn: the UFOs of a designspace, the Import
    Font and Import Master files, a project's linked font. They must lie inside the read root too,
    and are checked before anything is read.
  - A save writes more than the file it names: the UFOs of a designspace, the files inside a
    package or UFO. Each must lie inside the write root too (a link inside a package can lead
    elsewhere), and a designspace's UFOs are all checked before any is written.
  - While roots are in force, a designspace source whose `filename` climbs above the
    designspace's folder (`../masters/A.ufo`) is not written, even when it would land inside the
    write root: the save is refused. Without roots such sources are written as usual.
  - Places a command uses without a parameter naming them:

    | Command | Checked |
    |---|---|
    | `file.save` without `path`; `file.exportWithProfiles` with `bySource` | Every open document's file lies inside the write root |
    | `project.save` without `path` | Every open project's file lies inside the write root |
    | `project.export` | Every open project's export destination lies inside the write root, its linked font inside the read root |
    | `font.features.listSnippets`, `font.features.insertSnippet` without `folder` | The session's snippet folder, when it has one, lies inside the read root |
    | `font.features.showSnippetFolder` without `folder` | The session's snippet folder, when it has one, lies inside the write root |
    | `script.saveActionSet` without `path`; `script.recordMacro` with `name` | Refused: they write into the Macros folder |

  - Files a document links to are read only inside the read root, whenever a command reads them:
    Import Font and Import Master sources (at export, in hinting previews, when reviewing external
    changes), images, glyph data files beside the document and feature includes. A link that
    points outside the read root is treated as a missing file, with a warning. This also covers
    links an agent sets during the session.
  - `audit.run` with a folder target skips each entry of the folder that lies outside the read
    root (a link that leads out of it, for example) and names it in the warnings; the other
    entries are audited.
  - Feature code may include files that climb out of the source's folder (`../shared.fea`).
    Without roots they are read, as the reference compilers read them. With roots in force,
    each included file on disk must lie inside the read root; one outside it fails the feature
    compile, and the export. The error is the one a missing file gives, with the name as the code
    has it: no reply tells whether the file exists, or where a link leads.
  - `command.batch` checks each step when it runs. A refused step fails the batch, and the
    session is as it was before it.
  - Commands that run steps or open files no parameter names (`script.run` and the other macro
    commands, `file.openRecent`, `url.open`, `url.show`) are refused, and `list_commands` leaves
    them out. Run the steps one by one, or with `command.batch`.
  - `plugin.installFromFile` and `pluginManager.install` install script modules and no macros: the person would run a macro as
    their own.
  - `app.recoverDocuments` is refused and left out too: the copies of unsaved work lie in the
    app's own folder and name the files they came from. The person at the computer answers for
    them.
- What an answer tells, results, errors, resources and progress messages alike:
  - A file or folder is named only when it lies inside the read root or the write root. Elsewhere the value is `null`, an
    entry of a list of paths is left out, and a message ends where the path begins, with `(a path outside the folders this
    request may use)`. The font's own texts (feature code, notes, custom parameters, Font Info…) are given whole by the
    tools that read or write them, with the files they name, so that an agent can write back what it read.
    `script.readText` refuses a macro that names a file outside.
  - Nothing tells whether a file outside exists or has changed: it is missing from the recent documents and from
    `file.changedOnDisk`, a font with a file outside is saved over its own file only with `force`, whether or not it
    changed, and its versions are neither listed nor brought back. `settings.get` and
    `settings.schema` leave such places out of a setting, and `settings.exportText` leaves out the whole setting.
  - In the desktop app, what an agent typed or set in a dialog reaches only the agent's folders, also when the person presses
    OK, until the person changes that field.
  - In the desktop app, how the person's own exports, previews and dialogs came out is not told either: see
    [Control protocol](control-protocol.md#confining-file-access).
  - Glyphs an open font has already taken in from a linked font outside (Import Font) are part of that font, and are read
    like its others.
- How a path is compared:
  - It is made absolute against the server's working directory, and its links are followed. A
    file or folder link that leads out of a root is outside it.
  - A parameter marked `from_document` (the image files of `glyph.addImage`,
    `layer.setIColorImage` and `layer.setSvgImage`) is read by its command relative to the active
    document's folder. A relative path there is made absolute against that folder instead, so it
    names the same file with and without roots. For a document never saved, the working
    directory is used.
  - For a file that does not exist yet, the links of its nearest existing folder are followed and
    the rest of the path must be plain names: `..` below a missing folder is refused, as is a link
    that leads nowhere (writing through it would create its target).
  - A path that comes back into a root through `..` from a folder outside (`/work/other/../fonts/A.glyphs`
    for the root `/work/fonts`) is refused, whether that folder exists or not. `..` is followed from a folder
    inside either root, and from the working directory and the folders above it or a root, named without links.
  - Such a path and one that leads outside get the same refusal, so it does not tell what stands
    outside the roots.
  - The result is compared with the root by whole folder names: `/work2/x` is not inside `/work`.
    On Windows case is ignored, UNC paths (`\\server\share\…`) are resolved as drive-letter paths
    are, and device names (`CON`, `NUL`, `COM1`…) are refused.
  - The command then runs on the absolute path that was checked.
- A refused path is an ordinary tool error the agent can read and correct, for example
  ``file.saveAs: `path`: automation path rejected: outside the write root /work/fonts/build, or it cannot be followed: /etc/x.glyphs``
  or ``file.saveAs: `path`: automation filesystem access is not granted: write authority is absent: /work/fonts/x.glyphs``.
- Outside the desktop app, the engine writes no file that an instance's Export Folder parameter
  would put outside the export destination, so exports stay inside their destination.
- A path is checked, then opened. Another program that swaps in a link between the two can still
  win that race: the roots keep an agent to the files it was given; they do not guard against
  other software on the computer.

### Command restrictions

- Patterns are shell-style over the whole id: `*` is any run of characters, `?` one character
  (`glyph.*`, `kerning.set*`).
- A refused command is a tool result with `isError: true` and the reason. It changes nothing.
- `list_commands` lists only the commands the server admits. Resource reads and completions run
  query commands, so the same rules apply to them.
- `command.batch` is checked step by step before it runs: one refused step refuses the whole
  batch. It must itself be admitted.
- Under `--read-only`, a command that is not in the catalogue is refused, and so is a query that
  writes files (`writes_files`, or a `write` parameter, as `tables.delete` with `inPlace` or
  `font.dumpTables` with `output`).
- With `--read-only`, `--allow` or `--deny`, macros and the other commands that run steps the
  server cannot see are refused.
- `initialize` describes the restrictions and the roots in its `instructions`.

## Prompts

`prompts/list` and `prompts/get` offer workflows. Each prompt's text names the commands that do
the task, in order; when the server refuses some of them, the text says which.

| Prompt | Arguments |
|---|---|
| `start_family` | `family_name`, `glyphs?`, `file?` |
| `add_master` | `name`, `axes?`, `from_master?` |
| `build_accented_glyphs` | `glyphs` |
| `kern_pair_list` | `pairs` (one pair per line: left, right, optional value), `master?` |
| `prepare_release` | `destination?`, `version?` |

## Resources

| URI | Contents (JSON) |
|---|---|
| `glyphcraft://document` | the open documents, as `inspect_document` returns them |
| `glyphcraft://font/info` | the active font's Font Info (`font.info.get`) |
| `glyphcraft://masters` | the masters in list order (`font.master.list`) |
| `glyphcraft://instances` | the instances and variable font settings in list order (`font.instance.list`) |
| `glyphcraft://glyphs` | the glyphs in glyph order (`font.listGlyphs`) |
| `glyphcraft://features` | the prefixes, classes and features in order (`font.features.list`) |
| `glyphcraft://kerning/{master}` | the stored pairs of the master, named by its id or name (`kerning.listPairs`), at most 10,000; `truncated` is true when the master has more |
| `glyphcraft://glyph/{name}` | the glyph's properties (`glyph.getInfo`) and, for each master (at most 64), its layer as `layer.inspect` returns it |
| `glyphcraft://command/{id}` | the command's catalogue entry: label, menu, shortcut, parameters, `query` |
| `glyphcraft://parameter/{name}` | the custom parameter's catalogue entry (name or another spelling, any case) |
| `glyphcraft://feature/{tag}` | the feature's code, notes and labels (`font.features.get`) |

`resources/list` lists the six fixed resources; the others are templates in
`resources/templates/list`. Names in URIs are percent-encoded. A resource that does not exist,
or that the server's rules refuse, is error `-32002`.

### Subscriptions

`resources/subscribe {uri}` asks to hear of changes of a resource. Every resource can be subscribed
to except `command/…` and `parameter/…`, which do not change. The resource must be readable. `resources/unsubscribe
{uri}` ends it. A client has at most 64 subscriptions.

`notifications/resources/updated {uri}` says that the resource reads differently than before. It
is sent once for each request that changed it, before that request's reply. Attached to a running
app, the server also looks once a second while it waits for requests (and never opens the app for it), so the person's changes are
announced too; several changes within that second are one notification. Over HTTP a session hears
of changes, its own and other sessions', with the reply to its next request, when the client
accepts a stream.

## Completion

`completion/complete` completes the variables of the resource templates (glyph names, command
ids, custom parameter names, feature tags, master names) and the prompt arguments that name glyphs or masters.
Matches start with the typed text, ignoring case, in font or catalogue order, at most 100. A value
with spaces completes its last word. With no document open, or when the needed query is refused,
the list is empty.

## Logging

`logging/setLevel {level}` turns on `notifications/message` at that level and above (`debug`,
`info`, `notice`, `warning`, `error`, `critical`, `alert`, `emergency`). No notifications are sent
before the client sets a level.

| Level | Sent when |
|---|---|
| `debug` | a prompt or resource is read; a completion found nothing to offer |
| `info` | a command ran: `{command, ok: true}`; a window tool ran: `{tool, ok: true}` |
| `warning` | a command or window tool failed (`{command, error}`, `{tool, error}`) or was refused (`{command, refused}`, `{tool, refused}`) |
| `error` | a bug inside the server was caught |

Notifications go out before the reply to the request that caused them; at most 1,000 per request.

## Progress and cancellation

A request with `_meta: {progressToken}` (a number or a string of at most 256 bytes) gets, on stdio
and over HTTP when the client accepts a stream,
`notifications/progress {progressToken, progress, total, message}` while it runs: `progress` and
`total` count units of work (`total` can grow as more work is found), and `message` names the last
one, at most 200 characters. At most one is sent every 100 ms and 1,000 for a request. These
commands report:

| Command | Unit |
|---|---|
| `audit.run` | a layer examined, a layer run through a check module, and the stages compiling, source checks and binary checks |
| `font.compile`, the static and variable exports | a font built; `font.compilePlan`: an instance planned |
| `command.batch` | a step |

`notifications/cancelled {requestId}` cancels a request that runs or waits, on stdio and over HTTP
(sent on another connection, in the same session). Unknown and finished requests are ignored, and
`initialize` is never cancelled.

- A cancelled request changes nothing. A command stops between its units of work, or before its
  next step, and is undone whole; one without such places runs to its end and is then undone. A
  compile and a variable export stop between two glyphs or tables of one font; the commands that
  work through glyphs (overlap removal and the other path filters, autohinting, auto-spacing,
  auto-kerning, detecting composites, tracing, the audit's fixes) stop between two glyphs or pairs.
  One glyph's overlap removal runs to its end or its time limit.
- A `command.batch` or a macro that fails or is cancelled after a step wrote files undoes the
  documents; the files stay, and the error names them. A client that cancelled reads it in the
  [logging](#logging) message, as its request gets no reply of its own.
- In the open window a command that says nothing for a minute, neither progress nor its end, is given up with an error.
- Exported files are written under temporary names and moved into place at the end. A cancel
  before that removes them. Once files are written the request stands.
- A cancelled request gets no reply on stdio, and error `-32800` over HTTP. A cancel that comes
  after the change was kept is too late: the request is answered as usual.
- Attached to a running app, the server passes both on ([Control protocol](control-protocol.md)):
  commands of `run_command` report progress and can be cancelled while they run. A window tool can
  be cancelled before it starts, `elements`, `click` and `set` also while they wait for frames; what
  `set` did before that stays.

## Protocol behaviour

- `initialize`, `ping`, `tools/list`, `tools/call`, `prompts/list`, `prompts/get`, `resources/list`,
  `resources/templates/list`, `resources/read`, `resources/subscribe`, `resources/unsubscribe`,
  `completion/complete`, `logging/setLevel`.
  Notifications from the client are accepted and never answered. Lists come whole: a `cursor` is
  refused.
- Malformed JSON is `-32700`; a request that is not an object, lacks `method`, or exceeds 4 MiB is
  `-32600`; an unknown method is `-32601`; an unknown tool, prompt or log level, a missing tool name, or wrong prompt arguments are `-32602`; a bug
  inside a tool is `-32603` and the server keeps serving.
- A line that is not UTF-8 gets a parse error and the session continues.
- Requests are answered one at a time, in arrival order. On stdio the server goes on reading
  while a request runs, so it sees a cancellation; at most 256 messages or 16 MiB wait for an
  answer, and beyond that it reads no further until there is room, so a cancellation sent after
  them is seen once there is. The server sends no requests to the client.

## HTTP transport

`glyphcraft-cli mcp --transport http [--listen ADDR]` serves the protocol's streamable HTTP
transport (revision `2025-06-18`) at `http://ADDR/mcp`. `ADDR` defaults to `127.0.0.1:7986`, which
only this computer can reach. The other options (backend, roots, command restrictions) work as on
stdio. Register it with a client that speaks HTTP:

```sh
glyphcraft-cli mcp --transport http --headless &
claude mcp add --transport http glyphcraft http://127.0.0.1:7986/mcp
```

| Request | Answer |
|---|---|
| `POST /mcp`, one JSON-RPC request | `200` with `application/json`; `text/event-stream` instead when there are notifications (log messages, changed resources, progress) and `Accept` lists the stream type (the notifications, then the reply). Progress goes out while the request runs, as a chunked body (to an HTTP/1.0 client, as one the end of the connection ends) |
| `POST /mcp`, a notification or a client response | `202`, no body |
| `POST /mcp` with `initialize` | as a request, plus an `Mcp-Session-Id` header. Every later request sends it back |
| `DELETE /mcp` with `Mcp-Session-Id` | `200`; the session ends, and a live preview it left running is cancelled |
| `GET /mcp`, other methods | `405`: the server never opens a stream of its own |

Sessions:

- A request without `Mcp-Session-Id` (other than `initialize`) gets `400`; an unknown or ended
  session gets `404`, and the client starts again with `initialize`.
- An `MCP-Protocol-Version` header that names a revision this server does not speak gets `400`.
- Each session has its own log level and subscriptions. All sessions share one backend, so they edit the same
  document, one request at a time in arrival order.
- At most 64 sessions are open; a new one ends the session unused for longest.

Errors carry a JSON-RPC error without an id in the body, so a client can show the reason.

| Refused request | Status |
|---|---|
| Malformed request line or header, missing `Host`, two different `Content-Length` values | `400` (connection closed) |
| A body that is not JSON or not UTF-8 (`-32700`), or a JSON array: batches are not supported (`-32600`) | `400` |
| `Host` that is not `localhost` or a loopback address, while listening on loopback; on any other address, a `Host` that is a name rather than `localhost` or an IP address (a page could have rebound that name to this machine) | `403` |
| `Origin` other than the server's own (`http://` plus the `Host` value): a web page on another site | `403` |
| Path other than `/mcp` | `404` |
| `Accept` that allows neither JSON nor an event stream | `406` |
| A head or body that does not arrive in full within 60 seconds | `408` (connection closed) |
| `POST` without `Content-Length` | `411` |
| Body over 4 MiB | `413`, before the body is read |
| `Content-Type` other than `application/json` | `415` |
| More than 200 messages in one second, over all clients | `429` with `Retry-After: 1` |
| Request line and headers over 16 KiB, or more than 100 headers | `431` |
| `Transfer-Encoding` (chunked bodies) | `501` |
| An HTTP version other than 1.0 and 1.1 | `505` |
| A 17th connection while 16 are open | `503` |

A connection stays open for further requests (HTTP/1.1 keep-alive) and closes after 60 seconds
without one, or after the first reply once it has been open for 10 minutes. There is no authentication: a `--listen` address that is not loopback lets anyone who
can reach the port edit the document, and the server warns about it at start. This also holds for the open window: over HTTP
whoever reaches the port gets what the window gives an agent, without its token.

Transport: `crates/mcp/src/http.rs`, with the limits as named constants at the top.
