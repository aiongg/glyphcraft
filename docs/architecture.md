# Architecture

How GlyphCraft is put together, and why. The M0 skeleton implements the shape described here with a
thin slice of behaviour; sections say **today** for what exists and **planned** for what the
milestones add. Decisions with alternatives are recorded in [`decisions/`](decisions/).

## One picture

```
            people                         agents                       scripts, CI
              │                              │                               │
        ┌─────▼─────┐   JSON lines    ┌──────▼──────┐  stdio JSON-RPC  ┌─────▼──────┐
        │ glyphcraft │◄────────────────│ control     │◄─────────────────│ glyphcraft- │
        │ (desktop, │  127.0.0.1:port │ protocol    │   MCP (attached) │ cli        │
        │  web)     │                 └─────────────┘                  │ run, mcp…  │
        └─────┬─────┘                                                  └─────┬──────┘
   L6   ui: menus, panels, tools' overlays                 mcp: tools ───────┤ (headless)
              │  app.run(id, params)                                         │
   L5   engine: Session ── execute(id, params) ── command registry ── history, journal, guard
              │
   L4   tools: pointer and key events → commands (begin / preview / commit)        (4 tools today)
   L3   format · compile · decompile · io-glyphs · io-ufo · io-svg · oracle · render · tables · proof   (skeletons: tables, proof)
   L2   pathops · interp · spacing · textlayout · shaping · components · features · fontinfo · hinting · color · audit · glyphquery · plugins   (skeletons: interp, shaping, fontinfo, hinting, color, plugins)
   L1   model: Font ─ masters ─ glyphs ─ layers ─ shapes (pure data, Arc-shared)  ·  medial (strokes kept along the medial axis)  ·  scan (pictures of letters to outlines)  ·  autohint (skeleton)
   L0   geom (kurbo)  ·  standalone crates: plist, cff, ttasm, container, glyphdata, fea, imagery  (skeletons: ttasm, fea, imagery)
```

Everything a person does goes through `app.run(id, params)`, which is the same call the control
channel, the MCP server and the CLI make. There is no second way in.

## Layers

`cargo layers` enforces this table (`xtask/features/src/layers.rs`). A crate uses only lower layers.
Nothing below L6 may depend on a UI toolkit. Everything from L0 to L6 builds for
`wasm32-unknown-unknown` (`cargo xtask wasm`). The test kit is a dev-dependency only.

| Layer | Crate | State | Holds |
|---|---|---|---|
| L0 | `geom` | today | kurbo re-exports; cubic → quadratic; rounding. Later: extremes, inflections, curve fitting, quadratic → cubic (qu2cu, M12) |
| L0 alone | `plist` | today (OpenStep); XML in M1 | OpenStep and XML property lists, reading and writing, keeping spelling, key order and layout (for `.glyphs` and UFO) |
| L0 alone | `glyphdata` | today (M4.1) | the glyph database: record lookup by nice, alternative and production name and code point, synthesis for suffixes, ligatures and code-point names, production names, nice and canonical names, the naming rules, direction, the default sort key, search, and custom `GlyphData.xml` files read within limits. Built-in tables (`data/glyphdata.bin`) compiled from GlyphsInfo, the Adobe Glyph List and the UCD by `cargo xtask glyphdata`; equal to fontc's and glyphsLib's answers on the cross-check apart from listed causes |
| L0 alone | `cff` | today (M2.3a: static CFF writer) | CFF tables from plain data: DICTs, INDEXes, charsets, Type 2 charstrings with the reference's specialiser, width optimisation and FontBBox; byte-identical to fontTools on the cross-check. Later: subroutiniser, hints (M10), CFF2 (M9), CID-keyed fonts (M12). Not in any crate we can use |
| L0 alone | `container` | today (M2.4a: WOFF 1, untransformed WOFF2) | WOFF and WOFF2 wrapping and unwrapping of sfnt fonts, as fontTools writes them; `crates/decompile` reads WOFF through it. Later: the WOFF2 glyf/loca and hmtx transforms (M2.4b), collections (M12) |
| L0 alone | `fea` | M8 (created by M8.1) | the feature compiler: virtual files, glyph order and generated lookups in, `GSUB`, `GPOS`, `GDEF`, `BASE`, `name` and `STAT` bytes and the table-block values out, diagnostics by file and byte span. Wraps fea-rs 1.0.0 and is the only crate that sees its `write-fonts` 0.52; every call runs behind limits checked first, on a big-stack thread on native targets. `FeaVariations` is M9's interface for variable fonts |
| L0 alone | `ttasm` | M10 (skeleton M10.1, filled by M10.16) | TrueType bytecode: assembler and disassembler (our text syntax, fontTools mnemonics), decoder, static analysis of stack depth, functions, storage and twilight points for `maxp` |
| L0 alone | `imagery` | M11 (created by M11.1; bodies M11.12) | image files: format and pixel size from the header alone, PNG, JPEG and TIFF decoded to RGBA within size and pixel limits and turned upright as their orientation tag says, RGBA written as PNG; PDF and PSD recognised, not decoded. On the `image` crate's PNG, JPEG and TIFF decoders; builds for wasm |
| L0 alone | `ttinstr` | M10 | TrueType instruction assembler and disassembler |
| L1 | `model` | today (M0 subset) | the font source model, pure data |
| L1 | `scan` | tracing, steps 1 and 2 | from scans and photos of printed and written pages to outlines: the page straightened, its columns read one after the other, lines found, and the letters of a line found and named by its text, typed or pasted, changes that recalculate only what depends on them, handwriting tidied; several pictures of one letter averaged and ordered, one picture traced to few nodes with nodes at the extremes, straight stems and true corners, offset and stem widths. Gray pictures and geometry only, within size limits and cancellable. Depends on `geom` only. Measured by `cargo xtask trace-bench` |
| L1 | `autohint` | M10 (skeleton M10.1, port M10.8 to M10.13) | the PostScript autohinter, ported from AFDKO's otfautohint: pure functions from cubic contours and a validated zone-and-stem set to stem hints, hint masks, counter masks and flex, one master or several compatible ones; stem and zone reports; override sets. Depends on `geom` only; overlap-free contours come from the caller |
| L2 | `pathops` | M3 | overlap removal, booleans, offset, corner operations, clean-up (on linesweeper) |
| L2 | `interp` | M9 (created by M9.1) | the designspace (axes, internal and external coordinates, Axis Location and Axis Mappings, virtual masters, the origin), glyph sources with intermediate and alternate layers, compatibility checks, static instances with extrapolation, and the alternate-layer region overlay. Depends on `model` and `geom` (whose `VariationModel` it builds on) |
| L2 | `spacing` | metrics keys and sidebearings built (M5.1); kerning by M5.2 | metrics keys, sidebearings, kerning lookup, groups, locks, Clean Up and Compress, the kerning-text and AFM formats. Depends on `model`, `geom` and `components`, which says whether a layer gets its width from alignment |
| L2 | `shaping` | M8 (created by M8.1) | text shaping with harfrust on a layout-only preview font, UAX #9 ordering with unicode-bidi, and script itemisation from `icu_properties`. Glyphs typed by name reach the shaper as private-use code points; advances come live from the model. `textlayout` uses it (a same-layer order `shaping` → `textlayout`) ([decision 0007](decisions/0007-feature-compiler-and-shaper.md)) |
| L2 | `textlayout` | built (M5.6) | text as a list of items (glyph, missing character, placeholder, line break) with a cursor, a selection and the current glyph; display strings read and written with `/name` escapes and `/Placeholder`; the layout of those items with advances from the linked metrics source, kerning by mode, the three writing directions, line breaks and wrapping at the line width, and hit testing. Edit View, the previews, Text Preview, `ui.render` and hit testing use it. Depends on `model` and `spacing` (a same-layer chain in `xtask/features/src/layers.rs`) |
| L2 | `components` | M6 (created by M6.1) | the reverse component index and dependency order, anchor propagation (M6.1), automatic alignment and derived metrics (M6.2), composition from the glyph database and recipes and the default-anchor table (M6.3), decomposition helpers. Pure functions on `model`, `geom` and `glyphdata`. Smart and corner components are drawn by `model`'s outline resolution (M6.4); caps, segments and brushes wait for M13 |
| L2 | `color` | M11 (created by M11.1) | colour fonts as pure functions on `model`, `geom` and `imagery`: `Color Palettes` as typed data, colour layer kinds and their paint order, the paint graph Edit View, Font View, Text Preview and the SVG and COLR writers all read, the instance switches resolved into one export plan, bitmap strikes, SVG documents, and the `AssetStore` trait image bytes come through (the engine's file store, `MemoryAssets` for tests and the web build) |
| L2 | `features` | partly built (M5.17: pair kerning); the mark writer M6.17; the rest M8 | the generated pair kerning as `GPOS`, ported from fontc's kern writer: pairs resolved per master in lookup order, split into lookups by script and direction, `kern` and `dist`; a reader of the pair kerning of compiled fonts for tests and the oracle. Depends on `model` and `spacing` (a same-layer chain in `xtask/features/src/layers.rs`). In M6.17: the mark writer (mark, mkmk, abvm, blwm, curs) and the `GDEF` classes and carets, ported from fontc. Later (M8): feature-code preprocessing (tokens), automatic features, compiling (on fea-rs). M9.11: the reference's variable feature syntax lowered to condition sets, variation blocks and variable values, with the region overlay of `interp` (a same-layer chain too) |
| L2 | `fontinfo` | M7 (created by M7.1) | the custom-parameter catalogue (`catalog_data.rs`) and the value checks (M7.2), the General field lists, master and instance addressing and the row clipboard (M7.3), scaling a font to a new units-per-em (M7.4), the glyph-set parameter grammar (M7.9) and text tokens (M7.13). Pure functions on `model`, `plist` and `geom`; the compiler's export parameters, the engine's commands and export steps, and the Font Info window use it |
| L2 | `hinting` | M10 (skeleton M10.1) | typed PostScript hints and TrueType instructions over the stored layer hints, node references and their upkeep after edits, hint settings per master and instance, the font-hint checks, the TrueType execution model, the compiler from instructions to glyph programs with our own `fpgm`, `prep` and `cvt `, and the TrueType autohinter. Depends on `model`, `geom`, `autohint`, `ttasm` and `glyphquery` (a same-layer chain in `xtask/features/src/layers.rs`) |
| L2 | `glyphquery` | today (M4.5) | which glyphs Font View shows: the search matcher, smart-filter rule trees compiled to the glyph predicate language (the Custom rule, global-guide filters and, in M8, the feature-code glyph tokens), list filters and folders, sidebar entries (categories, scripts and languages, `Groups*.plist` entries) and how a selection of them combines, and the glyphs an entry expects that the font lacks. Rule trees, predicates and patterns are read within depth, length and regex size limits |
| L2 | `audit` | today (M3.17: 34 outline checks); the rest M12 | the checks of `docs/spec/21-qa.md`: a registry with ids, severities, profiles, thresholds and fixes, and pure check functions from one layer to findings. The `audit.*` commands run them |
| L2 | `plugins` | interface fixed (M13.1); the host M13.2 | sandboxed WebAssembly modules of five kinds (filter, reporter, check, script, format) on `wasmi`: the manifest and parameter schema (the sibling apps' format), loading and one call under fuel, memory, time and call-depth limits, the layer JSON modules read and the checked filter output, reporter drawings and their cache, check findings, the rounds of a script run and its capped steps, the two calls of a format module, the session's registry of installed modules, and the `Filter` export parameter string. Depends on `model` and `geom`; builds for wasm32. The engine keeps the registry, the macros (`macros.rs`), the command log (`log.rs`) and extension indexes (`extension_index.rs`) in `extensions.rs` |
| L3 | `format` | today | the native `.glyphcraft` format, atomic writes |
| L3 | `compile` | today (M2.1: staged pipeline) | model → OpenType binary |
| L3 | `decompile` | M1 | OpenType binary → model, for opening compiled fonts. In M12: Type 1 (PFA, PFB) and bare CFF reading |
| L3 | `io-glyphs` | M1 | `.glyphs` 2, 3, 4 and `.glyphspackage`, reading and writing, lossless |
| L3 | `io-ufo` | M1 | UFO and designspace, reading and writing, lossless |
| L3 | `io-svg` | today (M3.8) | SVG outlines in and out, and the clipboard fragment format. Reading runs on usvg, after a first pass that checks the limits and rewrites the document as geometry only. In M12: SVG fonts |
| L3 | `oracle` | M2 | compiled fonts compared table by table with a reference compiler's build (the oracle harness behind `glyphcraft-cli oracle`); runs the reference tools as subprocesses |
| L3 | `tables` | today (M12.1a: sfnt reading and writing; the tools are skeletons) | the binary tools behind the CLI: sfnt reading and writing with table pass-through, table actions and `tables show`, collections, TTX, text views, layout normaliser and feature writer, rename and reorder, metrics, subset, instance, merge, transform, optimize, dehint, outline repairs, conversion, diff, variation utilities. One module per tool. Same-layer order: uses `compile` and `decompile` |
| L3 | `proof` | today (M12.1a: skeleton) | proof sheets: page layout and the SVG, HTML and PDF (pdf-writer) writers. Same-layer order: uses `render` and `tables` |
| L3 | `render` | today (M3.2) | glyph layers and lines of glyphs to RGBA images and PNG (tiny-skia, nonzero fill): `ui.render`, Edit View's filled glyphs, coverage measures |
| L4 | `tools` | today (M3.3: Select, Lasso Select, Hand, Zoom) | pointer tools: events in, commands and overlays out; hit testing, snapping, the selection and the Edit View keys |
| L5 | `engine-core` | today | the session-free parts of the engine: `EngineError`, command parameters, user settings, the edit clock and the panic guard. Same-layer order: `engine-base` builds on it |
| L5 | `engine-base` | today | what two or more command areas use: `Session` and `DocState` with all their methods, history, files, the type of a command and the registry, shared functions. Same-layer order: builds on `engine-core` |
| L5 | `engine-layers`, `engine-spacing`, `engine-drawing`, `engine-color`, `engine-features`, `engine-glyphs`, `engine-export`, `engine-masters`, `engine-automation`, `engine-fonttools`, `engine-audit`, `engine-hinting` | today | the commands, one crate per area. Same-layer order: each builds on `engine-base` and on no other area, so an edit in one rebuilds that one and `engine` |
| L5 | `engine` | today | puts the command tables of the areas together, holds the dialogs and the menus, and offers all of the engine under one path (`glyphcraft_engine::…`), which is what the UI, the CLI and the other hosts use. Its `Session` wraps the one of `engine-base` and installs the commands when it is made |
| L5 | `editing` | today (H.draw.1) | editing state without a window: the edit target (glyph, layer, side, path focus) resolved against a font, the scene the tools work on, the command targets a selection supplies, and the selection's upkeep after edits. Same-layer order: builds on `engine` |
| L6 | `kit`, `widgets` | today | what every part of the window builds on: the interfaces of a part, the feature list, controls, colors and sizes, icons; and the blocks of dialogs and panels. Same-layer order: `craft-ext`, `kit`, `widgets`, then the parts |
| L6 | `shell`, `bars`, `canvas`, `glyphs`, `panels`, `dialogs`, `windows`, `font-info`, `alternates`, `trace-pages` | today | the window on the craft framework, a crate for each part ([window.md](window.md)). No part uses another; `shell` uses `host` |
| L6 | `craft-ext` | today (UI.34) | framework pieces craft lacks, in craft-libs' layout and free of GlyphCraft code, used by the crates of the window ([decision 0009](decisions/0009-framework-gaps-staged-here.md)) |
| L6 | `mcp` | today | the MCP server |
| L6 | `host` | today | what a front end runs beside its session, with no UI toolkit (`cargo layers` refuses one): one tick for the settings folder, recovery copies, extension folders, files changed on disk and External Preview; the launch rule; the preview web server and the TrueType preview page. Same-layer order: `shell` uses its preview types and page |
| – | `testkit` | today | fixtures, junk parameters, invariants |
| L7 | `glyphcraft`, `glyphcraft-cli`, `xtask` | today | apps and tooling. `glyphcraft-web` (the same app in the browser) joins at M3 |

A new crate is created in the lowest layer that works, starts with the no-panic lints (they are
inherited from the workspace), and is registered in the layering table in the same change.

## The model (L1)

**Today (M1.2 in progress):** `Font { source, family_name, units_per_em, version_major,
version_minor, metrics, masters, glyphs, extra }` with `metrics`, `masters`, `extra` and the glyph
table behind `Arc`s; the glyph table has a name index. Metrics are font-level definitions with
per-master values, as format version 3 stores them (`Font::metric`). `Glyph { name, unicodes,
export, layers }`; `Layer { id, master, width, shapes, anchors }`, where a master layer's id is its
master's; `Shape::{Path, Component}`; `Component { glyph, transform }` with the transform kept as
written (`Decomposed` or `Matrix`). Every struct keeps what it has no field for in an `Extra`:
entries tagged by format family, each a property-list value with its spelling and layout.

**Axes, metrics, stems and numbers, and the values on them** (`crates/model/src/per_axis.rs`, `axis_list.rs`, `by_master.rs`, `ids.rs`):

- Every axis, metric, stem, number and style of an open document has a number (`AxisId`, `MetricId`, `StemId`, `NumberId`, `StyleId`)
  that no other gets, also not after Undo.
- The definitions are lists of the font (`Defs`), read as slices and changed through `edit()`, which numbers a new one.
- `PerAxis` is a value for each of some axes: the place of a master or a style, what an intermediate or alternate layer says. It
  names its axes by their numbers. Their order is in `Font::axes` alone, so a new order changes no position.
- For a list in the order of the axes ask `in_order(&font.axes)`, for one value `design` or `at_place`; `font.axes.at(list)` makes a
  position from a list.
- A master's metric, stem and number values are kept in the same way (`Keyed`). `font.metrics.with(&values)` goes through the
  definitions that have a value; who takes a definition out calls `Font::forget` for its values.
- Two fonts count separately. Before a master, a style or a layer goes from one font into another, or is compared with
  it, `Font::with_ids_of` gives the axes with the same tags the same numbers, and so with metrics, stems and numbers that are the
  same. A layer that goes as text takes `Layer::leave_axes`, and `Layer::join_axes` on the way back.
- A file has positions as lists: `Font::as_file` is the font numbered 1, 2, 3 in the order of its lists, and a font is always
  serialized so.

**Shapes, nodes, guides, notes and hints** (`crates/model/src/ids/shapes.rs`, [decision 0012](decisions/0012-ids-of-shapes-and-nodes.md)):

- Each has an id while its document is open: `ShapeId`, and `NodeId` for a node, which counts within its layer. No file has them, and
  `==` leaves them out.
- The end of every edit numbers what has no id. A shape or node that was drawn anew gets the id of the one it stands for, by its place
  or its index. So most commands do nothing for this. Decision 0012 lists the exceptions, such as a node of another layer that is put
  into a path that stays (`Node::anew`).
- `Kept` says where each node and shape of a layer is after an edit. Hints, instructions, corner components, links of guides and metric
  lines, and stored selections name nodes by the numbers of the file, and are rewritten with it after each edit.

**Planned (M1):** the full model of [`docs/spec/30-source-formats.md`](spec/30-source-formats.md)
§ Recommended model. In short ([decision 0003](decisions/0003-source-model.md)):

- **One document per family**, shaped like the primary reference's file format (version 3 plus
  the version 4 additions): axes, masters, instances, glyphs with a layer per master plus backup,
  intermediate, alternate and colour layers, kerning by master, features as prefixes, classes and
  features, ordered repeatable custom parameters. UFO and designspace map into it with a short
  carry list; the reverse would push most data into untyped dictionaries.
- **A tree of `Arc`s.** A snapshot is a clone of the root. An edit copies the path from the root
  to what changed (the glyph table, one glyph, one layer) and shares the rest.
- **Lossless by construction.** Every struct carries an `extra` map tagged with the format family
  a key came from; numbers remember how they were written. Writers put back what readers did not
  understand.
- **Pure data.** No I/O, no caches, no UI state. `Font::check()` states the invariants: what a
  file must pass to load and what every command must leave true (names, code points, one layer
  per master, finite coordinates within a limit, well-formed node lists). `check_changed` applies
  them only to the glyphs an edit touched, so an edit does not cost a pass over the font.
- **Bounded work.** Resolving an outline is limited in component depth, in total segments and in
  coordinate range, so a hostile source cannot make it run away.

Node convention: nodes are in path direction; off-curve nodes precede the on-curve node that ends
their segment; a closed path's first segment may wrap. `Path::to_bez()` turns a node list into
Bézier segments or says what is wrong with it; nothing else interprets node lists.

## Commands (L5)

A command is a `CommandSpec { id, label, menu, shortcut, params, enabled, run, journal }`
(`crates/engine-base/src/cmd/mod.rs`). `run` is `fn(&mut Session, &Value) -> Result<Value>`: JSON in,
JSON out. Ids follow the reference's menu structure (`file.*`, `edit.*`, `glyph.*`, `path.*`,
`filter.*`, `view.*`…), and noun prefixes for what has no menu (`kerning.*`, `font.info.*`,
`hint.tt.*`, `audit.*`, `tables.*`).

Each command module has a table (`specs()`) in the crate of its area, and `COMMAND_TABLES` in
`crates/engine/src/cmd/mod.rs` lists the tables in registry order: the order listings show commands in. The menus have an order of their own, the
table of groups and submenus in `crates/engine/src/menu_layout.rs`. The tables are installed
once per process (when a `glyphcraft_engine::Session` is made); `cmd::registry` builds the
registry from them, refuses an id registered twice, and answers lookups.

A command that touches files declares it: `files` lists every parameter that holds a path (read
or write, and its form), and `writes_files` marks a command that writes to disk, a query
included. The catalogue carries both (`file_params`, `writes_files`). The automation roots
(`crates/engine/src/file_access/`, `--automation-read-root` and `--automation-write-root` on the
MCP server and the desktop app's control channel) and the MCP server's `--read-only` read nothing
else. A test in `crates/engine-base/src/cmd/file_params.rs`
fails when a params doc names a path-like parameter that is not declared.

What `Session::execute` guarantees for every command, checked for the whole registry by
`crates/engine/tests/engine/command_sweep.rs`:

1. **It never panics.** Parameters are read through `params::Params`, whose accessors return
   errors naming the command and the key. A panic from a bug or a dependency is caught by
   `guard::catch_panic` and reported as an internal error.
2. **A failed command changes nothing.** `Session::edit` works on a copy and swaps it in only
   after the checks pass; around that, `execute` snapshots the session (pointers and labels)
   before a top-level command that is not a query, and restores it on any error.
3. **A successful command leaves every font valid** (`Font::check`).
4. **Changes are undo steps** (`crates/engine/tests/engine/undo_sweep.rs`). Fonts change only inside `Session::edit(label, |font| …)`, which
   pushes the previous root to the history. A document is modified when its font is not the one
   on disk, so undoing back to the saved state makes it unmodified again.
5. **Queries are not journaled**; changes are, with their parameters, so a session can be replayed
   (actions, bug reports, tests).

Rules for writing one ([decision 0004](decisions/0004-commands.md)):

- **Explicit targets.** A command names what it acts on in its parameters (`glyphs`, `layer`,
  node and shape references). The UI passes its selection; nothing in the engine reads UI state.
- **One command per action, not per place.** The same command serves the open document and, with
  a `document` path, a file on disk; the CLI's whole-font tools and the editor's menu items are the
  same commands with different targets. (Some pairs still have to be merged: [`spec/00-open-decisions.md`](spec/00-open-decisions.md), D2.)
- **Dialogs are parameter editors.** A menu item with "…" opens a dialog that fills the command's
  parameters and previews by running it inside an interaction that is rolled back on Cancel.
- **Commands of the window** (`crates/engine-automation/src/window_commands`)
  change only view and window state: zoom, panels, selection, which tab shows.
- Nested commands share the outer command's transaction. `command.batch` runs a list of commands
  as one transaction and one undo step per document it changed; actions and scripts build on it.
  A window tells its session which commands it runs itself (`Session::set_host_steps`), and the engine refuses a batch, macro or script with such a step before
  the first one runs (`crates/engine-base/src/cmd/host_steps.rs`); hosts without a window run the engine's own.
- **The tab that shows.** A command that works on the showing Edit View tab when its parameters name none has
  `.on_showing_tab(…)` in its table, and asks `Session::shown_tab` for the tab, which knows none for a command without
  that. A window keeps its tabs itself: it lends the session the tab that shows for such a command
  (`Session::lend_tab`) or refuses it with the reason, and refuses it as a step. No command reads the engine's tab strip in another way
  (`Session::showing_tab`, `edit_tabs`, `text_tabs`, `DEFAULT_TAB`) but those that a window runs itself: a test in
  `crates/engine/tests/engine/edit_tabs.rs` holds the list of the functions that do.

## Tools (L4)

A pointer tool turns events into commands and overlays; it never edits the document. A drag is
`begin` (snapshot), any number of `preview`s (the command re-run on the snapshot), and `commit`
(one undo step) or `cancel`. The control channel injects the same pointer and key events
(`ui.pointer`, `ui.key`), so an agent can drive the Draw tool exactly as a hand does, and every
tool gesture also has a headless command (`path.addPath`, `selection.move`…) with explicit
coordinates. The gestures are specified in the behaviour notes (`docs/spec/`).

**Today:** `crates/tools` has the Select, Lasso Select, Hand and Zoom tools as state machines,
the toolbox (active tool, temporary tools on Space and Cmd+Space, key routing), hit testing,
snapping and the selection model. Events arrive in font units with the view they were measured
in, so tolerances given in screen points hold at every zoom. A tool sees the document as a
`Scene`: one layer, its master's guides and metric lines, and its components' outlines.

A `Selection` has the numbers of one drawing. To keep one while the font changes, take a `Held` from it (`crates/tools/src/held.rs`): it
has the ids, and gives the numbers for the drawing there is then, without what is gone.

## History

One history per document, of whole-font snapshots. The limit is 10,000 steps; a step costs a few pointers plus the data that
changed.

A step keeps the font from before it; the font after it is the one that stands beside it in the history. A save fits the open font
to its file (the format it is read from, what each master states), and that is no part of a step: the steps beside it then keep the
two fonts of their own (`crates/engine-base/src/own_fonts.rs`). A font of the history is never changed to another format. Undo past
the save gives the old one back as it was, and the next save converts it.

A save that puts the files of images into the font, or takes them out, names them anew in every glyph. A step beside it that changed a
glyph with an image has no fonts of its own (`HistoryEntry::moved_files`): it is taken back with all that the save changed, or not at
all, and so every glyph names its files as the font holds them. The same goes for a batch that changes a glyph and saves in another
format. Undo in the Glyphs view gets past such a step also after Undo in other letters: it takes the font from before the step, with
those letters as they are now. Wherever a letter goes into a font that another format names the files of its images for, by Undo or
Redo in the letter or in the Glyphs view, the files that font lacks go along, and the step is refused when there is no place for one. A
letter that differs before and after a step only in those names is not changed by it, and stays as it is now. A whole font that comes
back into a document saved out of a UFO since holds the images itself that its UFO had (`assets::brought_back`): nothing looks for them in
`images/` there. The list of open tabs, which every save writes into the font's user data, is no change that Undo or Redo looks at.

Undo in a letter and in Font Info is a view of that one history (`crates/engine/src/cmd/edit_letter.rs`): `edit.undo` and
`edit.redo` with `glyph` or `scope` take one of its steps back out of turn, as a new entry on top. A letter has

- the steps that changed the letter itself, of which Undo takes back the letter's own part;
- the steps made while the letter was open, or in a component opened from it, that changed nothing but the letter and glyphs it was
  made of then, at any depth, attached corners and caps included. Undo takes back all of such a step. It stays a step of each glyph it
  changed as well;
- font-wide steps made while it was open, such as a kerning value.

The steps that changed a glyph stand in one order, wherever they are taken back. Undo takes a step back in a glyph only when it is
the newest that stands there, and Redo brings back only the one taken back there last. So Undo in a letter never takes later work
on another glyph with it, and Redo never brings older work back. Where a glyph the letter is made of has another step in the way,
the letter takes back or brings back its own part alone; a step without such a part is refused, and goes in that glyph. A later
change of the glyph ends the letter's Redo of it. In the Glyphs view one Undo takes what stands of the newest step in all its
glyphs, and one Redo brings back what one Undo took. A letter that only followed a step, such as one that took a
form of a mark when it was first drawn, keeps its drawing in every Undo and Redo of it. Written in it are single values, as the
steps that stand give them: which glyph a component stands for and where it is, the width and the mark of a spaced layer
(`edit_letter/followed.rs`). Alignment then places what it holds. So the same standing steps give the same font, in whatever order
Undo and Redo came to them, and what was set by hand in the letter stays. A font-wide step is no step of a glyph
it didn't redraw: it is in nobody's way.

`Session::work_in` says which letter is open; commands of an agent have none, so their steps belong to the
glyphs they changed.

## Compiling (L3)

**Today:** `compile(font, target, flavour, options)` builds a static TrueType font of one master,
or of an instance that sits at a master (`compile_ttf` is the first master). It runs in stages,
each a function of what the stages before it produced:

| Stage | Where | What it does |
|---|---|---|
| Export steps | `crates/engine/src/export_steps.rs` | on a copy of the font, per export job: linked sources, PreFilter, Scale to UPM, Filter; Export Folder names the sub-folder |
| Resolve | `Font::resolve` in `crates/model` | the glyphs, contours, components, metrics and names at the target; no `Extra`, no editing data |
| Preflight | `crates/compile/src/preflight.rs` | component cycles refused, missing components dropped, non-exported glyphs inlined and removed, code point conflicts refused |
| Export parameters | `export_params.rs` | Export, Keep, Remove, Rename and Reencode Glyphs and the Arabic presentation forms on the resolved glyphs; renames and removals go to the kerning writers |
| Glyph order | `order.rs` | the font's order, `.notdef` first and drawn when absent, at most 65,535 glyphs |
| Outline preparation | `outline.rs` | mixed glyphs and transforms beyond ±2 decomposed (everything for CFF), cu2qu, contours reversed |
| Table builders, assembly | `build.rs` | `glyf` with composites, `loca`, `cmap`, `head`, `hhea`, `hmtx`, `maxp`, `name`, `OS/2`, `post` |

The milestones add these stages:

| Stage | Where | What it does |
|---|---|---|
| Export steps (M7) | `crates/engine/src/export_steps.rs`, before the compiler, on a copy of the font | linked sources (Import Font, Import Master), PreFilter, Scale to UPM, Filter (components decomposed first), Export Folder |
| Export parameters (M7) | `crates/compile/src/export_params.rs`, right after resolving | Export, Keep, Remove, Rename and Reencode Glyphs and Arabic presentation forms change the resolved glyphs and hand a rename map to the kerning writer |
| Names and legacy `kern` (M7) | `info.rs`, `kern_table.rs` | the name parameters and properties, OS/2 classes, and the `kern` table when Export kern Table asks for it |
| Layout (M8) | `layout.rs`, through the `fea` crate | feature code assembled, tokens expanded and lowered, automatic features regenerated per target, compiled by fea-rs with the generated kerning and marks; `preview.rs` builds the layout-only preview font, with the automatic features `automatic.rs` keeps from the last build |
| Variations (M9) | `crates/compile/src/var/` (`compile_variable`) | the variable compile: the same stages for every source of the designspace from `interp`, then one table builder per module (`fvar`, `avar`, `gvar`, `HVAR`, `VVAR`, `MVAR`, `STAT`, feature variations, `CFF2`), each from plain data rather than the font |

The CLI, the control channel and the oracle harness all export through the engine, so the export
steps run for every export.

It is a pure function: the timestamp is an input, the same font gives the same bytes. The resolved
projection lives in the model because it reads every part of the font and nothing outside it; the
compiler's own choices (what to decompose, the order, the defaults) stay in `crates/compile`.

**Planned** ([decision 0002](decisions/0002-compile-pipeline.md), specified in
[`spec/40-compile.md`](spec/40-compile.md)):

```
source model
  → preflight (audit: what would fail or surprise)
  → resolve (export-time parameters, filters, glyph set, production names)
  → instance or keep masters (interpolate, or build the variation model)
  → outlines (decompose where required, remove overlaps for static, cubic → quadratic for TrueType)
  → glyph order
  → table builders (one module per table, each a pure function of the resolved font)
  → layout (preprocess feature code → fea-rs → GSUB, GPOS, GDEF, BASE; kern and mark writers)
  → variations (gvar, HVAR, MVAR, avar, STAT, fvar; CFF2 blends)
  → hinting (autohint or manual; instructions; CFF hints)
  → assemble (table order, checksums) → container (plain, WOFF, WOFF2, collection)
```

- We write tables with `write-fonts` where it has them, and ourselves where it does not: CFF and
  CFF2 in full, TrueType instructions, WOFF and WOFF2, collections, `kern`, the bitmap and SVG
  colour tables (`docs/spec/40-compile.md` § 3).
- **Oracles decide.** For every table, GlyphCraft's output from a corpus source is compared with
  fontc's and fontmake's (TrueType flavour) and fontmake's and makeotf's (CFF), by the `oracle`
  crate and `glyphcraft-cli oracle`. See [`testing.md`](testing.md).
- **Incremental by design.** Table builders are functions of small parts of the resolved font, so
  editing one glyph recompiles that glyph's entries and the tables that depend on bounds. The
  editor's live preview and the final export are the same code.

## File formats (L3)

- **Native** `.glyphcraft`: JSON, `{format, version, generator, font}`, stable key order, two-space
  indent, written atomically. Readers reject newer versions and oversized files. Planned: an
  embedded preview.
- **A native font as a folder**, with the same ending, for version control: `font.glyphcraft`, `order.txt`, a file per
  glyph, per master's kerning and per feature (`format::folder` lists them). It is the first choice for a new font. A save
  writes only the files that changed, and leaves alone what isn't the font's. Opening takes the folder or its
  `font.glyphcraft`.
- **`.glyphs` 2, 3 and 4 and `.glyphspackage`:** our own reader and writer, on our `plist` crate.
  No Rust crate writes the format, and the one that reads it is lossy by design
  (`docs/spec/30-source-formats.md` § 4). Round trips are byte-exact where the format allows.
- **UFO 2 and 3, designspace 4 and 5:** our own reader and writer, in the layout fontTools
  writes; norad reads our output in tests (decision 0003). Round trips are byte-exact for files
  ufoLib and designspaceLib wrote.
- **A save of several files** (a package, a UFO, a designspace, their images, a UFO export) is all or nothing: when it
  fails, every file is put back (`format::rollback`), and the error says so or names those that could not be.
- **Compiled fonts** open for editing through `decompile` and are written by `compile`.
- **SVG** (`io-svg`): outlines are read through usvg and written as a compact document. Only
  geometry is read; styling, text, images and effects are left out and reported. A first pass
  checks the file against size, nesting and expansion limits and rewrites it as geometry only,
  so usvg never loads files or decodes images.
- Everything else (`docs/spec/30-source-formats.md`) is import or export around these.

Saving in a foreign format reports what that format cannot hold as structured warnings in the
command's result, so an agent can read them.

## Agent surfaces

| Surface | Transport | Where | Today |
|---|---|---|---|
| CLI | process, JSON on stdout | `apps/glyphcraft-cli` | `commands`, `run`, `control`, `mcp`, and the font tools (`convert`, `info`, `compile`, `check`, `dump`, `tables`, `subset`, `woff`, `collection`, `autohint`, `features`, `variations` and more, one module each in `apps/glyphcraft-cli/src/sub/`). Options: [`cli-options.md`](cli-options.md) |
| Control channel | JSON lines, loopback TCP | `crates/shell/src/agents.rs` and `control.rs` (window), `crates/mcp/src/control.rs` (`glyphcraft-cli control`, no window) | `engine.*`, `document.inspect`, `events.*`, `control.*`; without a window also the `edit.*` tool methods; with one, screenshots ([`control-protocol.md`](control-protocol.md)) |
| MCP | stdio or HTTP JSON-RPC | `crates/mcp` | headless or attached to the app: the tools `list_commands`, `run_command`, `inspect_document`, `list_events`, four task tools, the window tools when attached, and renders; resources with subscriptions, prompts, completion, logging, progress and cancellation, permissions and automation roots ([`mcp.md`](mcp.md)) |

The request and reply shapes are the sibling apps'. The conventional control port is 7985 (theirs
is 7979), so an agent can drive GlyphCraft and VectorCraft side by side; the app listens only when
started with `--control PORT`. [`engine-api.md`](engine-api.md) describes the session calls a UI makes and how the
wire surfaces map onto them.

## The UI (L6)

The window is made of small crates on the craft framework (egui on wgpu through eframe). The desktop app
`apps/glyphcraft` registers the parts that stand in it (`registry.rs`) and starts `glyphcraft-shell`, which owns the
`Session` and draws title bar, tabs, menus and docking. Titles, menu rows, keys and buttons are read from the feature
list, so a row that nobody built is there and gray. [`window.md`](window.md) says how to add a part.

Text is English in code and in everything the app keeps. Translations come from
the catalogs in `i18n/locales` and the shared ones of craft-i18n
([decision 0011](decisions/0011-interface-languages.md), `crates/i18n`; the window does not use them yet). Command ids, the control channel, the CLI and MCP always use the English ids and
labels.

## Plug-ins and scripting (planned, M13)

No embedded Python ([decision 0005](decisions/0005-extensions.md)). The scripting surface is the
command registry itself: CLI `run --script`, `command.batch`, the control channel, MCP and macros.
A macro is a `.gcmacro` JSON file of command steps with arguments, run as one transaction and one
undo step; the Script menu mirrors the macros folder, and recording writes a macro.

Plug-ins are WebAssembly modules run in a sandbox (the `plugins` crate), with the manifest and
parameter schema the sibling apps use. There are four kinds: filters (one layer and parameters
in, the layer's new contents out), reporters (read-only layer data in, drawing primitives over Edit
View out), checks (one layer in, findings for the audit out) and scripts (a font summary and the
layers they ask for in, command steps out, limited to the commands the user allowed). An export step is a filter named
in the `Filter` or `PreFilter` export parameter. Modules add no command ids: `plugin.runFilter`,
`view.showReporter`, `audit.run` and `script.run` take a module id, so the registry stays static. Installed
modules belong to the session, not to documents.

## Never crash, concretely

- Lints: `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable`,
  `indexing_slicing` and `string_slice` are denied outside tests for every shipped crate (`xtask`,
  build tooling, is exempt); `unsafe_code` is forbidden.
- Limits on everything read from input, each a named constant: file size, node count, glyph
  count, code points per glyph, name length, component depth, segments per resolved outline,
  coordinate range, points per compiled glyph, line length and reply size on every protocol,
  connections, requests answered per frame.
- `guard::catch_panic` around command dispatch, each control request, each MCP request, each UI frame.
- The command sweep, format fuzzing by truncation and corruption, protocol tests with malformed
  input. Extend them with every importer, parser and protocol method.
- Dependencies are input too. Tests and an independent review found that the table writer
  overflows on points more than 32,767 units apart and on oversized name strings, panics on more
  glyph names than its `post` format can index, and that curve conversion and flattening allocate
  without bound on huge coordinates. Each now has a limit checked before the call
  (`MAX_TT_COORDINATE`, `MAX_TT_POINTS`, `MAX_FONT_GLYPHS`, `MAX_COMPONENTS`, `MAX_POST_NAMES` in `crates/compile`; `MAX_COORDINATE`,
  `MAX_OUTLINE_ELEMENTS`, `MAX_NAME_LEN` in `crates/model`) and a regression test.
- The panic guard cannot catch an out-of-memory abort, which is why unbounded work is treated as
  a crash.

## Performance targets

To be turned into a measured budget suite (`glyphcraft-cli bench`, planned for M12; bring
it forward when M3 starts). Until measured, these are aims, not facts.

| Operation | Target |
|---|---|
| Open a 3,000-glyph two-axis family | under 500 ms |
| Undo or redo | under 1 ms |
| Recompile one edited glyph for the live preview | under 16 ms |
| Full static compile, 3,000 glyphs | under 2 s |
| Font View scrolling, 10,000 glyphs | 60 frames per second |
| Remove overlap on one glyph | under 5 ms |

The plan is that the UI thread never blocks on compiling, saving or rendering previews: they run
on snapshots on worker threads, which the `Arc`-shared model makes cheap. Today everything runs on
the calling thread.

## Known scaling limits of the M0 code

Measured by the review of 2026-10-07. Fixed in M1.2: glyph lookup by name (now an index), the
copy of the font's top level on every edit (the parts are now behind `Arc`s), the double parse on
load, and undo steps for edits that change nothing. Still open:

- **An edit to a glyph copies the glyph pointer list** (one pointer per glyph): 80 µs at 3,017
  glyphs, under 2 ms extrapolated to 65,535, so the flat vector stays (`docs/plans/M1.md`,
  question 13). History is bounded by count, not yet by bytes.
- **A command that is not a query copies each document's history list** for its rollback snapshot
  (pointers and labels: about 0.5 ms at 10,000 undo steps). A persistent list removes it.
- **The menu tree is rebuilt every frame**, asking each command whether it is enabled. Fine at 27
  commands; cache it per document revision before there are hundreds.

