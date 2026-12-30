# Development

## Build, test, run

```sh
cargo check -p glyphcraft -p glyphcraft-cli      # once, when the piece of work is written
cargo fmt --all                                  # before each commit
cargo xtask ci                                   # the gate, once before a version (see below)
cargo app                                        # builds the desktop app: target/debug/glyphcraft
cargo cli                                        # builds the command line tool: target/debug/glyphcraft-cli
cargo engine-test kerning_pairs::                # one module of the engine's integration tests
cargo nextest run -p glyphcraft-engine kerning_pairs::          # the same with nextest (name filter; -E 'test(/regex/)' for more)
cargo test --profile measure -p glyphcraft-oracle --features oracle --test kern -- --ignored   # speed measures and oracle runs
cargo run -p glyphcraft                           # the desktop app (docs/ui.md), with a new font
cargo run -p glyphcraft -- file.glyphcraft --control 7985   # + the JSON control channel
cargo run -p glyphcraft-cli -- commands           # the command catalog as JSON
cargo run -p glyphcraft-cli -- run --cmd glyph.newGlyph --params '{"name":"A.alt"}' --export out.ttf
cargo run -p glyphcraft-cli -- mcp --headless     # the MCP server on stdio
cargo xtask testfonts [--out DIR]                # synthetic test fonts as .glyphs files for the reference-app checks (default plan/local/testfonts/)
cargo xtask glyphdata --check                    # the glyph database against fontc (runs xtask/glyphdata-oracle, its own workspace, with cargo run --manifest-path) and glyphsLib
```

Speed measures and oracle runs use `--profile measure` (release optimisation, no link-time
optimisation, 16 codegen units, incremental), which rebuilds in a fraction of the release time.
Shipping builds use `--release`.

## Languages of the interface

The window can show in every language with a catalog in [`i18n/locales`](../i18n/README.md); a build
embeds them. The texts that the Craft apps share, and the interface faces of other scripts, come from
checkouts of [craft-i18n](https://github.com/storytold/craft-i18n) and craft-fonts, when the build is
told where they are:

```sh
CRAFT_I18N_DIR=/abs/craft-i18n CRAFT_FONTS_DIR=/abs/craft-fonts cargo build --release -p glyphcraft
cargo xtask i18n-report                           # every English text, what each language lacks, a test language; never fails
glyphcraft --language-file de=/abs/glyphcraft.tsv # try a translation without a build
```

`craft-i18n.rev` and `craft-fonts.rev` name the commits a release takes. `CRAFT_I18N_REQUIRED=1`
and `CRAFT_FONTS_REQUIRED=1` make a missing checkout an error. Settings › General › Language
chooses the language. How to write a text that can be translated: [`ui.md`](ui.md) › Words.

### The face of the window

The window is written in Source Sans 3, Regular and Semibold, from craft-fonts. A build without `CRAFT_FONTS_DIR` warns
and is written in craft's own face, Inter: `CRAFT_FONTS_DIR=/abs/craft-fonts cargo app` (`crates/shell/build.rs`).

### Fonts for every script

`cargo fonts` fetches the fonts for all other scripts (174 files, 99 MB) to where a build of one's own looks for them:
`~/.local/share/glyphcraft-fonts`, on macOS `~/Library/Application Support/GlyphCraft Fonts`, on Windows
`%LOCALAPPDATA%\GlyphCraft Fonts`. `cargo fonts FOLDER` puts them elsewhere; `GLYPHCRAFT_FONTS=FOLDER` names that folder to the
app and to the packaging scripts, which take it along as `fonts`. The files and their order are listed in
`xtask/fonts/fonts.toml`; `characters.tsv` in the folder says which file has which character.

The app reads a file when a character first needs it (`crates/kit/src/faces`). Without the folder it uses the installed fonts.

### Faces of other scripts

The font the window is drawn with has Latin, Greek and Cyrillic. A build with `CRAFT_FONTS_DIR` embeds faces for the other
scripts of the window's languages (`crates/ui/build.rs`):

| Script | Face | Size |
|---|---|---|
| Arabic | Noto Sans Arabic (weights 100 to 900) | 825 KB |
| Devanagari | Noto Sans Devanagari Regular | 271 KB |
| Hebrew | Noto Sans Hebrew Regular | 65 KB |
| Japanese, Chinese | craft-fonts' interface faces, cut to the characters of the catalogs: BIZ UDPGothic, Noto Sans SC UI and TC UI | grows with the catalogs |

craft-fonts also has faces for Hong Kong (`Hant-HK`) and Korean. The build leaves them out: a reader in Hong Kong gets the
catalog and the face for Traditional Chinese. A catalog `zh-hant-hk` or `ko` needs its script in `SCRIPTS` of `build.rs`.

A build without the faces lets the system draw Chinese and Japanese: PingFang and Hiragino on macOS; Microsoft YaHei, JhengHei,
Yu Gothic or Meiryo on Windows; Noto Sans CJK, WenQuanYi, IPA Gothic or Takao on Linux. craft looks for the system's faces by
itself, also for a character that a cut face lacks and for names in any other script.

A language that no face can show, such as Japanese on a Linux system without a Japanese font, is off in Settings and says
that it needs a font; a window that would open in it is in English (`app::tongue::drawable`).

Every build of the window needs a C++ compiler, also one without `CRAFT_FONTS_DIR`: craft-font-subset, which cuts the faces,
compiles HarfBuzz's subsetter from source. Nothing of it is in the program. On Linux that is `g++` or `clang++`; Xcode's
tools and Visual Studio's have one.

## Fast builds

- Never build or test the whole workspace: it takes in `crates/ui`, the largest crate.
- Development builds don't optimise our own crates, except those that calculate much and change seldom
  (`Cargo.toml`). For an app that is quick in daily use: `CARGO_PROFILE_DEV_OPT_LEVEL=1 cargo app`, or `--release`.
- Build with `cargo app`, `cargo cli` and `cargo engine-test` (`.cargo/config.toml`). All three name the same
  packages, so they share every compiled crate. `cargo build -p glyphcraft`, `cargo build -p glyphcraft-cli`
  and `cargo test -p glyphcraft-engine` each compile about 50 of our crates for themselves.
- The engine's integration tests are one crate of 125,000 lines. Run them once, when the work is done.
- Keep your target directory between tasks. A new one costs minutes before the first check is done, and
  far more before the first app runs.
- Clippy, the wasm build and the whole test suite are part of the gate, not of the daily work.
- Two sizes to hold for a small change in a crate of the window: `cargo check` within 10 seconds, the app
  rebuilt within 30. A crate that misses them is split.
- A new crate is cut so that its neighbours don't need it: what two crates share goes into a crate
  below both.

## Requirements

Rust 1.95 or newer (edition 2024), as in the sibling apps. `rustup target add
wasm32-unknown-unknown` once, for `cargo xtask wasm`. A C++ compiler,
for the build alone (above). Nothing else is needed: no system libraries, no Python, no network at build time
beyond crates.io and github.com.

The Craft suite's shared libraries come from git, pinned to one commit of craft-libs
(`craft-*` in the root `Cargo.toml`; decision 0008). To bump a pin, read the upstream changes
since the old commit, set `rev` to the new full commit hash for every `craft-*` entry, run
`cargo update -p craft-atomic` (and each other `craft-*` crate), then the gate. The bump is its
own commit.

The first build of the desktop app compiles the windowing and GPU stack and takes several minutes
(over ten on a two-core machine). The libraries and the CLI do not depend on that stack.

## The gate

One agent runs it once before a version, on the merged tree. It is not run after a task, and nobody
waits for it. A version waits for a failure in files, saving, Undo or export, and for a panic. Other
failing tests are repaired or deleted by the rule in [`testing.md`](testing.md) › What to test.

`cargo xtask ci` runs, in order, and stops at the first failure:

| Step | What | Fails when |
|---|---|---|
| `fmt` | `cargo fmt --all -- --check` | code is not formatted (`rustfmt.toml`: 150 columns) |
| `clippy` | `cargo clippy --workspace --all-targets -- -D warnings` | any warning, including the no-panic lints (`unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, indexing and slicing) |
| `test` | `cargo nextest run --workspace`, then `cargo test --workspace --doc` | a test fails |
| `features` | `cargo features` | the feature list or `spec/status.toml` breaks a rule of `spec/README.md`: a number twice, an unknown field, a number without a status line |
| `assets` | `cargo xtask assets` | an asset (an image anywhere in the tree, or any file under `assets/`) has no row in `ASSETS.md`; a row names a file that is gone; a compiled font is in the tree, whatever its extension |
| `brands` | `cargo xtask brands` | user-visible text names another vendor's product |
| `layers` | `cargo layers` | a crate depends upward, a UI crate is used below L6, a crate is not registered, a file of `crates/dialogs` draws by itself |
| `i18n-report` | `cargo xtask i18n-report` | never: it prints how many texts there are and what the languages lack |
| `wasm` | `cargo xtask wasm` | a library crate does not build for the browser |

The `test` step runs the tests in parallel, one process per test, with cargo-nextest
(`cargo install cargo-nextest --locked`). Nextest does not run doctests, so they run apart. It
prints failures and a summary with the counts of tests run, passed, failed and skipped; skipped
tests are the `#[ignore]` ones (speed measures and oracle runs). Without nextest installed, the
step prints a note and runs `cargo test --workspace` instead. The command sweep is split into 16
tests so that it spreads over the cores (see `docs/testing.md`). `.config/nextest.toml` holds the
runner's settings. Because every test has its own process, a test must not rely on state another
test left behind: no shared statics, working directory or fixed temp paths.

Run a step alone with `cargo xtask <step>`.

## Repository layout

```
AGENTS.md  CLAUDE.md      rules for agents (short; read first)
README.md  ROADMAP.md     what it is; where it stands
ASSETS.md  NOTICE         every asset's origin and licence; third-party notices
crates/                   libraries, by layer (docs/architecture.md)
apps/glyphcraft            the desktop app: the window of crates/ui (docs/ui.md)
apps/glyphcraft-cli        the command-line tool and MCP entry point
xtask/                    the gate, the check of the feature list, the corpus fetcher
vendor/                   third-party crates carried with a change of ours; each has a VENDORED.md
spec/                     the feature list and the status of each feature
docs/                     charter, architecture, decisions, the specification, guides
docs/spec/                behaviour notes, one per source chapter or tool family
corpus/  plan/local/  log/   git-ignored: fetched test fonts, reference screenshots, local notes
```

## Never crash: how to write code here

Shipped code does not panic. The lints catch the explicit forms; these are the implicit ones:

| Instead of | Write |
|---|---|
| `x.unwrap()`, `x.expect("…")` | `x?`, `x.ok_or(err)?`, `let Some(v) = x else { return … }`, `unwrap_or*` |
| `v[i]`, `&s[a..b]` (banned by lint, whatever the index) | `v.get(i)`, `s.get(a..b)`, iterators, `split_first` |
| `a / b`, `a % b` on integers | check `b != 0`; `checked_div` |
| `n - 1` on unsigned values | `saturating_sub`, or compare `i + 1 == n` |
| `x as u16` from a float | check `is_finite`, clamp, then cast (see `i16_of` in `crates/compile`) |
| a loop or allocation sized by input | cap it with a named constant |
| recursion over document structure | a depth limit (see `MAX_COMPONENT_DEPTH`) |
| `unreachable!()` in a match arm | return an error; the arm you believe impossible will be reached by a fuzzer |

Tests may unwrap and panic (`clippy.toml`). Integration tests under `tests/` and the test kit
start with `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`. `xtask` is build
tooling and does not take the workspace lints.

Don't silence a lint by discarding an error. `let _ = …` and `.ok()` are for failures that
truly do not matter, with a comment saying why.

A dependency can panic on input you hand it. When a test finds one, validate before the call, name
the limit, and add it to `docs/architecture.md` › Never crash.

## Vendor names

`cargo xtask brands` scans Rust string literals (outside comments and tests), `Cargo.toml`
descriptions and `packaging/`. Say "the reference app" or name the feature. Markdown and `spec/`
are not scanned: they are where the references are named. A line that must keep a name carries a
`brand-ok` comment with the reason.

## Working with the feature list

```sh
grep -n '^id = "6\.1' spec/features/*.toml               # the features of a sub-group
grep '^"6\.1' spec/status.toml                           # what is built of them
cargo features                                     # check both
```

One file per area, edited by hand; `spec/README.md` explains the fields. When you build or change a
feature, change its line in `spec/status.toml` in the same change.

## Driving the app

See [`control-protocol.md`](control-protocol.md). A minimal session:

```sh
cargo run -p glyphcraft -- --control 7985 &
printf '%s\n' '{"id":1,"method":"engine.execute","params":{"command":"glyph.newGlyph","params":{"name":"A.alt"}}}' | nc 127.0.0.1 7985
```

Without a display (CI, a container), the app runs on a virtual one:
`xvfb-run -a cargo run -p glyphcraft -- --control 7985`. The control channel works the same.

## Packaging

[`releasing.md`](releasing.md). `packaging/linux/package.sh` builds the Linux packages into
`dist/release/`; `packaging/lint.sh` checks the packaging files without a build.

## Parallel agents

[`execution-plan.md`](execution-plan.md) § 5. In short: your own `CARGO_TARGET_DIR`, one agent per crate, small merges at least once a day, new commands in new modules, atomic manifest writes.

## Not here yet

Listed so nobody looks for them: the web app crate and its `trunk` build, translations of the interface, the
performance suite, property-test dependencies, a CI workflow
file (the gate is one command; wire it to whichever CI the repository's home provides).
