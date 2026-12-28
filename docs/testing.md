# Testing

What to test, what kinds of tests exist, what the oracles are, and how real fonts get into tests
without getting into the repository.

## What to test

### What a test is for

A test is worth keeping if it is likely to catch a mistake that **nobody would see** and that **hurts somebody**: lost work or a wrong font.
It costs time three times: when it is written, on every run, and each time the code around it changes. The third is the largest.

Before you write one, finish this sentence: **"If this breaks, a user will …, and nobody would notice because …"**
If you can't, don't write it.

### What we test

1. **Files:** open and save again, nothing is lost. Recovering after a crash.
2. **Undo:** after any command, Undo gives back exactly the same font.
3. **The exported font:** outlines, kerning, features, names, axes.
4. **Arithmetic nobody sees:** interpolation, rounding, path operations.
5. **Bad input from outside:** a damaged file or a strange message gives an error, never a crash.
6. **A fault that came back.** A fault fixed once needs a test only if it belongs to 1 to 5.

### How a good test looks

- **It checks a result, not the way there.** It goes through a file, a command or the exported font. If the code is rewritten and the result stays the same, the test stays green.
- **The right answer comes from somewhere else than our code:** another program (fontc, fontmake, HarfBuzz), a real font, a calculation by hand, or a rule that always holds ("Undo gives back the same font"). An answer copied from our own output only proves that nothing changed.
- **One broad test instead of a hundred small ones.** A test that runs every command and then Undo also covers the commands of next month. A test for each command has to be written and looked after each time.
- **It can fail.** Say in one line which mistake turns it red. Where a run takes seconds, see it red once; where it takes minutes, think it through instead.
- **It checks only what matters.** Not the whole reply of a command, not the wording of a message, not a number that grows with every feature.
- **It is quick and always gives the same answer.** Under a second, no waiting, no network, no clock. Only the broad tests on real fonts may take longer.

### What we don't write

- **A panel has these rows, a button this label, a menu this key.** It breaks with every change of the design and protects nobody. Look at the running app instead.
- **Each command refuses each wrong parameter.** One test already throws bad input at every command.
- **A function returns what was just put in; a default value.** The first use shows it.
- **The same formula in the test as in the code.** Both are wrong together. Take a value from elsewhere, or a rule.
- **The whole output compared with a stored copy.** It turns red with each harmless change and is then "updated" without a look. Check the two or three values that matter.
- **Stand-ins for our own parts.** They check the stand-in. Use the real part with a small font.
- **"Just in case", or to raise a number.** No fault in mind. We don't count tests or coverage.

### When a test fails

1. Would a user be harmed? Then the code is wrong: repair the code.
2. Did the design change on purpose? Delete the test. Write it again only if it belongs to the list above.
3. Never change the expected value just to make it green. Say in the commit why the new value is right.
4. Sometimes red, sometimes green: repair it the same day or delete it.

Deleting a test is normal work and needs no permission, except for files, Undo and export.

### When tests run

- **While working:** none.
- **After a batch of finished work:** the new tests, and the tests of the area for a change to files, Undo or
  export. One run for the whole batch, while the next work goes on.
- **Before a version:** all of them, once.
- **Limit:** the whole run stays under 5 minutes on a quiet machine. If it gets longer, the slowest or least useful tests go first.

### Who writes them

The one who writes the code tends to test what they already thought of. For files, saving, export and Undo, the reviewer therefore names the cases, and the author writes at most those.

The full run is part of the gate ([`development.md`](development.md) › The gate).

## What there is

`cargo xtask ci` runs all of it except the oracle comparisons.

| Kind | Where | What it proves |
|---|---|---|
| Unit tests | each crate's `#[cfg(test)]` | node lists → curves; cubic → quadratic; the format's round trip and rejections; parameter readers |
| Read-back | `crates/compile` | the compiled font parses with skrifa and has the outlines, metrics, names and mapping we put in |
| Determinism | `crates/compile` | the same font and options give the same bytes; the timestamp is an input |
| Hostile values | `crates/compile`, `crates/format` | extreme coordinates, surrogates, truncated and corrupted files are errors or warnings, never panics |
| Engine behaviour | `crates/engine/tests/engine/engine.rs` | undo restores exactly; snapshots share untouched glyphs; a failed command changes nothing; the vertical slice (new → draw → save → open → export → read back) |
| **Command sweep** | `crates/engine/tests/engine/command_sweep.rs` | every engine command, from four starting states, with junk parameters: no panic, no change on error, invariants hold on success. A new command is swept without further work |
| **Undo** | `crates/engine/tests/engine/undo_sweep.rs` | a call that succeeds for every command: one undo step, Undo gives back exactly the same font, Redo the changed one |
| Headless UI | `crates/ui/src/testing.rs`, `crates/ui/src/control/tests.rs`, each panel's Fixture test | frames draw without a window; every menu item is a command; the control protocol drives the app and answers malformed requests |
| Protocol | `crates/mcp` | MCP negotiation, tools, JSON-RPC errors for malformed input, bad bytes on the wire |
| Oracle comparison | `crates/oracle` | the normalised comparison on fonts built in code (identical builds, keyed differences, start points, reversed contours, glyph set and order, cmap, the allow-list, broken input; the location set of a variable comparison and its checks at each location); the tool runner with stand-in tools (output, failure, time limit, the options passed on, gftools mode, kept builds reused as `--rebuild` and `--cache` say, `--expect-hash`); the off-by-one budget; the HTML report. Opt-in (`--features oracle`): fontc and fontmake builds of a fixture compare as expected |
| Repository checks | `xtask` tests | the check of the feature list names each kind of mistake; the layering rules catch each kind of violation; the vendor-names scanner; the asset rules; the corpus pins |

The desktop app was also run on a virtual display during the skeleton's verification and driven
over the control channel; that is a manual check, not yet an automated one.

## The oracles

A compiled font is an exact artefact, and several independent programs produce one from the same
source. That is the main correctness tool GlyphCraft has, and the reason the compiler and the CLI
can be built to a provable standard.

| Oracle | Installs with | Use it for |
|---|---|---|
| fontc | `cargo install fontc` (and its `ttx_diff`, `otl-normalizer`) | static and variable TrueType from `.glyphs` and designspace sources. Fast, deterministic |
| fontmake | `pip install fontmake` | the same, plus static CFF and variable CFF2; overlap removal |
| makeotf, otfautohint, tx, spot, sfntedit, sfntdiff, mergefonts | `pip install afdko` | the CFF path, PostScript hinting, dumps, table edits, merges |
| fonttools | `pip install fonttools` | `ttx` dumps, subsetting, merging, instancing, feature compilation, interpolation checks |
| fontbakery | `pip install fontbakery` | check results on the same binaries |
| skrifa | already a dev-dependency | outlines, metrics and names of our own output |
| harfrust | planned with text mode (M5) | shaping results of our own output |

A crate with many integration-test areas has one test binary, `tests/<name>/main.rs`, with
each area as a module (`engine`, `decompile`, `io_glyphs`, `io_ufo`, `plist`):
`cargo engine-test <module>::` runs one of the engine's. Speed measures and oracle
runs use `--profile measure`; shipping builds use release.

The gate runs the tests with `cargo nextest run --workspace` (one process per test, in parallel)
and the doctests with `cargo test --workspace --doc`. To run one test or a group with nextest:
`cargo nextest run -p glyphcraft-engine <name filter>` or `-E 'test(/regex/)'`; add
`--run-ignored ignored-only` for the `#[ignore]` tests (nextest counts them as skipped otherwise).
A test that asserts on wall-clock time reserves test slots in `.config/nextest.toml`, so a busy
machine does not fail it.

**The command sweep** (`crates/engine/tests/engine/command_sweep.rs`) runs every registered
command with hostile parameters from four starting states: `Empty`, `NewFont`, `Drawn` and
`Hinted` (outlines with PostScript hints and TrueType instructions). Each state is split into
four chunks by a hash of the command id, giving 16 tests named `command_sweep::<state>_chunk_<n>`:
`empty_chunk_0` … `empty_chunk_3`, `new_font_chunk_*`, `drawn_chunk_*` and `hinted_chunk_*`. Every
command lands in exactly one chunk per state, and a new command is swept without further work. Run
the whole sweep with `cargo nextest run -p glyphcraft-engine 'command_sweep::'`. An ordinary run uses the 20 values of
`glyphcraft_testkit::junk_values`; with `GLYPHCRAFT_FULL_SWEEP=1` it also uses those of `more_junk_values`. Before a
version, run that full set once, with the long tests of limits, which are `#[ignore]` and whose names end in `_long`:
`GLYPHCRAFT_FULL_SWEEP=1 cargo nextest run --run-ignored all -E 'test(command_sweep::) + test(/_long$/)'`.

**The Undo test** (`crates/engine/tests/engine/undo_sweep.rs`) reads its calls from `undo_calls.jsonl` beside it, one a
line, so a change to a call needs no build. A new command needs a line there with parameters that succeed and change the
font, or an entry in `WITHOUT_A_CALL` with the reason; the test names the commands that have neither. Commands need no
Undo test of their own.

None of these is needed to build or to run the ordinary tests. Oracle tests are opt-in
(`cargo test -p glyphcraft-oracle --features oracle`), skip with a message when a tool is missing,
and are meant to run always once a CI service exists.

Where the harness looks for a tool: `--reference-bin PATH` on the command line, then the
environment variable (`GLYPHCRAFT_FONTC`, `GLYPHCRAFT_FONTMAKE`), then `PATH`, then the install
locations `~/.cargo/bin/fontc`, `~/.local/share/uv/tools/fontmake/bin/fontmake` and
`~/.local/bin/fontmake`.

#### The pinned reference tools

The readers follow the tests of fontc and glyphsLib at the commits `xtask/corpus.toml` pins, which
are newer than the releases that call themselves the same version. Measure against tools built from
those commits, in a folder of their own (`DIR` here):

```sh
cargo install --locked --git https://github.com/googlefonts/fontc --rev COMMIT --root DIR fontc
uv venv --python 3.12 DIR/fontmake
uv pip install --python DIR/fontmake/bin/python fontmake==3.12.1 ufo2ft==3.9.1 fonttools==4.66.1 \
    "glyphsLib @ git+https://github.com/googlefonts/glyphsLib@COMMIT"
glyphcraft-cli oracle --corpus --reference-bin DIR/bin/fontc
glyphcraft-cli oracle --corpus --against fontmake --reference-bin DIR/fontmake/bin/fontmake
```

`COMMIT` is the full commit of the `fontc` or the `glyphslib` row. When a pin moves, build the tool
again and rerun the corpus.

Every run names the versions it compares with (`tool` in the JSON report) and warns when fontc or
glyphsLib is not known to be the pinned build. The commit comes from the installer's own record, so
a binary copied out of its install folder has none.

### How outputs are compared

Byte equality is the wrong test: two correct compilers differ in table order, padding, offsets,
checksums, timestamps and equivalent encodings. The method (described in our own words from the
reference tools' documentation; see `docs/spec/20-cli.md` › Oracles):

1. Compile the same source with GlyphCraft and with the oracle, same options, fixed timestamp.
2. Dump both to a normalised form, table by table: values that are allowed to differ are removed
   or canonicalised (checksums, modification time, glyph and lookup ordering that carries no
   meaning, floating-point rounding within a stated tolerance).
3. Layout tables are compared by *effect*: expand lookups to the list of rules they apply per
   script, language and feature, sort, and compare. Kerning and mark positioning are compared as
   values per glyph pair across the variation space, not as table structure.
4. Outlines are compared as curves within a tolerance; variation deltas by evaluating at sample
   locations.
5. Report per table: identical, equivalent, or different with the first differences. A table
   that differs for a known, accepted reason is on an allow-list **with the reason**
   (`docs/spec/40-compile.md` § 4); anything else fails.

`glyphcraft-cli oracle` runs this for one source or for a whole corpus and prints the table of
results. The corpus-wide run shows how close the compiler is to the reference compilers.

### The oracle harness

`crates/oracle` and `glyphcraft-cli oracle`. How the two builds are made the same is in
`docs/plans/M2.md` › M2.0.

```sh
glyphcraft-cli oracle corpus/fontc/resources/testdata/glyphs3/WghtVar.glyphs   # one source, fontc
glyphcraft-cli oracle --corpus                       # the comparison set (fontc's test data, Oswald)
glyphcraft-cli oracle --corpus --against fontmake    # the other TrueType oracle
glyphcraft-cli oracle --corpus --format otf          # fontmake's CFF builds
glyphcraft-cli oracle --corpus --json --differences 10000 > report.json
glyphcraft-cli oracle SOURCE --output-dir out/       # keep both fonts and the tool's log
```

Each table comes out as one of:

| Status | Meaning |
|---|---|
| identical | the same bytes (`head`: apart from the checksum and the dates) |
| equivalent | different bytes, nothing different once normalised |
| coverage-equal | `glyf` or `CFF ` against fontmake: some glyphs have different points but cover the same pixels (below) |
| allowed | every difference is on `crates/oracle/allow.toml`, which gives the reason |
| different | the first differences are listed, keyed by field, record or glyph |
| skipped | not compared, and the report says why: variation tables against a variable reference (compared by `--variable`), signatures. A table only one font has, or that cannot be read, is different |

What normalisation removes or canonicalises:

| Table | Normalisation |
|---|---|
| head | `checksumAdjustment`, `created` and `modified` removed; `indexToLocFormat` (an offset size) not compared |
| hhea, vhea | `numberOfHMetrics` and `numberOfLongVerMetrics` not compared (`hmtx` and `vmtx` compare the values); the rest field by field |
| hmtx, vmtx | advance and side bearing per glyph, by glyph name |
| name | a set of records; the reference compiler's stamp at the end of name ID 5 (`;fontc 1.0.0`) removed; IDs 256 and up left out here (features' names are compared with `GSUB` and `GPOS`, axis and instance names by `--variable`) |
| cmap | code point → glyph name over all Unicode subtables together, then each subtable both fonts have, the list of subtables, the variation sequences |
| glyf, CFF | outlines drawn by skrifa without hinting, components resolved, compared within half a unit with any start point; reversed contours are named as such. For `glyf` also each glyph's kind (empty, simple, composite with its components and flags), bounds and instructions, and between static fonts the overlap flag; against a variable reference the `USE_MY_METRICS` flag is left out (fontc never sets it in a variable font, and GlyphCraft's static build does) |
| loca | offsets: compared through `glyf` |
| CFF, CFF2 | beside the outlines: every Top, Font and Private DICT value by name (the format's default where an entry is left out; not offsets, sizes, `vsindex`, `defaultWidthX` and `nominalWidthX`), the font name, the encoding, each glyph's Font DICT, CID and width, its stems as edges, and its hint and counter masks as the stems they select |
| COLR | the paint graph of each colour glyph, from its root: numbers with their deltas by region, palette indices, modes, glyphs by name, then the clip box. Offsets, shared paints and shared layers do not matter; a version 0 layer reads as a glyph with an opaque solid fill, and the version is its own difference (`COLR A form`) |
| CPAL | the colour of every palette entry, the types and labels |
| maxp, OS/2 | field by field |
| GSUB, GPOS, GDEF, BASE | decompiled to feature code and compared lookup by lookup; the same rules may be split into other subtables, and stand in another order where no two that can match the same glyphs change places. Each feature's lookups are compared per script and language, and the names of stylistic sets and character variants with their text. Kerning pairs in other subtables are compared by what each pair gets |
| kern, JSTF, MATH | the lines of their XML dumps |
| meta | the header's reserved field left out |
| post | field by field; each glyph the two fonts name differently, as `post glyphName <ours>` (both build with production names) |

Overlaps. fontc never removes overlaps, so against fontc GlyphCraft builds with overlaps kept
and outlines are compared point by point. fontmake removes them for static fonts (its default
backend), and so does GlyphCraft against it. Two overlap removals give the same shape with
different points, so a glyph whose points differ is then compared by rendered coverage
(`glyphcraft_pathops::coverage_difference`): both outlines filled with the nonzero rule at one
pixel per unit, coverage exact across each row and sampled on 16 sub-rows per pixel. The glyph
is coverage-equal when no pixel differs by more than 0.5 and the differences add up to at most
0.5% of the reference glyph's ink. The fill does not show which way a contour runs, so a glyph
with the same coverage whose contours run the other way is different. A coverage-equal simple glyph is not compared by contour
count or bounds. The summary counts the glyphs of each outline table: compared, the same,
coverage-equal, different.

Glyphs are matched by name. When both fonts have as many glyphs, a glyph whose name only one
font has is matched with the other font's glyph of the same id, if that glyph's name is also only
in its font and both have the same code points: the compilers named it differently, which `post`
reports, and the per-glyph tables still compare it under GlyphCraft's name. Allow-list keys name
glyphs by the names written to the font (production names, such as `uni0410`). Any other
different glyph set or glyph order is reported once, as a source-reading difference: the two programs read the source differently (fontc turns bracket
layers and colour layers into glyphs, for example). The per-glyph tables then compare the glyphs
both fonts have. Exit status 1 means a table differs or a build failed.

To accept a difference, add an entry to `crates/oracle/allow.toml` with the table, the difference
key as the report prints it (`key`, more in `keys`; a `*` matches any run of characters, as in
`hmtx * advance`), optionally the oracle, parts of the source path (`source`, `sources`) and the
two values as the report prints them (`ours`, `theirs`, with `*` as in keys), the largest
distance between two numbers (`within`), `masters_only = true` when it is not about static
instances, and the reason. An
entry with values accepts a cause wherever it shows (a source without a version: `ours = "0"`,
`theirs = "1"`) without listing every source. A difference GlyphCraft is meant to fix does not go
there.

### Variable fonts and static instances

Two more runs of the harness, each with its own report per source and the same summary table:

```sh
glyphcraft-cli oracle --corpus --variable                    # variable fonts against fontc
glyphcraft-cli oracle --corpus --variable --against fontmake # against fontmake -o variable
glyphcraft-cli oracle --corpus --instances                   # static instances against fontmake -i
```

`--variable` takes the sources with two masters or more. It builds GlyphCraft's variable font
(the first variable font setting, else the whole designspace) and the reference's, and reads
both at a set of locations made from GlyphCraft's reading of the source, in user coordinates:

| Locations | Rule |
|---|---|
| masters, virtual masters | every one |
| instances | the exported static instances inside the axis ranges |
| midpoints | between each two neighbouring master coordinates on each axis, the other axes at their defaults |

A location equal to an earlier one is read once; at most 64 per source, and at most 6,000 glyphs
per location (`MAX_LOCATIONS`, `MAX_GLYPHS` in `crates/oracle/src/variable.rs`). The report has
one row per check: `fvar`, `avar` and `STAT` as structures (records keyed by axis tag, instance
name or axis value, names resolved), then `outlines` (drawn by skrifa at the location, as for
`glyf`), `advances` (`HVAR`, or the phantom points without it), `phantom` (the scaler's advance
from the phantom points), `vertical advances` (`vmtx` with `VVAR`), `MVAR` (each tag's delta), `GSUB variations` (the single substitutions
the matching feature variation record puts in place), `GPOS kerning` (pair values with device
deltas, keyed by glyph pair), `GPOS marks` (anchor offsets per base and mark) and `hints` (the
stems and masks of `CFF2` charstrings). `COLR`, `CPAL` and the DICTs of `CFF2` have a row each,
compared by value with the deltas of every variation region (`BlueScale`: `0.037 (wght 0..1..1:
+0.002)`). Difference keys
end in `at <location>`, such as `A outline at midpoint (wght=550)`; an allow-list entry names
the check as its table.

`--instances` takes the sources with an exported static instance and builds every one with
fontmake `-i` (fontc builds none between masters). Each instance is compared with GlyphCraft's
build of it by the static comparison above, labelled `<source> › <instance>`, so allow-list
entries for the source also apply to its instances, except those with `masters_only`.

Both runs end with the measure line: equal, different, not built by GlyphCraft, failed. A font
GlyphCraft does not build yet (the variable compile, or an instance between masters) counts as
not built and does not set the exit status. For such a source `--variable` still reads the
reference at every location and compares it with itself, which checks the harness on it.

Reading our own output back: every corpus run with `--output-dir` keeps GlyphCraft's font
(`glyphcraft.ttf` or `glyphcraft.otf`) in each source's folder, also when the reference fails, so
the fonts can be checked with other readers (fontTools' `TTFont(...).ensureDecompiled()`, `ttx`).

### Other oracles

- **Source round trips.** `.glyphs → model → .glyphs` is compared byte for byte, and semantically
  where the format allows several spellings. UFO likewise. The fontc `.glyphs` reader and norad
  are second readers of what we wrote.
  `cargo xtask roundtrip` runs this over the whole corpus and prints, per format and version,
  how many files come back identical; files saved by the format's reference tool are reported
  apart, since only they are held to byte identity. Accepted differences, each with its reason,
  are in `xtask/roundtrip-allow.toml`. A designspace whose masters are not UFOs in the corpus is counted
  as not applicable.
  `--mode stable` reads our own output and writes it again: the second output must equal the first.
  `crates/io-glyphs/crosscheck/semantic_roundtrip.py` (a Python environment with glyphsLib) sorts the
  differences of `--mode model --out DIR` into cosmetic and data changes.
- **CFF tables.** `crates/cff/crosscheck/crosscheck.py` (run with the fontmake tool's Python,
  outside the gate) compiles each corpus UFO and a few synthetic fonts with ufo2ft at
  `--optimize-cff 1`, records what its charstring pen receives, has the `cff_from_json` example
  build the table from that recording, and compares the two tables byte for byte. On a
  difference it names the first differing DICT entry or charstring.
- **Cross-check scripts.** Each runs locally with the fontmake tool's Python (`python -I`), outside the gate. The
  docstring at the top of each gives its arguments. The `tables` and `io-ufo` scripts call `glyphcraft-cli`
  (`--cli`, default `target/release/glyphcraft-cli`).
  - `crates/cff/crosscheck/subr_check.py`: the CFF subroutiniser (through the `subr_measure` example) against
    cffsubr over the corpus: outlines, fontTools warnings and size. tx needs a writable temporary folder.
  - `crates/cff/crosscheck/cff2_export_check.py`: variable CFF2 exports against fontmake's `variable-cff2`: every
    glyph drawn by fontTools at the default and at each axis's extremes without a warning, the CFF2 table size
    against fontmake's default build, and each charstring, subroutines expanded, token for token against fontmake's
    `--optimize-cff 1` build. fontmake's default build needs tx.
  - `crates/tables/crosscheck/morph.py`: the TTX writer and reader of `mort` and `morx` against ttx. The corpus
    has neither table, so `--build N` writes random fonts of each with fontTools.
  - `crates/tables/crosscheck/optimize.py`: the `optimize` steps (`gvar` IUP, implied on-curve points, variation
    store, `GPOS` compaction, `COLR` layer reuse) against the same work done by fontTools.
  - `crates/autohint/tests/oracle/corpus.py`: the PostScript autohinter against otfautohint over the corpus's
    static CFF builds, glyph by glyph: stems, hint masks, counter masks and flex. `--compiled PATH...` hints
    compiled CFF and CFF2 fonts instead, decodes every glyph with fontTools and compares it with otfautohint's.
    Its Python is an AFDKO installation's.
  - `crates/render/crosscheck/hinted_freetype.py`: hinted outlines (through the `hinted_dump` example) against
    FreeType's TrueType interpreter at 8 to 72 PPM, on the corpus's hinted fonts, GlyphCraft's instructed and
    autohinted exports and a synthetic font of every instruction. Its Python is that of the next script.
  - `crates/hinting/crosscheck/tt_autohint.py`: the TrueType autohinter against ttfautohint over the corpus, each
    distinct font once, both hinted by FreeType at 9 to 30 PPM: zone extremes on their pixel row, x-height and
    cap-height rows, bar heights and font size; `--runs` repeats it with TTFAutohint options. Its Python needs
    ttfautohint-py, freetype-py and fonttools (the docstring has the commands).
  - `crates/tables/crosscheck/python_tools.py`: ttxn, cu2qu, ttfcomponentizer, ttfdecomponentizer, statisticsPen,
    `reorderGlyphs`, fontTools `diff`, otf2otc, otc2otf and `pyftsubset --no-hinting` against our subcommands.
    `crates/tables/crosscheck/afdko_c_tools.py` does the same for sfntedit, spot, sfntdiff and tx;
    `crates/audit/crosscheck/afdko_findings.py` for checkoutlinesufo and comparefamily. All three share one harness:
    `--reference-only` runs the reference tools alone, and a rerun reuses what is there. `tx -afm` needs a writable
    system temporary folder.
  - `crates/audit/crosscheck/fontbakery_verdicts.py`: FontBakery's verdicts against the audit's, check by check.
    `crates/audit/crosscheck/threshold_survey.py` counts how often each audit check fires on the corpus (no oracle).
  - `crates/io-ufo/crosscheck/color_layers.py`: a UFO's colour layer list, palettes and layer glyphs against
    glyphsLib's UFOs, and their round trip through GlyphCraft.
- **Glyph database.** `cargo xtask glyphdata --check` (outside the gate; needs
  `cargo xtask glyphdata --fetch` first) looks up about 200,000 names in GlyphCraft's database, in
  fontc's `glyphs-reader` 1.0.0 and in glyphsLib (through `crates/glyphdata/crosscheck/glyphslib.py`,
  with the fontmake tool's Python or `FONTMAKE_PYTHON`): every record of GlyphsInfo's main file,
  each with `.sc`, `.ss01` and `.001`, 10,000 seeded ligatures, `uniXXXX` for every BMP code point
  with a record, and 1,000 `_` names. It compares category, subcategory, production name and code
  point with both, and script, case and description with glyphsLib. Known differences are in
  `crates/glyphdata/crosscheck/allow.toml`, each with its cause and the number of names it covers.
- **Path operations.** Overlap removal is compared with the result's area and winding, and with
  an independent implementation where one is available; property tests (a union's area is at most
  the sum, removing overlap twice changes nothing).
- **Hinting.** The interpreter in skrifa runs our instructions; rendered pixels at sample sizes
  are compared with the reference autohinters' output within a tolerance.
- **The reference app itself**, where the owner can run it: export from both, compare as above.
  This is the only oracle for the editor's own export decisions (`docs/clean-room.md` › Observation).

### Commands on every master

A command that works out on each drawing how many nodes there are can give two masters nodes that don't belong together, which
distorts the weights between them. For seven commands the engine makes the step on the drawing halfway between the two as well and
compares the shapes (`crates/engine/src/cmd/every_master_between.rs`); a master that is further off than the limit gets back what it
had. The limit comes from a measurement in December 2026 with Offset Curve, Remove Overlap, Subtract, Intersect, Round Corners,
Erase Open Corners and Extrude on 100 letters each of Newsreader, Oswald and Inter:

- Of 5,692 results 41 (0.7 %) were put back. Looking at the nodes alone, as is done for every other command, put back 434, of which
  376 were fine.
- Of results whose nodes were moved on purpose 91 % were caught, for Extrude alone 75 %.
- Two masters that don't pair up before the command are not looked at: 4 results over the limit were kept for this reason, all in
  `less` of Newsreader.
- The check takes 8 to 10 ms for a pair of masters (median; at worst 70 ms). Offset Curve on all of Newsreader took 10.7 s instead of
  4.8 s, on all of Oswald 3.5 s instead of 1.5 s. So a live preview leaves the check out and goes by the nodes alone, and what is kept has had it.

`cargo nextest run -p glyphcraft-engine every_master` runs the tests, among them an I with serifs of five bars that has to be caught
and, where Newsreader is fetched, its letters `c`, `Q` and `comma`, which Offset Curve dents between some of the masters.

## Corpora

Real fonts are never committed (`docs/decisions/0006-fonts-in-the-repository.md`). They are pinned
by commit in `xtask/corpus.toml` and fetched into the git-ignored `corpus/`:

```sh
cargo xtask corpus            # what is pinned, what is present
cargo xtask corpus --fetch    # download at the pinned commits (about 400 MB)
```

| Corpus | Use |
|---|---|
| `fontc` (`resources/testdata`) | 353 small sources (`.glyphs`, packages, designspace, UFO), each isolating one compiler behaviour: with Oswald, the oracle harness's comparison set. `fea-rs/test-data`: valid and invalid feature files with their expected tables and errors (`crates/engine/tests/engine/fea_expected.rs`) |
| `fonttools` (`Tests/`) | feature files with expected output (compared by the same test), designspaces with expected tables (`crates/oracle/tests/varlib_expected.rs`), variation-model cases, subset and merge fixtures |
| `oswald` | one real variable family in `.glyphs`: the first whole-family comparison |
| `inter` | a large real family in package form: performance budgets, round-trip stress and the shape check of path operations (`cargo xtask overlap --check`) |
| `newsreader` | a real serif family in UFO form, 18 masters with an optical size axis: the shape check of path operations and three letters for the commands on every master (the tests that read every source under `corpus/` leave it out) |
| `glyphssdk` | the format documents' own sample files for versions 2 and 3, single file and package |
| `markow`, `glyphspack`, `glyphs-mcp`, `openplotfont` | the only version 4 files: one real family, one font as file and package, small documents and packages (16 files in all) |
| `ufo2ft` (`tests/`) | ported tests of static instances, kerning, mark, cursive and `GDEF` writers, filters |
| `glyphslib` (`tests/`) | ported tests of `.glyphs` reading, smart and corner components |
| `fontmake` (`tests/`) | ported tests of designspace 5 builds |
| `afdko` (`tests/`, the folders of the tools we have) | ported tests of feature files (`crates/fea/src/hotconv_tests.rs`), `makeotf` (`crates/engine/tests/engine/makeotf_expected.rs`), `tx`, and the outline, instance and font tools (`crates/engine/tests/engine/afdko_cases.rs`) |
| `skia-pathops`, `booleanoperations` (`tests/`) | ported tests of the boolean operations |

The last five rows are other projects' test suites. Many of their files are damaged or edited by
hand on purpose, so the tests of the gate that read every font or source under `corpus/` leave
them out (`xtask/src/suites.rs` has the names; a new suite is added there too). A ported test names
the files it reads. The ignored measures, `cargo xtask roundtrip` and the cross-check scripts take
every folder, the suites included, unless the measure names its sources: expect new differences and refusals from the suites
there, above all from `afdko`.

A test that needs a corpus skips with a message when it is absent. To add a corpus, check its
licence, add a pin with the licence and what it holds, and say here which tests use it.

## Fixtures

- Build fonts in code: `Font::new`, the testkit's `Fixture`, `rect` and `oval`.
- A source fixture that must be a file (a `.glyphs` with one odd construct) is written by us,
  small, under the crate's `tests/data/`, with a row in `ASSETS.md`.
- Never a compiled font, never anything from a reference app.

## Fuzzing and property tests

Today's hostile-input tests are deterministic loops (truncation, corruption, a junk-value table).
From M1, importers and parsers get property tests (proptest) with a few dozen cases in the gate and a
deeper run before touching an importer; a found failure becomes a regular test. Targets: every
source reader, the binary reader, the property-list parser, the feature preprocessor, the control
channel and MCP readers.

## Measuring

`glyphcraft-cli perf` and `bench` (planned, M3) check the targets in `architecture.md` on a
synthetic font and on the `inter` corpus. Numbers are recorded with the date and the machine;
a budget that is not measured is not claimed.

## Performance budgets

`cargo run --release -p xtask -- perf` times the operations that have a budget on a 3,000-glyph
two-axis family built in code and on `corpus/inter` (when fetched): open, undo, redo, the preview
font after an edit, static and variable compiles, `tables.show`, the TTX dump, a Basic Latin subset,
a static instance, `audit.run` with `universal`, one edit with 1,000 undo steps in the history, and
the recovery copy of the document. The budgets are in `xtask/perf-budgets.toml`; rows marked GUESS
there have no reference number yet.

- Only a release build is judged. A debug build prints the numbers and marks every row `unjudged`.
- `--save FILE` writes the date, the machine (processor model and thread count) and every sample as
  JSON. `--baseline FILE --threshold PCT` marks a median more than PCT percent (default 20) and
  0.5 ms above the saved one as `REGRESSED`. The command exits 1 when a row is over budget,
  regressed or failed.
- `--glyphs N`, `--runs N` and `--subject synthetic|inter` shrink or narrow a run. The smoke test
  `perf::tests::the_suite_runs_every_case_on_a_tiny_family` runs every synthetic case on 120 glyphs
  and checks that each produced a time, not what the time was.
