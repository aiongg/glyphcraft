# The engine API for UI writers

What a user interface needs from the engine, and where each piece lives. The UI is a host: it owns one
`glyphcraft_engine::Session`, reads engine state through queries, and changes fonts only by running commands.
The control channel and MCP offer the same surface to a process on the other end of a wire.

Entries marked **pending** are written on a branch of the current push but not merged yet; the package id in
brackets names the branch's work (`H8.menu.1`). Check `git log` before relying on one.

## The session

`Session` (`crates/engine/src/lib.rs`) holds the open documents (`DocState`: `id`, `font: Arc<Font>`, `history`,
`path`, `title`, `revision`, `saved`), the open projects, the user settings, the extension state (plug-in
modules, macros), the event log and the running interaction.

| Call | What it does |
|---|---|
| `Session::new()`, `Session::with_document()` | an empty session, or one with a new font |
| `execute(id, &params) -> Result<Value>` | runs a command by id with JSON parameters and returns its JSON result. A command that fails leaves the session exactly as it was. Commands that change a font are journaled and make one undo step; top-level commands that are not read-only queries go into the event log |
| `query(id, &params) -> Result<Value>` | runs a read-only command without journal or event; refuses a command that changes the document. For views that read state every frame |
| `begin(label)`, `preview(id, &params)`, `commit() -> Result<bool>`, `cancel()` | one interaction: a drag or a dialog with a live preview (see below) |
| `interaction()`, `interaction_start()` | the running interaction's label, and the font it began from |
| `events(since) -> EventPage`, `clear_events()`, `record_error(text)` | the event log (see below) |
| `inspect() -> Value` | the open documents: index, active, title, path, modified, revision, family name, glyph count, masters, undo and redo labels. `document.inspect` on the wire |
| `documents()`, `active()`, `doc()`, `font()` | direct read access to the documents and the active font |
| `settings()`, `settings_mut()` | the user settings (`crates/engine/src/settings.rs`); changing one through `settings.set` is a command |
| `set_window_commands(list)` | hands over the host's own commands (view and window state) and fixed keys, once at start; without it the shortcut commands and `commands.search` use the table of `window_commands` |

`Session::edit` and `Session::one_step` exist for commands and tests. A UI never calls them: every change the
user can make is a command, so the CLI, a macro, an agent and the UI make it the same way.

Three properties hold for every command, checked by `crates/engine/tests/engine/command_sweep.rs`: it never
panics, a failure changes nothing, and a success leaves every open font passing `Font::check`.

### Commands and the catalogue

`glyphcraft_engine::cmd::command_specs()` lists every command as a `CommandSpec`: `id`, `label`, `menu` path,
`shortcut`, `params` (one line documenting the parameters and the result), whether it is a query, its `enabled`
rule, the kinds of target it takes, the context menus it appears in, and the parameters that name files.
`commands.list {pattern?}` returns the same as JSON. Commands take explicit targets (glyph names, a layer id,
point addresses `[shape, node]`); none reads UI state.

The commands only a window can run (zoom, tabs, the View menu's switches, its panels and dialogs) are rows of
`glyphcraft_engine::window_commands::WINDOW_COMMANDS`, with the same label, menu, shortcut, `when` and params line,
the command that takes a row's place while Option is held, and each on/off switch's key and first state.
`commands.list {host: true}` returns them. In replies such a command has `host: true`: the host runs it, and
`Session::execute` refuses its id.

- **pending [H8.ref.1]**: `glyphcraft_engine::params_doc::parse(doc)` splits a params line into parameter keys
  (type, choices, default) and result keys.
- **pending [H8.ref.2]**: `commands.list {detail: true}` adds `paramKeys`, `resultKeys` and a JSON Schema
  `inputSchema` per command, for generating forms.
- **pending [H8.ref.3]**: `cargo xtask commands-doc` writes the whole catalogue to `docs/commands.md`.

### Interactions: drags and previews

A drag or a dialog with a live preview is one interaction:

1. `begin(label)` takes the active document's font as the snapshot. One interaction runs at a time, never inside a
   command.
2. `preview(id, &params)` runs an editing command on the snapshot, replacing the previous preview, without
   history or journal. A preview that fails keeps the previous one. Undo, redo and commands that open, close or
   switch documents cannot be previewed. While an interaction runs, `execute` refuses other editing commands;
   queries still run and see the previewed font.
3. `commit()` keeps the last preview as one undo step and one journal entry and returns whether the font changed
   (no change: no undo step). `cancel()` puts the snapshot back: the document's font is the same `Arc` as before.

The interaction's document must stay the active one; closing it ends the interaction.

## Noticing change

### Revisions

Every change gives the document a new `revision` from one process-wide counter that only grows. A command that
fails puts the old font back with its old revision, so a revision always names one font. Undo steps record the
revision they return to. A view that caches anything keys it on `(document id, revision)`.

### Cheap comparison by field

`Font` keeps each part behind an `Arc` (`crates/model/src/font.rs`): `axes`, `metrics`, `stems`, `numbers`,
`masters`, `instances`, `info`, `kerning`, `features`, `groups`, `display_strings`, `files`, `bitmap_strikes`,
`extra`, and the glyph table, which holds each glyph as an `Arc<Glyph>`. An edit copies only what it changes, so
`Arc::ptr_eq` on a field tells a view whether that part changed since it last looked, and the same test per glyph
finds the changed glyphs. The plain fields (`family_name`, `units_per_em`, the version, `note`, `source`) compare
by value. The interpolation cache does this (`crates/engine/src/interp_cache.rs`, `changed_glyphs`).

- **pending [H8.ev.1]**: `glyphcraft_engine::changes::between(old, new)` does this comparison once for every
  command and puts the result in its event: `changes: {areas, glyphs, glyphsTruncated?, glyphOrder?}`.

### Events

The session keeps the last 1,000 events in a ring (`crates/engine/src/events.rs`). Each has a sequence number
`seq`, counted from 1 and never reused, and a `kind`: `command` (`command`, `ok`, `revision`, `error?`),
`document` (`opened`, `saved`, `closed`) and `error`. `events(since)` returns the entries after `since` and a
`dropped` flag when some have already left the ring; pass the page's `last` next time. Read-only queries are not
logged. The window adds `dialog` events of its own. Field lists: `docs/control-protocol.md` § Events.

Pending additions:

- **[H8.ev.1]** `command` events carry `label`, `document` and `changes`.
- **[H8.ev.2]** kind `interaction`: `begun`, `previewed` (with `changes`; consecutive previews of one drag replace
  each other in the ring), `committed`, `cancelled`.
- **[H8.ev.3]** `document` events with action `activated` when the active document changes.
- **[H8.ev.5]** `events.list` filters by `kinds`, `document` and `limit`, with `more` for paging.
- **[H8.ev.6]** `tool` and `selection` events from the headless tool driver (`Session::record_host_event`).
- **[H8.ev.7]** `settings` events (the keys changed) and `session` events (extensions or glyph data changed).

## Threads, progress and cancelling

One thread owns the session and runs every command on it; the window runs requests on its UI thread between
frames. Long work stays on that thread and is cancelled from another one through a token
(`crates/engine-core/src/work.rs`):

- `work::with(token, report, || session.execute(..))` runs a request as cancellable work. `token` is a
  `work::Token` (`Token::new()`, `cancel()`, `is_cancelled()`) another thread may hold; `report`, when given, is
  called with `(done, total, message)` as the command advances.
- A cancelled command fails with `EngineError::Cancelled` and changes nothing. A command that reached its end
  seals the token before its change is kept, so a cancel either undoes it whole or comes too late. A command that
  wrote files keeps them.
- Only the outermost command reports progress. The commands that report it are listed in `docs/mcp.md`
  § Progress and cancellation.

## Automation roots

`glyphcraft_engine::file_access` confines the files a request may reach: `AutomationRoots::new(read, write)` and
`confine(Some(&roots), || ...)` put a read root and a write root in force on the calling thread. While they are,
every command's declared file parameters are checked before it runs, the files a document links to are read only
inside the read root, and commands that open files no parameter names (macros, recent documents, URLs) are
refused. A UI acting for the person at the computer runs without roots; a host that forwards an agent's requests
puts them in force around each one. Details: the module's documentation and `docs/mcp.md` § Confining file
access.

## What the panels ask

Each panel of the window has a query that answers what it shows, so a new UI can draw it without the window's
code. The ones a menu or the canvas needs:

| Need | Query | State |
|---|---|---|
| Is a command available now, and why not | `commands.availability {ids?, view?, targets?, textMode?, dialogs?}` | merged |
| The canvas context menu for a click | `contextMenu.items {glyph, layer?, side?, selection?, object?, ...}` | merged |
| The Info box | `selection.describe`, `selection.getInfo`, `hint.describeSelection` | merged |
| The Layers palette | `layers.rows`, `layers.list` | merged |
| Font View cells and lists | `glyphs.cellMarks`, `fontView.queryGlyphs` | merged |
| Edit View text and kerning | `editView.getText`, `editView.kerningContext` | merged |
| The menu bar with shortcuts, Undo and Redo labels, recent files, document rows; with `window` the host's own rows and their check marks | `menus.bar {window?, switches?, platform?, ...}` | **pending [H8.menu.1]** |
| The Script and Filter menus' rows | `menus.dynamicRows` | **pending [H4.q.8]** |
| A glyph cell's context menu | `fontView.glyphMenu` | **pending [H4.q.2]** |
| Show All Masters | `editView.allMastersItems {glyph}` | **pending [H8.q.1]** |
| Every shortcut with where it works, the tools' letters and the numbered keys | `settings.listShortcuts {platform?}` | merged |
| Which engine command a key runs | `shortcuts.resolve {key, cmd?, ctrl?, alt?, shift?, place?, tool?}` | **pending [H8.key.1]** |

The other panel queries (Font Info rows, Kerning window, Space Center, Text Preview, Master Compatibility,
hinting, Bitmap editor and more) are in the catalogue under their area's prefix. **Pending [H8.ref.4a, H8.ref.4b]**:
`spec/panels.toml` lists every panel with the queries it reads, the commands it runs and the events that should
make it re-read; `cargo xtask panels` turns it into `docs/panels.md`. **Pending [H8.ref.5]**: a test that runs the
panel queries and compares their replies with their params docs.

Window and view state (Font View selection, open tabs, zoom, the selection in Edit View) stays in the host. The
headless tool driver keeps its own copy for the `edit.*` methods (`crates/editing/src/driver.rs`).

## The same surface over a wire

The control channel (`docs/control-protocol.md`) and MCP (`docs/mcp.md`) put this API on a socket or stdio, so a
UI in another process, or an agent, can drive a session the same way:

| Session call | Control method | MCP |
|---|---|---|
| `execute` | `engine.execute {command, params?}` | `run_command` |
| `commands.list` | `engine.commands` | `list_commands`, resource `glyphcraft://command/{id}` |
| `inspect` | `document.inspect` | `inspect_document` |
| `events`, `clear_events` | `events.list`, `events.clear` | `list_events` |
| cancel token | `control.cancel {key}` with the request's `cancelKey` | `notifications/cancelled {requestId}` |
| progress report | `progress: true` on the request | `_meta: {progressToken}`, then `notifications/progress` |
| several `query` calls at one revision | `engine.queries` **pending [H8.ctl.1]** | `run_queries` **pending [H8.ctl.1]** |
| `begin`, `preview`, `commit`, `cancel` | `interaction.begin`, `.preview`, `.commit`, `.cancel`, `.state` **pending [H8.ctl.2]** | `interaction_begin`, `_preview`, `_commit`, `_cancel` **pending [H8.ctl.2]** |
| event push | `events.subscribe {since?, kinds?}`, `events.unsubscribe` **pending [H8.ev.4]** | `resources/subscribe` on the document or a glyph, then `notifications/resources/updated` |

`glyphcraft-cli control` serves the control protocol over a session in the CLI process, without a window.
**Pending [H8.ref.6]**: `control.methods` describes each method's parameters and result.

## In the browser

Every crate below the UI builds for `wasm32-unknown-unknown` (`cargo xtask wasm`), and the command catalogue is the
same there. On master, commands that read or write a path refuse in the browser (`not supported yet: opening a file
by path in the browser…`); a host reads the bytes itself and opens the font with `Session::add_document`.

- **pending [H8.wasm.1]**: a file store in memory (`files.put`, `files.get`, `files.list`, `files.remove`) that
  `file.open`, `file.save`, `file.saveAs` and `file.exportUfo` read and write in the browser.
- **pending [H8.wasm.2]**: the remaining path readers and writers use the store.
- **pending [H8.wasm.3]**: the file-version commands exist in the browser too (`file.listVersions` answers an empty
  list); `font.convert` takes its timestamp from the session clock there.
