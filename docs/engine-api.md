# The engine API for UI writers

What a user interface needs from the engine, and where each piece lives. The UI is a host: it owns one
`glyphcraft_engine::Session`, reads engine state through queries, and changes fonts only by running commands.
The control channel and MCP offer the same surface to a process on the other end of a wire.

## The session

`Session` (`crates/engine-base/src/lib.rs`) holds the open documents (`DocState`: `id`, `font: Arc<Font>`, `history`,
`path`, `title`, `revision`, `saved`), the open projects, the user settings, the extension state (plug-in
modules, macros), the event log and the running interaction.

| Call | What it does |
|---|---|
| `Session::new()`, `Session::with_document()` | an empty session, or one with a new font |
| `execute(id, &params) -> Result<Value>` | runs a command by id with JSON parameters and returns its JSON result. A command that fails leaves the session exactly as it was. Commands that change a font are journaled and make one undo step; top-level commands that are not read-only queries go into the event log |
| `query(id, &params) -> Result<Value>` | runs a read-only command without journal or event; refuses a command that changes the document. For views that read state every frame |
| `begin(label)`, `preview(id, &params)`, `commit() -> Result<bool>`, `cancel()` | one interaction: a drag or a dialog with a live preview (see below) |
| `dialog_state() -> Option<Value>` | the open dialog, `{session, id, title, document}` (see Dialogs below) |
| `interaction()`, `interaction_start()` | the running interaction's label, and the font it began from |
| `events(since) -> EventPage`, `clear_events()`, `record_error(text)`, `record_host_event(kind, data)` | the event log (see below) |
| `inspect() -> Value` | the open documents: index, id, active, title, path, modified, revision, family name, glyph count, masters, the newest 100 undo and redo labels with their full counts, whether undo and redo are possible, view-only, format and collection face; also the running interaction, the open dialog and the open projects. `document.inspect` on the wire |
| `note_in_document(id, name, &value) -> Result<bool>` | what `font.record.note` does, for a host that keeps notes of its own until a save: into any open document, also while an interaction runs (its snapshot has the note too), and left out of the journal and of a macro being recorded |
| `documents()`, `active()`, `doc()`, `font()` | direct read access to the documents and the active font |
| `settings()`, `settings_mut()` | the user settings (`crates/engine-core/src/settings.rs`); changing one through `settings.set` is a command |
| `set_window_commands(list)` | hands over the host's own commands (view and window state) and fixed keys, once at start; without it the shortcut commands and `commands.search` use the table of `window_commands` |
| `set_host_steps(runs)` | for a host that keeps state of its own in place of the engine's: `runs(id, params)` says whether it runs a command itself. A batch, macro or script with such a step is refused, before it starts where the step can be seen by then, else at that step, and undone. Without it every step runs in the engine. A command that works on the tab that shows, because its parameters name none (`CommandSpec::showing_tab`), is refused by itself too, unless the host lends it the tab |
| `lend_tab(id, text, view)`, `take_back_tab(id)` | around one command, for such a host: hands over the tab that shows, with its text and how it draws (`edit_tabs::EditTab::of_window`: master, picked layers, previews), and gives the text back as the command left it |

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

`glyphcraft_engine::params_doc::parse(doc)` splits a params line into parameter keys (type, choices, default) and
result keys. `commands.list {detail: true}` adds them as `paramKeys` and `resultKeys`, with a JSON Schema
`inputSchema` per command, for generating forms. `commands.search {text}` ranks commands for a palette.
`cargo xtask commands-doc` writes the whole catalogue to `docs/commands.md`.

**Which open font.** Between calls a UI keeps `DocState::id`, never a position or a title. `doc_ref::of(id)` writes it as the
parameters take it (`document:12`), `doc_ref::choices` lists the open fonts for a pop-up with labels that differ, and
`doc_ref::find` is the one lookup behind every parameter that names an open font. `doc_ref::PARAMS` lists those parameters: a
new command that takes an open font gets its row there, so that dialogs hold a reference and macros a name.

### Interactions: drags and previews

A drag or a dialog with a live preview is one interaction:

1. `begin(label)` takes the active document's font as the snapshot. One interaction runs at a time, never inside a
   command.
2. `preview(id, &params)` runs an editing command on the snapshot, replacing the previous preview, without
   history or journal. A preview that fails keeps the previous one. Undo, redo and commands that open, close or
   switch documents, write files or change the settings or the view cannot be previewed. While an interaction runs, `execute` refuses other editing commands;
   queries still run and see the previewed font.
3. `commit()` keeps the last preview as one undo step and one journal entry and returns whether the font changed
   (no change: no undo step). `cancel()` puts the snapshot back: the document's font is the same `Arc` as before.

A preview leaves out checks that take long; `commit()` then runs the command once more with them, and `committed()` is its reply. A
host that shows a change on a copy of the font (`detached()`) instead calls `leave_out_checks()` on the copy's session. Where
`left_out_checks()` then says that one was left out, run the change again without that before you keep it.

The interaction's document must stay the active one; closing it ends the interaction.

### Dialogs

A UI shows a command's dialog in one of two ways:

- **It keeps the dialog.** `dialog.describe` gives the fields and opening values, `dialog.check` checks values, and
  `dialog.params` gives the command OK runs. They keep no state; previewing is the UI's, with the interaction calls
  above.
- **The engine keeps it.** `dialog.open` returns the same description with a `session` number and shows the first
  preview. `dialog.set {session, key, value}` changes one field and previews; its reply has every field's value, the
  errors and what the preview changes. `dialog.tab {session, index}` shows another tab. `dialog.confirm {session,
  button?}` makes one undo step of the last preview, or runs the command of a `runOnOk` dialog, and returns the
  question the result asks as `next`, already open. `dialog.cancel {session}` puts the very font back.

One dialog is open at a time. It owns its interaction: `begin`, `preview` and `commit` are refused while it is open,
and `cancel` closes it. An error never closes it and leaves the last good preview on screen. The dialog commands are
run with `execute` on their own; as steps of `command.batch` or a macro they are refused. A `runOnOk` dialog holds no
interaction, so other commands run while it is open; when its document closes the dialog closes too, and while
another document is active it can only be cancelled. Code: `crates/engine/src/dialog/session.rs`.

## Noticing change

### Revisions

Every change gives the document a new `revision` from one process-wide counter that only grows. A command that
fails puts the old font back with its old revision, so a document's revision always names one font. Undo steps record
the revision their font had; `edit.history` lists the steps with what each changed, and `document.changesSince
{revision}` compares the font at an earlier revision with the current one. A view that caches anything keys it on `(document id, revision)`.

### Files beside the font

Images, SVG files and included feature files can change on disk while the revision stays. A view that keeps something made
from them keys it on one more number (`crates/engine-base/src/kept_files.rs`):

- `files_seen().number()` for the image and SVG files. `files_seen()` is also the store to read them through.
- `includes_seen(doc).key` for the files the feature code includes.

Both are cheap enough for every frame. The disk is asked after `look_again()`, after a command that wrote files, and for what
is new: another document, path or folder in force, feature code that changed, an image nobody asked for before. A host calls
`look_again()` when the files may have changed: when its window gets the focus, and before each request of an agent or a script.
It calls `wrote_files()` after it wrote a file without a command, or whenever `glyphcraft_format::written::mark()` moved on its
thread.

### Cheap comparison by field

`Font` keeps each part behind an `Arc` (`crates/model/src/font.rs`): `axes`, `metrics`, `stems`, `numbers`,
`masters`, `instances`, `info`, `kerning`, `features`, `groups`, `display_strings`, `files`, `bitmap_strikes`,
`extra`, and the glyph table, which holds each glyph as an `Arc<Glyph>`. An edit copies only what it changes, so
`Arc::ptr_eq` on a field tells a view whether that part changed since it last looked, and the same test per glyph
finds the changed glyphs. The plain fields (`family_name`, `units_per_em`, the version, `note`, `source`) compare
by value. The interpolation cache does this (`crates/engine-base/src/interp_cache.rs`, `changed_glyphs`).

Axes in a new order change `axes` alone: masters, styles and glyphs name their axes and stay as they are. A view that lists values
in the order of the axes looks at `axes` too.

`glyphcraft_engine::changes::between(old, new)` does this comparison once for every command and puts the result in
its event: `changes: {areas, glyphs, glyphsTruncated?, glyphOrder?}`.

### What a change did

A host that remembers something by a glyph's name or by a place in a list calls `report_font_changes()` once, and
`take_font_changes()` after what it ran (`font_changes.rs`). Each `FontChange` names the document, the font before and after,
the glyphs with a new name, what happened to the undo steps, whether one edit made it (`one_edit`: an entry of a list with
another value is the same entry then), and its kind: edit, undo, redo, preview, commit or cancel. A
command is one change of each document it changed. A preview is told from the font the interaction began from, so what goes
along with it starts from there each time. Save tells of the font as its file reads. A command that fails tells nothing.

A shape, node, guide, note or hint has the same id in both fonts (`Shape::id`, the field `id` of the others). A host that
remembers one by its number looks up the id in the font before and finds it in the font after. `glyphcraft_tools::Held` does that for a
whole selection. The ids of nodes count within a layer, so compare them only in the same one.

### Events

The session keeps the last 1,000 events in a ring (`crates/engine-base/src/events.rs`). Each has a sequence number
`seq`, counted from 1 and never reused, and a `kind`:

- `command`: a command ran (`command`, `label`, `ok`, `revision`, `error?`, `document`, and what it changed).
- `document`: a document was `opened`, `saved` or `closed`, or became the active one (`activated`).
- `interaction`: `begun`, `previewed` (with `changes`; the previews of one drag replace each other in the ring),
  `committed` or `cancelled`.
- `settings` (the keys changed) and `session` (extensions, glyph data, the edit view's switches or a document's Edit View tabs
  changed; for `view`, `switches` has the changed ones with their state (or `instructor` or `hoiAxis` the new tool state), and for `tabs`, `document` and `tab` say whose
  and which one shows).
- `tool` and `selection`: recorded by a host with `Session::record_host_event`, as the headless tool driver does.
- `error`: a failure that was not a command run.

`events(since)` returns the entries after `since` and a `dropped` flag when some have already left the ring; pass the
page's `last` next time. On the wire `events.list` also filters by `kinds`, `document` and `limit`, with `more` for
paging. Read-only queries are not logged. The window adds `dialog` events of its own. Field lists:
`docs/control-protocol.md` § Events.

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
inside the read root, and commands that open files no parameter names (macros, recent documents, URLs, copies of
unsaved work) are refused. Whatever opens a file asks the roots again there: reads go through `file_access::{open, read,
read_to_string, read_dir}`, writes through `glyphcraft_format::output`. `Scope` says for whom a thread works, the person
(`Scope::PERSON`) or a request (`Scope::request(roots)`); a host that forwards an agent's requests runs each one in the
request's scope, and hands `file_access::scope()` to work that runs later or on another thread.

An answer to a confined request may tell nothing of a file outside. A host that carries requests keeps to these rules:

- Every answer and every error passes through `file_access::tell(command, result)`, and a progress message through
  `told_error`. They leave out the paths outside the roots. They cannot know what else tells of a file, such as that it
  exists or has changed: whatever finds that out asks `file_access::may_tell(path)` first.
- They cut the font's own texts too, unless the command names the reply's values that hold them (`CommandSpec::own_text`).
  A command that gives back a text it can also be given needs that mark. One that hands on the answers of other commands
  passes each through `told` with that command's id, and marks the value that holds them.
- What is kept for a later look knows for whom it was made: a build in a `PerReader`, which gives each reader their own,
  and a text beside its `Reader`, shown through `as_told`. `Reader::here()` is the one the thread works for. Where
  `Reader::tells_here()` says no, the whole answer has one shape: a count, a kind or whether there is an error tells too.
- What the host works out to show the person runs in `Scope::PERSON`, also right after a request.

Details: the module's documentation and `docs/mcp.md` § Confining file access.

## What the panels ask

Each panel of the window has a query that answers what it shows, so a new UI can draw it without the window's
code. The ones a menu or the canvas needs:

| Need | Query |
|---|---|
| Is a command available now, and why not | `commands.availability {ids?, view?, targets?, textMode?, dialogs?}` |
| The canvas context menu for a click | `contextMenu.items {glyph, layer?, side?, selection?, object?, ...}` |
| The Info box | `selection.describe`, `selection.getInfo`, `hint.describeSelection` |
| The Layers palette | `layers.rows`, `layers.list` |
| Font View cells and lists | `glyphs.cellMarks`, `fontView.queryGlyphs` |
| Edit View tabs, with each tab's glyph, layer, master and previews | `tabs.list` |
| View switches, Instructor state, HOI axis | `view.getDisplayOptions` |
| Edit View text and kerning | `editView.getText`, `editView.kerningContext` |
| The menu bar with shortcuts, Undo and Redo labels, recent files, document rows; with `window` the host's own rows and their check marks | `menus.bar {window?, switches?, platform?, ...}` |
| The Script and Filter menus' rows | `menus.dynamicRows` |
| A glyph cell's context menu | `fontView.glyphMenu` |
| Show All Masters | `editView.allMastersItems {glyph}` |
| Every shortcut with where it works, the tools' letters and the numbered keys | `settings.listShortcuts {platform?}` | merged |
| Which engine command a key runs | `shortcuts.resolve {key, cmd?, ctrl?, alt?, shift?, place?, tool?}` |

## Lines of text

One query lays out lines in the document's font as it is now: `textPreview.layout` with `lines`. From Rust the same is
`glyphcraft_engine::cmd::text_preview_lines::lines(session, &LinesAsk)`, and in a place `cx.lines(&ask)`.

The query and `lines` wait when the whole font has to be built. A window does not: `lines_now` gives the build back
(`live_lines::Wanted`), to run on another thread and to hand to `live_lines::keep_built`, after which the lines are asked
again. `cx.lines` does all this and answers `LinesNow::Building` meanwhile: the place draws its plain letters, keeps
nothing made of that answer, and asks again in the next pass, which comes by itself when the build is done
(`crates/ui/src/shell/line_work.rs`). An edit during a build is safe: the build is used only where it follows the font as
it is by then.

Where automatic feature code goes by drawings (figures with `.lf` forms), an edit of such a drawing takes a build. While an
interaction is open on the document, `lines_now` goes on with the build it has instead, with the advances, kerning and
marks as they are now, and says so: `passing`. Keep nothing made of such lines and ask again: once the interaction is
over they take one build, though the font may be the one they were made for. `lines` and the query never do this.

- Ask once for everything shown at one place on the axes: at most 2,000 lines of at most 1,000 items, 20,000 together.
  A line is a string or a list of glyph names. The place is a `master`, an `instance` or a `location` (internal
  coordinates; a missing axis stands at the origin master).
- `script` and `language` are OpenType tags (`arab`, `URD`). `features` are `tag`, `-tag` or `tag=value`.
- Each glyph comes with its name, the item it came from (`item`, the first of its cluster), its origin (`x`, `y`) and its
  advance, in font units from the line's left end, from left to right in either direction.
- A mark that another glyph holds has `on`: the holder's index in the line, the holder's anchor and the mark's own, each
  with its place on its glyph, and the offset from the holder's origin to the mark's. Moving a mark on this letter means
  moving `anchor` on the holder; moving it on every letter means moving `mark` on the mark.
- `message` with `shaped: true` says what the font leaves out of the lines: so far the marks of a text
  whose script and language are a language system without the font's features for marks, as when the feature code has no
  `languagesystem` for Hebrew and no Hebrew pair is kerned, or writes `GPOS` rules for a script it does not list.
- A character the font lacks comes as `char` with half an em of room. A joiner or a variation selector it lacks joins
  or selects as it would in the font, and draws nothing.

Ask again after every edit: a line is always what a full build of the font as it is now would shape. The session keeps
a few builds and remakes the advances, kerning and marks of the glyphs asked for (`live_lines.rs`,
`crates/compile/src/live.rs`), so an edit of an outline, a side, an anchor, a component's place or a kerning value, a
new pair in a script that is kerned, and another place on the axes take no build. A build comes with a new, removed or
renamed glyph, a new anchor, another kerning group, a removed kerning pair, the first pair of a script and any change
of the feature code, of a file it includes or of the font's settings. Undo finds the build before it. Included files are
looked at once per revision of the document.

Some fonts take a build after every edit of a glyph or of the kerning: those whose code has tokens (`$…`), those
with contextual marks or optical bounds, and those whose settings leave out or rename glyphs or filter the drawings.
Where the drawings, the code or the settings differ from place to place (alternate layers, `condition`, variable values,
parameters of a master, a designspace rule that swaps glyphs there), the place has a build of its own.

The other panel queries (Font Info rows, Kerning window, Space Center, Text Preview, Master Compatibility,
hinting, Bitmap editor and more) are in the catalogue under their area's prefix. `spec/panels.toml` lists every panel
with the queries it reads, the commands it runs and the events that should make it re-read; `cargo xtask panels`
checks it against the registry and writes `docs/panels.md`. A test (`crates/engine/tests/engine/query_shapes.rs`)
runs the panel queries and compares their replies with their params docs.

The session also keeps the edit state a second UI or an agent must see the same way
([decision 0010](decisions/0010-hosting-the-engine.md)): each document's tabs with their text, master, shown layers
and preview settings, the View menu's switches, and the state some tools and palettes read (`edit_tabs.rs`,
`view_state.rs`). Camera, scroll, dock, palette placement, hover and selections stay in the host. The headless tool
driver keeps its own selection for the `edit.*` methods (`crates/editing/src/driver.rs`).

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
| several `query` calls at one revision | `engine.queries` | `run_queries` |
| `begin`, `preview`, `commit`, `cancel` | `interaction.begin`, `.preview`, `.commit`, `.cancel`, `.state` | `interaction_begin`, `_preview`, `_commit`, `_cancel` |
| event push | `events.subscribe {since?, kinds?}`, `events.unsubscribe` | `resources/subscribe` on the document or a glyph, then `notifications/resources/updated` |

`glyphcraft-cli control` serves the control protocol over a session in the CLI process, without a window. Only it has
`engine.queries`, `interaction.*` and `events.subscribe`; the window's control server does not answer them yet.
`control.methods` describes each method's parameters and result.

## In the browser

Every crate below the UI builds for `wasm32-unknown-unknown` (`cargo xtask wasm`), and the command catalogue is the
same there. Files live in a store in memory: `files.put` keeps a file's bytes under an absolute path, `files.get`
gives them back, `files.list` and `files.remove` manage them (`crates/engine/src/cmd/files_store.rs`). `file.open`
reads a file the host put there, and what `file.save`, `file.saveAs` and `file.exportUfo` write is taken back with
`files.get`; the compiling exports give their fonts in the reply when `destination` is left out. A command that still needs a real file system refuses with `not supported yet:` and what it was doing.
A host may also read the bytes itself and open the font with `Session::add_document`.
