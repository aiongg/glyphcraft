# Control protocol

`glyphcraft --control <port>` listens on `127.0.0.1:<port>` (loopback only). One JSON request per
line, one JSON reply per line:

```
→ {"id": 1, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "A.alt"}}}
← {"id": 1, "ok": true, "result": {"name": "A.alt"}}
← {"id": 1, "ok": false, "error": "glyph `A.alt` already exists"}
```

The shapes are the sibling Crafting Apps'. There is no default: the app listens only when started with `--control`, or for agents
when the person lets them in ([Agents in the open window](#agents-in-the-open-window)). The conventional
port is **7985** (the siblings use 7979), so one agent can drive two apps. If the app logs that it could not bind the port, another program holds
it: pick another, or your requests reach that program.

**Only requests are read.** A line must be a JSON object with a string `method` (`id` and
`params` are optional; blank lines are skipped). Anything else gets one error reply and the
server closes the connection: text that is not JSON, an array or a number, an object without
`method`, bytes that are not UTF-8, a line longer than 4 MiB. A web page's cross-origin request to
the port is therefore rejected at its first line and its body never runs. At most 16 connections
are served at once. There is no authentication: enable the port only while you use it.

Requests are answered on the UI thread between frames, exactly as a click would be. A bug inside a
request becomes an error reply; the app keeps running.

A request can have two more keys beside `method`:

- `progress: true`: while an `engine.execute` command that reports progress runs, lines
  `{"id": …, "progress": {"done", "total", "message"}}` come before the reply, at most one every
  100 ms and 1,000 in all. The commands are those `docs/mcp.md` lists.
- `cancelKey`: a string of at most 128 bytes that no other running request has.
  `control.cancel {key}`, sent on another connection, cancels the request: one that waits does not
  run, and an `engine.execute` command stops at its next step and changes nothing (`ok: false`, error
  `cancelled`). The reply is `{cancelled}`: `false` when no request has the key or it has finished.
  `control.cancel` is answered at once, also while the window is busy.

Transport: `crates/ui/src/control/server.rs`, given its listener by the desktop app. Dispatch:
`crates/ui/src/control/mod.rs`. `ui.screenshot` needs the window, so the reply waits until the
next frame is captured.

## Confining file access

```sh
glyphcraft --control 7985 --automation-read-root /work/fonts --automation-write-root /work/fonts/build
```

`--automation-read-root <dir>` and `--automation-write-root <dir>` confine the files that control
requests read and write. They are the same flags as `glyphcraft-cli mcp` takes, and also come as
`--flag=<dir>` or as the variables `GLYPHCRAFT_AUTOMATION_READ_ROOT` and
`GLYPHCRAFT_AUTOMATION_WRITE_ROOT` (a flag replaces its variable).

No file outside the roots is read or written because of a request, whichever way it comes about: a
command, a click, or a question the click answers. The app asks the roots where it opens the file.
The roots are a check inside the app and no sandbox: for a client you do not trust, also run the app
as a user, or in a container, that can reach only those files.

- Every file an engine command of a request reads (open, import, a source's linked files, images,
  feature includes…) must lie inside the read root. Every file it writes (save, export, also
  `ui.render` and `ui.screenshot` with `path`) must lie inside the write root. Anything else is an
  ordinary error reply that names the root. A feature include outside the read root gives the reply
  of a missing file.
- A root left out grants none of its access. Without either flag nothing is confined.
- Each root must be an existing folder, or the app does not start. Each flag is given once.
  Without `--control` the flags are ignored.
- Paths are made absolute against the app's working directory and their links are followed (for
  a file that does not exist yet, its nearest existing folder's). They are compared with the root
  by whole folder names, ignoring case on Windows. `..` below a missing folder, a link that leads
  nowhere and Windows device names are refused.
- Macros, recent documents and URLs (`script.run`, `file.openRecent`, `url.open`, `url.show`…) are
  refused while a root is set: the steps they run cannot be checked first. So is
  `app.recoverDocuments`, since the copies of unsaved work lie outside the roots. `recovery` of `ui.inspect` leaves out
  the copy of a font whose file lies outside; one of work that was never saved is listed.
- While a root is set, a request cannot set the list of extension indexes, since the app reads it and
  installs from it by itself, nor choose the autohinter program, nor turn on External Preview or
  Test Install for agents.
- What a request begins stays its own after the reply: the answer to a question, the save on closing
  or quitting, an export, a test install or a comparison that runs on. Whatever the window does next
  is confined too, until the person at the keyboard presses, types or drops something. Requests that
  only read (`app.state`, `ui.inspect`, `ui.elements`, `events.list`, `ui.screenshot`…, and
  `engine.execute` of a command that `engine.commands` marks as a `query`) change nothing in this.
- The person at the keyboard is not confined: files opened from the command line, everything done
  with the mouse and keyboard, and the answer to a file window, also one that a request opened. Work
  the person began goes on as theirs while requests are carried. While a root is set, a request that arrives
  right after a press of the person's waits until that press has taken effect: a few frames, or about a
  quarter of a second in a window that is hidden or minimized, and longer while they go on typing.
  Requests that only read do not wait. The other way round, what the person does within a few frames
  of a request, or while its window input runs, counts as the request's: a save asked for with a button
  or in a menu of the window may be refused, and works when asked for again. A shortcut of the person's,
  and a choice in the Mac's menu bar, is theirs also then; a shortcut not right after a request that
  typed keys or held a modifier key. A window that is hidden cannot go on with the window input of a
  request: when the person acts meanwhile, what is left of it is dropped after about a quarter of a
  second, and the request fails with `input cancelled`.
- What the window works out by itself is the person's: previews, placed pictures, the check of feature code, what stops
  the files in Export and the results in Checks read linked files and included feature code wherever they lie, whoever
  acted last. Each of these results is kept for the one it was made for: a request compiles, previews and audits for
  itself, and finds nothing of the person's.
- An answer names a file or folder only when it lies inside the read root or the write root. Elsewhere the value is
  `null` (`path` of a document; its `title` stays), an entry of a list of paths is left out, and a message, also an error,
  ends where the path begins, with `(a path outside the folders this request may use)`. That holds for a path the request
  itself named too, and the reply is the same whether or not something is there. The font's own texts (feature code,
  notes, custom parameters, Font Info…) are given whole in the replies of the commands that read or write them, with the
  files they name, so that a request can write back what it read. `ui.inspect` shows them cut like any other text, and
  `script.readText` refuses a macro that names a file outside.
- What became of a file outside is not told either:
  - The recent documents (`file.recentDocuments`, `startWindow` of `ui.inspect`, `settings.get`, the menu) list only
    files inside. `settings.exportText` leaves out a setting that names one outside.
  - `file.changedOnDisk` leaves out a font of which any file lies outside, and `file.save` of such a font always needs
    `force`, without saying whether anything changed.
  - `file.listVersions` and `file.revertTo` are refused for a font whose file lies outside.
- How something the person did came out tells of the files too, also by a count or by there being an error at all. While a
  root is set, a request finds the same whatever it was:
  - `status` of `ui.inspect` and `app.state`, `places.said`, `warnings` of `openReport`, `why` of `fileQuestion` and
    `error` of `print` hold one fixed sentence. `print` has no `pages`, `font` and `making`.
  - `exportResults` is as before the first export, `file.exportResults` is refused, and its row in `ui.menu.list` is greyed
    out. The table viewer is empty, and `fontAudit` has no run.
  - `actions` has no preview, and neither the person's action set nor the scope that came with it: a set can come from a
    file. A request can neither change, run nor save that set.
  - `events.list` says which commands of the person's ran, without `ok` and `error`. An `error` event has the fixed
    sentence. That a font was saved shows in its `document` event and its title.

  A request still gets its own failures, in its reply.
- A dialog the person opened or changed is theirs: a request can cancel it, and neither set nor confirm it. `ui.text`,
  `ui.key` and `ui.set` are refused while it is open. `ui.dialog.inspect` gives its name and no fields. What the person
  enters in a dialog while a request's clicks or keys are still at work in the window is not taken: the dialog shows what it
  held and says so. A macro recording with a step of the person's cannot be stopped by a request, only dropped with `action` `cancel`.
- A text or value that a request typed or set stays the request's until the person changes that field, also after the client
  has gone. A preview, a list and the person's own OK, Run or Open then reach only the folders the request may use, and the
  message says which field to change. This holds in dialogs, in the questions a save asks, in the Actions window with its
  action set, for the text of a script and for the console line. Clearing the set makes it the person's again. A script that
  a request wrote does not run or save for the person before they change it. In a dialog opened with parameters that no field shows, the person opens the dialog again.
  A text that a request typed and did not enter is entered as its own when the person goes on elsewhere. Once the person
  types in the field, the whole text is theirs.
- While a root is set, a request installs no macro (`plugin.installFromFile` of a `.fcmacro` file, or one from an index): the
  person would run it as their own. A script module can be installed. An index that a request names, or gives the content of
  (`fetched`), lists no macros, and one
  that it types in the Extension Manager is not added before the person changes it.
- Two things a request can still see:
  - `ui.elements` and `ui.screenshot` show the window as the person sees it. The first leaves out paths outside, a
    picture does not. So a request can see the titles of open fonts, the names under Recent Files, and the text of an
    included file that is on screen. A path below a top folder of an unusual name (`/work/out`) stays where nothing marks
    the text as a path.
  - Glyphs a font has already taken in from a linked font (Import Font) belong to the open font, and are read like its
    others.
- A link in an open document that points outside the read root is treated as a missing file when
  a request reads it.

[MCP › Confining file access](mcp.md#confining-file-access) has the details of what each command
is checked for.

## Agents in the open window

The desktop app takes requests from agents once the person turns on Settings › AI Agents › Let AI Agents Use This
Window; it is off at the start. `glyphcraft-cli mcp` ([`mcp.md`](mcp.md)) and `glyphcraft-cli run --connect` do all of
what follows by themselves. A `--control` port the app was started with works beside it and is another thing.

**Connecting.** The app listens on `127.0.0.1`, on any free port, or on the one `agents.json` names. In its settings folder
it writes `agent-connection.json` (the port) and `agent-control.token` (a secret only the person's account can read). A
client signs in by a challenge, in which each side proves that it holds the token without sending it. Until then no request
is read. A file that a crashed window left is recognized, since nothing there can prove it. The protocol is the suite's: use
`craft_automation::client::ControlClient::connect_challenged`. A port that is taken is shown on the page and tried again
every five seconds. Once the switch is off no request is run; closing the app ends every connection. The switch is one for all apps that
share the settings folder: another one stops within a second, or at the next request when nothing moves in it. The settings
are in `agents.json` there. No command and no request changes them.

**Methods.** Agents work by commands.

| Method | Params | Result |
|---|---|---|
| `engine.execute` | `{command, params?}` | the command's own result, run on the font of the window in front. `app.quit` `{discard?}` ends the app |
| `engine.commands` | | every engine command with its params |
| `document.inspect` | | the open fonts |
| `agent.folders` | | `{read_folder, write_folder}` |
| `control.methods` | | these names |
| `ui.screenshot` | `{path?, window?}` | a picture of a window; `path` is inside the folder |

No agent clicks, types or reads the elements of the window: every other `ui.` and `app.` method is refused. Refused too
are the `dialog.` commands and a command that leaves a preview open.

**The person comes first.** A command that changes something is refused while a question about unsaved changes, a file
window, a save beside the window or a drag is open, and for two seconds after the person typed. `app.quit` is also refused
while Settings or a dialog is open. Without `discard` it is refused while a font has unsaved work; `file.close` is as well.
A quit that the app has not followed after two seconds is off.

**What an agent does not change.** Nothing kept in Settings, and nothing that is installed. The exceptions: the list of
recent fonts is kept; where the person turned on test installs from automation, `testInstall` and `file.removeTestInstalls`
work. What the app records of an agent's own command (the choices it exported with, say) is put back afterwards.

**Unsaved work** is not given up without `discard`. This covers anything that would throw away undone steps, clear the
undo history, or bring a font back to its file without writing it; accepting external changes
(`file.reviewExternalChanges`); `project.revertInstances` on a project with unsaved changes; and closing or quitting over
undone steps or over text typed in a field the person has not left.

**Links.** An agent adds no link to a file to a font or project and changes none, by any command: no linked picture, no include
in feature code or in a custom parameter that holds code, no Import Font or Import Master source, whether its row is on or
off. This holds for links inside the folder too, and for a Save As into another folder that would make a link lead
somewhere else. The person adds links. An agent can't open, import or copy from a font whose links lead outside the
folder. Nor does it write a file that includes one outside it (an absolute path there, or one that climbs with `..`),
unless the file at that place already has that include. Files a refused command already wrote stay; a refused batch
puts its files back.

Links are judged after every command, and after every step of a batch. Somebody who can already put symlinks into the
folder can swap a file for a link afterwards, and the window follows it.

**Files.** Requests are confined as under [Confining file access](#confining-file-access), to the folder on the page:
files are read from it and written to it. It is a whole path; with a part of a path no file is reached. The app's settings
folder is never written to, also when it lies inside. `agent.folders` gives it. What the app itself does with an open font
after a request (copies of unsaved work, the list of recent fonts, watching its files) is the app's own.

**Long calls.** A request gets one reply, within a minute, and `cancelKey` and `progress` are not read. For a command that may
take longer:

| Method | Params | Result |
|---|---|---|
| `call.start` | `{method, params?}` | `{call}`: starts it |
| `call.wait` | `{call}` | `{done: false, progress}` while it runs, else `{done: true, reply}`, once; `reply` is the whole reply line. It never waits: ask again after a pause |
| `call.cancel` | `{call}` | `{cancelled}`; `call.wait` still gives the reply |

They are answered while the window is busy. Every client that signed in can ask about every call: the token is one for all.
A call that says nothing for a minute, neither progress nor its end, is given up.
At most 64 are kept; one nobody asks about for five minutes is forgotten.

**Limits.** 16 connections; 1 MiB a request; 8 MiB a reply, so ask for a large screenshot with `path`. A request that no frame
takes up within two seconds fails and has not run: the window was busy, so send it again. What `call.start` names waits up to a
minute. A connection without a request for 30 seconds is closed: sign in again.

## Without a window

```sh
glyphcraft-cli control --listen 7985 --automation-read-root /work/fonts --automation-write-root /work/fonts/build
```

`glyphcraft-cli control` serves the same protocol over an engine session in the CLI process, with no window.
It answers `engine.execute`, `engine.queries`, `engine.commands`, `document.inspect`, `events.list`, `events.clear`,
`events.subscribe`, `events.unsubscribe` ([pushed events](#pushed-events)), the [live previews](#live-previews-without-a-window)
(`interaction.*`), `control.cancel`, `control.methods` and the [`edit.*` methods](#editing-without-a-window) (`edit.tool.select`,
`edit.tool.list`, `edit.pointer`, `edit.key`, `edit.selection`, `edit.command`), with the request keys, limits and replies described above: one JSON
object per line with a string `method`, lines of at most 4 MiB, 16 connections, `cancelKey` and `progress`.
A `ui.*` method answers that it needs the running app. The session starts with a new font; open files with
`file.open`. `--listen` takes a port (loopback) or an address; the default is 7985, so `mcp --connect` finds
it. `--read-only`, `--allow`, `--deny` and the two root flags are those of
[`mcp`](mcp.md#permissions) and apply to `engine.execute`, `engine.queries` and `engine.commands`. Requests run one at a time;
`control.cancel` on another connection stops a running command, as for the window. There is no
authentication. Code: `crates/mcp/src/control.rs`.

The session uses the app's settings folder, or the one `--settings-dir DIR` names (empty: settings stay in memory):
its settings, glyph data, groups, snippets, extension modules and macros. A setting a request changes is on disk before
the reply. The Modules and Macros folders are read again every 5 seconds. With `--recovery` the server copies unsaved
documents every 30 seconds while they change, and `app.recoverDocuments` lists what an earlier run left (refused while an automation root is set). A save of a UFO, a
`.glyphspackage` or a designspace first keeps such a copy too, and waits for it: a process that is killed while it saves leaves
old and new files in the folder. Without `--recovery`, and for the other commands of the command line tool, there is no copy. While
`sharing.enableExternalPreview` is on, External Preview shows the showing Edit View tab (else the text of tab `1`) to trusted devices
(`sharing.status`, `sharing.answerDevice`); a server started with an automation root never serves it. These services
are `crates/host`.

`engine.queries {queries: [{command, params?}]}` runs up to 64 read-only queries in one request, from one state, so
a panel reads everything it shows in one round trip: `{revision, document, results: [{ok: true, result} | {ok:
false, error}]}`, one result per query in order; `document` is the active document's index and `revision` its
revision. A command that changes something, an unknown id or a query the restrictions refuse fails in its own
result and the others still run. MCP's `run_queries` tool takes the same.

`control.methods` answers `{methods: [{name, params, result, headless: true}], names: [name], later: []}`: every
method the server answers, with its params and result in one line each as this page gives them, and `names`, the
bare names. A method the host adds beyond these has null `params` and `result`.

### Naming an open font

Commands that work on another open font (Compare Fonts, Overlay Fonts, Merge Fonts to Masters, Export with Profiles…)
take it by its reference: the text `document:` and the `id` that `document.inspect` gives, such as `document:12`. A
reference keeps meaning that font whatever is opened, closed or renamed, and is refused once the font was closed. A
title or the path the font was opened from is taken as well, and is refused with the candidates when two open fonts have
it; so is, where the command's params say `index`, the font's position in `document.inspect`, which moves when a font
before it is closed. Ids count from 1 in every session, so a macro and the log hold the path or title instead; a font
never saved is `Untitled` there, which in another session is whatever font has that title.

### Live previews without a window

A client previews a command the way a dialog or a drag does: the font changes on screen with each new value, and
only the last value becomes an undo step.

| Method | Params | Result |
|---|---|---|
| `interaction.begin` | `{label}` | starts an interaction on the active document; `label` names its undo step. One runs at a time |
| `interaction.preview` | `{command, params?}` | runs an editing command on the font as it was at `interaction.begin`, replacing the previous preview, with no undo step: `{result}`. A failed preview changes nothing. Undo, redo and commands that open, close or switch documents, write files or change the settings or the view cannot be previewed |
| `interaction.commit` | | ends it, keeping the last preview as one undo step: `{changed, result?}`; `changed` is false when the font ended as it began. A command whose preview left out a check that takes long runs once more with it: `result` is its reply then, and can name masters that stayed as they were |
| `interaction.cancel` | | ends it and puts the font back as it was at `interaction.begin`: `{cancelled}` |
| `interaction.state` | | `{running, label, document, revision, dialog}` |

Every reply also holds `running`, `label`, the active document's index (`document`) and `revision`, and the open
`dialog` (`{session, id, title, document}`, or null). The
revision changes with each preview, so a client knows to redraw. The restrictions check a preview's command as they
check `engine.execute`; a read-only server refuses every method but `interaction.state`. A connection that closes
while an interaction it began is running, a pointer drag included, or a dialog it opened is open, cancels it. MCP offers the same as the tools `interaction_begin`,
`interaction_preview`, `interaction_commit` and `interaction_cancel`, headless only.

### Dialogs without a window

`engine.execute` runs the engine's own dialogs. `dialog.open {dialog | command | after, params?, glyphs?}` answers the
fields, their values and a `session` number, and shows the first preview:

```json
{"id":1,"method":"engine.execute","params":{"command":"dialog.open","params":{"dialog":"dialog.transformations","glyphs":["A"]}}}
{"id":2,"method":"engine.execute","params":{"command":"dialog.set","params":{"session":1,"key":"scaleX","value":50}}}
{"id":3,"method":"engine.execute","params":{"command":"dialog.confirm","params":{"session":1}}}
```

`dialog.set` answers `{values, errors, preview?}`, `dialog.confirm` keeps the preview as one undo step, and
`dialog.cancel` puts the font back. While a dialog is open `interaction.begin`, `interaction.preview` and
`interaction.commit` are refused, and `interaction.cancel` closes it. A question that a confirmed dialog asks opens at
once, as `next` in the reply, and belongs to the connection that confirmed. A server with `--allow` or `--deny` checks
every command a dialog can run when it opens. In the running app `dialog.open` opens the window's dialog instead
([Dialogs](#dialogs)).

## Methods today

| Method | Params | Result |
|---|---|---|
| `engine.execute` | `{command, params?}` | runs any engine or UI command; the command's own result. The steps of a `command.batch`, macro, action set, macro text or script module, and the `commands` of `font.addVariation`, are engine commands only. A run with a step that the window runs itself is refused before its first step, also when the step stands in a batch or macro among the steps, and the error names the step; send that one by itself. These are `view.selectMaster`, `layers.select`, `view.newTab`, `path.editBackground`, `preview.setInstance` and the other settings of the previews, `tabs.list`, `view.getDisplayOptions`, any UI command but the on/off switches and the sample strings, and every command that works on the tab that shows because its parameters name none: `editView.insertText`, `editView.pasteText`, `editView.layout`, `kerning.setMode` and the others that take a `tab`, sent without it, and `preview.line` and `preview.render` without the text (`text`, `glyphs`) or without what it is drawn in (`master`, `instance`, `location` …). By themselves these get the window's tab, with its text, master, layers, features and previews. Four are refused by themselves too, with the reason: `editView.pointer` and `editView.key` (send `ui.pointer` and `ui.key`), `editView.storeDisplayStrings` without `tabs` (the window stores its tabs' texts as it saves) and `editView.openDisplayStrings` (the window opens them with their file). With a `tab` the text commands work on a text that the engine keeps under that name and the window does not show, as they do by themselves. The `window:…` ids in their replies are the window's own tabs: by itself a text command takes that of the tab that shows and is refused for another, and in a run such a step is refused. A step that only shows as the run goes on (an earlier step's result names it, an earlier step writes the macro, or a script module inside the run gives it) is refused at its turn, and the run is undone |
| `engine.commands` | `{pattern?, detail?}` | `{commands: [{id, label, menu, shortcut, params, query, enabled, disabled_reason?}]}`; UI commands carry `ui: true`. With `detail: true` each entry also has `paramKeys: [{name, optional, type, alternative?, choices?, default?}]` (`alternative: true`: a call gives one of the keys the doc joins with `|` or `or`), `resultKeys: [{name, optional}]` and `inputSchema` (JSON Schema, draft 2020-12; `required` lists the keys without `?` that have no alternative, `additionalProperties` is true) |
| `agent.folders` | | `{read_folder, write_folder}`: where requests open and save files, `null` for a folder there is not; `unrestricted: true` and a `note` when they are not confined |
| `document.inspect` | | `{documents: [{index, id, active, title, path, modified, revision, familyName, glyphs, masters, undo, redo, undoCount, redoCount, canUndo, canRedo, viewOnly, format, face}], active, interaction: {label, document} \| null, dialog: {session, id, title, document} \| null, projects, activeProject}`: `id` is the `document` of the events, and `document:<id>` the reference that commands take ([Naming an open font](#naming-an-open-font)); `format` is `glyphcraft`, `glyphs`, `glyphspackage`, `ufo`, `ufoz`, `designspace` or `binary` (as `file.open` gives it); `undo` and `redo` hold at most the newest 100 labels, `undoCount` and `redoCount` the full numbers of steps (`edit.history` lists more); `viewOnly` is true when Save has no format to write back (a compiled font); `face` is the collection member a document was opened from, else null; `interaction` is the running live preview or drag; `projects` and `activeProject` are `project.list`'s `projects` and `active` |
| `ui.inspect` | | the UI state: `selected_glyphs`, `tabs` (each `{id, glyphs, edited, view: {scale, center}, selection, focus, selection_glyph}`: `selection` and the path `focus` belong to the glyph `selection_glyph`), `active_tab` (an index into `tabs`; `null` while Font View shows), `editing` (the edited glyph's name), `closed_tabs`, `display` (the View toggles), `show_palette`, `canvas_size`, `status`, `closing` (the question on closing: `{open, document: title, remaining: n, saving, quitting}`), `pendingInput` (window input events not yet drawn), `windows` (the app's OS windows with their rects in main-window points; see [Window input](#window-input)) |
| `ui.menu.list` | | the menu tree: `[{title, items: [{command, params?, label, path, shortcut, enabled, disabled_reason?, checked?, alternate?, alternateOf?}]}]`. `params` is there for a row that gives its command some: pass it on to `ui.menu.invoke`. A row with an Option alternate names its command in `alternate`; the alternate follows as an item of its own, with `alternateOf` naming the row: what the row reads and runs while Alt is held |
| `ui.menu.invoke` | `{command, params?}` | runs a menu item as a click on it does, and returns the command's result: a command with a dialog fired without parameters opens the dialog on the selection and returns `{dialog}`; Close and Quit with unsaved work ask about it and return null; the follow-up question its result asks (a pasted outline outside the glyph, imported files without a glyph) opens as a dialog; an Option alternate (`alternateOf` in `ui.menu.list`) is invoked by its own id, as a click with Alt held; an id that is in no menu is an error |
| `ui.screenshot` | `{path?, window?}` | captures a window as PNG, written to `path` or returned as base64 `png`; `{width, height, pixelsPerPoint, path?, png?}`. Sizes are in pixels. The reply comes after the next frame is drawn. The image is the main window only: dialogs and panels in OS windows of their own are not in it. `window` captures one of those instead, by its name from `windows` of `ui.inspect`. Headless hosts (tests, MCP) answer with an error |
| `ui.render` | `{path?, glyphs?, text?, master?, layer?, layers?, instance?, location?, features?, script?, language?, direction?, color?, palette?, showNodes?, invert?, compare?, size?, scale?}` | draws glyphs without a window, black on white, through the engine's `preview.render`, or `preview.compare` with `compare`, and answers with that command's reply: `{width, height, glyphs, master?, warnings, …, path?, png?}`. `glyphs` names them (at most 1,000), `text` maps characters to glyphs; neither: the shown glyph, or in a comparison the changed ones. `master` (an id or name) defaults to the master the window draws in; `instance`, `location` (`{axis tag: internal value}`) and `layer` (of the one glyph named) are drawn instead of it, and `layers` picks the layers of single glyphs. `features`, `script` and `language` shape the line; `color` draws colour layers in `palette`; `showNodes` marks nodes and handles. `compare: {revision}` or `{steps}` draws each glyph as it was then in red under as it is in blue. `size` is pixels per em (default 256), `scale` pixels per font unit instead. The same request gives the same bytes |
| `ui.tool.select` | `{tool}` | makes a pointer tool active (the command `tool.select`): `{tool, previous}`. A gesture in progress is cancelled |
| `ui.tool.list` | | the pointer tools (the command `tool.list`): `{active, tools: [{id, label, shortcut, group}]}` |
| `ui.pointer` | `{events: [{kind, x, y, space?, mods?}]}` | drives the active tool like the mouse; see below |
| `ui.key` | `{key, shift?, alt?, cmd?, ctrl?, action?}` | a key as the keyboard gives it; see below |
| `ui.text` | `{text}` | types as the keyboard does, at most 4,096 characters: into the open dialog's field that has the keyboard, else into the text field that has it, in the window that has the keyboard (a floating panel's OS window after a `ui.click` in it), at the next frame (`{field: true}`); else nothing while a dialog waits for an answer (`{typed: false, dialog: true}`); else, in text mode, into the tab's text at the cursor (`{typed: true}`); otherwise it types nothing (`{typed: false}`) |
| `ui.dialog.inspect` | | the open dialog: `{open, dialog, title, command, mode: "preview" \| "runOnOk", message, tabs, fields: [{id, label, kind, value, focused, min?, max?, choices?, labels?, default, doc}], editing, params, error, actions, buttons, captions: {ok, cancel}, canChooseFolder}`; a dialog with a third button lists its id in `buttons` (`["ok", "replace", "cancel"]`) and its caption in `captions`; `{open: false}` when none is. `tabs` (`[{id, tab, label, active}]`) and `actions` (`[{id, label, command}]`) are `null` when the dialog has none |
| `ui.dialog.set` | `{field, value}` | gives a field of the open dialog a value and previews it; a number field also takes text. The `ui.dialog.inspect` reply |
| `ui.dialog.confirm` | | OK: the preview becomes one undo step, `{confirmed, changed, command, params, result?}`, with `result` as for `interaction.commit`; in a `runOnOk` dialog the command runs once, `{confirmed, command, params, result}`, and a failure keeps the dialog open |
| `ui.dialog.cancel` | | Cancel: the font as it was when the dialog opened; `{cancelled}` |
| `ui.dialog.click` | `{id}` | the same as `ui.click {id}` |
| `ui.dialog.key` | `{key, shift?}` | a key for the open dialog (`Return`, `Escape`, `Tab`, `ArrowUp`, `ArrowDown`) as `ui.key` gives it: `{handled, open, error?}`; `handled` is false for any other key or with no dialog open |
| `ui.dialog.text` | `{text}` | types into the dialog field that has the keyboard, as `ui.text` does: `{field}`, false when none has it |
| `ui.click` | `{id}` | presses a control of the open dialog: `ok`, `cancel`, a third button by its id (`replace`, `decompose`), a tab by its dialog id (shows that tab), an action by its id (runs it: `{action, command, text, result}`; `text` also goes to the system clipboard), or a field by its key (a checkbox or lock toggles; a number field takes the keyboard, its text selected, for `ui.text` and `ui.key`; a folder field opens the folder chooser, or without one takes the keyboard) |
| `ui.click` | `{x, y, button?, count?, mods?}` | a mouse click at a window point; see [Window input](#window-input) |
| `ui.click` | `{element, button?, count?, mods?}` | a mouse click in the middle of what shows of an element; see [Elements](#elements) |
| `ui.elements` | `{prefix?, role?, window?, offset?, limit?}` | the elements of the windows: `{elements, total, truncated}`; see [Elements](#elements) |
| `ui.drag` | `{x, y, toX, toY, steps?, count?, button?, mods?}` | press, move in steps, release; see [Window input](#window-input) |
| `ui.move` | `{x, y}` | the pointer moves to a window point (hover) |
| `ui.wheel` | `{x, y, dy?, dx?, unit?, mods?}` | a wheel turn over a window point |
| `ui.set` | `{key: bool, …}` | turns view switches on or off with their menu commands; see [View switches](#view-switches) |
| `ui.set` | `{element, value}` | sets an element; see [Elements](#elements) |
| `ui.resize` | `{width, height}` | the window's inner size in points, width 640 to 16,384 and height 400 to 16,384, at the next frame. A size larger than the monitor, or than the graphics device can draw (8,192 points at most), is clamped; `{width, height, clamped}` has the size asked of the window |
| `ui.focus` | | brings the window to the front with the keyboard, at the next frame; `{focus: true}` |
| `ui.contextMenu.list` | `{x?, y?, space?}` | the open canvas context menu: `{open, glyph, screen, at, hit, sections: [{context, items: [{command, label, enabled, disabled_reason?, checked?, alternate?, choices?: [{value, label, checked}]}]}]}`; `{open: false}` when none is. With `x` and `y` it first opens the menu there, as a right-click does (`space` as in `ui.pointer`, default `font`); that is refused while a tool is dragging, a dialog is open or the canvas has not been drawn yet |
| `ui.contextMenu.invoke` | `{command, value?}` | runs an item of the open canvas context menu as a click on it does, and closes the menu; the item's result. A submenu item (one `ui.contextMenu.list` shows with `choices`) needs `value`, one of its choices' values; a plain item takes none. The item is checked as the menu would show it now: a disabled or missing item is refused and the menu stays open; a menu whose tab, glyph, layer or side changed, or that a dialog covers, closes and the request is refused. Refused while the question about unsaved changes is open |
| `ui.times` | `{on?, with?}` | where the time of the frames goes. `on: true` starts measuring afresh, `on: false` stops: `{measuring}`. Without `on`, what was measured in the last 600 frames that drew the main window: `{measuring, frames, graphics?: {backend, adapter}, whole, rest, parts: [{part, runs, medianMs, p95Ms, maxMs}]}`. `whole` is all the work of the window's thread on a frame, painting included and waiting for the screen left out; `rest` is what of it no part covers, mostly the painting; both are `{medianMs, p95Ms, maxMs}`. `runs` is how often a part ran in a frame, the middle one of the frames: `window` runs twice when the window is laid out twice. A part inside another one is named `outer/inner` and counted in both. `with` keeps only the frames in which that part ran, such as `commands/messages/tool/preview` for a drag on the canvas |
| `ui.wait` | `{frames?, idle?, timeoutMs?}` | the reply waits until `frames` frames (at most 3,600) have been drawn, or until the window is idle, or both: `{frames, idle, timedOut, elapsedMs}`. Without `frames` it waits for idle; with `frames` alone only for the frames. Idle means no window input queued or running, no screenshot or input reply waiting, and at least two frames drawn since the request, so what the request before it fired has been applied and drawn. `timeoutMs` (default 5,000, at most 30,000) ends the wait with `timedOut: true`. Headless hosts answer with an error |
| `control.cancel` | `{key}` | cancels the request with that `cancelKey`: `{cancelled}`; see the top of this page. Headless hosts answer with an error |
| `events.list` | `{since?}` | what happened, oldest first: `{events: [{seq, kind, …}], last, dropped}`; see [Events](#events). The window reads only `since`; the headless server and MCP also take `kinds`, `document` and `limit` |
| `events.clear` | | empties the event ring: `{cleared}`. Sequence numbers keep counting |
| `control.methods` | | this table |

`ui.inspect` answers with camelCase keys. Beside the active pointer tool (`tool`), `glyph`,
`panels`, `canvas`, `status`, `tabs`, `activeTab`, `editText` and the panels' own keys, it reports:

| Key | Holds |
|---|---|
| `display` | the View toggles, by the names above: `nodes`, `nodesInBackground`, `extraNodes`, `pathDirection`, `metrics`, `metricsNames`, `alignmentZones`, `info`, `background`, `guides`, `boundingBox`, `annotations`, `fillPreview`, `anchors`, `groupMembers`, `hints`, `masterCompatibility`, `keepLayerSelectionInSync`, `showImage` |
| `switches` | every menu row that turns something on or off, by command id, and whether it is on (the row's check mark) |
| `selectedGlyphs` | Font View's selection, in the order it was made |
| `editing` | the edited glyph while an Edit View tab shows, else `null` |
| `placed` | what is open inside a letter, in place or alone: `{in, path, glyph, by}`, the letter, the way to the copy as `{shape: index}` or `{hint: index}` for each level, the glyph that is edited, and the affine (6 numbers) from its units to the letter's, which only moves a glyph that shows alone; else `null` |
| `interaction` | the label of the interaction in progress (a drag, a previewing dialog), else `null` |
| `dialog` | the open form dialog's id, else `null`; `ui.dialog.inspect` has its fields |
| `transform` | the Transformations panel's settings, as `transform.getSettings` returns them |
| `fontView` | Font View's state, as `fontView.getState` returns it |

Five read-only commands return the same state through `engine.execute`: `editView.getText` (the `editText` reply),
`editView.getFeatures` (the Features menu), `fontView.getState`, `transform.getSettings` and `view.getDisplayOptions`
(every edit view switch, `metricsBeamY` and `guideOpacity`, which a session without a window answers too, with the
window's showing tab, zoom, centre, `palette`, `direction` and `previewFeatures`). They change nothing, and
answer for the window by themselves only: as steps of a batch or macro they are refused.

### Pointer and keys

`ui.pointer` runs its events in order through the same path as the mouse: the active tool turns
them into commands, a drag is one interaction (one undo step), and the tab's selection follows.
Every event is checked before the first one runs.

| Field | Values |
|---|---|
| `kind` | `down`, `drag`, `up`, `move` (hover), `doubleclick` (send it after the two clicks' `down` and `up`) |
| `x`, `y` | the position |
| `space` | `font` (default): font units of the edited glyph; in text mode, font units of the laid-out text (the first line's baseline at y = 0, its start at x = 0). `screen`: window points, as the mouse reports them |
| `mods` | modifier names held: `shift`, `alt`, `cmd`, `ctrl`. `cmd` is Command on a Mac and Control elsewhere; `ctrl` is the key that suspends snapping |

At most 10,000 events per request. The reply is `{tool, busy, interaction, selection, overlays,
errors}`: `busy` is true while a gesture is unfinished (send its `up`), `overlays` lists what the
canvas draws for the tool (marquee, snapping lines, hover), `errors` the messages of commands that
failed. Use `space: "screen"` with the Hand tool: it scrolls by the pointer's movement on screen.

`ui.key` resolves a key as the keyboard does: first the user's shortcuts of macros and filter modules, which run on
the selection as their menu rows do, then the Edit View keys of the tools (tool letters
`V` Select, `Shift+V` Lasso Select, then Select All Layers, `P` Draw, `B` Pencil, `F` Primitives, `H` Hand, `Z` Zoom,
`E` Erase, `Shift+E` Knife, `R` Rotate, `S` Scale, `L` Measurement, `A` Annotation; a letter shared by several
tools keeps the one in use, else picks the one used last, and `Shift` with it steps to the next; `Space` held for the Hand tool; arrows with the font's increments;
`Return`, `Delete`, `Tab`, `Escape`), then the menu shortcuts. `key` is a character or a name:
`ArrowLeft`, `Return`, `Delete`, `Backspace`, `Tab`, `Escape`, `Space`. `action` is `tap`
(default: press and release), `press` or `release`; hold `Space` with `press`, send pointer
events, then `release`. The reply is the `ui.pointer` reply plus `handled` (whether anything
took the key), and `command` and `result` (or `error`) when a menu shortcut ran. A shortcut
whose command has a dialog opens it, as the keyboard does: `result` is then the
`ui.dialog.inspect` reply. Other shortcuts act on the selection (Font View's selected glyphs, or
Edit View's edited glyph and selection). A shortcut works only where its command's `when` says
(`commands.list`): one for `editView`, `textMode` or a tool (`tool:trueTypeInstructor`) does not
fire while Font View shows, and a tool's one only while that tool is current; the keyboard follows
the same rule. While Font View shows, the tools take no key: the arrows, `Home` and `End`
(alone or with `Shift`) and `Return`, `Delete` and `Backspace` go to the window as the keyboard
sends them, so the grid or list that has the keyboard (after a `ui.click` on a cell) moves the
selection, opens it or asks to remove it; the reply is `{queued, handled: true, fontView: true}`.
A character no shortcut there takes (a letter with no `cmd`, `ctrl` or `alt`) is typed into the
window the same way, and the grid or list that has the keyboard selects the first glyph whose
name starts with what was typed (type-ahead); with nothing focused it does nothing. Every other
key goes on to the menu shortcuts. While a context menu is open (the canvas menu or Font View's
glyph menu), every key goes to the window that has the keyboard as the keyboard sends it, and the
menu takes it as it takes the keyboard's (`Escape` closes it). The reply is `{queued, handled: true, contextMenu: true}`.
While a text field has the keyboard (a panel's field or the macro editor, after a `ui.click` on
it, in the main window or a floating panel's OS window), every key goes to that field's window the
same way, before the tools and Font View: the
arrows move the caret, `shift` with them selects, and a character with no `cmd`, `ctrl` or `alt`
is typed. The reply is `{queued, handled, field: true}`; a shortcut a key fires there is not named
in it. `ui.text` types into such a field too (`{field: true}`). While a modal dialog shows over the
window (About GlyphCraft, Settings, …) and no field of it has the keyboard, every key goes to the
window the same way, and the dialog takes it as it takes the keyboard's: `Escape` closes it. The
reply is `{queued, handled: true, dialog: true}`. A form dialog (`ui.dialog.inspect`) takes its own
keys first, as below.
While the window with places shows (`docs/ui-places.md`), every key goes to the window as the keyboard sends it,
except in Edit while one draws, whose canvas takes the tools' keys as above: `{queued, handled: true, places: true}`.
`ui.inspect` then has `places`: what stands where, the arrangement (`window`; `states` has for each place how it looks,
with the texts and other work it holds), and in `passes` how long the last 600 passes took, with the newest 200 one by one
in `newestMs`.

In text mode (the Text tool), `ui.key` and `ui.text` type into the tab's text at the cursor, as
the keyboard does: characters, `Space`, `Return`, `Backspace`, `Delete` and the arrows (with
`Shift` to select); `Home` and `End` step to the previous and next glyph of the font; `Escape`
leaves text mode. The spacing and kerning shortcuts act on the glyphs at the cursor in the
tab's master. A character with `cmd` or `ctrl` goes to the menu shortcuts; `Cmd+A`, and
`ui.menu.invoke` of `edit.copy`, `edit.cut` and `edit.selectAll`, act on the text.

### Editing without a window

A headless session drives the pointer tools with its own methods, not registry commands (window and view
state have no commands there). They run the same toolbox on the same scene as `ui.pointer` and `ui.key`,
against an engine session, so a gesture and the command it stands for give the same font.

| Method | Params | Reply |
|---|---|---|
| `edit.tool.select` | `{tool}` | the state below, and `previous` (the tool before); a gesture in progress is cancelled |
| `edit.tool.list` | `{}` | `{active, tools: [{id, label, shortcut, group}]}` |
| `edit.pointer` | `{events: [{kind, x, y, mods?, time?}], view?}`, at most 10,000, positions in font units of the edited glyph, `time` in milliseconds from any fixed start (`snapping.suggestActivation` measures with it) | the state below |
| `edit.key` | `{key, mods?, shift?, alt?, cmd?, ctrl?, action?, menuShortcuts?, view?}` as `ui.key`; with `menuShortcuts: true` a pressed key no tool takes runs the command whose shortcut it is in the edit view (`shortcuts.resolve` with the current tool and `place: editView`, or `textMode` with the Text tool), with the selection's targets | the state, `handled`, and `command`: the command a menu shortcut ran, else `null` |
| `edit.selection` | `{glyph?, layer?, master?, side?, selection?, clear?, options?, view?}` | the state |
| `edit.command` | `{id, params?}`, a selection or path focus command | the state |

The window's selection and path focus commands work here too: `edit.selectAll` (the second time it adds anchors and
components), `edit.deselectAll`, `edit.invertSelection`, `selection.selectNext` and `selectPrevious`,
`selection.set` (`mode`: `replace`, `add`, `remove`, `toggle`), `selection.selectInRegion` (`rect` with `angle`, or
`polygon`; `nodesOnly`, `components`), `edit.recallSelection` (`name`), `annotation.selectAll`,
`path.focusOnSelectedPath` (`shapes`) and `path.clearFocusOnPaths`. They take the window's parameters and refuse with
its messages. `edit.command` runs them by id; tool keys (`Tab`, the Annotation tool's `Cmd+A`) and `edit.key` with
`menuShortcuts` (`Cmd+A`, `Cmd+Alt+A`, `Cmd+Alt+Shift+I`) reach them too. None changes the font, so a restricted
server allows `edit.command`. `engine.execute` does not know these ids. The state's `focus` lists the focused shapes
(null when there is no focus); focus ends when the edited glyph, layer or side changes.

`edit.selection` names what is edited: the glyph, its layer (default the glyph's layer of the master), the master and
`side` (`foreground`, `background`). While none was named, the tools edit what the showing Edit View tab edits
(`tabs.list`), or the font's first glyph with no tab; `glyph: null` goes back to that. `selection` replaces the
selection with the addresses the layer has (`points: [[shape, node]]`, `shapes`, `anchors`, `guides`,
`annotations`); `clear: true` empties it. Naming another glyph, layer or side empties the selection and ends a
gesture. Without parameters it reads the state.

`options` sets what the tools read of the view; the ones not named stay. `lockOutline`, `tunniLines`, `boundingBox`,
`showHints`, `showImage`, `masterCompatibility` and the four of `suggest` follow the session's view switches
(`view.lockOutline` and the rest of `view.getDisplayOptions`) until one is given here: true or false holds for these
tools alone, and null follows the session again. `lockOutline`, `tunniLines` and `boundingBox` are off in a new session. `reference` is the
point placed for the Rotate and Scale tools, `[x, y]` in font units, or null; it is the session's, the same value as
`transform.setOrigin`'s `point`, and giving it makes it the origin. Those tools go about the session's origin, whatever its mode. `ttDirection` is `vertical` or
`horizontal`, the TrueType Instructor's direction; it and `hoiAxis` follow the session (`hint.tt.toggleDirection`,
`hoi.selectAxis`) until one is given here, and null follows it again. `showImage` (true at the start) is View › Show Image: while it is
off, a placed image takes presses only on a side with no paths and no components. `masterCompatibility` (false at
the start) is View › Show Master Compatibility: while it is on, the line ends of the layers beside the edited one
can be dragged. `slide` (false at the start) makes an arrow key slide the one selected on-curve node along its
outline with `path.slideNode`, by the font's increments (plain, Shift, Cmd): Right and Up forward, Left and Down
back. With Alt or Ctrl, a locked node or any other selection, the arrows move as usual. `showHints` (false at the start) puts the layer's PostScript hint
marks in the scene; `hoiAxis` is the axis tag the Higher-Order Interpolation tool works along (the first axis while none is chosen or
for an unknown tag), whose picked knobs the state lists in `hoiPicks`. `suggest` is an object of true/false switches, `handles`, `lines`,
`distance` and `stems` (all off at the start; the ones not named stay), the View menu's Suggest switches: with them on,
dragged points snap to the suggestions as in the window, `stems` to the stem widths the master declares for the glyph
and `distance` to the master's `suggestDistance`. With `lockOutline` on, the tools' edits of paths, nodes and
components are dropped and `errors` says so; commands run by name (`engine.execute`) still edit. `tunniLines` lets
a drag on a Tunni line or point act, `boundingBox` makes the selection's knobs take presses. The state reports them
in `options`.

`view` is the canvas camera, kept for later requests: `scale` (screen points per font unit, 1 at the start),
`origin` (`[x, y]`, where the font origin sits on screen), `size` (`[width, height]` of the canvas in screen points;
the Zoom tool's rectangle needs it, and without it that zoom does nothing) and `display` (the same switches as
`options`). The tools measure their hit distance (6 points), snap distance (4 points) and drag threshold (3 points)
on screen at that scale. A click with the Rotate or Scale tool places the reference point (`options.reference`) and
makes it the origin, as in the window.

Before the tool, the pointer reaches the edited side's placed image and the gradient knobs of selected full-colour
paths, as in the window: a Select-tool press on a knob drags it (`attributes.setGradientPosition`); a press on the
image where no other object lies selects it alone and a drag moves it; with Show Bounding Box on, its knobs scale it
and `Ctrl+Alt` on a knob crops it; the Rotate and Scale tools turn and scale a selected image; arrows and `Delete`
move and remove it (`image: true`). `imageSelected` in the state says the image is selected. With
`masterCompatibility` on and the Select tool, a line end dragged onto another shape's end of the same layer (within
3 end radii, 3.5 points each) runs `glyph.swapShapes` there; `Escape` ends the drag. With the TrueType Instructor, a
click on a badge of the current direction selects its instruction (`Shift` toggles), a badge dropped on a node or
handle runs `hint.tt.moveInstruction`, and `Delete` runs `hint.tt.deleteInstructions` on the selected ones;
`instructions` in the state lists them.

The Select All Layers tool (`selectAllLayers`) is the Select tool with its edits made on every layer of the glyph that
has the edited layer's shapes and node types. With it, `layers` in the state is `{matched: [layer id], skipped:
[{layer, reason}]}`: the layers its edits reach, and the master and intermediate layers left alone because they are
drawn differently. It is null with any other tool. `layer.displayAllLayers {glyph, layer, side, points}` gives the
outlines and colours to draw and where the selected points lie on each layer.

The state is `{tool, busy, interaction, target: {glyph, layer, side}, selection, overlays, options, hoiPicks,
imageSelected, instructions, layers, view, status, dialog, errors}` as for `ui.pointer`, plus the `target`. `status` is what the window would show in its status
bar after the request (Lock Outline refusing an edit, the layers Select All Layers left alone), else null. `dialog` is a dialog a tool opened or asked for, else
null: a double-click on a guide opens Guide Properties and gives `dialog.open`'s reply, with its `session`;
a Primitives click gives `{id: "dialog.primitiveMeasurements", command, params, defaults}`, and the caller runs
`command` (`path.addRectangle` or `path.addEllipse`) with `params` plus the `width` and `height` it asked for
(`defaults` are the dialog's opening values). A drag is one interaction: one undo step when it ends, and `Escape` or another
tool puts the font and the selection back as they were. A command a tool runs without parameters takes the
selection's targets, as a shortcut does in the window (`Delete` removes the selected points).

Smart-component handles and sizes, PostScript-hint marks (with `showHints`) and interpolation knobs (with the Higher-Order Interpolation tool current) are in the scene as the window has them. A hint mark stands 18 points to the left of the glyph's origin (horizontal hints) or 18 points below the master's descender (vertical hints), so a drag on it starts at that point. Not available
headless: the parallel outlines Suggest Distance draws, and text mode. Code:
`crates/editing/src/driver.rs` (`ToolSession::call`).

### Window input

`ui.click {x, y}`, `ui.drag`, `ui.wheel` and `ui.move` act on the window as the mouse does. They
reach every widget: Font View cells and list rows, panel fields and lists, the tab strip, menus,
and the canvas, where a right-click (`button: "right"`) opens the context menu that
`ui.contextMenu.list` reads. `ui.pointer` stays the way to drive a tool in font units.

| Field | Values |
|---|---|
| `x`, `y` (`toX`, `toY`) | main-window points from the top left, as `ui.screenshot` divided by `pixelsPerPoint` shows them; at most 100,000 either way. The desktop around the main window uses the same origin and unit, so a point over a floating panel's OS window reaches that window (see below) |
| `button` | `left` (default), `right`, `middle` |
| `count` | clicks, 1 (default) to 16; `2` is a double click. On a drag the extra clicks come at the end point |
| `steps` | moves of a drag between press and release, 1 to 256 (default 8) |
| `dy`, `dx` | wheel notches: `dy` up (+) or down (−), `dx` right (+) or left (−); at most 100 each. `unit: "point"` makes them points |
| `mods` | as in `ui.pointer`; the flags `shift`, `alt`, `cmd` and `ctrl` (true) add to it |

Panels floating in OS windows of their own (Font Info, the Bitmap Glyph Editor, Space Center, …)
are palettes above the main window. A point inside one of them goes to that window, at the same
place on the desktop; every other point goes to the main window. `ui.inspect` lists the windows
under `windows`: `[{window, rect: [x0, y0, x1, y1], focused}]`, the main window first as `main`,
each `rect` the window's inside in main-window points, so the centre of a control at (cx, cy) in a
floating window is at (x0 + cx, y0 + cy). A drag stays in the window its press lands in, as a held
mouse button does. A click or drag gives its window the keyboard, as a click on the desktop does, so
`ui.text` and `ui.key` then reach the field it focused; nothing is asked of the system for a click
in the main window while no window of the app has the keyboard. Where the main window does not
report its place on the desktop (Wayland), panels float inside it and every point is the main
window's.

The reply is `{queued, pending, window}`: the events this request added, the events not yet drawn
in all, and the window they went to (`main` or the id `ui.inspect` lists). The events are handed to the window one per drawn frame (each press and release after a move
to its position), so egui sees hover, clicks, double clicks and drags as it does from a mouse.
While the window is minimized or hidden no event is handed out. `ui.inspect` reports the count as
`pendingInput`; once it is 0 the last event has been drawn and the commands it ran are done, so
read the result then. The modifiers a request names are held for the frames its input spans,
from the press through every move to the release; the keyboard's own come back after. Off the
Mac, `cmd` and `ctrl` both hold the Control key, as the keyboard reports it.

The input still waiting is dropped when the person presses a mouse button or a key in the window,
and when the question about unsaved changes opens other than from the agent's own window input
(the person closes the window or quits).

Limits, as in the sibling apps: at most 256 `steps` and 16 `count`; 1,024 events waiting across
all requests. A request that breaks a limit, or does not fit in the queue, is refused whole
before any of its events is queued; retry once the waiting input has drained. Counts must be
non-negative integers; `0` acts as `1`.

`ui.click {id}` presses a dialog control (below) and `ui.click {element}` an element; give one of
`id`, `element`, or `x` and `y` (`null` counts as not given).

### Elements

`ui.elements` lists what the windows show, panel fields included, from the accessibility tree: the
main window's elements first, then those of the panels floating in OS windows of their own, each
window in reading order. Elements hidden from assistive technology are left out, such as those
behind a modal dialog, and so are nameless containers.

`prefix` lists only the elements whose label, or its English, starts with it, `role` only those of one role (both
in any case), `window` only those of one window (`main` or an id `ui.inspect` lists). `total`
counts what matches; `offset` (default 0) and `limit` (default 500, at most 2,000) pick the part
listed. At most 20,000 elements are read of a window; `truncated` says that there are more. Labels
and values are cut at 500 characters.

| Key | Value |
|---|---|
| `id` | the element's id, 16 hexadecimal digits: the same from frame to frame while it shows, also while a number field is typed in, which turns its role from `spinButton` to `textInput` |
| `window` | `main`, or the OS window's id |
| `role` | such as `button`, `textInput`, `spinButton`, `checkBox`, `tab`, `label` |
| `label` | its name, in the language of the window; `""` when it has none |
| `english` | only while the window shows in another language: the English of `label`, where it has one |
| `value` | its text or number, when it has one |
| `in` | the label of the nearest labeled element around it |
| `rect` | `[x0, y0, x1, y1]` in main-window points; `null` while its window has not reported where it is |
| `visible` | whether part of it shows: `false` when it is scrolled or clipped away |
| `enabled`, `focused`, `selected`, `expanded` | its states; the last three only where they apply |
| `toggled` | `true`, `false` or `"mixed"`, for what can be on or off |
| `set` | what `ui.set` takes for it: `"bool"`, `"text"`, `"choice"` or `"number"`; absent when it cannot be set |
| `min`, `max`, `step` | for `"number"`: the smallest and largest value, and what one key press changes it by |

`ui.click {element}` clicks the middle of the part that shows, and `ui.set {element, value}` sets
the element through the window's input, as a person does. A change that needs to see what its first
input did takes several rounds of frames and is answered after the last:

- `set: "bool"`: `value` is `true` or `false`; the element is clicked unless it is there already
  (`{changed: false}`). A radio button is turned off by choosing another one.
- `set: "text"`: `value` is a text of at most 4,096 characters or a number. The field is clicked,
  its text selected and replaced, and Tab commits it; a list of suggestions the typing opened is
  closed first with Escape, so the text stays as given. Nothing is typed, and the request fails,
  when the click did not give the field the keyboard. Line breaks are taken by multi-line fields
  only; other control characters are refused. The Tab can open the next number field for typing:
  it is a `textInput` then, with the id it had.
- `set: "choice"`: `value` is the label of an option, in any case where only one matches. The list
  opens and the option is clicked; one that is not in view is typed first, which brings it there.
  `{changed: false}` when it is chosen already. A label the list does not show is refused with the
  ones it shows, and the list is closed without a change.
- `set: "number"`: `value` is a number from `min` to `max`. The slider is dragged there, up to four
  times until it is within a thousandth of its range; each drag is a change of its own. The reply
  has the `value` it reached, which is another one where the slider keeps to its own stops.

An element that is disabled, read-only or out of view is refused. What covers an element at that
point takes the click, as it takes the mouse's, but not the keys after it. The replies are those of
[Window input](#window-input), with `changed: true` for a change; read the new value with
`ui.elements`.

A request that reads elements is answered after three frames, so it sees what the requests before
it changed. A hidden or minimized window draws no frames: the request fails after 10 seconds.

### View switches

`ui.set` takes switches by key, each `true` or `false`, and runs the menu command of each switch
whose state differs, so the result is what the View or Window menu item gives. The reply has each
key's state afterwards. Every key is checked before the first switch moves; if a command fails,
the switches already moved are put back (Show Indexes to the labels it showed).

A key is a switch's command id (`view.showTunniLines`) or its short key: the id after its area,
without a leading `show`, `set` or `toggle`, first letter lower case.

| Keys | Switch |
|---|---|
| `nodes`, `nodesInForeground`, `nodesInBackground`, `extraNodes`, `pathDirection` | Show Nodes and its submenu |
| `metrics`, `metricsNames`, `alignmentZones`, `info`, `background`, `guides`, `boundingBox`, `annotations`, `anchors`, `hints`, `image`, `groupMembers`, `masterCompatibility` | the View menu's Show items |
| `fillPreview`; `outline` | Fill Preview; `outline: true` is Fill Preview off |
| `tunniLines`, `curveTension`, `curveLength`, `indexes`, `detailsAcrossGlyphs`, `lockOutline`, `metricsBeam`, `stemWidths`, `counterWidths`, `cornerAngles`, `quickMeasurement`, `measurementLine`, `spacingCutOff` | the editing aids |
| `suggestHandles`, `suggestLines`, `suggestDistance`, `suggestStems` | the suggestions |
| `keepLayerSelectionInSync`, `editBackground`, `powerNudge`, `moveAlongSlant` | Edit and Path switches |
| `palette`, `previewPanel`, `auditPanel` | the Palette, the Preview panel, the Audit panel |

The list follows the menus' switches; an unknown key is an error that lists them all. The
sibling apps' keys `panel`, `brightness`, `controlBar` and `status` have no switch here and are
unknown keys. Two keys for one switch (`fillPreview` and `outline`, or a short key and its
command id) that ask for opposite states are refused.

### Dialogs

A dialog is a form over one command's parameters. In the running app, open it with `dialog.open`
(`{dialog: "dialog.filterRoundCorners"}` or `{command: "filter.roundCorners"}`, with `params`
for first values and targets). Each field's id is its parameter's key. Every change previews the
command on the canvas inside an interaction (`ui.inspect` shows its label in `interaction`);
`ui.dialog.confirm` keeps it as one undo step, `ui.dialog.cancel` puts the font back. `params`
in `ui.dialog.inspect` is what OK runs: the same command with those parameters gives the same
font. While a dialog is open, `ui.key` goes to it (`Return`, `Escape`, `Tab`, `ArrowUp`,
`ArrowDown`, the rules of `dialog.fieldKeys`), `ui.text` types into its focused field, and
editing commands fail with "an interaction is running".

While the question about unsaved changes is open (`closePrompt` of `ui.inspect`), it has the keyboard:
`ui.key` goes to the window as the keyboard sends it, so Tab moves among its buttons, Return and
Escape answer it and no tool letter or shortcut runs (`{queued, handled, closePrompt: true}`);
`ui.text` types nothing (`{typed: false, closePrompt: true}`), and `ui.dialog.key` and
`ui.dialog.text` do not reach a dialog behind it. `window.closePrompt` answers it by command.

A dialog in `runOnOk` mode (the tabs of `dialog.export`, opened by `file.export`) previews
nothing, because its command writes files: `ui.dialog.confirm` runs the command once, and a
failure keeps the dialog open with the message in `error`.

Field kinds and how to set them with `ui.dialog.set`:

| `kind` | `value` |
|---|---|
| `number`, `integer` | a number, or its text |
| `bool`, `lock` | `true` or `false` (a `lock` is a lock button, closed while `true`) |
| `text` | a string of at most `max` characters; `""` is allowed. `lines` above 1 is a box in which Return starts a line and Cmd+Return is OK |
| `choice` | one word of `choices`; `labels` is what the menu shows |
| `multi` | a list of words of `choices` (any order; kept in the list's order) |
| `folder` | a folder path; `""` is none, and the parameter is left out |
| `order` | every row index of `labels` once, the first row on top (`dialog.shapeOrder`: the first is the bottom shape) |
| `list` | with `select: true`, the selected rows of `rows` (any order; kept in the list's order). Without it the list only shows `rows` and cannot be set |
| `rules` | a rule tree as `fontView.addSmartFilter` takes it, `{all \| any \| none: [rule or group]}` |

A field with a `group` sits under that heading in the window; the heading does not change the
parameters.

A dialog's fields need not be its command's parameters one to one: `params` in
`ui.dialog.inspect` is always what OK runs. `dialog.transformations` has Translate X and Y, Scale
horizontal and vertical with a lock and a slant kind, and runs `path.transformations` with
`translate`, `scale` and `cursivy`. `dialog.open` takes either shape in its `params`.

A dialog with tabs (`dialog.export`) shows one tab at a time; each tab is a dialog of its own
command. `ui.click {id: "dialog.exportUfo"}` shows another tab; a tab shown again has its values
back, and a tab shown first takes the values of the fields it shares with the one before. OK
with an empty folder field is an error over the control channel: set it first. A person
pressing OK in the window is asked for the folder. Follow-up questions (`dialog.pastedOutlineBounds`,
`dialog.importOutlinesMissingGlyph`) open after a person's run of their command, or after
`ui.menu.invoke`; `engine.execute` never opens one. Open one yourself with `dialog.open
{dialog}` and the parameters from the command's result.

`revision` in `document.inspect` grows with every change to a document, whoever made it. Compare
it to learn whether the font changed since you last looked. The numbers come from one counter for
all documents, so they are not consecutive, and a command that fails puts the number back with
the font.

## Clients

Any language with TCP sockets and JSON can drive the app. A client connects to
`127.0.0.1:<port>`, writes one request per line and reads one reply per line. Send a request,
then wait for its reply before sending the next. The clients below are complete; copy one and
build on it. Each expects the app started with `glyphcraft --control 7985`.

`engine.execute` runs any command; `engine.commands` lists them with their parameters. For the
reference app's usual script tasks, [`porting.md`](porting.md) names the commands to use. An
agent that speaks MCP can use `glyphcraft-cli mcp` instead ([`mcp.md`](mcp.md)). `glyphcraft-cli run` runs a list or a file of
commands on files without the app, and with `--connect` in the open window that lets agents in:

```sh
glyphcraft-cli run --connect --cmd glyph.newGlyph --params '{"name": "A.alt"}'
glyphcraft-cli run --connect --script steps.txt --undo-group "Set up the font"
```

### Python

Python 3, standard library only:

```python
import json
import socket


class GlyphCraft:
    def __init__(self, port=7985):
        self.sock = socket.create_connection(("127.0.0.1", port))
        self.file = self.sock.makefile("rw", encoding="utf-8", newline="\n")
        self.next_id = 0

    def request(self, method, params=None):
        self.next_id += 1
        self.file.write(json.dumps({"id": self.next_id, "method": method, "params": params or {}}) + "\n")
        self.file.flush()
        reply = json.loads(self.file.readline())
        if not reply.get("ok"):
            raise RuntimeError(reply.get("error"))
        return reply.get("result")

    def run(self, command, **params):
        return self.request("engine.execute", {"command": command, "params": params})


fc = GlyphCraft()
fc.run("glyph.newGlyph", name="a.alt")
print(fc.run("spacing.getMetrics", glyph="a.alt"))
```

### JavaScript

Node.js, no packages (save as `glyphcraft.mjs`):

```js
import net from "node:net";
import readline from "node:readline";

export function connect(port = 7985) {
  const socket = net.connect(port, "127.0.0.1");
  const waiting = new Map();
  let nextId = 0;
  readline.createInterface({ input: socket }).on("line", (line) => {
    const reply = JSON.parse(line);
    const pending = waiting.get(reply.id);
    waiting.delete(reply.id);
    if (pending) reply.ok ? pending.resolve(reply.result) : pending.reject(new Error(reply.error));
  });
  const request = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = ++nextId;
      waiting.set(id, { resolve, reject });
      socket.write(JSON.stringify({ id, method, params }) + "\n");
    });
  return {
    request,
    run: (command, params = {}) => request("engine.execute", { command, params }),
    close: () => socket.end(),
  };
}

const fc = connect();
await fc.run("glyph.newGlyph", { name: "a.alt" });
console.log(await fc.run("spacing.getMetrics", { glyph: "a.alt" }));
fc.close();
```

### Rust

The standard library and `serde_json`:

```rust
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

use serde_json::{Value, json};

struct GlyphCraft {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    next_id: u64,
}

impl GlyphCraft {
    fn connect(port: u16) -> std::io::Result<Self> {
        let writer = TcpStream::connect(("127.0.0.1", port))?;
        let reader = BufReader::new(writer.try_clone()?);
        Ok(Self { writer, reader, next_id: 0 })
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let line = json!({ "id": self.next_id, "method": method, "params": params });
        writeln!(self.writer, "{line}").map_err(|e| e.to_string())?;
        let mut reply = String::new();
        self.reader.read_line(&mut reply).map_err(|e| e.to_string())?;
        let reply: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
        match reply.get("ok") {
            Some(Value::Bool(true)) => Ok(reply.get("result").cloned().unwrap_or(Value::Null)),
            _ => Err(reply.get("error").and_then(Value::as_str).unwrap_or("no reply").to_string()),
        }
    }

    fn run(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.request("engine.execute", json!({ "command": command, "params": params }))
    }
}

fn main() -> Result<(), String> {
    let mut fc = GlyphCraft::connect(7985).map_err(|e| e.to_string())?;
    fc.run("glyph.newGlyph", json!({ "name": "a.alt" }))?;
    println!("{}", fc.run("spacing.getMetrics", json!({ "glyph": "a.alt" }))?);
    Ok(())
}
```

### Shell

One request with `nc`, or an interactive session with `socat`:

```sh
printf '%s\n' '{"id": 1, "method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "a.alt"}}}' \
  | nc -w 2 127.0.0.1 7985

socat READLINE TCP:127.0.0.1:7985
```

### Events

The app keeps the last 1,000 events in a ring. Each has a sequence number `seq`, counted from 1 and never reused,
and a `kind`:

| `kind` | Fields | When |
|---|---|---|
| `command` | `command`, `label`, `ok`, `revision`, `error?`, `document`, `changes?`, `documents?` | a command ran, from any source: a request, a menu, a key, a panel. `revision` is the active document's after it. `document` is the id of the document the command changed, else the active one. A command that succeeded has `changes` (see below); one that changed several documents (a batch) has `documents: [{document, changes}]` instead. Read-only queries are left out |
| `document` | `action` (`opened`, `saved`, `closed`, `activated`), `document`, `title`, `path`, `previous?` | a document was opened, saved (also under a new path) or closed, or another document became the active one. `activated` follows the `opened` or `closed` that caused it and carries `previous`, the id of the document active before (null if none); when the last document closes, its `document`, `title` and `path` are null |
| `interaction` | `action` (`begun`, `previewed`, `committed`, `cancelled`), `label`, `document`; `previewed`: `command`, `changes`; `committed`: `command` (the one kept, `null` if none), `changed`; `cancelled` after a failed commit: `error` | a drag or a dialog's live preview (`Session::begin`, `preview`, `commit`, `cancel`). `changes` compares the preview with the font the interaction began from. A `previewed` entry replaces the one before it when that is the newest entry, so a drag leaves one, with a new `seq` each time. A commit that changed the font also records its `command` event, before `committed` |
| `settings` | `keys`, `revision` | the user's settings changed, by a command or the host: `keys` lists the ids whose stored values were set, changed or removed, sorted, and `revision` is the settings' revision after. The recent documents are the reserved id `file.recentDocuments`, so opening and saving a file records one, and a host refreshes its Open Recent menu from it |
| `session` | `area` (`extensions`, `glyphData`, `view`, `tabs`), `switches?`, `instructor?`, `hoiAxis?`, `document?`, `tab?` | the installed modules, the macros or safe mode changed (`extensions`, for example after `app.loadExtensions`), or the user's glyph data, a document's source glyph data or the user's groups were set (`glyphData`), or edit view switches were flipped (`view`: `switches` has each one that changed, by its key in `view.getDisplayOptions`, with its state now; `instructor` or `hoiAxis` instead carries the TrueType Instructor's state or the interpolation axis after a change), or the Edit View tabs of `document` changed (`tabs`: `tab` is the showing one, null for Font View; read `tabs.list` for the rest) |
| `dialog` | `action` (`opened`, `closed`), `dialog` | a form dialog opened or closed |
| `error` | `message` | a failure that was not a command run: a tool's input, a view change, a file chooser's answer |
| `tool` | `tool`, `previous` | the chosen tool changed (headless `edit.*` methods; a tool held for the length of a key is not a change) |
| `selection` | `glyph`, `layer`, `master`, `nodes`, `paths`, `anchors`, `components`, `guides`, `hints`, `total` | the edit selection differs after an `edit.*` request (headless); the counts are by kind, `total` counts every item |

The engine session keeps the same ring for headless hosts (`Session::events`, `Session::clear_events`,
`Session::record_error` in `crates/engine-base/src/events.rs`), fed by every top-level command that is not a read-only
query, interactions (begun, previewed, committed, cancelled), and the documents found opened, saved, closed or made active, and the settings,
extensions, glyph data and view switches found changed, before and after each of them and when the ring is read; `dialog` events stay the window's. A host records `tool` and `selection` events with `Session::record_host_event`, whose `HostEvent`
kinds are a closed list; the headless tool driver (`crates/editing/src/driver.rs`) records them after each request. MCP's `list_events` tool reads it headless.

`changes` says what a command changed in its document, so a host re-reads only that: `{areas, glyphs,
glyphsTruncated?, glyphOrder?}`. `areas` names the parts of the font that differ from before the command, in this
order: `glyphs`, `axes`, `metrics`, `stems`, `numbers`, `masters`, `instances`, `info`, `kerning`, `features`,
`groups`, `displayStrings`, `files`, `bitmapStrikes`, `extra`, `names` (family name, units per em, version, note and
source format). `glyphs` lists the glyphs changed, added or removed, at most 1,000; `glyphsTruncated: true` says more
changed. `glyphOrder: true` says the glyphs both states have are in a new order. A command that changed nothing has
empty lists. Undo and redo carry the same summary, and an interaction's commit compares with the font the
interaction began from. Documents a command opened or closed have no `changes`: their `document` events say so.
The window's ring does not carry `label`, `document`, `changes` and `activated`, nor `interaction`, `settings` and
`session` events yet; the engine session's does.

Without a window, `events.list` takes `{since?, kinds?: [kind], document?: id, limit?: 1..1000}` and answers
`{events, last, dropped, more}`. `kinds` keeps only the kinds named (at most 32); `document` keeps the events about
that document: its `document` events, and the `command` and `interaction` events whose `document`, or one of whose
`documents`, is that id. `limit` cuts the page; `more: true` then says events are left, and `last` is the number of
the last event returned, so passing it as `since` reads the next page. MCP's `list_events` takes the same; attached
to the window, the MCP server filters the window's reply itself.

Pass the reply's `last` as `since` next time to read only newer events. `dropped: true` says that events after
`since` have already left the ring. Error texts are cut at 2,000 bytes.

### Pushed events

`glyphcraft-cli control` also pushes events, so a client need not poll `events.list`:

| Method | Params | Result |
|---|---|---|
| `events.subscribe` | `{since?, kinds?}` | `{subscribed: true, last}`: from now on this connection gets a line for every new event. `kinds` (a list of at most 32 kind names) keeps only those kinds. With `since`, the events after it that the ring still holds follow the reply. A second subscribe replaces the first |
| `events.unsubscribe` | | `{unsubscribed}`: false when the connection had not subscribed |

After every request any connection makes, each subscriber gets the new events, oldest first, one line each:
`{"event": {seq, kind, …}}`, with no `id`. Such a line can come between a request and its reply. A subscriber that
lets more than 10,000 pushed lines wait unwritten gets `{"event": null, "dropped": true}` and no more events; it can
subscribe again with `since` set to the last `seq` it read. Closing the connection ends the subscription; a
subscribed connection is not closed for sending nothing. The window app does not push events yet.

## Files and quitting

The sibling apps' `app.open`, `app.save`, `app.export` and `app.quit` methods have no counterpart here: they are
commands, run through `engine.execute` (or `ui.menu.invoke` for the click with its file dialog): `file.open`,
`file.save`, `file.saveAs`, `file.exportStatic`, `file.exportVariable`, `file.close`. Quitting is the window's;
`ui.menu.invoke` on its Quit row asks about unsaved work as a click does, and `engine.execute` of `app.quit`
refuses it unless `discard` is true. A request can't quit while Settings or another dialog than the question about
unsaved changes is open, also not with `discard`, through the menu or, under Settings, by `window.fileQuestion` with `proceed`. Nothing is
given up then. A quit that the window doesn't follow at once is off, and the next close
asks about unsaved work again.

Feature code a person is typing is in its field only, until they leave it. Saving, closing and quitting by
`engine.execute` never put it into the font:

- `file.save` and `file.saveAs` write the font without it. The reply names the entries in `stillTyped`.
- `file.close` and `app.quit` count it as unsaved work: they are refused and name the entries. With `discard` they
  throw it away, and the reply names it in `discardedTyped`.

It is the same when the command is a step of a batch or macro. `window.fileQuestion` with `proceed` names in `discardedTyped`
what that answer throws away, and is refused when the person typed something the question does not name. The font does get the
text when a request brings another font to the front, and when it presses Close or Quit as a person does (`ui.menu.invoke`): then the
question about unsaved changes covers it.

Check drawing with `ui.screenshot` on the running app, or with a headless frame test
(`crates/ui/src/testing.rs`). Without a display the app runs on a virtual one
(`docs/development.md`).

## Errors agents will see

| Error text begins | Meaning |
|---|---|
| `unknown command` | no such id: call `engine.commands` |
| `` `x` is not available: `` | the command is disabled now; the reason follows (`no document open`, `nothing to undo`) |
| `<command>: ` followed by a parameter name | a parameter is missing, of the wrong type or out of range |
| `not supported yet:` | the command exists but this part is a later milestone |
| `internal error (please report it)` | a bug. The document was put back as it was |
