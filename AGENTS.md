# GlyphCraft: instructions for agents

GlyphCraft is a clean-room, open-source, Rust-only professional font editor and command-line font
tool suite. It follows the conventions of the ArtCraft Crafting Apps (VectorCraft, PhotoCraft…):
every action is a command, and the UI, the CLI, a JSON control channel and an MCP server all run
the same commands. The primary reference for the editor is Glyphs 4; for the command line, AFDKO
(fonttools, fontmake and fontc are oracles). Code and original assets are MIT OR Apache-2.0.

## Start every session here
1. Read the first section of [`docs/status.md`](docs/status.md): where the work stands and what to pick up.
2. Read the honest assessment in [`ROADMAP.md`](ROADMAP.md). Unless the user gives you a task,
   take the next one from its "What to build next" list.
3. Before coding a feature, read its entry in `spec/features/*.toml` and its notes in
   `docs/spec/`, then follow [`docs/execution-plan.md`](docs/execution-plan.md): orient → write →
   try it in the app → record → commit.

Deeper reading, on demand: [`docs/architecture.md`](docs/architecture.md) (crates, layers, the
model, commands), [`docs/decisions/`](docs/decisions/) (why things are the way they are),
[`docs/testing.md`](docs/testing.md) (what to test, oracles, corpora), [`docs/development.md`](docs/development.md).
For a UI or another host driving the engine: [`docs/engine-api.md`](docs/engine-api.md).

## Non-negotiables
- **Clean-room.** Behaviour comes from public documentation and from watching the reference apps
  run on our own synthetic fonts. Never read, disassemble or copy anything inside a proprietary
  app. Never read or copy GPL/AGPL source (FontForge, Fontra, Inkscape…); their public user docs
  are fine. Permissive code (Apache/MIT/BSD: AFDKO, fonttools, fontc, fontations) may be read and
  ported with attribution in the file header and `NOTICE`. Write every sentence yourself: feature
  names, menu labels, shortcuts and file-format keys may match a reference; prose may not. Full
  rules: [`docs/clean-room.md`](docs/clean-room.md).
- **Assets.** Nothing from a reference app, ever. Every asset has a row in
  [`ASSETS.md`](ASSETS.md). No compiled font is committed anywhere: build test fonts in code, fetch
  real ones with `cargo xtask corpus --fetch`. Reference screenshots stay in the git-ignored
  `plan/local/`.
- **Never crash.** A crash loses unsaved work, and files, pasted data, MCP and control messages
  and command parameters are all untrusted.
  - Fallible work returns `Result`; failures reach the user as a message, never as an abort.
  - Workspace lints ban `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!` and
    `unimplemented!` outside tests. Use `?`, `ok_or`, `let … else`, `if let`, `unwrap_or*`.
  - Indexing and slicing (`v[i]`, `&s[a..b]`) are banned by lint too: use `.get(…)`.
  - Not caught by lints: integer division by something that can be zero, unsigned subtraction,
    counts and sizes read from input (cap every one with a named limit), floats that are not
    finite, recursion without a depth limit, work that grows faster than its input.
  - A dependency can panic, or allocate without bound, on what you hand it. Validate first (see
    the limits at the top of `crates/model` and `crates/compile`); every entry point also runs
    under `glyphcraft_engine::guard`, which cannot catch an out-of-memory abort.
  - A panic on a file, on pasted data or on a message from outside gets a test that panicked before
    the fix.
- **Everything is a command.** User-visible behaviour is a command (id, label, menu path, shortcut,
  params doc, `enabled`, `run`) in `src/cmd/` of the crate of its area, `crates/engine-<area>`, and
  `crates/engine/src/cmd/mod.rs` lists its table. An area uses `engine-base` and no other area. Commands
  take explicit targets in their parameters; none depends on UI state. A command that fails
  changes nothing. View and window state only: shell commands, each area's `Module` listed in
  `MODULES` of `crates/ui/src/shell/commands.rs`.
- **List first.** What the app does and shows is in the feature list, `spec/features/*.toml`; what is
  built is in `spec/status.toml`, one line per number ([`spec/README.md`](spec/README.md)). The
  change that builds a feature changes its line; `cargo features` checks both files.
- **Layering** is enforced by `cargo layers`. Nothing below L6 depends on egui, eframe,
  winit or rfd. Register a new crate in `xtask/features/src/layers.rs`.
- **The UI is thin.** Panels read engine state and act through `app.run(id, params)`. Colours and
  sizes come from `theme::Tokens`.
- **Rust only**, no handwritten JS/TS, no webview shells. One exception: the short script inside the exported test
  page, for its sliders and number fields; it loads nothing, and the page works without it. **Never break wasm** (`cargo xtask wasm`).
- **No vendor names in user-visible text** (labels, params docs, MCP tools, CLI help):
  `cargo xtask brands` fails on them. Say "the reference app". Markdown docs and `spec/` may name
  the references.
- **Oracles decide compiler questions.** Where GlyphCraft and a reference compiler disagree on a
  table, the difference is either fixed or written down in `docs/spec/40-compile.md` with the reason.
- **Build seldom.** Write the whole piece of work, check it once, build the app once, try everything in
  it. No test runs while working, never the whole workspace. Before a commit: `cargo fmt --all`. One piece of work per commit, named by its
  number or task id.
- **Few tests.** Write one only where a mistake would go unnoticed in the app and cost somebody their
  work or give a wrong font: saving, opening, Undo, export, arithmetic nobody sees. None for panels,
  menus, labels or layout. The rule in full: [`docs/testing.md`](docs/testing.md) › What to test.
- **The gate** is `cargo xtask ci` (fmt, clippy with the no-panic lints, tests, features, assets,
  brands, layers, wasm). One agent runs it once before a version, not after a task.

## Running and looking at the app
- Build with `cargo app` (the app) and `cargo cli` (the command line tool), then run
  `target/debug/glyphcraft` or `target/debug/glyphcraft-cli`: they share every compiled crate
  (`docs/development.md` › Fast builds).
- `glyphcraft --control 7985 [file.glyphcraft]`: the desktop app with the control
  channel. The sibling apps default to port 7979; if the log says the port could not be bound,
  pick another, or your requests reach a different app.
- Drive it with JSON lines on `127.0.0.1:7985`, e.g.
  `{"id":1,"method":"engine.execute","params":{"command":"glyph.newGlyph","params":{"name":"A.alt"}}}`.
  Methods: `docs/control-protocol.md`.
- Headless: `glyphcraft-cli run --cmd path.addPath --params '{…}' --export out.ttf`,
  `glyphcraft-cli commands`, `glyphcraft-cli mcp --headless` (`docs/mcp.md`).
- For UI work, use the feature in the running app and look at the result (`ui.screenshot`). That
  is the test.
- The window is being written new, in small crates. Nothing new goes into `crates/ui`; code that is
  still good moves out of it.
- Parallel agents: one `CARGO_TARGET_DIR` each, never two agents in one crate, new commands in
  a new `cmd/<area>.rs` module, manifests written atomically.

## Keeping the picture honest
- `spec/status.toml` is the shared picture: change the line of the feature in the same change that
  builds it. Grade by what works, tried in the app or by a test, not by whether a command exists, and
  err low. `ROADMAP.md` says what comes next.
- No time estimates: never estimate agent hours (`docs/execution-plan.md` § 6). Report progress
  by what works and by `spec/status.toml`.
- `docs/status.md` is the hand-over note: sessions end abruptly, so a tree that compiles plus that file is
  how the next agent picks up. Update it before you stop.
- Everything under "Open questions" in `docs/spec/`, and the `open` pairs of the feature list, has not
  been confirmed. Don't treat it as fact. Check it in the running reference app, on our own fonts or
  in a public tutorial video, or ask the owner; then correct the entry.
