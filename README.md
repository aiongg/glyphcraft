# GlyphCraft

A professional font editor and command-line font tool suite: open source, written from scratch in
Rust, and drivable by AI agents as fully as by people. It follows the conventions of the ArtCraft
Crafting Apps (VectorCraft, PhotoCraft and their siblings) and aims at parity with the leading
commercial font editor and with the standard open font-engineering tools.

**[Feature list with the status of each feature](https://aiongg.github.io/glyphcraft/)**

## Status

GlyphCraft is an early alpha. Work on copies of your fonts.

What works:

- **Files.** `.glyphs`, `.glyphspackage`, UFO and designspace sources open and save, and compiled
  fonts open for editing. A save reports what the chosen format cannot hold.
- **Export.** Static fonts (TrueType and CFF), variable fonts (TrueType and CFF2) and colour fonts,
  also as WOFF and WOFF2, with kerning, feature code, hinting and overlap removal.
- **The editor window.** Font View, and Edit View in tabs with drawing tools, components, layers,
  spacing, kerning and text; Font Info, feature code, masters and instances, colour, macros and
  quality checks.
- **Without the window.** Most editing commands also run from the command line, a JSON control
  channel and an MCP server.

What to expect:

- Most of the listed features are built, but "built" does not mean finished in every detail: of 44
  features recorded as complete that we tried out, 10 lacked something.
- The window has had little use by people. Automated tests cover it, and scripts open every menu
  item and dialog, but few hands have worked in it.
- The editor follows public documentation of the leading commercial editor. It has not been
  compared with that app side by side.
- There are no installers and no update check yet: build it from source. It has run on Linux and
  macOS; Windows is untested. The library crates build for WebAssembly, but there is no web app yet.

Known problems that can lose work:

- Renaming a glyph that is in a kerning group can overwrite the groups of the other masters in a UFO
  or designspace project whose masters have different groups.
- Pasting an extremely long run of opening brackets into a number field of a panel crashes the app.

Known gaps in the window:

- Colour: one path cannot take a palette colour (it takes a fixed colour), and a shadow's blur,
  offset and colour cannot be edited.
- The Bitmap Glyph Editor copies and pastes the whole bitmap, not a part of it.
- Font View's filters move through a menu, not by dragging.
- The Export dialog has no test install, and the embedding permission (fsType) is set as a custom
  parameter.
- These settings are reached by command only: the stem scale of small caps, the width of ink traps,
  the size of loops, and Same Width and Same Height that keep no proportions.
- Freezing features works on compiled fonts, from the command line.

## Try it

You need [Rust](https://rustup.rs) 1.95 or newer. The first build of the window takes several minutes.

```sh
git clone https://github.com/aiongg/glyphcraft.git
cd glyphcraft
cargo run --release -p glyphcraft                  # the editor
cargo run --release -p glyphcraft -- MyFont.ufo    # the editor, with a font
```

The command line draws, saves and exports without the window. This draws a triangle in "A", sets its
width, saves the source and exports a font:

```sh
cargo run --release -p glyphcraft-cli -- run \
  --cmd path.addPath --params '{"glyph":"A","nodes":[{"x":60,"y":0},{"x":560,"y":0},{"x":310,"y":700}]}' \
  --cmd spacing.setWidth --params '{"glyphs":["A"],"value":620}' \
  --save demo.glyphcraft --export demo.ttf

cargo run --release -p glyphcraft-cli -- commands  # every engine command, with its parameters
```

It also has tools for finished fonts, among them `check`, `subset`, `instance`, `merge`, `convert`,
`autohint`, `diff`, `dump` and `proof`. `glyphcraft-cli help` lists them all.

Use it from Claude Code and other agents:

```sh
cargo build --release -p glyphcraft-cli
claude mcp add glyphcraft -- "$PWD/target/release/glyphcraft-cli" mcp
```

The MCP server runs headless, or drives the window when that was started with `--control 7985`.
Details: [`docs/mcp.md`](docs/mcp.md), [`docs/control-protocol.md`](docs/control-protocol.md).

Found a fault? Please [open an issue](https://github.com/aiongg/glyphcraft/issues) with the steps and,
if you can share it, the font.

## How it is built

- **Everything is a command.** One registry of commands with ids, parameter descriptions and JSON
  results. The menus, the CLI, the control channel and the MCP server all run the same ones.
- **Spec first.** [`spec/inventory/`](spec/) lists every command, tool, panel, setting, quality check,
  file format and font table we mean to support, and [`docs/spec/`](docs/spec/README.md) describes
  their behaviour. A command has a row there before it has code.
- **Never crash.** Lints ban panics in our code outside tests, a command that fails changes nothing,
  and every engine command is tested with hostile parameters.
- **Checked against reference compilers.** `glyphcraft-cli oracle` compares compiled fonts, table by
  table, with what fontc and fontmake produce from the same source
  ([testing](docs/testing.md)). A difference is fixed or gets a written reason
  ([compiling](docs/spec/40-compile.md)).
- **Clean-room.** Specified from public documentation; no code, prose or assets copied from any
  proprietary app ([policy](docs/clean-room.md)).
- **Rust only.**

## For agents and contributors

Start with [`AGENTS.md`](AGENTS.md), then [`docs/status.md`](docs/status.md) and
[`docs/development.md`](docs/development.md). `cargo xtask ci` runs every check. [ROADMAP.md](ROADMAP.md)
has the detail of what was built and measured; its overall grades date from November 2026.

Background: [charter](docs/charter.md) · [architecture](docs/architecture.md) ·
[decisions](docs/decisions/) · [execution plan](docs/execution-plan.md) · [references](docs/references.md)

## License and credits

Code and original assets are dual-licensed under MIT or Apache-2.0, at your option
([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), [NOTICE](NOTICE)).

GlyphCraft is an independent project that follows the ArtCraft Crafting Apps' conventions; it is
not part of that organisation. Product names in the documentation are trademarks of their owners
and are used only to identify what GlyphCraft is compared with or interoperates with.
