# Compile specification

What `glyphcraft` must produce when it turns a source into a binary font, stage by stage and table by
table. This file explains how they fit together.

References and the versions read (2026-10-07, local clones):

| Reference | Version | Licence | Role |
|---|---|---|---|
| fontations | read-fonts 0.45.0, write-fonts 0.54.0, font-types 0.12.6, skrifa 0.48.0, skera 0.8.0 (commit d6a9007) | MIT/Apache-2.0 | The crates we read and write tables with |
| fontc | fontc, fontbe, fontir, fea-rs 1.0.0 (commit f7d2bd9); depends on write-fonts 0.54.0, kurbo 0.13.0 | Apache-2.0 | Rust compiler; TrueType-flavoured output only |
| fontmake | commit 92f6ea7; pins fonttools 4.63.0, ufo2ft 3.8.0, glyphsLib 6.11.6, cffsubr 0.3.0, compreffor 0.6.0 | Apache-2.0 | Python pipeline; options and documented defaults |
| fonttools | 4.66.2.dev0 (commit 9d3adb4) | MIT | Assembly, WOFF/WOFF2, collections, cu2qu, CFF helpers |
| AFDKO | commit c53bdc6 | Apache-2.0 | makeotf / addfeatures rules for the CFF path |

**How far each statement was checked.** "Verified" below means read in the source code or
documentation named. ufo2ft and glyphsLib are not in the reference folder: anything said about
them comes either from fontmake's `USAGE.md` or from fontc source comments that cite the Python
line they imitate, and is marked "per fontc" or "per fontmake docs". Nothing was compiled or run;
no binary output of any reference was inspected.

---

## 1. Pipeline

Each stage consumes only earlier stages' results. Stages 3 and 5 are per-glyph and run in parallel
(fontc's work graph does the same); stage 8 is the only one that sees every table.

**Threads** (`compile.pipelineStages`, `compile.reproducibleOutput`). Outline overlap removal and
curve conversion, static `CFF ` charstrings and their hints, the variable fonts' point conversion,
`gvar` deltas, `CFF2` deltas and hints, the planning of interpolation curves and the glyph loop of a
static instance run one job per glyph on up to every core (`Options::threads`, the CLI's `--jobs`;
one thread in the browser). The font, the warnings (in glyph order) and the error (that of the first
glyph in order) do not depend on the number of threads. Budgets that glyphs share are charged in
glyph order: decomposition runs before the jobs, and a glyph whose curve planning does not fit what
is left is planned again in its turn. A cancel reaches every thread, and a panic in a job is an
error naming the glyph.

### 1.1 Preflight

Input: the source model plus export options. Output: a list of errors and warnings, or a go.

- Drop component references to glyphs that do not exist, with a warning (`compile.pruneMissingComponents`).
- Remove non-exported glyphs from the build set and inline them where exported glyphs use them
  (`compile.nonExportGlyphs`).
- Check master compatibility for variable output: same component sequence and same path structure
  in every master (`compile.interpolationCompatibility`). Contours are compared, blended and written
  from their first on-curve point, whatever the point list begins with. fontmake's check
  (3.12.2) turns closed contours the same way; older releases compare the lists as they stand and
  refuse a font such as Newsreader, where some masters list the last segment's off-curve points first.
- An anchor that stands twice in one drawing: the last counts, in a static font, an instance between
  masters, a variable font and what a component passes on, with a warning that names each such glyph
  once and its masters. **Difference from fontmake:** it refuses a variable font whose masters differ in that.
- Refuse more than 65535 glyphs (`compile.glyphCountLimit`) and a codepoint mapped to two glyphs
  (`compile.cmapConflict`): of an export of several fonts, those that hold both glyphs are not written and
  the others are; a collection that would hold one is not written. Report advisory items: name lengths (`compile.nameLengthAdvice`),
  weight classes below 250 (`compile.os2WeightAdvice`).
- Resolve feature `include()` paths against the source location (`compile.expandFeatureIncludes`).

### 1.2 Instance or master preparation

- Static instance: interpolate masters at the instance location first
  (`compile.instanceInterpolation`, `glyphcraft_interp::instance::instance_font`): the result is a
  font with one master at the instance, which resolves like an instance at a master. An instance
  at a master goes the same way when an alternate layer applies there. An instance beyond the
  masters is extrapolated and named in the export report (§ 4a). Kerning interpolates as
  fontmake's instancer does (`compile.kernGroupReconciliation`); outlines are not rounded before
  the compile, as fontmake leaves them by default. Layout values written in feature code are not
  interpolated (`compile.instanceLayoutInterpolation`). The export steps (PreFilter, Scale to UPM,
  Filter, § 1.12) run on the interpolated font.
- `public.fontInfo` (`compile.publicFontInfo`): a static instance takes the designspace's under
  the names the instance states, then its own over everything; a variable font takes the
  designspace's, then its `<variable-font>`'s. They replace a variable font's default values only:
  `MVAR` and the vertical metrics vary as they do between the masters (ufo2ft's `InfoCompiler`,
  which runs after the merge).
- Variable font: keep all masters; single-point axes are removed from the variation model
  (`compile.variableOnlyTables`).
- Apply instance glyph filters here (`compile.subsetOnExport`): Keep Glyphs and Remove Glyphs
  unless the subset switch is off, as fontmake's `--no-subset` ignores them. § 1.6 says what goes with
  the glyphs they leave out.
- Source preparation, before the master is resolved, as both references do when they load a
  source: corner components are fitted into their paths, then smart components are drawn as
  outlines (`glyphcraft_compile::prepare_source`). GlyphCraft then writes components pinned to
  another master or layer (`masterId`) as the paths they draw, on every layer of the glyph, since
  a composite refers to its base glyph at the same location; both references ignore the pin. The
  two paths of a corner on an extra node become one outline before the corner is fitted; fontc
  reads the first two numbers of such a corner's origin and fits it on that node. A corner, cap,
  segment component or brush that cannot be fitted is left out on every layer that interpolates
  with the one it fails on, with a warning, and a smart component that cannot be interpolated is
  written as it is, with a warning.
- Source filters (`compile.sourceFilters`), before the source preparation: the `transformations`
  and `dottedCircle` entries of the master's ufo2ft filter list (else the font's) change the source
  itself, every layer of the master, so that outlines, anchors, advances and interpolated instances
  agree (`glyphcraft_compile::source_filters`). Entries of filters that are not built in are named
  in a warning.
- Erasing open corners (`openCorner.invisibleWhenSmall`): a path that runs past a corner, turns on
  a straight segment and comes back across itself loses the loop beyond the crossing, when the
  loop is on the outside and small next to the segments it belongs to (the shares of the two
  segments beyond the crossing are both under 0.5, or one is under 0.3 and the other under 0.99;
  glyphsLib's `eraseOpenCorners` filter, which fontc follows too). It runs on each resolved
  glyph's own contours before they are decomposed, for both outline formats. A filter list in the
  master's user data (else the font's) says which glyphs; without one, a `.glyphs` or native
  source erases in every glyph and a UFO, a designspace or an opened compiled font in none. In a
  variable font a glyph whose masters and intermediate layers do not all lose the same corners
  keeps them, with a warning, so that it stays compatible; fontmake and fontc erase in each master
  by itself and then refuse the glyph. A project compile does the same as any other compile.
- Glyphs-style pre-steps when the source enables them: erase open corners, propagate anchors;
  propagation precedes any flattening (`compile.glyphsOutlinePreSteps`). Propagation reads the
  source as stored, so a smart component passes on its glyph's anchors, interpolated at the
  component's values; a pole layer drawn with components gives what its components pass on, as
  glyphsLib does. A smart component that cannot be interpolated passes on its glyph's layer
  anchors instead, with a warning. A glyph
  whose anchors cannot be worked out keeps its own, with a warning; the rest of the master
  propagates. For a static instance between masters the anchors that smart components drawn as
  paths alone and components pinned to a layer pass on are worked out in each master and then
  interpolated, so marks stand on the part that is drawn; other components, and those pinned to
  a location, pass theirs on at the instance. This needs the same components, pinned to the same
  layer, in every layer the composite is made from (backup layers do not count), and in each of
  them the anchor from the same component or as the layer's own. A composite whose layers differ
  in this, such as one with a smart component only in the layers for a range, has all its
  anchors passed on at the instance, so a mark can stand beside the part that is drawn there. An
  anchor worked out in the masters counts as the composite's own at the instance, for everything
  that reads anchors: marks, ligature carets (`caret_N`), the automatic `ccmp`, and anchor
  tokens and predicates in feature code.

### 1.3 Outline preparation

Order follows fontmake's filter order (`compile.filterOrder`): decompose, flatten, remove overlaps,
convert curves.

1. **Components.**
   - CFF and CFF2 output: decompose everything (`compile.otfDecomposesAllComponents`).
   - TrueType output: a glyph mixing contours and components becomes contours
     (`compile.mixedGlyphsBecomeSimple`); so does a composite whose transforms vary between
     masters (`compile.inconsistentComponentsDecompose`) or exceed ±2.0
     (`compile.overflowingComponentTransformDecompose`).
   - Optional: decompose all or listed glyphs (`compile.decomposeAllComponents`), decompose
     transformed components (`compile.decomposeTransformedComponents`), flatten nesting
     (`compile.flattenNestedComponents`). When both of the last two are on, transformed components
     go first.
   - Optional: keep the components of a mixed glyph and move its contours into a new glyph
     (`preferSimpleGlyphs: false`), before flattening. Glyphs the other rules decompose are not
     split.
2. **Overlaps.** Removed for static output by default, kept for variable output
   (`compile.removeOverlapsStatic`); a composite of a static font whose components overlap becomes
   contours or has the overlap flag (`compile.overlappingComponents`); variable TrueType glyphs get
   the overlap flags (`compile.overlapFlags`, our choice: simple glyphs and composites). Before this step, a layer with strokes or masks is
   replaced by the composite of its shapes (`compositing.shapesCombineInOrder`): strokes
   expanded, masks applied in shape order. Details in § 3.8.
3. **Curves** (TrueType only). Cubic to quadratic at 0.001 em tolerance (`compile.cu2quTolerance`),
   all masters converted together segment by segment (`compile.cu2quAcrossMasters`). The splines are
   kurbo's, as in fontc, and equal fontTools' to the last bit, except where the two handles of a
   curve are parallel to within rounding error: fontTools then always splits the curve, and kurbo
   may use one quadratic that is within the tolerance too. The
   `keep-quad` mode converts nothing and refuses a glyph with a cubic curve; `mixed` (cubic only
   where one quadratic curve is not enough) and `keep-cubic` write cubic curves into `glyf`, with
   `head.glyphDataFormat` 1 (`compile.ttfCurveModes`). On-curve points halfway between two off-curve points are left out,
   as fontc writes them; the option to keep every on-curve node writes glyphs as fontmake does by
   default (`compile.dropImpliedOnCurves`).
4. **Direction** (TrueType only). Reverse contours unless told to keep them
   (`compile.reverseContourDirection`). Opening a font with TrueType outlines turns its contours
   round, into the direction sources are drawn in, so this step gives them the font's own direction
   again and CFF outlines need no step. In such a document `outlines.keepDirection` has no effect.

   The source's `sortContours` and `reverseContourDirection` filters (`compile.sourceFilters`)
   run on a glyph's own contours before step 1 when they say `pre`, else between steps 2 and 3.
5. **Rounding.** Half-up everywhere, masters rounded before deltas (`compile.rounding`); CFF
   rounding tolerance 0.5 by default (`compile.cffRoundTolerance`).

### 1.4 Glyph order and names

- The `glyphOrder` parameter's glyphs, then the rest in stored order (`glyphcraft_model::glyph_order`,
  the order Font View shows), `.notdef` forced to id 0 and generated if absent
  (`compile.glyphOrder`, `compile.notdefFirst`, `compile.notdefSynthesis`). AFDKO-style ordering is
  an alternative mode (`compile.glyphOrderMakeotf`); CID-keyed fonts use CID order
  (`compile.cidKeyedFonts`).
- *TrueType Keep GlyphOrder* puts `space` second in a TrueType font and keeps the rest. Without it the
  handbook moves `NULL`, `CR` and `space` behind `.notdef`; GlyphCraft keeps the source's order, as both
  oracles do.
- Compiler-made glyphs (bracket layers, colour layers) are appended (`compile.bracketLayerGlyphs`).
- Production renaming and sanitising (`compile.productionNames`,
  `compile.productionNameSanitising`, `crates/compile/src/names.rs`): a glyph's stored production
  name, else the glyph database's; for a UFO only its `public.postscriptNames`. Names are cleaned to
  `A-Z a-z 0-9 . _` and made unique with `.1`, `.2`… as fontc does. *Don't use Production Names* and
  *Use Custom Naming* keep the source names. GOADB renaming for AFDKO projects (`compile.goadbRenaming`,
  `compile.unicodeFromGlyphNames`).

The glyph order is final after this stage. Everything later indexes by glyph id.

### 1.5 Per-table builders (static core)

Dependencies between builders, as fontc schedules them (verified in each module's `read_access`):

| Builder | Needs first |
|---|---|
| glyf fragments (per glyph) | prepared outlines, component glyphs |
| glyf + loca | all fragments, final glyph order; yields loca format and composite bounds (`compile.compositeBounds`) |
| CFF / CFF2 | prepared outlines, glyph order, names, hint data |
| hmtx, hhea, maxp | built glyphs with bounds (`compile.hmtxConstruction`, `compile.hheaExtents`, `compile.maxpCompositeLimits`) |
| vmtx, vhea | same, only with vertical data (`compile.verticalMetrics`) |
| head | loca format, font box, timestamps (`compile.headFlagsAndPpem`, `compile.headFontRevision`, `compile.timestamps`, `compile.headMacStyle`) |
| cmap | glyph order, codepoints (`compile.cmapSubtables`, `compile.cmapVariationSequences`) |
| post | glyph order, production names, metrics (`compile.postVersion`, `compile.postFields`) |
| name | font info, then axis/instance/STAT names, then FEA records (`compile.namePlatforms`, `compile.nameFallbacks`, `compile.nameFullAndPostScript`, `compile.nameVersionString`, `compile.nameUniqueId`, `compile.nameTypographicDropped`, `compile.styleLinking`, `compile.nameIdAllocation`, `compile.nameFeaOverrides`) |
| OS/2 | hmtx, hhea, cmap codepoints, GSUB and GPOS (for usMaxContext), FEA overrides (`compile.os2*`, `compile.typoMetricsDefaults`, `compile.winMetricsDefaults`, `compile.subSuperStrikeoutDefaults`) |
| gasp, meta | font info only |

Default metric derivations are in `compile.ascenderDescenderDefaults`,
`compile.typoMetricsDefaults`, `compile.winMetricsDefaults`, `compile.hheaMetricsDefaults`,
`compile.underlineDefaults`, `compile.caretSlopeDefaults`. Feature-code table blocks are applied
last (`compile.feaTableOverrides`).

### 1.6 Layout compile

1. Parse and validate feature code once against the final glyph order (`compile.featureCompilation`).
   A UFO master whose `features.fea` differs from the default source's: its static build and
   interpolatable master compile its own file; an instance between masters compiles the default's.
   In a font with discrete axes, the default source is the one of the instance's or variable
   font's part of the designspace (fontmake splits the designspace first).
   A variable font compiles one text. The files are compared token by token without comments and
   white space, and where only numbers of value records, anchors and ligature carets differ, each
   becomes a variable value with one number per master. Any other difference keeps the default
   source's code, with a warning naming the master and line. Code changed since the designspace
   was read replaces every master's file.
2. Decide which generated features run and where their lookups land
   (`compile.featureWriterModes`).
3. Generate kerning: resolve pair values per master (`compile.kernValueLookup`), reconcile
   differing groups (`compile.kernGroupReconciliation`), split by script and direction into
   kern/dist (`compile.kernFeatureWriter`), optional quantisation (`compile.kernQuantisation`).
4. Generate mark, mkmk, abvm, blwm, curs from anchors (`compile.markFeatureWriter`).
5. GDEF: classes (`compile.gdefClasses`), ligature carets (`compile.gdefLigatureCarets`), and in a
   variable font the variation store for all varying values.
6. Feature variations from rules or bracket layers (`compile.featureVariations`).
7. Pack subtables; failure to pack is an error (`compile.layoutPacking`).

`--skip-features` style preview builds stop before this stage (`compile.skipFeatures`).

Built so far (M5.17, `crates/features`): step 3 for one master of a static build whose source has
no hand-written `kern` feature, ported from fontc's kern writer (`fontbe/src/features/kern.rs`). The master's
left-to-right and right-to-left pairs (those of the master it follows when its metrics are
linked) are resolved into rules in lookup order, rounded half up, split into one lookup per group
of scripts (rules with marks in lookups of their own), and assigned to `kern`, or to `dist` for
the Indic and Universal Shaping Engine scripts, Khmer and Myanmar. Glyph pairs come before class
pairs in each lookup; write-fonts splits subtables and moves lookups to extension lookups when
offsets overflow. Each feature lists each of its lookups once, in order, as fea-rs leaves them.
A native source compiles as the editor shows its columns. These rules are for native sources only; imported formats compile as
the reference compilers do.

- With vertical kerning, a glyph ending in `.vert`, or a height or origin of its own, `vhea`, `vmtx` (and `VORG`) are written.
- With a glyph ending in `.vert` and neither `vert` nor `vrt2` in any form, both are generated as Update writes them.
- A glyph a `vrt2` substitution gives keeps the default vertical advance, not the width of the glyph it replaces.

Vertical kerning becomes one `vkrn` lookup of y advances (`kerning.verticalGroups`, 08 question 22).
Neither reference compiler writes `vkrn`, so the `GPOS` of a font with vertical pairs differs from
theirs by that lookup and feature: the reference app exports vertical kerning, and its release notes
are the source. A script or language gets no record of its own for `vkrn` alone, so it goes on reading
the record it read without vertical kerning. In a font with vertical pairs whose code has an
automatic-code marker in `kern` and in `dist`, fea-rs may take the other of the two markers than it
does without them.

Built by M8.7 (`crates/compile/src/layout.rs`), for static builds:

- The target's entries are prepared first: the automatic entries the font has are regenerated for
  the target's glyph set unless Update Features is off (Update adds no entry at export), then the
  instance parameters apply. A warning names the replacements of a stored automatic feature that no
  feature of the exported font has and Update would add (`sub f i by f_i;` stored in liga, in a font
  without a dlig entry). Tokens, lowering and assembly follow (`glyphcraft_features`).
- A first pass compiles `GSUB` alone and reads what the feature writers need from the code: its
  language systems, the generated features it declares and whether each holds `# Automatic Code`,
  and the classes of a `table GDEF` block.
- The kern writer adds the code's language systems to the scripts it guesses and registers its
  lookups for each declared language; unencoded glyphs the substitutions reach take the scripts
  and directions of the glyphs they come from (the `GSUB` closure). Lookups that skip marks get
  a mark filtering set of the spacing marks when the font has any.
- The mark writer registers its features for the code's language systems, as fontc and ufo2ft do. The
  kern writer makes a record for each script it kerns, listed or not, and shapers read one script's
  record.
- **Difference from ufo2ft and fontc.** A record that generated kerning alone brings for a script the
  code does not list gets the features of the record it hides (`crates/fea/src/kerned_scripts.rs`).
  Reason: someone who kerns a pair must not lose the marks of the word. With
  `languagesystem DFLT dflt;` alone the reference compilers give a font with Latin pairs a `latn` record
  with `kern` only, and shapers attach no marks in Latin text (checked with ufo2ft 3.9.1 and HarfBuzz
  14.6).
  - The hidden record is the one shapers read for a script without one: that of the script's older tag
    (`deva` for `dev2`), else `DFLT`, else, in code that lists `latn` but not `DFLT`, that of `latn`.
    `DFLT` itself gets `latn`'s features in such code.
  - All its features come over, generated and written by hand, for each of its languages. By the
    feature-file rules, code without a `script` statement goes to the listed scripts, so text of
    another script reads it in `DFLT` until the kerning brings a record.
  - Generated kerning is not copied: each script has its own. A `kern` with rules written by hand gives
    these rules, joined to the script's own pairs.
  - A listed script keeps what the code gives it, and so does a script the code writes `GPOS` rules
    for. A font whose code lists all its kerned scripts has the same tables as without this rule.
  - It holds for `GPOS` alone. Shapers choose the script for `GSUB` separately, and nothing generated
    brings a script record there, so `ccmp` and `locl` are not lost.
- A shaper ignores `GPOS` for Hebrew text without a `hebr` record, so the marks of a Hebrew font without
  Hebrew kerning need the script listed. The automatic Languagesystems prefix does that
  (`docs/spec/12-feature-code.md` § 8), and `check.layout.scriptWithoutLanguageSystem` reports a font
  whose code does not.
- A generated feature the code declares without the marker is not generated (skip mode); a writer
  in append mode adds its lookups after every hand-written lookup. A hand-written `kern` entry gets
  the marker at its end when assembled.
- A compile error stops the export with the diagnostics mapped to the entries. Includes are read
  from the folder of the source (the folder that holds a UFO); a path that leaves that folder is
  refused.

The source's feature-writer setting (the `com.github.googlei18n.ufo2ft.featureWriters` key of
the font's user data or the master's UFO lib) is read as fontc reads it: without the key the
kerning is written; with it, only when the list has a valid kern writer entry, whose `features`
option can limit it to `kern` or `dist`. An entry with an unknown option, or a malformed one, is
dropped. The kern writer's `ignoreMarks` (off: one set of lookups, none skipping marks) and
`quantization`, and the mark writer's `quantization`, are applied as ufo2ft applies them: every
kerning value, and every anchor position of the mark writer but the ligature carets, is rounded
to a multiple of the number, halves up. A `quantization` that is not a whole number from 1 to
32,767 drops the entry. A writer the setting names that has no generator (another class or module)
is left out with a warning. Where fontc refuses to build (a value that is not a list, the legacy
`kernFeatureWriter2`), GlyphCraft builds with the standard settings and warns; a value that is
not a list turns the kerning off, as in fontmake.

The `features` group of `font.compile` (M2.12; the command line's feature options) changes the
source for one build, before any stage runs:

- `file` (`--features`) and `mtiSource` (`--mti-source`) replace the feature code with one
  entry. FontDame files are converted to feature code first (§ 4b), and no feature writer runs,
  as ufo2ft's MTI compiler runs none.
- `writers` (`--feature-writer`) replaces the feature-writer setting above; `...` stands for the
  source's list, or the four default writers (kern, mark, GDEF, cursive) without one, as ufo2ft
  reads it. `generateGdef: false` (`--no-generate-gdef`) drops the GDEF writer, so `GDEF` holds
  only what the code states. In fontmake the option stops glyphsLib from writing a `GDEF` block
  into the master UFOs, and ufo2ft's GDEF writer still runs; a corpus run with the option is the
  measure that shows whether the two differ.
- `debugFile` (`--debug-feature-file`) receives the code the first font compiled: the assembled
  entries and any contextual mark code. fontmake's file also holds the generated kerning and mark
  features as code; ours merges them as lookups, so they are not in it. `font.compilePlan`'s
  `features` section returns the same text per static output.
- `stubGsub` (`--stub-gsub`) writes an empty `GSUB` (no scripts, features or lookups) when the
  layout stage gives none.
- `variable: false` (`--no-variable-features`, per-master layout merged by varLib) and
  `expandToInstances` (`--expand-features-to-instances`) are refused: one variable feature set is
  compiled, and instances compile the source's code with includes resolved against its folder.

#### Glyphs the font is made without

`compile.rulesWithoutGlyphs`. A font has the glyphs that are left after the export flags, Export
Glyphs, Keep Glyphs and Remove Glyphs, and no others: **nothing that a kept glyph refers to is put
back**. What needs a missing glyph goes, in the same way for all of these causes, in static and in
variable fonts:

| Refers to a missing glyph | What the font has |
|---|---|
| A component | The base glyph's outline in the composite (§ 1.3), as both reference compilers do |
| A feature rule | The tables without the rule (below) |
| Kerning, anchors, generated marks | The pairs, groups and marks of the glyphs that are there |
| Metrics, vertical metrics, variation data | The entries of the glyphs that are there |
| A color layer built from a color glyph | That component as its outline, with a warning |
| An alternate layer's substitution | The feature variations without it; a record that loses all of its substitutions keeps its place |
| `MATH` data | The data without the glyph, with a warning |

The feature code in the source stays as it is. It is compiled as it is written, with every glyph of the
source, the ones left out numbered behind the font's own. Then `crates/fea` (`cut.rs`) takes those out of the
finished `GSUB`, `GPOS` and `GDEF`, and refuses to write a table that still names one:

- A class or coverage loses the glyph, and so do pairs, marks, bases, ligature carets, attachment points,
  glyph classes and `vmtx` values.
- A rule with a place in its sequence that has no glyph left goes, and so does one without a context that loses its
  result. An `ignore` rule goes only for a place without a glyph, so nothing applies more widely. An alternate set
  loses the glyph, so later alternates move up, as in fontTools' subsetter.
- A contextual rule stays when what it does is gone, its result or all of the lookups it calls: its context still keeps the later rules of
  the lookup from applying. A reverse chaining rule whose result goes does the same.
- A subtable for kerning classes stays while a first glyph is left, whatever is left of the second classes. It
  settles every pair of that glyph, so no later subtable gains one.
- Lookups, mark sets and the script and language records keep their places, empty if need be. A language with
  a record of its own by a rule that went does not get the features of the default language.
- A feature goes when none of its lookups does anything any more. It still counts as written, so nothing is
  generated in its place.

**Every rule that stays acts on the glyphs that stay exactly as in the full font.** Text is therefore shaped as
in the full font whenever every glyph is in the font at every step of the shaping. It is not when a missing
glyph is only a step on the way: with `a` to `a.x` in one lookup, `a.x` to `b` in the next and no `a.x` in the
font, `a` stays `a`. Nor does a rule begin to apply that another one of its lookup took the place of: of
`sub a by b;` and `sub a by a.x;` in one lookup the later one counts, so `a` stays `a` too, and the compiler
warns of the two. The warning below lists the rules that need such a glyph.

One warning of the export, and of `file.exportCheck` before it, says how many rules went and lists
them with their places and the glyphs they need. The list comes from a pass over the text (`left_out.rs`). When
that reaches a limit, a warning says so instead, and the font is made all the same.

The errors are those of the full font, also in a rule that goes for a missing glyph: a name that neither the font
nor its source has is one error, at the first rule that uses it. An error stops only the fonts whose
code has it: a static export writes the others and lists this one in `skipped` with `error`.

A glyph's own name wins over a production name, also when the font is made without that glyph.
Where Rename Glyphs gives a glyph of the font the name of one that is left out, the name is the first one's.

Code whose rules go from the text instead, by the same pass:

- **Remove Glyph** with its feature code, since the source itself loses the glyph.
- An export of a source with so many glyphs that the font's own and those left out are together more than the
  65,535 that glyph ids can number.

There the pass writes what keeps the rules that stay acting as they did:

- A lookup or feature that loses a rule and does nothing more goes, and so do the calls of the
  lookup and the lines of `aalt` that name the feature. Its class and anchor definitions stay, since later code
  may use them, and so do the `script`, `language` and `lookupflag` statements of a lookup block in a feature,
  which hold for the rules behind the block.
- A contextual rule that only called such lookups becomes an `ignore` rule, for substitutions and for positions. So
  does a contextual substitution that loses its result and nothing else (`sub a' b by a.sc;` becomes
  `ignore sub a' b;`). Where only some glyphs of a class lose theirs, an `ignore` rule for those stands behind it.
  A reverse chaining rule replaces such a glyph by itself. A positioning rule has no other result to lose: without
  its marks it lacks a place in its sequence, and goes. The patterns of an `except` rule that goes stay.
- `lookupflag` with a mark class or filtering set that has no glyph left becomes `IgnoreMarks`,
  which skips the same marks.
- The compiler puts neighboring rules of one type and with one set of flags into one lookup, of which only one
  rule applies at a place in the text. Rules that a rule or a lookup block between them, or a flag that differed
  by a missing glyph alone, kept in two lookups stay in two: a lookup block without rules is written between
  them (`lookup lookup_end_1 { } lookup_end_1;`, with a number no entry has yet, on or off), or in a lookup block an `ignore` rule of `.notdef`. Single
  substitutions and deletions (`by NULL`) that a one-to-many rule held in one lookup stay in one behind
  `sub [] by NULL;`. Remove Glyph goes by the MakeOTF Compatibility Mode of the default master.
- The name of a lookup block stands for the last lookup in it. When nothing of that is left, an `ignore` rule of
  `.notdef`, which does nothing, takes its place; the name would else stand for the lookup before it.
- Where the classes of class kerning overlap, the first subtable that has the first glyph settles the pair.
  A first glyph that never reached a rule for that reason goes from the rule; the rule goes when none is
  left, and is not listed, as it never applied. Where two subtables would become one that later rules do not
  fit in, a pair that adds nothing keeps them apart.
- A script or language has a record only by a feature with rules for it. When the last one goes, and text of
  it would get the features of the default language or script, an `ignore` rule of `.notdef` stays in its place,
  with the feature block around it (`records.rs`). What `# Automatic Code` or an included file adds is not
  known there, so the rule may be written without need. In the source it goes into an entry written by hand: an
  automatic entry is written anew, so none is relied on to keep the record either. A language that only automatic
  entries had rules for loses its record with them.
- Remove Glyph reads the entries that are on without those that are off, as a compile does. What an entry that is
  off loses is worked out with all of them.

In rewritten text a name that no glyph has and classes of different sizes in a substitution that replaces one
for one, counted with the missing glyphs, stay errors. Where the pass cannot tell the size of a class (a `$[…]`
token), the classes of the rule keep the missing names, which are errors then. A statement that cannot be read
stays with its block. A rule that goes takes its own errors with it. Classes that hold more glyphs together than
the limit, and code that grows larger than the limit when classes are written out in its rules, are refused
before they are written.

The reference compilers differ from this and from each other:

| Compiler | Feature code that names a glyph that isn't exported | Glyphs that kept glyphs lead to |
|---|---|---|
| fontc | An error: the code is compiled against the exported glyphs | Not added; components are drawn as outlines |
| fontmake (ufo2ft), `public.skipExportGlyphs` | An error, from feaLib | Not added; components are drawn as outlines |
| fontmake, Keep Glyphs or Remove Glyphs on an instance | Compiled whole, then subset with fontTools: its rules go from the built tables | **Added**: the subsetter's closure keeps each glyph that `GSUB` makes from kept glyphs, and component bases |

GlyphCraft does not add glyphs because a glyph someone left out would then be in the font. The
warning names the glyphs to export for the rules to stay.

### 1.7 Variation tables

Only when at least one axis has a range (`compile.variableOnlyTables`).

- fvar and its names (`compile.fvarInstances`, `compile.nameIdAllocation`).
- avar, version 1 or 2 (`compile.avarMaps`). Version 2 holds the font's cross-axis mappings
  (`font.setCrossAxisMappings`, a designspace's `<mappings>`): their design coordinates are
  normalized through the designspace, clamped to the axis ranges, and become an item variation
  store of `output − input` deltas at each input location, as fontTools' `varLib._add_avar`
  builds it. Mappings the store cannot hold leave version 1 and a warning.
- The sources between the masters: each location of an intermediate layer (up to 1,024) draws the
  glyphs with a layer there, the composites that take them in and the glyphs those are built from
  (`intermediateLayer.sparseInExport`). A designspace's own rules swap no glyphs there; the font's
  feature variations do.
- A master a glyph has no layer for counts as one whose drawing is left out: the static font at that master and the
  variable font both draw the glyph from its other masters, and a warning names the glyph, the master and what is drawn
  there (`crates/compile/src/not_drawn.rs`). A font made of the master itself (`mastersAsInstances`) follows the same rule, for
  a missing layer and for a drawing left out. The font that shapes the lines of the window at a master
  has the master's own drawings, also those left out. A master that is a layer of a UFO holds few glyphs on purpose; there a
  layer counts as missing only beyond the glyph's last drawing on an axis along which it changes. Marks on a composite
  drawn this way go with its components, which have their own drawings at the master.
- gvar: per-glyph deltas with phantom points, IUP at 0.5 units, shared tuples
  (`compile.gvarEveryGlyph`, `compile.gvarPhantomPoints`, `compile.gvarIupOptimisation`,
  `compile.gvarSharedTuples`).
- HVAR and VVAR, smaller of direct and mapped stores (`compile.hvarStoreChoice`). With vertical
  metrics (`vhea` and `vmtx` at the origin by the static rule, `compile.verticalMetrics`): the
  vertical phantom points of every source and VVAR. A layer without its own vertical width or
  origin takes its master's typographic ascender and descender, an intermediate layer those of
  the master it belongs to. CFF2 has VORG at the origin and the origin map in VVAR, always with
  index maps. The feature code's `table vmtx` block (`fea.table.vmtx`) replaces a glyph's
  vertical advance or origin: its default goes into `vmtx` (and VORG), its value at each source
  into the vertical phantom points, and its deltas into VVAR (the advance, and in CFF2 the
  origin). VORG itself has no deltas. A TrueType glyph without layers of its own in the masters
  has no phantom point deltas, so a varying origin there reaches no table: VVAR of a TrueType
  font has no origin map, as in both reference compilers.
- Higher-order interpolation curves: added sources for the glyphs whose nodes keep them
  (`hoi.appliesToAllExports`, § 9.1 of 10-interpolation.md). Their IUP tolerance is 0, as the
  regions lie close together and errors add up.
- MVAR for tagged global metrics.
- Variable kerning and mark positions in GPOS, their deltas in the GDEF variation store
  (`compile.instanceLayoutInterpolation`). Kerning: the rules of every master; a master's value
  of a rule is what its own pairs and groups give it (a UFO master's own `groups.plist` where it
  differs; the classes written then follow `compile.kernGroupReconciliation`), else 0; a master with no kerning at all
  has no value there, so the others' values interpolate. Marks: the mark writer runs for the
  origin, which decides the lookups and classes, and each anchor varies over the sources of its
  own glyph that have an anchor of that name, as fontc and ufo2ft work positions out: the masters
  the glyph has a layer for and its intermediate layers. An anchor one master lacks varies over
  the other sources, with a warning; one only the origin lacks is not in the font, with a warning.
  Ligature carets and contextual anchors vary the same way. A composite with a layer for every
  master takes the positions of the anchors its components pass on at the locations of the
  components' intermediate layers too, since the component drawn in it moves there; its own
  anchors keep its own sources.
- STAT (`compile.statDefaults`), also allowed in static fonts.
- Axis, instance style and STAT label names with translations are one name ID with a record per
  language (`compile.nameIdAllocation`); the elided fallback is the designspace's
  `elidedfallbackname` when it states one.
- CFF2 instead of gvar for the cubic flavour, with its companion tables
  (`compile.cff2VariableBuild`, `compile.cff2CompanionTables`).
- cvar when the masters' TrueType control values differ (M10.19, `var/cvar.rs`): each other
  master's values are worked out as the default master's `cvt ` is, and their deltas are written
  per master region, rounded half to even one region at a time, all-zero regions left out, as
  fontTools' varLib does. A master with Dehint on has no `cvt `; as in fontTools, it is left out
  (a sparse master) and the other masters still give their regions. A master at a location
  another master already has adds no region and, when its values differ, gives a warning;
  fontTools refuses two masters at one location. When the masters' values do not line up (count, zone and stem names, or
  where they come from), fontTools drops the font's hinting; GlyphCraft writes no cvar, keeps the
  default master's hinting and warns, since those programs still fit the default outlines.

### 1.8 Assemble and checksum

- sfnt version from outline flavour (`compile.sfntVersion`).
- Recommended physical table order, tag-sorted directory, 4-byte padding (`compile.tableOrder`).
- Per-table checksums and `head.checkSumAdjustment` (`compile.checksums`).
- Deterministic output under a fixed `SOURCE_DATE_EPOCH` (`compile.reproducibleOutput`,
  `compile.timestamps`).

write-fonts's `FontBuilder` does all of this for single fonts (verified in
`src/font_builder.rs`).

### 1.9 Container

- Plain `.ttf` / `.otf`: the assembled bytes.
- WOFF: per-table zlib (`compile.woffEncoding`).
- WOFF2: glyf/loca transform, DSIG dropped, Brotli (`compile.woff2Encoding`).
- Collections: shared identical tables (`compile.collectionSharing`).
- TrueType autohinting, when requested, runs on the finished font before wrapping
  (`compile.ttfAutohintPostStep`).

Output names and format lists: `compile.outputNaming`, `compile.outputFormats`.

### 1.10 Stage-independent rules

- The stage split itself is our design (`compile.pipelineStages`), and every stage is checked
  against the reference compilers by the oracle harness (`compile.oracleComparison`).
- Composite details: `compile.componentFlags`, `compile.useMyMetrics`.
- The individual OS/2 rules behind the `compile.os2*` shorthand used above:
  `compile.os2Version`, `compile.os2WeightWidthClass`, `compile.os2FsSelection`,
  `compile.os2VendorId`, `compile.os2FsType`, `compile.os2AvgCharWidth`,
  `compile.os2UnicodeRanges`, `compile.os2CodePageRanges`, `compile.os2CharIndexes`,
  `compile.os2MaxContext`.
- CFF naming data must agree with name and post (`compile.cffNamesAndStrings`).
- Colour: clip boxes and gradient geometry (`compile.colrClipBoxes`,
  `compile.colrGradientGeometry`).
- Hinting: instructions travel as bytes (`compile.instructionBytes`).
- Variable fonts and interpolatable masters refuse incompatible glyphs among those the export
  holds after Export, Keep and Remove Glyphs, read at the origin master, and among those they
  draw as components at any depth (`compatibility.exportBlocked`). Layers that differ only in
  their anchors are no reason to refuse: the anchors vary over the layers that have them
  (`compile.instanceLayoutInterpolation`).
- A static instance between the masters refuses an incompatible glyph when the export holds it
  after those lists, uses it as a component at any depth, or reads it with a token of feature
  code or of a name. The glyph's own export flag does not matter. Any other glyph that does not
  export stops nothing. fontmake's instancer never fails on a glyph in `public.skipExportGlyphs`:
  it draws the composite with one source's outline, which is wrong at the instance.

### 1.11 AFDKO-compatible mode

A project that carries AFDKO side files is compiled with makeotf's rules instead of the defaults
above. The rules are recorded so the mode can be implemented without re-reading the guide:

- Draft versus release (`compile.makeotfReleaseMode`) and the precedence of fontinfo, project file
  and command line (`compile.makeotfOptionPrecedence`).
- Menu names from `FontMenuNameDB` (`compile.fontMenuNameDb`, `compile.styleLinking`).
- Order, aliases and Unicode values from `GlyphOrderAndAliasDB` (`compile.glyphOrderMakeotf`,
  `compile.goadbRenaming`, `compile.unicodeFromGlyphNames`).
- CID-keyed sources and their CMap resources (`compile.cidKeyedFonts`,
  `compile.cidCmapResources`).
- What makeotf reads from a UFO and what it works out itself: metrics, style bits, version,
  names, coordinates and segments (`compile.makeotfMetrics`).
- Legacy switches we expose only here: `compile.cmapLegacyOptions`,
  `compile.kernClassOptimisation`. Synthetic glyphs are not reproduced
  (`compile.makeotfSyntheticGlyphs`).
- The paths a project file names, relative to the project file and under the automation roots,
  its feature file and licence code (`compile.makeotfOptionPrecedence`).
- `OS/2` selection bits and version with the reference's checks and quirks
  (`compile.os2FsSelection`, `compile.os2Version`).
- The source's Unicode variation sequences, written as the same subtable: the font's list
  (a UFO's `public.unicodeVariationSequences`) and, outside UFO sources, the `.uvNNN` glyph
  names of [31](31-glyphslib-crosswalk.md). A sequences file takes their place.
- Unicode Variation Sequences files, written as a `cmap` format 14 subtable for any font
  (`compile.cidCmapResources`).

### 1.12 Export

`file.exportStatic`, `file.exportAll` and `font.compile` share one way of choosing, naming and
writing fonts; `font.compilePlan` describes the same choices without building.

| Question | Rule | Row |
|---|---|---|
| Which fonts | The exportable static instances; the first master when the font has no static instance. Named instances are built whether they export or not. `font.compile` can add each master | `export.staticUsesInstancesOrDefault` |
| Instances between masters | Built from the font interpolated at the instance. Incompatible layers stop the export, naming the glyph (`strict: false` skips the instance); one that cannot be interpolated for another reason is skipped with a reason in the result. An export that builds nothing fails | `export.instancesBetweenMasters` |
| Steps before the compile | PreFilter, Scale to UPM and Filter, in that order, on a copy of the font: on the layers of the master an instance sits at, or on the font interpolated at the instance | `Filter`, `PreFilter`, `Scale to UPM` |
| File name | The instance's `fileName` parameter as written, else, for a master of a designspace, the name of its UFO without the extension, as fontmake names it (`FontInfo-Thin.ufo` gives `FontInfo-Thin.ttf`; a layer source of a UFO that another source is the master of has no UFO of its own; only `font.compile` and the command line name by the UFO), else the PostScript name (name ID 6, as the compiler derives it, with the text tokens of the names expanded for the instance), plus `.ttf`, `.otf`, `.woff` or `.woff2`; characters a file name cannot hold are dropped. A font with no family name takes the family `Unnamed font` for the file name when its source is a .glyphs file or package, as fontmake does (`Unnamedfont-Bold.ttf`), and the source file's name without its extension when it is any other (`Draft.ufo` gives `Draft-Bold.ttf`, where fontc writes `-Bold.ttf`); the `name` table keeps the empty family | `export.fileNaming`, `compile.outputNaming` |
| File name of a variable font | *Variable Font File Name* or the setting's `fileName`, else the family name, `-` and the setting's name unless it is Regular, and `VF`, without spaces; a setting called `Regular 2` (or another number) gives the family name, `VF` and the number. The `filename` of a designspace's `<variable-font>` is read without folder and ending, as fontmake puts the ending of the format it builds in its place. With `nameBy: postscript-name` name ID 6 names the file as it does a static font's, but a variable font keeps its file name where the PostScript name could put it in the place of another font: when another variable font of the run has that name, as its PostScript or its file name; when a static font beside it has a file of that name; and when it has no PostScript name of its own, so that it has the one of a static font at its origin, unless it is the only font of the run in its folder (`ttf` and `otf` subfolders count as one). Names that differ only in case count as one, and the folders of the export entries are not told apart | `compile.outputNaming` |
| Formats an instance sets | *Save as TrueType* gives the instance TrueType outlines and *Webfont Formats* its containers (`TTF` a plain file; EOT skipped with a warning), whatever the request says; a variable font setting's *Webfont Formats* counts too. The fonts of a collection keep its format; a one-file destination the parameters contradict skips the instance with a reason | `Save as TrueType`, `Webfont Formats` |
| Web containers | With *Remove post names for webfonts* or *Webfont Only* the font is compiled once for the plain file and once for the WOFF and WOFF2 files | `Remove post names for webfonts`, `Webfont Only` |
| Web font blocks | WOFF and WOFF2 carry extended metadata written from the `woffMetadata*` font information, else the metadata kept from the opened web font, and the kept private data; `woffMajorVersion` and `woffMinorVersion` set the header's version. *Webfont Only* leaves the metadata out | `woff.export`, `woff2.export` |
| Both flavours at once | Each into a `ttf` or `otf` subfolder; a repeated file name keeps the later font, with a warning | `export.flavourSubfolders` |
| One file as destination | Its extension sets the flavour and container; it receives the first font that can be built | `export.singleFileDestination` |
| Failure | Files are staged under temporary names and renamed only when every font is built; a failure leaves the destination as it was | `export.failingExportWritesNothing` |
| Overlaps | Removed by default (`removeOverlap`, `outlines.removeOverlaps`, `--keep-overlaps`); `font.compilePlan` reports the setting per output. A glyph whose removal fails or runs out of time keeps its overlaps, with a warning naming it | `export.removeOverlapOption` |

WOFF2 uses the container's default options: `glyf` and `loca` transformed, `hmtx` not, as
fontTools does.

`font.compile`'s outline, CFF, glyph-set and output options (M2.13; the command line's
`--glyphs`, `--notdef`, `--cff-round-tolerance` and the rest) work in three places:

| Where | Options | How |
|---|---|---|
| Compile options | `cff.roundTolerance`, `cff.optimize`, `cff.maxSubrs`, `cff.optimizeWidths`, `outlines.autoUseMyMetrics`, `autohint`, `glyphData` | Passed to the static compile; `autohint`, `cff.warnUnhinted` and `uvsFile` also to a variable one. The other CFF options apply to a static `CFF ` table only, except `cff.roundTolerance`, which rounds `CFF2` coordinates and deltas too; `CFF2` keeps the default subroutine cap |
| A copy of the font | `glyphs`, `notdef: "replace"`, `productionNames`, `bumpVersion` | Glyphs outside the subset stop exporting, so the feature assembly drops them as it drops any non-exporting glyph; the subset keeps `.notdef` and every glyph a kept glyph's components use. `replace` removes the source's `.notdef`, so the compiler draws one. `productionNames` sets or clears the *Don't use Production Names* parameter |
| The built bytes | `postFormat: 3`, `excludeTables`, `tables` | Each static or variable font is rewritten after its build: `post` keeps its 32-byte header as version 3, the excluded tables are left out, and the tables named are also written as raw files. Not with an interpolatable format or a collection |

fontmake's `--cff-round-tolerance`, `--optimize-cff`, `--max-subrs` and `--optimize-widths` are
the models. GlyphCraft keeps the source's `defaultWidthX` and `nominalWidthX` unless asked;
fontmake optimises them by default. `--erase-open-corners` and `--no-erase-open-corners` override
what the source asks (§ 1.2). The options with no counterpart are refused with the reason.

---

## 2. Table matrix

"Needed for": S = static TTF, O = static OTF (CFF), V = variable TTF, C = variable OTF (CFF2);
lower-case = optional or conditional. "Gap" says what is missing in the crates, not in the
reference compilers.

| Tag | Needed for | Read crate | Write crate | Gap |
|---|---|---|---|---|
| head | S O V C | read-fonts | write-fonts | none |
| hhea | S O V C | read-fonts | write-fonts | none |
| hmtx | S O V C | read-fonts | write-fonts | none |
| maxp | S O V C | read-fonts | write-fonts | instruction limits are ours to compute when hinted |
| OS/2 | S O V C | read-fonts | write-fonts | none; range-bit tables and code page heuristics are compiler logic (fontc has them) |
| name | S O V C | read-fonts | write-fonts | Mac-platform encodings if we emit Mac records |
| cmap | S O V C | read-fonts | write-fonts | builders only for formats 4, 12, 14; legacy Mac subtable (format 0/6) has structs but no builder |
| post | S O V C | read-fonts | write-fonts | helper only for 2.0; 3.0 by setting fields |
| glyf | S V | read-fonts | write-fonts | no instruction assembler; no cubic outlines |
| loca | S V | read-fonts | write-fonts | none |
| CFF | O | read-fonts | own | no version 1 writer in the crate; `glyphcraft_cff` writes DICTs, INDEXes, charsets, charstrings, subroutines and CID structures |
| CFF2 | C | read-fonts | own (M9.13, M12.25c, M12.25d, H.out.5) | hints only where every source's hints share one structure |
| vhea, vmtx | s o v c | read-fonts | write-fonts | none |
| VORG | o c | read-fonts | own | generated code is not compiled into the crate |
| GSUB | s o v c | read-fonts | write-fonts | none (contextual lookups assembled by fea-rs) |
| GPOS | s o v c | read-fonts | write-fonts | none |
| GDEF | s o v c | read-fonts | write-fonts | none |
| BASE | s o v c | read-fonts | write-fonts | no builder from a source model; fontc only passes through FEA output |
| fvar | V C | read-fonts | write-fonts | none |
| avar | v c | read-fonts | write-fonts | none (v1 and v2) |
| gvar | V | read-fonts | write-fonts | none (IUP included) |
| HVAR | V C | read-fonts | write-fonts | none |
| VVAR | v c | read-fonts | write-fonts | none |
| MVAR | v c | read-fonts | write-fonts | none |
| STAT | s o V C | read-fonts | write-fonts | none |
| cvar | v | read-fonts | write-fonts | source model for varying control values |
| gasp | s v | read-fonts | write-fonts | none |
| cvt  | s v | read-fonts (raw i16 slice) | own | trivial serialiser |
| fpgm, prep | s v | own (raw bytes) | own | assembler and disassembler |
| COLR | s o v c | read-fonts | write-fonts | none in the crate; v1 variable paints need our source model |
| CPAL | s o v c | read-fonts | write-fonts | none |
| sbix | s v | read-fonts | own | built from placed images |
| SVG | s o | read-fonts | own | document index writer, SVG generation |
| CBDT (+CBLC) | s | read-fonts | own | the crate writes neither |
| EBDT (+EBLC, EBSC) | s | read-fonts | own | written from bitmap strikes by bitmap.exportStrikes; font.compile passes them through |
| kern | s | read-fonts | own | format 0 writer (`compile/src/kern_table.rs`) |
| meta | s o v c | read-fonts | write-fonts | none |
| DSIG | s o v c | read-fonts | write-fonts | stub only; no signing |
| hdmx | s | read-fonts | own | computed from interpreter runs (`deviceTables`) |
| LTSH, VDMX | s | own | own | computed from interpreter runs (`deviceTables`) |
| MATH | s o | read-fonts | write-fonts | source model |
| JSTF | s o | own | none-yet | both directions; pass-through only |
| morx (+feat, ltag), kerx (+ankr), trak | s | read-fonts | none-yet | pass-through only |
| VARC | v | read-fonts | write-fonts | experimental |

Containers: read-fonts reads collections (`CollectionRef`); nothing in fontations reads or writes
WOFF or WOFF2, and `TTCHeader` writing panics as unsupported.

Of 50 tables, 31 are written with write-fonts, 15 with our own
writers and 4 (JSTF, morx, kerx, trak) are only passed through.

---

## 3. Gaps we must fill ourselves

Ordered by how much they block.

### 3.1 CFF writing (blocks static OTF, M2)

Verified state of write-fonts 0.54.0:

- `src/ps/cff.rs` declares one submodule, `v2`. There is no CFF version 1 module.
- `generated/generated_cff.rs` (941 lines: header, INDEX, FDSelect formats 0/3/4, charset formats
  0/1/2) exists in the repository but no `include!` references it, so it is not part of the crate.
- No DICT operand/operator encoder, no charstring encoder, no specialiser, no subroutiniser
  anywhere under `write-fonts/src` (searched for "dict", "charstring", "subr").
- The `skera` subsetter imports the CFF table types but has no CFF module in `src/`.

fontc cannot help either: its backend merges only TrueType-flavoured tables (the table list in
`fontbe/src/font.rs` has glyf/loca/gvar and no CFF).

What we build:

1. Type 2 number encoding and DICT serialisation (Top, Private, Font DICT), with two-pass offset
   resolution.
2. INDEX, String INDEX with standard-string lookup, charset formats, FDSelect, FDArray.
3. Charstring encoder from our path model: hint operators (hstem/vstem, hintmask, cntrmask),
   moves, lines, curves, width prefix.
4. Specialiser equivalent to fontmake's `--optimize-cff 1` (`compile.cffOptimisationLevels`).
5. Width optimisation (`compile.cffWidthOptimisation`) and FontBBox (`compile.cffFontBBox`).
6. Subroutiniser (`compile.cffSubroutinisation`): a separate, optional pass with a cap on
   subroutine count and nesting depth 10 (the limit read-fonts enforces when reading).
7. CID-keyed variant (`compile.cidKeyedFonts`), M12.

Verification plan: read our output back with read-fonts's charstring evaluator and compare
outlines; compare against fontmake and makeotf builds through the oracle harness.

State (M2.3, M10.14): items 1 to 5 are done for name-keyed fonts (`crates/cff`, byte for byte
as fontTools writes them for glyphs without hints; hint operators, masks and flex as
`crates/cff/src/hints.rs` describes), and the compiler builds static CFF fonts with them
(`Flavour::Cff`, `crates/compile/src/cff.rs`). What the compiler supplies follows ufo2ft's
`OutlineOTFCompiler`:

| Part | Value |
|---|---|
| Outlines | the decomposed contours in their drawn direction (no reversal); quadratic segments made cubic by fontTools' two-thirds rule; a closed contour's closing line left out unless the point before it sits on the start; the compiler's own `.notdef` keeps its closing lines, as ufo2ft draws it |
| Glyph names | the charset holds the names `post` would hold; `post` is 3.0 |
| Top DICT | font name = name ID 6; `version` = `major.minor`; `Notice` and `Copyright` from the trademark and copyright with `©` spelt out and reduced to printable ASCII; `FullName` and `FamilyName` from the PostScript full name or the typographic names of the `name` table; `Weight` only from `postscriptWeightName`; `ItalicAngle` always real; `FontMatrix` `1/upem` |
| Private DICT | blue values from the master's alignment zones (rounded), family blues from Family Alignment Zones (a UFO's `postscriptFamilyBlues` and `postscriptFamilyOtherBlues` parameters go before them, with a warning that names Family Alignment Zones when the values differ), and only with them `BlueFuzz` (1), `BlueShift` (7), `BlueScale` (0.037) and `ForceBold` (§ 4a); `StemSnapH/V` sorted with `StdHW/VW` the first stem of each direction, only when both directions have stems; a `postscriptBlueValues`, `postscriptOtherBlues` or `postscriptStemSnapH/V` parameter goes before the zones or stems, the master's or else the font's, but one the UFO reader kept as the file had it only while the master has no zones, or no stem of that direction, or once the user has given it a value, as in the UFO writer (`replaces_as_written`); a value that is no list of numbers, or a blue list in which a number lacks its pair, is not used, with a warning; in an instance of a UFO or designspace source, a list that is a parameter of a master is interpolated with what the other masters export for it, as fontMath does (a source that is a layer of another source's UFO has that UFO's lists), and where the lengths differ the default source's stays, with a note; widths optimised unless the source sets `postscriptDefaultWidthX` or `postscriptNominalWidthX` |
| Other tables | `maxp` 0.5; `hmtx` side bearings and `vmtx` top side bearings from the charstring bounds rounded half up; `hhea`/`vhea` extents from the bounds rounded outwards; `head` box = `FontBBox` |

Where GlyphCraft's CFF differs from ufo2ft's on purpose:

| What | ufo2ft | GlyphCraft | Why |
|---|---|---|---|
| A full or family name that Latin-1 cannot hold | the build fails (fontTools encodes CFF strings as Latin-1) | written with `?` for those characters, and a warning | a compile does not fail over a name |
| A font whose `name` table has no PostScript name | n/a (glyphsLib names the family `Unnamed font`) | the typographic family and subfamily joined by a hyphen | follows the M2.2 name rules (fontc's) |

ufo2ft writes no `LanguageGroup` or `ExpansionFactor`, whatever the source says, and neither does
GlyphCraft.

### 3.2 CFF2 writing (blocks variable OTF, M9)

`glyphcraft_cff::cff2` writes the whole table (M9.13): header, Top DICT, an empty global
subroutine INDEX, the FDArray, a Private DICT with `blend` per Font DICT, the charstrings with
`blend` and `vsindex`, and the item variation store with no items. The charstrings are
specialised as fontTools specialises a `CFF2` merge, and the export subroutinises the table when
that makes it smaller (M12.25c), and writes blended hints (M12.25d, M12.25e). A CID-keyed source
with sub-fonts gets one Font DICT per sub-font and an FDSelect (H.out.5).

| What | fontmake `-o variable-cff2` | GlyphCraft |
|---|---|---|
| Charstrings | specialised (`hlineto`, `hvcurveto`…, fontTools `specializeCommands` with blended operands, up to 512 operands) and subroutinised by `tx` (cffsubr) | specialised the same way, byte for byte on the test glyphs; subroutinised by our port of compreffor's method, kept when smaller, off with Disable Subroutines or `subroutinize: false`. A subroutine may hold some operands of a `blend` while the call site holds the rest: the operand stack is shared across calls, and the call number never overflows it |
| Blend runs | varying operands share a `blend` while the run stays below the 513-operand stack | the same; a run past the stack is split |
| Operators at the stack limit | fontTools' specialiser miscounts after two curves it cannot combine: 254 lines before such a curve make an `rlinecurve` of 514 operands, one more than the stack holds | the operator stops at the limit, one line fewer |
| Hints | the hints of the masters' CFF tables, merged into blended stems and masks | the same merge over every source of the glyph, intermediate and alternate layers included; autohinted sources are hinted together, each on its outline with the overlaps removed, so they share one structure; a glyph whose sources' hints still differ in structure is written without hints, with a warning |
| Private DICT | blended where the masters differ; a list some master lacks keeps the default's | the same, with a warning; BlueScale, BlueShift and BlueFuzz blended too |
| Composites | decomposed in each master; a composite follows its components' intermediate layers | the same: a decomposed composite gains its components' intermediate locations as sources |
| Font DICTs | fontmake builds no CID-keyed fonts; buildcff2vf keeps the FDArray and FDSelect of CID-keyed master fonts | one Font DICT per sub-font, FDSelect format 0 or 3 (the smaller; 3 on a tie); a sub-font's own hinting values fixed at every location, the others the font's blended Private DICT. Glyphs keep the source's order, not CID order |
| `post` | 2.0 with names (varLib switches CFF2 fonts to it) | 2.0 with names |

### 3.3 TrueType instruction assembly (M10)

write-fonts carries instruction bytes verbatim on glyphs; fpgm, prep and cvt have no table types
at all. We need an assembler from our hinting model to bytecode, a disassembler for import, and
the maxp limits (`maxFunctionDefs`, `maxStorage`, `maxStackElements`, `maxSizeOfInstructions`,
`maxTwilightPoints`, `maxZones`) that fontc hard-codes to zero. skrifa's interpreter can serve to
validate and to measure stack depth, but it is a consumer, not a producer.

### 3.4 Containers

- WOFF2 encoder: the glyf/loca transform, the optional hmtx transform, the table directory with
  known-tag indices, and Brotli. Decoder for import as well.
- WOFF 1 encoder and decoder (zlib, optional metadata block).
- Collection writer with table sharing.

State (M2.4b, `crates/container`): WOFF 1 both ways, and WOFF2 both ways with the `glyf`/`loca`
and `hmtx` transforms (on as fontTools has them by default: `glyf`/`loca` yes, `hmtx` on request);
collections are M12. Differences from fontTools, all checked with `crates/container/crosscheck`:

| Difference | Reason |
|---|---|
| WOFF 1 zlib streams differ (0 of 340 files byte-identical; in 57 a table one implementation shrinks is left raw by the other) | `miniz_oxide` is not zlib. A C zlib cannot build for wasm; `zlib-rs` matched zlib on 104 of 720 sampled tables, not enough to be worth a second deflate crate. Headers, directories and inflated tables are identical in all 340 |
| WOFF2 Brotli streams differ in 154 of 340 fonts untransformed, 319 with the `glyf` transform, 316 with `hmtx` too | the `brotli` crate and the C library (1.0.9 to 1.2.0 give the same result) choose other encodings at quality 11. Headers, directories and decompressed (transformed) streams are identical in all 340 |
| fontTools' WOFF2 output has other `head` timestamps when the source's are below 0x7C259DC0 (208 corpus fonts, mostly test fonts with zero dates) | its `head` reader reads such times as Unix time and shifts them, and its WOFF2 writer recompiles `head` to set bit 11. A container should not change dates, so GlyphCraft keeps them |
| A damaged glyph, or a `loca` that does not fit `glyf`, leaves `glyf` and `loca` untransformed; an `hmtx` whose size does not match `hhea`, `maxp` and `loca` stays untransformed | fontTools fails or drops data there. Wrapping must not lose data |
| In a collection, a `glyf` keeps its layout when another font uses the same `head` and its own `glyf` cannot be transformed | the transform rewrites `loca` in its shortest format, which `head` states for both fonts |
| A point with the cubic flag in any combination keeps `glyf` untransformed | fontTools only checks for a flag byte equal to the cubic bit alone, so a cubic point that also carries another kept flag would lose its cubic bit |
| The rebuilt `hmtx` keeps `hhea.numberOfHMetrics` (1 of 340 fonts differs: `Oswald-Stencil.ttf`) | fontTools' reader recompiles `hmtx`, which shortens it to the fewest metrics, and leaves `hhea` as it was, so the two disagree |

The rebuilt `glyf` follows fontTools' reader: glyphs written with greedy flag and coordinate
packing and recomputed component flags, unpadded except that odd-sized glyphs get one byte when
that keeps `loca` short. On fontTools' own WOFF2 files our reader gives the tables fontTools
reads for 340 of 340 with the default transforms and 339 of 340 with `hmtx` (the row above), and
for the 49 WOFF2 files in the corpus.

### 3.5 Bitmap and SVG colour tables (M11)

SVG document index; CBDT/CBLC index subtables and glyph bitmap formats. sbix has types but no
builder from images.

### 3.6 Legacy and rare tables (M12)

- kern format 0 from flattened pair kerning.
- VORG (small; wire up or re-implement).
- hdmx, LTSH, VDMX: opt-in (`font.compile` `deviceTables`), computed by running the font's
  programs in skrifa's interpreter with the monochrome target at every size up to 255
  (`crates/compile/src/device_tables.rs`). Neither reference compiler writes them, so there is
  no oracle; the tests check the widths and extremes against skrifa's own hinted glyphs. The
  linear test of LTSH (exact, or within 2% from 50 pixels per em), the default hdmx sizes and
  the single 0:0:0 VDMX ratio are guesses.
- EBDT/EBLC/EBSC, JSTF, AAT tables: pass-through of existing bytes with glyph-id remapping where
  feasible; generation is not planned.

### 3.7 Compiler logic we own even where a crate has it

fontc 1.0.0 can be called as a library: `fontc::generate_font` takes a source and returns the
font's bytes, and a source can be built from `.glyphs` text held in memory (checked on 2026-10-07;
see `docs/decisions/0002-compile-pipeline.md`). It compiles a whole font in one batch from its own
reading of the source, and its intermediate representation is internal. So it serves as an oracle
and as a bootstrap backend through the file format, and the decisions are still ours to implement
for the editor's own pipeline: metric defaults, name derivation, OS/2 bit tables, kern and mark
generation, the variation model, feature-variation region splitting, COLR geometry. fea-rs is the
crate we do build on: it exposes its compilation result (GSUB, GPOS, GDEF, BASE, STAT, name, OS/2,
head, hhea, vhea) for reuse.

### 3.8 Overlap removal

fontc does none; fontmake calls Python libraries. Ours comes from the path-operations engine
(`glyphcraft_pathops::remove_overlap`, the operation behind Path › Remove Overlap) and is on by
default for static export.

| Question | Rule |
|---|---|
| Which glyphs | Every glyph that has contours after decomposition, and every TrueType composite two of whose components overlap (next row). In CFF every glyph is decomposed first |
| Composites (`compile.overlappingComponents`) | Two components overlap when they share more than one square unit, each drawn in full; components that only touch, or that lie apart, stay. A composite with an overlap becomes the union of its components. A nested composite that overlaps in itself is joined as a glyph of its own, and the glyphs that use it stay composites. A mirrored component keeps its point order in a composite, so where it overlaps an unmirrored one the two cancel out into a hole; the union has none |
| Composites that keep overlapping components | They have `OVERLAP_COMPOUND` on the first component, and so has every composite that uses them. That is so with *Keep Overlapping Components* on, with Remove Overlap off, for a composite written with a TrueType program of its own (the program numbers the components), for a mixed glyph whose contours were split off (`preferSimpleGlyphs: false`), and, with a warning, where the components are too large to be tested (more than 10,000 path elements together, or past what the test may draw over the whole font), cannot be tested or joined in time, or have a union `glyf` cannot store. A simple glyph that keeps overlapping contours has no flag in a static font. The font behind text drawn in the editor, colour fonts drawn there and the comparisons with the reference compilers skip the test and the flag; the previews of hinting and proofs show the glyphs as the export has them |
| Instructions of joined glyphs | The TrueType programs of the components, manual or imported, do not reach the outline they are joined into; one warning names the glyphs that lose hinting this way. The autohinter hints a joined glyph as any other outline |
| Where in the order | After decomposition, before cubic-to-quadratic conversion and the TrueType direction change (`compile.filterOrder`) |
| Strokes and masks | Applied before, per layer, in shape order (`glyphcraft_compile::drawing`): such a glyph is contours only |
| Result | The nonzero union of the closed contours, outer contours counter-clockwise; result points are not rounded until the glyph is written (rounding them first put intersection points a unit away from fontmake's in 22 more Oswald glyphs); points of the input that survive keep their exact place; where curves meet at their lowest point, nodes the engine adds at most a tenth of a unit from it are taken out again (a node where another segment crosses stays); a counter narrower than 1/512 unit is a gap from rounding the input and is filled |
| Open paths | Left out, with a warning naming the glyph: the union takes closed paths only |
| Failure and hangs | Each glyph runs on a worker thread with a 5 s limit (`glyphcraft_pathops::run_with_time_limit`; docs/plans/M3.md › M3.6, rule 8). A glyph that fails or runs out of time keeps its overlaps, and a warning names it. In the browser the union runs inline, without a limit. Two of the engine's endless loops are avoided before it runs: straight curves go in as lines, and a topology whose winding numbers do not fit together is built again from the input turned by a tiny angle. On a third kind the published engine's sweep never finishes: curves tangent at the start of a horizontal line, about once in 130,000 random cases on a coarse grid and never in the corpus. Our copy of the engine (`vendor/linesweeper`) stops it at a step limit, in the browser too, and the operation runs again on the input turned, as for winding numbers that do not fit; a glyph on which every turn stops fails as above (test `a_sweep_without_end_stops_and_runs_again_on_the_turned_input`) |
| Oracle | Against fontc, GlyphCraft builds with overlaps kept. Against fontmake both sides remove them, and outlines that differ in their points are compared by rendered coverage ("coverage-equal", `docs/testing.md`) |

Against fontmake (booleanOperations, its default backend) over the corpus comparison set, M3.7:

| Flavour | Glyphs compared | Same points | Coverage-equal | Different from overlap removal |
|---|---|---|---|---|
| TrueType | 2,360 | 2,191 | 125 | 10, all in Oswald |
| CFF | 2,361 | 1,818 | 506 | 3, all in Oswald |

No glyph timed out or failed. The remaining glyph differences of the table are older,
allow-listed causes unrelated to overlaps.

The differences that overlap removal causes are on `crates/oracle/allow.toml`, for fontmake only:

| Difference | Why |
|---|---|
| A `glyf` or `CFF` outline whose coverage differs by less than a whole pixel anywhere and under 0.1% of the ink in total | An intersection point that falls near a half unit is rounded to the other side (327.5 written as 328 against fontmake's 327), or one engine leaves a point on a straight line where the other merges two segments |
| `maxp.maxPoints` | The two engines leave different numbers of points where contours merge (GlyphCraft keeps a node drawn on a straight line, and a contour's start where the merge puts it on one, docs/plans/M3.md › M3.6, rule 7); accepted up to 8 points apart |

fontmake's overlap removal fails on five corpus sources that build with overlaps kept:
booleanOperations takes no quadratic segments (`glyphs2/QCurve.glyphs`, `glyphs3/QCurve.glyphs`)
and stops with an internal error on the three `DoubleComponentError` sources. GlyphCraft builds
all five.

---

## 4. Where the references differ

| Decision | fontmake (Python) | fontc | makeotf / AFDKO | GlyphCraft default |
|---|---|---|---|---|
| Output flavours | TTF, CFF, CFF2, variable TTF and CFF2 | TrueType-flavoured static or variable only | CFF from one source; CFF2 by merging masters | all four |
| Overlap removal | on for static, off for variable; two backends | never | not part of makeotf | on for static, off for variable; off in a project compile |
| Overlap flag bits | never set | never set | n/a | on every glyph of a variable TTF: `OVERLAP_SIMPLE`, and `OVERLAP_COMPOUND` on the first component of a composite |
| cu2qu tolerance | 0.001 em, `-e` to change | upm/1000, fixed | n/a | 0.001 em, option |
| Curve modes | cu2qu, mixed, keep-quad, keep-cubic | cu2qu only | n/a | cu2qu; the other three as options |
| Contour direction | reversed for TTF | reversed for TTF | source direction | reversed for TTF |
| Implied on-curve points (an on-curve point exactly between two off-curve points) | kept unless `--drop-implied-oncurves` | left out | n/a | left out, as fontc; the oracle harness passes the flag to fontmake |
| Mixed contour+component glyph | decomposed | decomposed, or contours split off when preference is off | all decomposed (CFF) | decomposed; contours split off as fontc does with `preferSimpleGlyphs: false` |
| A component with the reference's `reversePaths` attribute | attribute not read | attribute not read | n/a | the glyph is decomposed and the component's contours are reversed (`glyph.decomposeGlyph`) |
| Flatten nested components | off, `-f` | source setting, flag overrides | n/a | off |
| USE_MY_METRICS | static only, switchable | static only, no switch | n/a | static only |
| IUP on gvar | on, `--no-optimize-gvar` | on, no switch, tolerance 0.5 | n/a | on, option |
| Glyph order | source order (via ufo2ft) | source order, rest sorted, .notdef first | CFF standard names, then GOADB, then source; CID order | fontc rule; AFDKO mode optional |
| Missing .notdef | generated (per fontc comments on ufo2ft) | generated box, variable if metrics vary | kept as is; `-addn` substitutes a designed one | generated box |
| Production names | map + uniXXXX + ligature naming | the source's map only (front ends fill it) | GOADB aliases, only with `-r`/`-ga` | map + uniXXXX |
| Unicode assignment | from source glyphs | from source glyphs | GOADB, then AGLFN, then uniXXXX names | from source glyphs |
| cmap subtables | (0,3)+(3,1) format 4; (0,4)+(3,10) format 12 if needed | same (uses write-fonts) | adds a Mac subtable; UVS from a file | fontc rule; a map that its format 4 builder may not be able to write gets the shortest segments, and format 12 alone when those are over 65,535 bytes |
| name platforms | Windows only | Windows only | Windows + Mac unless `-omitMacNames` | Windows only; Mac records with Export Mac Name Table Entries or Compatible name Table |
| Version string | `Version M.mmm` | same plus `;fontc <ver>` | `Version x.xxx;addfeatures <ver>`, "Development" unless `-r` | `Version M.mmm;GlyphCraft <ver>` from exports (the `versionStamp` option); a stated version string as written, `%d` forms filled; feature code's `FontRevision` reaches it only in a project compile, as in makeotf |
| Unique id | `ver;vendor;psname` | same | `x.xxx;vendor;FontName[;license]` | fontc style |
| Static instance names and classes | glyphsLib's style-linked names (the instance's bold and italic flags and base style), its familyNames and style-map parameters; a stated Weight Class, and without a width axis a stated Width Class, else `usWeightClass` and `usWidthClass` from the location on a weight or width axis | no static instances | fontmake's, plus the keys only the handbook describes (§ 4a); without a weight or width axis, the instance's Weight Class and Width Class |
| Vendor id default | `NONE` (ufo2ft); four spaces when the source states them | four spaces; fontc 1.0.0 as released `NONE` | from notice string, else `UKWN` | `NONE`, also for four spaces |
| fsType default | not checked | bit 2 for UFO, bit 3 for Glyphs | from source font | explicit in source |
| OS/2 version | 4 (per a write-fonts comment) | 4 | 3, or 4 when bits 7 to 9 used | 4 |
| Typo metrics default | ascender / descender / max(0, 1.2 em + desc − asc) | same | from d-height or cap height; desc = asc − em; gap = 1.2 em − asc + desc | fontc rule |
| Win metrics default | asc + line gap / abs(desc) | same | font box top / −bottom | fontc rule, box-based optional |
| hhea metrics default | asc + typo gap / desc / 0 | same | copies typo values | fontc rule |
| x-height, cap height default | 0.5 em, 0.7 em | same | measured from o and O | measured when glyphs exist, else fontc values (open question) |
| Underline position default | −0.075 em | −100 for `.glyphs`, −0.075 em for UFO | from source font | as fontc (the UFO reader stores ufo2ft's value) |
| lowestRecPPEM | 6 | 6 | 3 | 6 |
| xAvgCharWidth | mean of non-zero advances, rounded | same | same mean, truncated | rounded |
| post version | 2.0 for TTF and for CFF2 (varLib) | 2.0 always | 3.0 for CFF; CFF2 3.0 unless `-k` | 2.0 TTF and CFF2, 3.0 CFF |
| Timestamps | now, or SOURCE_DATE_EPOCH (fontTools) | source created date, now for modified, SOURCE_DATE_EPOCH | now | fontc rule |
| CFF subroutinisation | on by default (level 2) | n/a | off unless `-S` or `-r` | static CFF: on unless Disable Subroutines or `subroutinize: false`; a table past the subroutiniser's limits is written without, with a warning. Variable CFF2: the same rule (M12.25c). The draft preset (M12.40) is to turn it off |
| Feature compiler | feaLib; MTI optional | fea-rs | addfeatures (own parser) | fea-rs |
| Generated kern/mark | ufo2ft writers, modes skip/append, quantisation option | same modes, no quantisation | none; kerning is written in the feature file | fontc rule, quantisation optional |
| Suffixed cursive anchors (`entry.1`/`exit.1`, `entry.RTL`/`exit.RTL`) | a `curs` lookup per suffix and direction; `.LTR` and `.RTL` set the direction | only `entry` and `exit` attach | n/a | as fontmake: fontc's way loses the attachment silently |
| Contextual anchors (`*top` with a context in `GPOS_Context`) | ufo2ft's mark writer adds chained lookups that call the contextual anchors' attachments | ignored | n/a | as fontmake (M8.21) |
| First class 0 in class kerning | the largest first class | the largest first class | the first class the code names, also with `-skco` | the largest first class |
| GDEF classes | generated block unless `--no-generate-GDEF` | FEA block wins, else source categories | from feature file | fontc rule |
| Feature variations tag | rvrn/rclt from designspace | same; Glyphs bracket layers default rvrn | designspace grammar noted in CFF2 doc | fontc rule |
| DSIG | none | none | stub in release mode | none |
| `meta` header's reserved third field | the offset of the data | 0 | n/a | 0, as fontc and the OpenType spec |
| `meta` entries other than dlng and slng | ufo2ft writes a string value's UTF-8 bytes (glyphsLib passes appl and bild through) | left out with a warning | n/a | written, as fontmake; a tag that is not four printable ASCII characters is left out with a warning |
| TrueType hinting | external ttfautohint after build | none | n/a | own, after build |
| Variable CFF2 route | interpolatable masters merged | n/a | buildmasterotfs + buildcff2vf, or bare CFF2 + addfeatures | direct from source model |
| Option precedence | CLI over UFO lib keys | CLI over source defaults (tri-state flags) | fontinfo < project file < CLI, left to right | export preset < per-export options |

Cells for fontmake marked "per fontc" restate what fontc's comments say ufo2ft does; they were not
read in ufo2ft itself.

**Variable fonts: fontc against fontmake.** The variable comparison (`glyphcraft-cli oracle
--variable`, M9.10) was run with fontc 1.0.0's variable font on one side and fontmake 3.12.1's
on the other, at each font's default, axis ends and named instances. Of the 133 corpus sources
both build, 112 agree in every check. The 21 others differ in these ways, which M9.5 to M9.9
decide when GlyphCraft's variable font is compared with each:

| What | fontc | fontmake | Sources |
|---|---|---|---|
| `STAT` of a source with italic instances | no `ital` axis | an `ital` axis with a Roman value (format 3, linked to Italic) or an Italic value | 7 (`StatLabels`, `IntermediateLayer`, …); `StatLabels` also has an instance Black in fontc's `fvar` only |
| An Axis Location or Axis Mapping beyond the masters | `wght` 400–700 | `wght` 400–900 and 300–900; `avar` and the advances at the axis end differ with it | 2 (`AxisLocationBeyondMasters`, `AxisMappingsBeyondMasters`) |
| The `fvar` default of `UnnamedMaster` (both files) | 100 | 400 | 2 |
| Instances without an Axis Location (`AxisLocationInstanceWithout`) | at `opsz` 1 and 2, with an `avar` | at `opsz` 16 and 36, no `avar` | 1 |
| A generated `.notdef`, and `MVAR` where masters' metrics differ | `.notdef` the same at every location; `MVAR` deltas 0 | `.notdef` and the `cpht`, `hasc`, `hcla` deltas vary with the masters (up to 800 units) | 3 (`MasterNames`, `MasterNames-Italic`, `TheBestV2NamesInAV3File`) |
| A generated `.notdef` at a midpoint | rounded one way | one unit off | 2 (`wght_var`, `wght_var_wide_axis`) |
| Pairs with alternate (bracket) glyphs (`BracketTestFontKerning`) | `x x.BRACKET.varAlt01` −50 | no pair | 1 |
| Colour layer glyphs | marks attach to `A.color0`; `B.color0` advance 500, the colour layer's; the layer glyph of a glyph with a production name is named after it (`uni0311.color0`) | no attachment; advance 600, the base glyph's (0 for a non-spacing mark); the layer glyph keeps its own name (`mymark.color0`) | 3 (`COLRv0-component-anchors`, `color-and-bracket-glyph-order`, `COLRv0-marks`); GlyphCraft writes them as fontc does |
| Kerning of a linked master at the midpoint (`KerningLinkedMaster`) | `A B` −3.333 | −40 | 1 |

---

## 4a. Where GlyphCraft differs from fontc

The core tables match fontc 1.0.0 over the corpus (`docs/plans/M2.md` › M2.2) except where this
table says otherwise. Each row is also on `crates/oracle/allow.toml` with the sources it shows in.

| What | fontc | GlyphCraft | Why |
|---|---|---|---|
| A `.glyphs` master's custom parameters (`unicodeRanges`, `vendorID`, `license`, `trademark` and the other name parameters) | read from the font only; only the metric parameters come from the master | the master's in place of the font's, also in place of a font property of the same name | a static build of a master is that master's font, as glyphsLib and the reference app build it; fontmake writes the same values. `Use Typo Metrics` and `Has WWS Names` are the exception: glyphsLib adds their bit for the font's and the master's and never clears it, so a master's that is off leaves the font's on, which is also fontc's result |
| `USE_MY_METRICS` in a multi-master source | never set: the reference is a variable font | set, as in fontc's own static builds | the static comparison builds one master and does not compare the flag against a variable reference |
| Composites whose components differ between masters; curves | decomposed; converted across all masters | kept; converted per master | the static comparison builds one master |
| Names and panose of the variable font's export settings | merged into the font's | not used | they belong to the variable font (M9) and instances (M2.5) |
| A `.glyphs` metric parameter with a fraction (`typoAscender = 751.4`) | ignored, the default is written | rounded | fontmake rounds it; Scale to UPM on a grid finer than a unit leaves such values |
| `openTypeNameRecords` of a UFO | written as English records whatever their language | each in its own language | the records state their language |
| *Use Custom Naming* (`disablesNiceNames`) | ignored: production names are written | the source names are written | the handbook gives it the effect of *Don't use Production Names*; glyphsLib also ignores it (allow-listed for `CornerComponents.glyphs`) |
| The export parameters *Post Table Type*, *Remove post names for webfonts*, *Webfont Only*, *TrueType Curve Error*, *TrueType Keep GlyphOrder*, *Export vmtx Table* and *DisableAllAutomaticBehaviour* | not read (nor by glyphsLib 6.15, which has a comment where the last would keep mark widths) | applied as the handbook describes them, with our guesses. Without *TrueType Curve Error* the tolerance stays 0.001 em, the oracles' value, and not the handbook's 0.6 units | the handbook gives them these effects. No corpus source sets one, so this row has no allow-list entry |
| A grid below one unit (*Grid Spacing*, or the source's spacing over its subdivision) in a CFF font | writes no CFF; fontmake rounds every coordinate to a whole unit | coordinates keep hundredths of a unit, in `CFF2` the deltas too | `fontInfo.grid.fractionalCff`; `cff.roundTolerance` goes first. No source of the comparison set has a grid below one unit |
| A pair in both the left-to-right and the right-to-left kerning of a master, and groups of glyphs with right-to-left kerning | the two tables are joined: the right-to-left value replaces the left-to-right one, and a glyph with right-to-left kerning in any master is given by its other group on each side of every pair | the same, with a warning that counts the replaced pairs and the glyphs whose groups swap sides in left-to-right pairs | fontc's join, kept so the values agree; glyphsLib shares the group names between the directions the same way. The warning tells the user that left-to-right kerning changed |
| Variable `pos` values (`(wght=400:10 wght=700:20)`) in a static build of one master | compiled into the variable font | compiled as the numbers at the master's location; `variation` blocks apply where their conditions hold there (P12.layout.1) | a static font gets what the variable font has at its location. `varpos*` and `variable_fea/VarFeaOneShot*` in the corpus |
| Contextual anchors (`*top`, `*bottom.alt`, `*top_2` with a context) | ignored: no lookups come from the anchors or their contexts | chained contextual mark lookups as fontmake builds them; when one is written, the generated `mark`, `mkmk`, `abvm` and `blwm` lookups move into the same generated code | the reference app builds them; fontmake is the oracle. No corpus source has contextual anchors, so the allow list has no entry |
| Anchor propagation in a `.glyphs` source with a ufo2ft filter list (`com.github.googlei18n.ufo2ft.filters`) | propagates only when the list has a `propagateAnchors` entry | follows the Propagate Anchors setting, as fontmake does | the reference app knows no ufo2ft filters; its setting decides. `UfoFiltersDontPropagateAnchors.glyphs` and `UfoFiltersWithoutPropagateAnchors.glyphs` differ; the marks measure lists them (`KNOWN` in `crates/oracle/tests/marks.rs`) |
| A script the generated kerning gives a `GPOS` record although the feature code does not list it | the record holds the kerning alone, in fontmake's fonts too, so shapers attach no marks in that script's text | the record also has the features of the record it hides (§ 1.6) | someone who kerns a pair must not lose the marks of the word. No source of the comparison set has such a script beside marks and language systems written by hand, so the allow list has no entry |
| An automatic Languagesystems prefix in a font with marks and kerned scripts it leaves out | compiled as stored, by fontmake too | regenerated with the kerned scripts (`docs/spec/12-feature-code.md` § 8), so they have records in `GSUB` and `GPOS` with the lookups of `DFLT` | the reason of the row above, for fonts whose code another compiler reads. The stored prefix of `Oswald.glyphs` lists `DFLT` and `latn` and its kerning covers Cyrillic and Greek: `cyrl` and `grek` gain `mark` and `mkmk`, and copies of the `GSUB` features of `DFLT`; every other script, language and lookup is equal (allow-listed) |
| An automatic `frac` feature | compiled as stored, by fontmake too | regenerated: a made fraction replaces only a whole number, so two `ignore sub` rules stand before the ligatures (`docs/spec/12-feature-code.md`) | with the stored rules 11/4 becomes 1¼ and 21/2025 becomes 2½025. In `Oswald.glyphs` this is one more rule lookup, so the numbers of the `GSUB` lookups after it move by one, and `OS/2.usMaxContext` is 4 instead of 3. Not allow-listed: an entry for moved numbers would hide real differences |
| An `hhea` or `vhea` table block that leaves out some of its metrics | the metrics left out are written as 0 (the defaults of fea-rs's table) | the metrics left out keep their computed values | feaLib, and so fontmake, changes only the metrics the block writes, which is what the feature file specification describes; no corpus source leaves one out (`compile.feaTableOverrides`) |
| Marks of a UFO source in the kern writer's split | from `public.openTypeCategories` | from the glyph's stored category and subcategory | the compiler does not fill a UFO's categories from the glyph database (`compile.nonSpacingMarkWidth`); the rules with marks land in other lookups, with the same values |
| The scripts of the generated kerning of a source whose masters kern in different directions | taken from every master's pairs: the variable font gets a script for pairs only another master has, holding only those pairs | taken from the built master's pairs | the static comparison builds one master. In `KerningRtlOnlyMaster.glyphs` only the second master has right-to-left pairs, so a Latin pair read in `hebr` is 0 in fontc's font and the `DFLT` value in GlyphCraft's; `latn` and `DFLT` agree. The kern measure lists this difference (`KNOWN` in `crates/oracle/tests/kern.rs`), not the allow-list |
| Advances of a `.glyphs` source with `isFixedPitch` | every glyph takes the `.monospace` number, else the width of `space` | the source's own advances | the handbook states the widths as a side effect of the parameter; neither glyphsLib nor fontc applies it. A UFO or designspace saved as `.glyphs` has the parameter as `postscriptIsFixedPitch`, which leaves the advances as they are |
| `isFixedPitch` and PANOSE proportion with no parameter | set when the advances are those of a monospaced font by the rule of `check.metrics.monospaceFlags` (`glyphcraft_spacing::monospace`): 80% of the ASCII glyphs share one advance, or in a font with fewer characters all printable ones have at most two; never where a narrow and a wide letter differ, nor in a font of a few letters that has not both. A source that states `isFixedPitch` keeps it; with it on and no `panose`, the proportion is set too | only what the source says | a code font that is not marked is not offered as one by editors and terminals |
| Yes-or-no custom parameters of a `.glyphs` source (`Use Typo Metrics`, `Has WWS Names`, `isFixedPitch`, `postscriptForceBold`) | on only when the value is exactly 1 | on for any number, or text that reads as a number, other than 0 (`glyphcraft_model::param_flag`) | glyphsLib applies `bool(value)`, so fontmake builds a hand-written 2 as on; the reference app writes only 0 and 1. No corpus source has another value, so this row has no allow-list entry |
| The *Decompose Components* and *Decompose Glyphs* parameters | not read (nor by fontmake) | every composite, or the listed composites, of a TrueType build become contours | the handbook describes them (`docs/plans/M6.md` › M6.16). No corpus source has them, so this row has no allow-list entry |
| A master that a designspace leaves out the metrics of (`WghtVarOS2`: the Bold master has no ascender, descender or line gap) | takes its own default for each, so `MVAR` varies (`hasc` −393) | keeps the default source's value, so the delta is 0 | a master states only what differs from the font; allow-listed for both references |
| `STAT` of a `.glyphs` source or a font of our own format without an active variable font setting | the axes without values; fontmake the same | the values of the instances that export, and the `ital` axis, as with a setting; the axes alone when no instance exports | the handbook derives the style attributes from the instances by default, and `fvar` lists the instances either way: without values their names have no counterpart in `STAT`, which `check.variations.statCoversInstances` reports |
| A designspace's `STAT` | the labels of the document's axes only | the same: no labels derived from its instances (`stat_input`) | glyphsLib derives labels from a `.glyphs` source's instances before it writes a designspace; a designspace written by it holds none, so `designspace_from_glyphs/IntermediateLayer` has no values. Without labels, neither of an axis nor of a location, Checks shows what `check.variations.statCoversInstances` reports as a detail and not as a fault |
| Oswald's masters and midpoints (`oswald/sources/Oswald.glyphs`) | default master Regular (400) | default master ExtraLight (200), the handbook's origin | the other masters are the default plus rounded deltas, so a quadratic's implied point at a half unit lands a unit away (764 outlines, 68 advances at midpoints); allow-listed beside the origin entries |
| Axes of the references that differ in the sources of the table above | see the table of § 4 ("Variable fonts: fontc against fontmake") | GlyphCraft follows the reference named in each allow-list entry | `STAT` `ital` axis and `Black` instance, an Axis Location beyond the masters or without a value, an axis at one value (`BadIndexing`), the `Italic` word in the weight labels of an italic family, a generated `.notdef` and its `MVAR` |
| A `decomposeComponents` entry in the ufo2ft filter list | not read: only `--decompose-components` decomposes every composite | the composites the entry names become contours, as ufo2ft (fontmake) reads it | the entry is ufo2ft's filter, and fontmake applies it. No corpus source has one |
| The `include` and `exclude` lists of a `flattenComponents` or `decomposeTransformedComponents` entry | ignored: the filter reaches every glyph | the filter reaches only the glyphs the list allows, as in ufo2ft | the lists are part of ufo2ft's filter definition. No corpus source has one |
| `transformations`, `dottedCircle`, `sortContours` and `reverseContourDirection` entries in the ufo2ft filter list | not read | applied (`compile.sourceFilters`), as ufo2ft (fontmake) applies them; our guesses differ where they differ from ufo2ft | the entries are ufo2ft's filters. Only the ufo2ft suite's own test sources have one |
| Remove Features that names `kern`, `mark` or another generated feature | instances not built | not generated either, and `aalt` no longer lists a removed feature, as glyphsLib 6.17.2 does for fontmake; a feature that Add Feature brings back is generated or kept as usual | an instance that removes a feature has none of it, wherever its lookups come from |
| Components after Rename Glyphs in a static instance | instances not built | every composite keeps its drawing: a component follows the glyph it named. A UFO instance written from a designspace follows glyphsLib's tests instead: only the components of the renamed glyphs follow | in the font the swap is one of names; in the UFO glyphsLib swaps the drawings |
| `public.openTypePostUnderlinePosition` in a UFO's lib | not read | the `post` position; `CFF ` keeps the PostScript one | ufo2ft (fontmake) reads the key (`compile.underlineDefaults`) |
| Where the ufo2ft filter list is read for a `.glyphs` master that is not the default one | the default master's user data | the built master's user data, else the font's | the static comparison builds one master, and fontmake builds each master from its own lib, where glyphsLib puts that master's user data |
| A designspace axis whose map has points outside the axis range (range 300–700, points at 100 and 900 as well) | the points outside are written to `avar` with from-coordinates beyond −1 and 1 (−2 and nearly 2), which the format does not allow, and the masters' normalized locations come from the map's ends | the points outside are left out; the masters' locations come from the axis range. A map that is linear inside the range writes no `avar` | fontmake 3.12.1 writes the same font. Pinned by `map_points_outside_the_axis_range_are_left_out` in `crates/compile/src/var/avar.rs`. No corpus source has such a map |
| An axis that goes on past its last master (`AxisMappingsBeyondMasters`: the map ends at 900, the last master stands at 700) | built from the masters: `wght` 400–700 (fontmake: 300–900, and past 700 the letters go back to the origin's) | refused, with the axis and both values | fontmake's font shows the lightest drawing under the name of the heaviest style (`docs/spec/10-interpolation.md` § 10.1) |
| Axis Mappings or a stated range that goes on beyond the origin, where no master stands (a table of `wght` 200–700, masters at 400 and 700) | `wght` 400–700, as built from the masters (fontmake states the table's 200–700) | `wght` 400–700 | every style below 400 would look like the default. An axis on which no master moves keeps its stated range: alternate layers and rules may use it |
| Axis Mappings or a stated range in a variable font that leaves masters out (Disable Masters) | not compared: neither reads the parameter | each axis ends at the outermost master or virtual master that is left | past it the letters have no drawing of their own: at the origin's end every style would look like the default. With all its masters, a font keeps an end past the outermost master only to refuse it (the row above). Pinned by `an_axis_ends_at_the_masters_a_setting_keeps` and `a_font_without_an_end_master_is_that_of_a_family_without_it` |
| A map that neither rises nor falls throughout (`AxisLocationNonMonotonic`, or the `avar` of an opened font) | built | refused, with the axis and both values | the axis would turn back; fontmake 3.12.1 refuses it too |
| A designspace axis whose range is wider than its map (range 100–900, map 300–700) | refused: the map must reach the axis minimum, default and maximum (fontmake 3.12.1 refuses it too) | compiled: the map is read past its ends as fontTools' `piecewiseLinearMap` reads it (the same offset as the nearest point), and the `avar` points are those fontTools' normalization gives | refusing would leave such a source with no variable font; the result is a valid table and matches what fontTools computes before its check. Pinned by `an_axis_range_wider_than_the_map_extends_the_map` |
| Feature code on such an axis (a condition or variable value between the end of the range and the end of the map) | not reached: the axis is refused | the same reading of the map as `fvar`, `avar` and `gvar`, so a condition starts to hold at the user value it names. Pinned by `a_condition_past_the_end_of_the_axis_map_holds_from_its_user_value` | one font has one reading of its axis |
| Feature code on an axis whose map falls, has a flat piece, or has points outside the axis range | conditions and design coordinates are normalized with the lowest design value at −1, so on a falling map they hold on the other side of the default than `avar` puts them; the points outside count for the range | a user value (`conditionset`, a location) normalizes as the font's `fvar` and `avar` give it, a design coordinate (`100d`) to where the map has it. The limits of a `condition` are design values: it takes in every user value of the axis whose design value lies between them, so on a falling map the lower limit is the upper user value, and a limit on a flat piece takes in the whole piece. The place of a variable value (`(wght:40)`) is read back as a named instance is: at the design value of the default source it is the default, else the value read backwards, within the axis | fontTools' feaLib normalizes through `fvar` and `avar` too. glyphsLib reads each limit of a `condition` backwards on its own, which on a falling map gives a range that is never met. Pinned by `feature_code_holds_on_the_right_side_of_every_axis_map`, `feature_code_reads_every_axis_map_as_the_font_does` and `limits_and_places_are_read_through_every_axis_map` |
| The axes that feature code means: conditions, condition sets, locations of variable values, tokens and optical bounds | not compared | those of the exported font: the default, ranges and maps of its `fvar` and `avar`, with the setting's own Axis Mappings and the reach of virtual masters. Generated values (tokens, `lfbd` and `rtbd`) have a place for each master the font has; a disabled master has none | a master that Disable Masters names draws no axis out, and its values are not in the font. Pinned by `feature_code_goes_by_the_axes_of_the_exported_font` and `optical_bounds_are_those_of_the_masters_the_font_has` |
| Feature code in a variable font that holds a part of its design (an `<axis-subset>`, a value of a discrete axis, disabled masters) | not compared | the code means the design, and the font gets what lies in its axes. A condition that reaches past the kept range is cut to it; one that then takes in the whole range holds always; one wholly outside is left out with the rules under it. An axis the font does not have stands still at one place, where a condition on it holds always or never. A variable value is read in the design and taken at the ends and the default of the kept range and wherever its slope changes between them, so between those the font has the design's value but for rounding; one that would need more than 1024 such places, because it varies on many axes together, is an error. A place in the code can mean the design of the masters the font keeps, or that of all masters: the first that can take it holds, so a value with nothing at the font's own default is read from the default of the whole design. A `variation` block outside of the font that defines something other code can name (a lookup, a class, an anchor) keeps its definitions, so its lookups can stay in the font unused; one that defines nothing goes with its lookups. A lookup kept that way has the `lookupflag` in force where it is defined. Of two condition sets that differ only outside of the font, the one used first holds. A limit past the range of the whole design is an error, as in the font of the whole design | fontTools' instancer (`varLib/instancer/featureVars.py`) cuts the conditions of a finished font by the same rules: it drops a record that lies outside, removes a condition that covers the kept range and keeps the first of equal records. Three differences: it compares normalized 2.14 numbers, GlyphCraft design values; it puts the lookups that hold at the new default into the features themselves and adds a last record with the old ones, which GlyphCraft leaves out, since the records alone give the same shaping; and it removes every lookup that nothing names. Pinned by `feature_code_goes_by_the_axes_of_the_exported_font`, `a_lookup_of_a_left_out_block_stays_for_the_feature_that_names_it`, `of_two_sets_that_are_one_in_the_font_the_first_used_holds`, `a_condition_set_defined_twice_is_cut_for_each_block`, `a_lookup_of_a_left_out_condition_keeps_its_flags`, `a_left_out_condition_stands_between_those_around_it`, `a_value_on_many_axes_can_be_cut_to_a_part` and `a_value_in_a_table_block_is_taken_over_the_part_of_the_axis` |
| A map with a flat piece (user 200 and 300 are both design 30) read backwards, for `fvar` defaults, named instances and `STAT` | the lowest user value for the shared design value; the next piece starts at the highest | the same, as fontTools' `map_backward`, but not where the design values fall as the user values rise | There GlyphCraft takes the highest user value for the shared design value, so that each piece still starts at its own end; fontTools takes the lowest, and a design value just above the flat piece jumps across it. Where the default source stands at an end of the axis and the piece reaches that end, the default is the end, also where the source states another value of the piece: `avar` has to map the end to -1 or 1, so the values between would be away from the default although nothing varies there, and conditions that hold at the default would not hold at them. The same holds for the part of an axis an `<axis-subset>` leaves; a part inside the piece has no extent. A stated end of the axis stays the end where it leads to the outermost design value of the axis, also inside the piece. fontTools stops on such a source unless its default is the end. Elsewhere the default is the one the source states where that leads to the default source. A named instance at the design value of the default source stands at the default, in `fvar` and `STAT`; any other within the axis gets the value read backwards, moved to the nearest end where that lies outside the range. fontTools takes the value read backwards for every instance, so its instance can lie beside the default or outside the range. An end of the axis that differs from the default source by a rounding of the map's numbers (1e-9 of the value) counts as the default source. glyphsLib takes the last user value for the default of a `.glyphs` source, so fontmake can place that default at the other end of the piece. Pinned by `a_flat_piece_read_backwards_keeps_both_its_ends`, `the_default_of_an_axis_whose_map_is_flat_at_the_default_source`, `a_style_at_a_default_on_a_flat_piece_of_the_map_stands_at_the_default` and `a_default_on_a_flat_piece_of_the_map_leaves_no_side_on_which_nothing_varies` |
| Rounding of `gvar` deltas | each delta rounded on its own, so a source's coordinates can come back one unit off | region by region, each later region taken from the rounded earlier ones, as fontmake's varLib rounds them | every master and intermediate layer comes back exactly as `glyf` would store it; fontmake gives the same font (`compile.gvarIupOptimisation`) |
| TrueType composites whose components overlap, in a static font | stay composites without a flag, in fontmake too | become contours with Remove Overlap on; those that stay composites have `OVERLAP_COMPOUND` on the first component | the OpenType specification of `glyf` asks a static font to join such parts or to set the flag, since some rasterizers leave seams or holes there; fontTools' `removeOverlaps` joins the same composites. The oracle comparison builds without this step, so no allow-list entry is needed (`compile.overlappingComponents`, § 3.8) |
| Overlap flags in a variable font | never set | `OVERLAP_SIMPLE` on every simple glyph, `OVERLAP_COMPOUND` on the first component of every composite | a variable font keeps its overlaps, also those between the components of a letter, and some rasterizers need the flag to draw them. Parts can meet at one place of the axes and not at the masters, so every glyph has the flag, as fontTools' instancer sets it (`compile.overlapFlags`) |
| Stroked glyphs in a variable font or interpolatable masters whose outlines differ between the sources | not compared | written as overlapping contours, one per segment, join, cap and fill, the same points in every source | united outlines do not share points (`stroke.variableFonts`, `docs/spec/03a-edit-view-drawing.md` § 17) |
| Vertical phantom points of the drawn `.notdef` at an intermediate location | unchanged, as GlyphCraft; fontmake moves them by the ascender (−800), because the temporary font it builds for a sparse master has no OS/2 table | vary with the masters' metrics only | an artefact of fontmake's build: `.notdef` has no layer there (`compile.gvarPhantomPoints`) |
| Vertical origins (VVAR) of a CFF2 font with intermediate layers | no CFF2; fontmake gives every glyph without a layer at the intermediate location that sparse master's default vertical origin | interpolated from the glyph's own sources | the default belongs to other glyphs (`VVAR`) |
| Kerning of alternate (bracket) glyphs in a variable font, for a pair of a glyph with itself when the glyph has alternate layers | fontc 1.0.0 copies `x x` to every combination of the glyph and its alternate glyphs (`x x.BRACKET.varAlt01`, `x.BRACKET.varAlt01 x`, `x.BRACKET.varAlt01 x.BRACKET.varAlt02` at −50 in `BracketTestFontKerning`); a pair between two different glyphs is copied to every combination by all three compilers | `x x` is copied to `x.BRACKET.varAlt01 x.BRACKET.varAlt01` only, as glyphsLib copies it: (parent, x) gives (alternate, x), (x, parent) gives (x, alternate), (parent, parent) gives (alternate, alternate) | fontmake builds the same pairs as GlyphCraft (0 differences in the variable run against fontmake), and the fontc checkout in the corpus, newer than 1.0.0, has a case for equal sides that gives only the alternate's own pair; the reference app is not checked (`compile.bracketLayerGlyphs`). The variable measure against fontc lists 36 `GPOS kerning` differences of this source, allow-listed |
| A decreasing axis (`decreasing_axis/axis.glyphs` and `axis.designspace`, whose `opsz` masters fall from 144 to 9) | `.glyphs`: `fvar` gives the axis as 144 to 9 and `avar` from-coordinates of −2, so no alternate glyph applies at any location; `.designspace`: an `avar` map that falls as its input rises. Every value between masters follows from the invalid map | the axis ascends from 9 to 144 with an increasing `avar`, and `bar.BRACKET.varAlt01` applies inside its range | fontc's tables are outside what the format allows; fontmake builds neither source. `fvar`, `avar`, outlines, advances, `MVAR` and `GSUB variations` of both sources are allow-listed for fontc |
| `CPAL` of a source with `Color Palettes` and no colour layers | written on its own | not written, as fontmake writes it | no table refers to the palettes, so they change nothing in the font (`CPAL`) |
| Palette layers of a `.glyphs` version 2 file, named `Color 0`, `Color 1`… instead of a `colorPalette` attribute | not read | read as palette layers, as fontmake reads them | they are how the reference app's version 2 format stores palette layers (`color.export.colrFromPaletteLayers`) |
| Anchors of colour layer glyphs (`COLRv0-2layers`, `COLRv0-component-anchors`) | copied from the colour layer, so marks attach to `A.color0` and `GDEF` classes it as a base | none, as fontmake writes them | renderers draw the layers of the base glyph where the base glyph is placed, so marks attach to the base glyph |
| Full-colour paints in a separate Color layer, the reference app's usual form | ignored; only colour attributes on the master layer itself are read | read, as fontmake reads them; a master layer's own colour attributes are read too | the handbook makes full-colour glyphs with Color layers (`color.export.fullColorToColrV1`) |
| Shapes of a colour layer without nodes (`color-and-bracket-glyph-order`) | an empty layer glyph and a paint for each | none; a colour glyph whose shapes are all empty gets no `COLR` entry | nothing is drawn either way |
| A full-colour glyph whose shapes form one run of equal paints (`COLRv0-reordered`, `COLRv1-gradient`) | the base glyph itself is the glyph its paint draws | a layer glyph `<base>.color0`, as for every colour glyph | the base glyph stays the master layer's outline, the fallback for software without COLR (`color.fallback.masterLayerColr`) |
| A colour glyph of a full-colour source that is a stack of solid layers (`COLRv0-reordered`) | `COLR` version 0 layer records | the same, where fontmake writes a version 1 paint | both draw the same, and more software reads version 0 |
| A composite without colour layers of its own, whose components' glyphs have them | no `COLR` entry, so it shows in the text colour; glyphsLib writes it the same way | the composite shows its components' colours: a `PaintColrGlyph` for each in version 1, their layers in version 0 | the colour belongs to the component, so `Á` follows `A` without a copy of its drawing; the reference app colours such composites too, per its developer's forum answers |
| Stroked paths on full-colour layers | refused | the stroke expanded with the path's width, position, caps and joins into its own layer glyph above the fill | COLR has no stroke paint (`color.export.strokeInColr`); fontmake outlines centred strokes only |
| Paths on full-colour layers without a fill colour or gradient | refused | painted 50 % gray, the fill a new shape gets | the canvas draws them that way (`color.export.fullColorToColrV1`) |
| Gradient bounds | the layer glyph's `glyf` box (rounded control points) | the curve bounds of the layer glyph's outline | the bounds the editor shows, and the ones a compiled font is read back against; equal for outlines without curves (`compile.colrGradientGeometry`) |
| A variable font from full-colour layers whose gradients differ between the masters (`COLRv1-var`) | the default master's paints, static, with a clip list | `PaintVarLinearGradient` with a `DeltaSetIndexMap` and an `ItemVariationStore`, no clip list, as fontmake writes it | the gradient follows the outline at every location; a static clip box would cut the larger masters (`color.export.variableColr`) |
| Clip boxes that reach below 0 | the minimum rounded toward zero, which can cut the glyph | rounded down, as fontmake (fontTools) rounds it | a clip box must contain its glyph (`compile.colrClipBoxes`) |
| A radial gradient of a `.glyphs` version 4 file with radii, on a glyph whose box is not square | a circular `PaintRadialGradient` with radii as fractions of the box width | the same gradient inside a `PaintTransform` that squashes the circles by the box's height over its width and turns them by the gradient's angle | the gradient is stored in fractions of the box, so its circles take the box's proportions, as the editor draws them (`compile.colrGradientGeometry`); a square box gives the same table as fontc. A gradient marked `circle` (the key `com.glyphcraft.circle`, set on a circular gradient opened from a compiled font) is written without the transform, as fontc writes it |
| Gradient kinds and options of `.glyphs` version 4: radii, conic gradients, extend modes, a palette reference's alpha | linear and `circle` gradients only, others refused; radii, extend and alpha not read, every paint opaque | PaintRadialGradient with both radii, PaintSweepGradient, the stored extend, the alpha in the paint; a repeating or reflecting gradient whose stops start after 0 or end before 1 gets its end colours as stops at 0 and 1 | the version 4 file format stores them; a gradient repeats over 0 to 1, as in SVG, where COLR repeats from the first stop to the last (`compile.colrGradientGeometry`) |

Measured 16 Dec 2026 (`glyphcraft-cli oracle --corpus --variable --against fontc|fontmake`, and `--format otf --against fontmake` for CFF2), 159 sources: fontc 139 equal, 0 different, 20 not built by it; fontmake 134 equal, 8 different (before: 118/21 and 119/23); CFF2 against fontmake 133 equal, 5 different, 21 failed. Open, with fontc unable to build them: fontmake's axis range beyond the masters or from instance locations (`AxisLocationBeyondMasters`, `AxisLocationOverridesMaster`, `InstanceMappingBeyondMasters`, `InstanceMappingMissesMaster`, `InstanceMappingNotExtendable`, `LinkMetricsWithMasterByName`, `ThreeAxisWithInterpolationCustom`, `number_value`). The counts are from before three of these sources came to be refused (an axis that turns back or goes on past its last master, as above).

**Where the handbook decides against an oracle.** The M7, M8 and M9 plans follow the handbook on
these points (§ 7 of each plan, decided by the orchestrator on the owner's behalf). The oracle
comparison allow-lists each difference for the corpus sources it shows in.

| What | fontc | fontmake | GlyphCraft | Plan |
|---|---|---|---|---|
| `postscriptFullName` or `postscriptFullNames` on an instance | not read | the singular form only, written to the CFF FullName | either form sets name ID 4 and the CFF FullName (4 corpus sources differ) | M7, question 2 |
| `styleNames`, `styleMapFamilyNames`, `styleMapStyleNames` and `compatibleFullNames` properties | not read | not read | written to the name IDs the handbook gives them (14 corpus sources hold `styleNames`) | M7, question 2 |
| Name ID 1 of a bold or italic whose Link Style is Regular, or empty with a style name that has no Bold or Italic, such as *SemiBold* | not read | the family with the style name | the family of Regular: otherwise ⌘B would not find the style | Bold of and Italic of in Font Info |
| `familyNames` in another language | not read | name ID 1, the same for all styles | name ID 1 with the words the style-linked family has in the main language, and name ID 16; otherwise menus in that language could not tell the styles apart | localized names |
| An instance's Width Class without a width axis | no static instances | OS/2 `usWidthClass` stays 5 | the instance's value | M7, question 2 |
| Automatic feature code whose stored text is older than the glyph set | compiled as stored | compiled as stored | regenerated for each export target unless Update Features is off; a source last updated in the reference app gives the same code | M8, question 4 |
| Kerning of a master with Link Metrics With Master in a variable font (`KerningLinkedMaster`) | its own reading of the links: `A B` −3.333 at the linked Bold, 0 at Heavy | the kerning of the master the link names (−40); a master whose link leads to no kerning takes the others' interpolated value, as fontmake does | the handbook's link rule; fontmake agrees |
| Widths and kerning of a static instance between masters with Link Metrics With Master | instances not built | those of the masters the links name, as in the variable font at the same place. Pinned by `a_static_instance_follows_linked_metrics_as_the_variable_font_does` | one place of the design has one set of metrics |
| Mark attachment of colour layer glyphs in a variable font (`COLRv0-component-anchors`) | marks attach to `A.color0` | no attachment, as fontmake | the layer glyphs carry no anchors of their own |
| The origin of a variable font without Variable Font Origin | the master named by the words all master names share (Regular when none), else the first | the same | the first master; designs at every location agree, `fvar` defaults and `glyf` differ (22 corpus sources name their origin and agree; the three Oswald sources, whose first master is ExtraLight, are allow-listed for `fvar`, `avar` and the values at instances, which move by a unit where the quantized coordinates differ) | M9, question 3 |
| A layer whose axis rules have every bound empty (`BlankAlternateLayers`, `ReverseBracketLayers`, `ReverseBracketLayersMirror`) | an alternate set covering the whole designspace: its glyph is substituted everywhere | the same | the `[]` partner of a master layer with a range, which stands in as that master's main source; no layer with a range, no source at all (`alternateLayer.onMasterLayer`), so `GSUB` variations and the marks of those alternate glyphs differ in the variable measure | M9.3 |
| A static instance outside the masters | no static instances | clamped to the axis range | extrapolated, named in the export report, left out of variable fonts (25 instances in 11 corpus sources); compared with fontTools' model with extrapolation on | M9, question 6 |

| A master's capHeight or xHeight of 9223372036854775808, the number the reference app writes for no value | read as a number and clamped: `sxHeight`, `sCapHeight` and the strikeout position 32767 | no value: the defaults (x-height 0.5 em, cap height 0.7 em, strikeout position from the x-height), with a warning | the number means "none" in the reference's files (allow-listed for `glyphs2/DontUseProductionNames.glyphs` and `glyphs2/InstancePostscript.glyphs`; fontmake refuses both) |
| A GASP Table range past 65535 PPM | no `gasp` table | that range left out with a warning, the others written | the field holds 16 bits; the other ranges are still valid (allow-listed for `WghtVarGaspUppercase.glyphs`; fontmake refuses it) |
| An automatic feature entry whose generator writes nothing for the font's glyphs (FeaLegacyName's `ss02`, which stores `sub a by a.ss01;` and has no `.ss02` glyph) | compiled as stored (both oracles) | regenerated at export and so left out | Update Features regenerates automatic entries at export (§ 2; the `font.features.update` guess on removed entries) |
Macintosh name records stay off unless Export Mac Name Table Entries is on, as both oracles
write them and against the handbook's default (the M2 decision, kept by M7 question 2).

**Variable fonts against fontTools' `varLib` tests** (`crates/oracle/tests/varlib_expected.rs`, whose
list of accepted differences names every case):

- `STAT` is version 1.2, as fontc writes it; `varLib` writes 1.1. Only axis value format 4 needs 1.2, so
  the table reads the same.
- A source that cannot vary (one master, or every axis with one value) is refused as a variable font.
  `varLib` writes an `fvar` axis of one value, and fontc builds a static font.
- The default source of a designspace is the origin. A `Variable Font Origin` or `Variation Font Origin`
  that glyphsLib left in a UFO's lib stays there and is not read.

**Static instances against fontmake.** fontc builds no static instance, so fontmake is the oracle
for their names. Over the corpus, the 135 instances that sit at a master and both compilers build (64 sources) give 1,678
equal values and 120 different ones (name IDs 0–25 without GlyphCraft's version stamp, `usWeightClass`,
`usWidthClass`, `fsSelection`, `head.macStyle`; M7 plan § 5). Each difference has one of these
causes; none comes from the handbook's keys, which no corpus instance at a master uses:

| What | fontmake | GlyphCraft | Values | Sources |
|---|---|---|---|---|
| A source without a family name | `Unnamed font`, glyphsLib's default | no family name, as fontc (and as GlyphCraft's masters) | 108 (IDs 1, 3, 4, 6, 16) | 11 |
| A source without a version | 1.000 | 0.000, as fontc | 8 (IDs 3, 5) | 2 |
| A weight axis whose masters state no user location (no Axis Location, no weight class) | every location at 400, so `usWeightClass` 400 | the location through the axis mapping GlyphCraft derives for the font | 4 (`usWeightClass`) | 3 |


**Static instances of designspace sources.** These follow fontmake's instancer (ufo2ft's
`Instantiator`, then glyphsLib's `apply_instance_data_to_ufo`):

| What | Where it comes from |
|---|---|
| Family, style, PostScript and style-map names | the `<instance>` element; style-map names it leaves out are ufo2ft's fallbacks from the style name. A stated style-map style is lower-cased, as fontTools' instantiator writes it, so `Bold` is bold. One other than the four (`thin`) is kept; compiled, it is name ID 2 title-cased (`Thin`) with no REGULAR, BOLD or ITALIC bit. Bold or Italic set on the instance later wins over it |
| Names of one style in the masters' UFOs (PostScript, full, typographic, WWS, compatible, unique id, style-map) | left out, unless the source has one master and the instance sits at it |
| Other font information | the default source's; numbers interpolated over the masters |
| Vertical advance and origin of a glyph | the advance interpolated, a master at the default (the UFO reader drops a stated default) counting as its typographic ascender minus descender; the origin the default source's, not interpolated, as the instancer leaves the lib key alone |
| PostScript weight name, between masters | from the interpolated weight class, rounded to hundreds (fontMath's names, `Thin` to `Black`) |
| PANOSE, between masters | the digits every source with PANOSE shares, 0 where they differ; none when all are 0 or the default source has none |
| Embedding type, underline thickness and position | glyphsLib's `[3]`, 50 and -100 where no source states them |
| `usWeightClass`, `usWidthClass` | the instance's own parameters; else the Weight Class the instance states, and without a `wdth` axis its Width Class (a class chosen for a style is what its author wants in that font, whatever the location gives); else the user location on a `wght` or `wdth` axis (weight truncated, width the nearest class), over the masters' classes. A variable font takes the class of its default location |
| `public.openTypeCategories` | the default source's map (that of the instance's part of the discrete axes); an instance on another source that states a map takes that one (ufo2ft 3.11). A variable font of another part of the discrete axes takes its own default source's map, and a master exported alone its own |
| Master the interpolation starts from | the default source, except where sources lie on a side of it on an axis but none differs from it on that axis alone: then the first source without such a gap (`masters.originAutomaticForStatic`, an owner decision for every format). fontmake keeps the default source there, so its instance has other outlines; the export report names both masters. The instance has the default source's glyphs, as fontmake's has: one that source lacks is left out, and one the other source lacks is interpolated from the default source |
| `public.fontInfo` in the designspace's and the instance's lib | font information laid over the result (`compile.instancePublicFontInfo`): the designspace's over interpolated values and under the instance's names, the instance's over everything, location classes included |
| `<rules>` the reader does not make alternate layers | glyphs swapped where a rule holds at the instance's design location, with their names in kerning pairs and groups; in a variable font, feature variations under each tag of the lib key, `rclt` for `processing="last"`, else `rvrn` |

**Overlapping bracket ranges in a variable font.** Where the ranges of two alternate sets of one
glyph overlap, the set that covers less of the designspace applies, in a variable font as in a
static instance; of two that cover as much, the later in the glyph. fontc and fontmake can take the
wider one: they overlay the rules twice, and in the second overlay the glyph whose name sorts first
wins, whatever its range. With sets for 600 and up and for 700 to 800, in that order, they substitute
the glyph of the wider set at 750, and GlyphCraft that of the narrower. No source of the corpus
shows the difference. Ranges that only share a bound do not overlap: on the bound itself the first
matching record applies, as in both oracles. A designspace writes its `<rules>` as glyphsLib does,
where the later set wins.

**Static instances inside overlapping bracket ranges.** glyphsLib writes one designspace rule per
range between bracket thresholds and gives neighbouring ranges the same bound (`155–165` and
`165–193`). At an instance on that bound, or in any two overlapping ranges, both rules hold, and
fontmake's instancer swaps each glyph they name once per rule. A glyph in both rules is swapped
twice and keeps its master outlines and advance; a glyph in one rule is swapped. GlyphCraft picks
each glyph's alternate layer once, as the handbook describes. The difference shows in
`bracket-rules-processed-in-glyph-order` (ExtraBold Italic, Black Italic: `hbar`'s advance, 604
against 605) and `manual_bracket_layer_and_component_has_one_too` (Black: `e` and `estroke` keep
their master outlines). fontmake also keeps the glyph of each alternate layer in the instance, with
the master's contents after the swaps, so `hhea.advanceWidthMax` can come from it. All three
instances are allow-listed by source.

One case is known to differ: a single-source designspace whose instance states no style-map
names takes ufo2ft's fallbacks, where fontmake keeps the UFO's own style-map names.

A UFO instance with a style-map style other than the four differs from fontmake's. fontmake
writes the style into `fontinfo.plist`, and ufoLib's validating reader and fontc refuse that
file. GlyphCraft never writes a file the common tools refuse, so any UFO it writes keeps such a
style in its lib, under `com.glyphcraft.styleMapStyleName`, and leaves the key out of
`fontinfo.plist`. Reading the UFO puts the style back, so the instance UFO compiles to the same
names as the instance. Other tools read that UFO with the style-map style left out.

A UFO's own `styleMapStyleName` is compared with the four lower-case names exactly, as ufo2ft
compares it: `Bold` sets no style bit, and any stated value is name ID 2 title-cased. fontc
refuses a UFO whose `styleMapStyleName` is not one of the four.

A designspace without `<axes>` builds as fontmake builds it. One that states a `<location>`
anyway is refused, as fontTools' reader refuses it ("No axes defined"). Otherwise every source
sits at one location: the masters build one by one, and instances build only when there is one
source; with two or more, interpolation is refused, as fontTools refuses it ("Locations must be
unique"). An open document saved as a designspace from another format holds no designspace text, so
nothing in it states a location: it builds as a designspace without locations does. A variable export needs at least one axis.
A designspace GlyphCraft writes for a font without axes has no `<location>` elements, and each
`<variable-font>` has an empty `<axis-subsets/>`, so fontTools opens it.

**Against the handbook.** TrueType composites with transformed components stay composites by
default, as fontc and fontmake keep them. The text of the Keep Transformed Components parameter
implies that the reference app decomposes such composites unless the parameter is set; GlyphCraft
does not, so the parameter changes nothing (`docs/plans/M6.md` § 7, question 5). No allow-list
entry is needed: both oracles agree with GlyphCraft. Composites with overlapping components become
contours under Remove Overlap unless Keep Overlapping Components is on (§ 3.8). The handbook has
Remove Overlap decompose every composite, and an export without it decompose the overlapping ones;
GlyphCraft decomposes only the overlapping ones in the first case and none in the second, where
they have the overlap flag. A compile test checks that without Remove Overlap a build with both
parameters set is byte for byte the build without them.

In variable fonts, composites whose base glyph has intermediate layers stay composites, as both
oracles keep them; the handbook's Decompose Brace Layers default decomposes them. The parameter
set to on decomposes them (`docs/plans/M9.md` § 7, question 4 (a)). A composite that inlines a
glyph that does not export takes that glyph's own intermediate layers as sources, and a composite
decomposed for any reason takes those of every glyph it decomposes; both keep their own
interpolated advance there, and no variable font sets `USE_MY_METRICS` (fontc's
`NonExportWithBraceLayer.glyphs`, both oracles, M9.39b). Alternate layers are switched
in `rvrn`, as the appendix and both oracles say, against the Switching Shapes page's `rlig`
(question 2 (a)).

The readers follow fontc where a source leaves a value out (`docs/spec/30-source-formats.md` ›
Values a source leaves out): a `.glyphs` layer without a `width` is 600 wide; a designspace
master without a trailing metric gets ufo2ft's default; a UFO glyph without a height in a
vertical UFO has height 0; version 2's top-level names in a version 3 file are names. One case
stays different: a designspace master that lacks a metric but has a later one reads the missing
one as 0, where fontc uses ufo2ft's default (no corpus source has it).

Against fontmake (and so for CFF fonts, which fontc does not write), every field the two
references derive differently keeps fontc's value; `crates/oracle/allow.toml` lists those
differences for fontmake with their reasons (`docs/plans/M2.md` › M2.3b).

**Private DICT defaults, against fontmake.** When a master has alignment zones and the source
sets no blueScale or blueFuzz parameter, GlyphCraft writes BlueScale 0.037 and BlueFuzz 1, the
defaults the handbook's parameter descriptions give (the answer to `docs/plans/M10.md` § 7,
question 6). fontmake writes BlueScale as 3 / (4 × the tallest zone) and BlueFuzz 0, so every
CFF build from such a source differs in these two Private DICT entries. Where a source sets
blueFuzz or Family Alignment Zones, GlyphCraft writes them (Family Alignment Zones as FamilyBlues
and FamilyOtherBlues), and fontmake ignores both. The oracle compares the Private DICT value by
value, and its allow-list accepts these entries only, by the values named here: any other
Private DICT difference is reported. The
reference app's own export is not yet observed (`hinting.ps.blueScale`, `hinting.ps.blueFuzz`).

UFO sources get the same defaults: a UFO without `postscriptBlueScale` or `postscriptBlueFuzz`
is written with BlueScale 0.037 and BlueFuzz 1, where ufo2ft computes BlueScale from the zones
and writes BlueFuzz 0.

The handbook limits BlueScale by the tallest zone: (largest point size at 300 dpi − 0.49) ×
tallest zone < 240, that is BlueScale × tallest zone < 1. The default 0.037 breaks this for a
zone of 28 units or more. GlyphCraft keeps the BlueScale it writes (the default or the source's
value) and adds an export warning naming the zone size and the largest BlueScale it allows.

**PostScript hints.** No reference compiler writes a `.glyphs` source's manual hints:
glyphsLib passes them through as lib keys and ufo2ft drops them. GlyphCraft writes them into the
charstrings (`crates/compile/src/cff_hints.rs`), and the autohinter's for an instance whose
Autohint parameter is on, so a hinted glyph's charstring differs from fontmake's in its stems
and masks while its outline stays the same. The oracle compares stems and masks glyph by glyph;
its allow-list accepts those of a `.glyphs` source where fontmake's glyph has none.

**CID-keyed CFF against makeotf.** A CID-keyed source builds a CID-keyed table in any CFF
export, not only in a project compile (`compile.cidKeyedFonts`). Against makeotf 5.0.1 on the
same synthetic CID-keyed UFO and CMaps the CID data, sub-fonts, Private values, glyph order and
`cmap` subtables agree. The differences:

| What | makeotf | GlyphCraft |
|---|---|---|
| charstring coordinates | fractions kept | two decimals in a project compile, as makeotf; otherwise rounded, as every GlyphCraft CFF (`compile.cffRoundTolerance`) |
| `CIDFontVersion` | the source's version numbers (2.005 for 2 and 5) | the same in a project compile; otherwise not written |
| a `Copyright` with `©` | the sign's UTF-8 bytes | in a project compile `©` spelt `Copyright`, as makeotf writes a name-keyed font's |
| `defaultWidthX`, `nominalWidthX` | its own choice per sub-font | fontTools' method per sub-font |
| no Unicode CMap given | stops | encodes the source's own code points |

**A name-keyed source made CID-keyed.** `font.compile` with `cff.cidKeyed` (makeotf `-cn`,
compile `--cid-keyed`) builds each static CFF font of a source without a character collection
CID-keyed: Adobe-Identity-0 for `true`, or the collection a REGISTRY-ORDERING-SUPPLEMENT string
names; glyph n is CID n whatever the glyph names say; one Font DICT, named after the PostScript
name, holds the font's Private DICT; `post` stays format 3, so the glyph names are gone. The
table is built CID-keyed by the writer above (`CidOptions::convert`), not converted afterwards
as makeotf does with `convertfonttocid.py`. makeotf splits the glyphs into sub-fonts when the
project's fontinfo file defines FDDict groups, and so does a project compile
(`crates/compile/src/cid/fddict.rs`); any other compile writes one sub-font. A source with its own collection keeps it, with a warning when `cidKeyed` names a
collection other than an Identity one. Variable and TrueType fonts are not touched.

**Character lists.** The `ROS` parameter of the font or of an instance names the list a static CFF font is numbered by; `None` means
glyph names, and so does `cidKeys: false` of an export. Without a CMap file in the request the numbers come from the list:
the font's own, read from a CMap file and kept in its user data, or the app's (`crates/cid-lists`: Japan1, GB1, CNS1,
Korea1, KR and Manga1, from the public CMap resources). A project compile, which follows makeotf, uses no list.
makeotf numbers a source without a CMap file by its glyph names alone. An export with a list differs from that because a layout
program looks for a character by its number in the list: a font that states Adobe-Japan1 and numbers A as 2 shows other letters.

- A glyph takes the number of its first character that the list has in the chosen supplement. Of two glyphs for one number, the
  one with the usual character has it, not a radical or a compatibility ideograph. Japan1 gives the JIS 2004 forms, and the older
  number where the supplement lacks the newer one.
- A name ending in `.vert` takes the list's number for the vertical form of its character, and `cid01234` the number it names.
- The others are numbered after the last number of the list in that supplement and keep their characters, which a font made with
  a CMap file does not do. When they do not fit under 65,534, the font is written as Identity, with a warning.

**Hint values by script.** With `com.glyphcraft.hintValuesByScript` in the font's user data the sub-fonts are the scripts of its
glyphs: Han (with Bopomofo), Kana, Hangul, Latin and Other, each with zones and stems of its own in its Private DICT and
`LanguageGroup` 1 for the first three. Those fill a square and have measured stems only, as in Noto Sans CJK: where many of their
strokes end is the edge of the face, and aligning them makes strokes uneven at small sizes. Rasterisers want `BlueValues`, so a
group without zones states one below and one above everything its glyphs reach. Latin has the zones of the master, or where there
are none, and Other always, a zone where 8 % of the tops or 4 % of the bottoms end within 2 % of the em. At most two stems of a
direction are stated, the usual one first. Values edited in every master, as many in each, are interpolated for an instance; otherwise they are measured
on the instance's own outlines (`crates/compile/src/cid/groups.rs`).

**The reference's expected files.** `crates/engine/tests/engine/makeotf_expected.rs` builds the
sources of AFDKO's `makeotf_test.py` and compares every table with the file that suite expects
(P12.tests.15); its `ACCEPTED` list holds the differences that are meant, each with its reason.
makeotf 5.0.1 writes those files' values too, but for one mapping of a newer CMap file.

**Project compile against makeotf.** A project compile (`font.compile` with project
parameters) builds what makeotf 5.0.1 builds from a UFO (`compile.makeotfMetrics`). It follows
makeotf in these points:

- The source's OpenType values, kerning, groups and anchors are not used. The name table holds
  IDs 1 to 6, the menu names and the feature code's names.
- The version is 1.000 unless the feature code's `table head` sets a FontRevision. Only the CFF
  `version` string holds the source's own numbers, joined by a point: one alone when the UFO
  states one, no string when it states neither. The CFF `FullName` is the source's
  `postscriptFullName`, and there is none without it (P12.compile.12).
- A glyph whose name the glyph name list knows gets no code point, with a warning, when another
  glyph is named `uniXXXX` for that code point: `Delta` gives U+2206 to `uni2206`. The name
  alone counts, whatever code points the GlyphOrderAndAliasDB gives that glyph, and a `uXXXX`
  name does not (that stops the build). The legacy double mapping can still give the first glyph
  its second code point; it skips glyphs with code points in the GlyphOrderAndAliasDB.
- `ulUnicodeRange` and `ulCodePageRange` are worked out from the mapped code points, whatever
  the source states (`crates/compile/src/makeotf/coverage.rs`). A range bit needs more than a
  third of the characters of one of its blocks, or any character of a CJK, Hangul or Private Use
  block; bit 57 any character beyond the BMP. A code page bit needs one of the page's marker
  characters (ê for Latin 1, ň or Č for Latin 2, and so on); bits 29 and 30 bring Latin 1 along,
  and so does a font without any marker. The markers of Macintosh encodings without a bit count
  as markers, so a font whose only one is `dcroat` has no code page bit. Bopomofo with an
  ideograph gives Traditional or Simplified Chinese by the Macintosh script of a CID-keyed font,
  else Simplified when half of the 26 accented Pinyin letters are there; Hangul gives bits 19
  and 21, kana bit 17.
- A UFO that states no underline position or thickness gets the CFF defaults, −100 and 50 at any
  size of the em. The UFO reader stores ufo2ft's shares of the em for a missing value; the
  compile sees in the kept `fontinfo.plist` that the file states none, and leaves alone a value
  changed after the file was read.
- Weight and width classes come from the full name; fsSelection from the bold and italic
  options and the weight class; cap height, x-height, typographic, Windows and `hhea` metrics
  from the glyphs d, O, o and the font box. The feature code's blocks override them.
- Charstring coordinates keep two decimals and every segment; overlaps stay; composites keep
  the advance and position the file gives (the command line opens the source without aligning
  its composites).
- Components are drawn in with single-precision arithmetic, as AFDKO's UFO reader places them
  (`uforead.cpp`): each coordinate and transform value is read as a 32-bit float, a component
  inside a moved component adds the two offsets, any other nesting multiplies the matrices, and
  each point is placed in 32-bit arithmetic before it is kept to two decimals. A mirrored or
  flipped component keeps its point order, so its contours run the other way round (H.out.4). In double
  precision, a point at 18.8049629256 in a component moved by 512 lands at 530.81 instead of
  makeotf's 530.80.
- Without a FontMenuNameDB entry, a source that is not a UFO is named by its PostScript name, and
  so is any source a FontMenuNameDB does not list: family before the first hyphen, and the rest as
  the Macintosh name ID 17 alone.
- A TrueType source built as TrueType keeps its glyph order and code points; a
  GlyphOrderAndAliasDB that is applied must list the same glyphs in the same order. Its contours
  have the source font's direction, and a release build gets no stub `DSIG` unless `stub-dsig` or
  the project file asks for one.
- An opened OpenType font states the top of its underline, as `post` does, so its `post` keeps the
  position and the CFF table gets the centre, half the thickness lower.
- A CID-keyed source, and one whose feature code has a `table vmtx` block, gets `vhea`, `vmtx`
  and `VORG`. A source without a `.notdef` gets an empty one.
- `bumpVersion` changes the `FontRevision` of the feature code, as `-rev` does, in the files the
  code includes too; makeotf changes only one in the feature file itself.
- A `FontRevision` above 32767 is written with 32767 as its whole part, the decimals kept, with a
  warning (makeotf 5.0.1 writes 32767.25 for 40000.250), in the files the code includes too. In an
  ordinary compile it is an error.
- `GDEF` holds the glyph classes makeotf makes (marks, mark-to-base bases, ligatures, ligature
  components) when the code has a mark class or a lookup flag other than right-to-left and no
  `GlyphClassDef` (H7.cmpl.1).
- Each run of a feature block's substitutions of one type gets its own lookup, as the feature
  file specification groups rules and makeotf's feature compiler does (`FeatCtx::prepRule`). The
  ordinary compile follows fea-rs and feaLib instead, where a single substitution joins a
  neighbouring multiple or ligature substitution's lookup. The MakeOTF Compatibility Mode
  parameter turns this rule on for an ordinary export (M12.80).
- `OS/2` values the feature code does not set (H.out.4): the vendor id is `ADBE` when the
  trademark notice holds that vendor's name and `UKWN` otherwise (the source's vendor id is not
  read); `fsType` is 4; `xAvgCharWidth` is the mean of the advances above 0, truncated; the
  strikeout is as thick as the underline and sits at 0.6 of the measured x-height, rounded, or
  at 0.22 em when the x-height is 0; Panose leaves the family kind and serif style at 0, takes
  the weight as the weight class / 100 + 1 and the proportion from the width class (8 for 1 and
  2, 6 for 3 and 4, 5 for 6 and 7, 7 for 8 and 9) or 9 for a fixed-pitch font. Sub- and
  superscripts are 0.65 em wide and 0.6 em high, offset 0.075 em down and 0.35 em up (each
  em fraction truncated to units), with no sideways offset when upright and the vertical offset
  times the slant's tangent, rounded, when slanted (`VarValueRecord::scaleBy` rounds both).
- `post` holds the underline's top edge, the source's position (its centre) plus half its
  thickness, rounded; `hhea`'s caret rises 1 and runs 0 when upright, rises 1000 and runs the
  slant's tangent × 1000 when slanted; `head`'s smallest readable size is 3, and a FontRevision
  from the feature code is truncated, not rounded, to 16.16 bits (2.02 is written as 2.019989).
- The CFF `Notice` and `Copyright` strings hold the source's trademark and copyright, which
  stay out of the name table: `©` spelt `Copyright`, other printable ASCII kept, parentheses
  included, and no string at all when the source has none.
- The unique identifier (name ID 3) is the version to three decimals, the vendor id (the
  feature code's when it sets one), the PostScript name and the licence code, joined by
  semicolons: `1.000;UKWN;Synth-Light`.
- A name-keyed font gets a Mac Roman `cmap` subtable (platform 1, encoding 0, language 0) beside
  the Unicode ones: each code maps to the glyph its Mac Roman character maps to, and tab and
  return map to the space glyph. `cidMacScript` and `cidMacLanguage` (`-cs`, `-cl`) set its
  encoding and language ids and tell the Chinese code pages apart. It is format 6 from the lowest to the highest mapped code when a
  glyph id is above 255 or that is smaller than format 0's 262 bytes, else format 0. A CID-keyed
  font keeps the subtable of its Macintosh CMap, or the stub (§ CID-keyed CFF above).

The measure builds the first 10 corpus UFOs that makeotf can build with both tools and compares
a normalised dump: glyph order, `cmap`, names (ID 3 left out, ID 5 up to the first `;`),
advances, outlines (points rounded to two decimals, a closing line back to the start point
ignored), the OS/2 weight class, Regular, Bold and Italic bits, typographic and Windows metrics,
flattened kerning and GSUB single and ligature substitutions, and `DSIG`. makeotf refuses most
corpus UFOs (no postscriptFontName, keys it does not know, components with an empty base).

H.out.4 (16 Dec 2026) widened the dump to every `OS/2`, `head`, `hhea` and `post` field, every
name record, every `cmap` subtable, `GDEF`, the `GSUB` and `GPOS` lookup and feature lists and
the CFF top dictionary strings, and added three synthetic UFOs and seven lookup-flag variants
(makeotf 5.0.1 against `glyphcraft-cli compile UFO --no-release`). Over the 10 corpus UFOs the
differing fields (outlines left out) went from 171 to 38; every one left is a row of the table
below, a negative advance or the `threequarters` move. P12.compile.12 then followed the range
and code page bits, the CFF strings, the missing underline and the `uniXXXX` rule; the measure
has not been run again since. The three synthetic UFOs went from refused (a code point
mapped twice) to 13 differing fields, all rows of the table.

These differences are ours on purpose:

| What | makeotf | GlyphCraft | Why |
|---|---|---|---|
| a negative advance | wrapped to a large unsigned number (-78 becomes 65458) | 0, with a warning | a negative advance is not a valid `hmtx` value |
| a contour that starts with a line, in a component drawn in after the reader's list of path operations has grown past a multiple of 50 | the contour's move is sometimes lost, which joins it to the contour before it (`threequarters` of `Oswald-Regular-Round.ufo`) | the contour as drawn | a fault in makeotf: in `parseXMLContour` of `uforead.cpp`, the closing line can move the list, and the move is then written into the old copy |
| feature records | one per language system, even when two point to the same lookups | one shared record where fea-rs can share it | same lookups for every script and language |
| a CFF `FullName` with characters outside ASCII | their UTF-8 bytes | Latin-1, `?` for characters it lacks, with a warning | the CFF table's strings are read as Latin-1 |
| glyph names of a TrueType source whose `post` table spells out one name only | the name is lost: the glyph is called `g` and its index, or by its character | the name in `post` | a fault in tx, which makeotf takes the names from (seen with 5.0.1) |
| the vendor id of a Type 1 or CFF source that states a `Notice` and no `Copyright` | read from the notice | `UKWN` | the notice opens as the font's copyright, and the vendor id is read from the trademark |
| `post` of TrueType outlines in release mode | 2.0 with names | 3.0 unless `postFormat` or Post Table Type says 2 | released fonts need no glyph names (the owner's choice) |
| a `lookupflag` that changes between two rules of one type in a feature block | stops: "Lookup flags different from previous rules in this block" | a new lookup with the new flags, as fea-rs and feaLib build it | a font builds where makeotf builds none; every case makeotf accepts (a flag change at a change of rule type, the same flags stated again) groups the same in both |
| class pair subtables | classes numbered in the order the feature code names them, the first first class in class 0; `-skco` adds an empty class record at the end | sorted by size, the largest first class in class 0, as feaLib and fea-rs | every pair gets the same value; the pair positioning builder sorts its classes (`compile.kernClassOptimisation`) |

## 4b. FontDame conversion against mtiLib

`features convert` writes FontDame layout text as feature code (`crates/tables/src/fontdame.rs`).
fontTools' mtiLib is the oracle. The measure takes the 28 table tests of mtiLib's test data
(14 GSUB, 9 GPOS, 5 GDEF), compiles our feature code with feaLib into a font with the tests'
glyph order, and builds the same table from the file with mtiLib. It compares the two tables as
rules: lookup types folded, extension lookups unwrapped, class rules expanded over the glyph
order, called lookups replaced by their own rules, and features as script, language, tag and
lookups. 24 of the 28 tables are equal. The other 4 hold what feature code cannot say:

| Test file | mtiLib | GlyphCraft | Why |
|---|---|---|---|
| `chained-glyph` (read as GSUB and as GPOS) | the lookup flag holds mark attachment class 2; there is no GDEF table | the flag without the class, a warning, and a comment in the lookup naming the class | feature code names a mark attachment class by its glyphs, and the compiler numbers the classes itself, so a class number alone has no form. Converting the GDEF file in the same run keeps the class |
| `gdefmarkattach` | a GDEF table with a mark attachment class definition | the classes as named glyph classes (`@GDEF_MarkAttachClass1`, …); no GDEF table | the `GDEF` table block of feature code has no mark attachment classes: a compiler builds them only from the lookup flags that use them |
| `gdefmarkfilter` | a GDEF table with mark glyph sets | the sets as named glyph classes (`@GDEF_MarkFilterSet1`, …); no GDEF table | the same holds for mark filtering sets |

A lookup flag's mark filtering set without its GDEF file is left out in the same way as a mark
attachment class (no test file has one).

Two choices differ from mtiLib on input the tests do not hold:

- `# N` names glyph N of the glyph order when a glyph order is given (`--font`); mtiLib always
  writes `glyphNNNNN`.
- A reverse chaining subtable is written as one rule whose classes are sorted by name, or as one
  rule per glyph when the replacements do not sort in the same order. feaLib pairs the two
  classes after sorting each by name, and fea-rs pairs them in written order; both forms give
  the file's pairs in both compilers.

## 4c. Format conversion against the reference converters

`font.convert` (`crates/tables/src/convert.rs`) is measured over the corpus, glyph by glyph in
glyph order, with the outlines as fontTools draws them:

| Direction | Oracle | Compared |
|---|---|---|
| CFF → TrueType | AFDKO otf2ttf | `glyf` points, on-curve flags and contour ends |
| TrueType → CFF | `tx -cff` | drawn area within 0.5 % and drawn bounds within 1 unit |
| CFF → CFF2 | fontTools `CFFToCFF2` | the drawn path |
| CFF2 → CFF | fontTools `CFF2ToCFF` | the drawn path |
| Type 1 → bare CFF, bare CFF2 | `tx -cff`, `tx -cff2` | glyph names in order, advance widths and the drawn path |
| bare CFF → bare CFF, bare CFF2 | `tx -cff`, `tx -cff2` | glyph names in order, advance widths and the drawn path |

The rules GlyphCraft takes from the oracles:

- **Drawing.** Charstrings are drawn as fontTools' `T2OutlineExtractor` draws them: operands
  added up in 16.16 units, so fractions stay; the FontMatrix is not applied; a path without a
  `moveto` starts at the current point.
- **Error bound.** Without `maxError` the curve conversion stays within one font unit, the
  default of otf2ttf (`-e`, in font units) and of fontTools' qu2cu. `maxError` is a fraction of
  the em when given.
- **seac to TrueType.** A `seac` glyph becomes a composite: the base at the origin and the
  accent at `(adx, ady)` rounded, both with `ROUND_XY_TO_GRID`, as otf2ttf's `TTGlyphPen`
  writes the two components fontTools draws. `maxp` holds the composite fields.
- **Type 1 input.** The CFF table is the one `tx -cff` writes: `.notdef` first, then the glyphs
  whose names are CFF standard strings in standard-string order, then the others in file
  order; coordinates kept to two decimals; every segment kept, a closing line included;
  `hstem3` and `vstem3` stems in one counter mask; `seac` kept; FontBBox from the drawn glyphs
  without the `seac` glyphs. The other targets convert that table as they convert any CFF.
- **Left side bearing.** TrueType to CFF moves each glyph so that the `xMin` of its `glyf`
  header sits at its `hmtx` left side bearing. tx and fontTools' glyph set both draw a
  TrueType glyph there; the two values differ only in fonts edited by hand.

Differences kept:

| What | Reference | GlyphCraft | Why |
|---|---|---|---|
| A `seac` glyph, CFF → CFF2 | `CFFToCFF2` leaves the four seac operands at the end of the charstring, so the glyph draws nothing | the base and the moved accent written into the charstring; the base keeps its hints when the glyph has none of its own, the accent's are dropped | CFF2 has no seac, and the reference's result loses the glyph |
| A `seac` glyph with contours of its own, or whose base or accent is accented, CFF → TrueType | otf2ttf's pen decomposes the components without converting them, so cubic points reach `glyf` | the parts drawn out and converted with the rest of the glyph | a `glyf` table of format 0 holds quadratic curves only |
| Merging quadratic runs, TrueType → CFF | tx merges by its own rule, which is not documented; on some glyphs of the old Oswald fonts its curves stray up to 3 % in area from the source | fontTools' qu2cu within the error bound, every curve cubic | both are valid cubic outlines; GlyphCraft's stay within the stated bound |
| Glyph names of a TrueType font without `post` names, TrueType → CFF | tx names glyphs from the cmap with Adobe Glyph List names (`Gcommaaccent`, `ff`) and `g<gid>` otherwise | `glyphNNNNN` | tx's name table is not documented, and fontTools names the same glyphs differently again (`uni0122`, `glyph00001`); the measure compares outlines by glyph index |
| A path operator with operands `T2OutlineExtractor` cannot draw (an `rrcurveto` with five), CFF ↔ CFF2 | `CFFToCFF2` and `CFF2ToCFF` do not check its operands | the conversion is refused with a message | every conversion reads each charstring once into operators under one memory limit, and an operator that cannot be drawn is refused as it is read |
| A Type 1 glyph whose replacement hint set holds two overlapping stems | `tx` writes the hint masks and warns | the glyph's hints dropped, with a note | the CFF writer refuses overlapping stems in one hint mask, which the format forbids |
| Charstring operators of a Type 1 glyph | `tx` chooses its own operators | the CFF writer's specialised operators, `hstemhm` when a counter mask is present | the drawn paths are the same; the operators are not compared |
| CFF2 → CFF oracle | fontTools 4.66 `CFF2ToCFF` fails on a table with local subroutines, and on recalculating `hhea` after it renames the glyphs | — | the measure expands the subroutines first and keeps the stated bounds |
| A `dotsection` in a `CFF2` charstring: instancing, expanding or subroutinising it | fontTools' instancer keeps it | left out | `CFF2` has no `dotsection`, and it draws nothing; CFF → CFF2 drops it the same way |

---

## 4d. Units per em against scaleUpem

`font.transform` with `unitsPerEm` (`crates/tables/src/transform.rs`, `transform/cff.rs`) follows
fontTools' `ttLib.scaleUpem` table by table. On CFF and CFF2 fonts the charstrings, Private DICT
and Top DICT values, the metrics and the bounds match it on the test fonts. Differences kept:

| What | Reference | GlyphCraft | Why |
|---|---|---|---|
| The character codes of a `seac` `endchar` | scaled with the other operands | kept | scaled codes name other glyphs, so the accented glyph shows the wrong parts |
| A CFF2 Private DICT value with a `blend` | not checked | the whole value left unscaled, with a warning | no test font with a varying Private DICT value has been run through the reference yet |
| DICT entries equal to their default | left out when the table is compiled | kept as the input wrote them | the values read the same |
| Charstring arithmetic and storage operators | scaled as numbers | refused | their operands are indices and flags as well as coordinates |
| `FontMatrix` written as a real | eight significant digits | the shortest decimal that reads back exactly | the values read the same to eight digits |

### A matrix against rotatefont

`font.transform` with a matrix on CFF and CFF2 outlines (`transform/cff_matrix.rs`) follows
AFDKO rotatefont 5.0.1 (`c/rotatefont/rotateFont.cpp`):

- A transformed glyph is read as rotatefont's charstring reader (`t2cstr`) reads it: coordinates
  and stem edges add up in single precision, and the end point of each segment is rounded to
  0.01 (`roundf(v · 100) / 100`). The control points of a curve are not rounded. A flex kept as
  flex rounds its sixth point only; a flex read as two curves rounds the third and the sixth.
- Each absolute point becomes `RND(a·x + c·y + e)`, `RND(b·x + d·y + f)`, in single precision,
  halves up.
- Stems and hint masks then follow rotatefont's charstring writer:
  - a stem whose width comes out negative has its edges swapped, except a ghost stem of
    width -20 or -21;
  - every stem is in force before the first hint mask, or from the first move when no mask comes
    before it; a hint mask that repeats the stems in force goes;
  - stems that no hint group or counter mask uses go;
  - a glyph left with one hint group gets plain `hstem` and `vstem`, without hint masks;
  - the last vertical stem operator before a first hint or counter mask is left out, as the mask
    implies it.
- Hints follow the linear part:

| Linear part | Stems | Private DICT |
|---|---|---|
| `b = c = 0`, `a, d > 0` | kept: `offset + RND(scale · edge)` | blue zones `RND(d·v + f)`; `StdHW`, `StemSnapH` by `d`; `StdVW`, `StemSnapV` by `a` |
| `b = c = 0`, `a, d < 0` | kept, edges swapped | as above, blue zones reversed, widths and snaps negated back to positive |
| `a = d = 0`, `b < 0 < c` (quarter turn clockwise) | horizontal and vertical swap | `BlueValues` -250 -250 1100 1100, the other zones dropped; `StdHW` ↔ `StdVW` and `StemSnapH` ↔ `StemSnapV` through `b` and `c` |
| `a = d = 0`, `c < 0 < b` | as above, the other edge order | as above |
| `b = 0` otherwise (shear, mirror) | horizontal kept, vertical dropped | as in the first row |
| anything else | all dropped, flex written as two curves | `BlueValues` -250 -250 1100 1100; the other zones, standard widths and snaps dropped |

Differences kept:

| What | Reference | GlyphCraft | Why |
|---|---|---|---|
| `-rt` with an angle that is not a multiple of 90° | turns by half the angle (it converts degrees with π/360) | `rotate` turns by the full angle | the option is documented in degrees; compare with `-matrix` |
| Output | a bare CFF or Type 1 font from the default master | the whole OpenType font: `hmtx` widths and side bearings, `head` and `hhea` extents, `CFF2` deltas | an OpenType font in, an OpenType font out |
| `CFF2` blends | the default master only | each delta transformed by the linear part as an absolute point delta, rounded on its own | keeps the font variable |
| Charstring operators | the writer picks its own specialised forms | general forms with a few single-curve and axis-line forms; stems sorted, masks remapped | the outline and hints read the same |
| `defaultWidthX`, `nominalWidthX` | chosen by the writer | chosen again for the new widths, by the method of `font.optimize --cff-widths` | the widths read the same |
| A negative advance (half turn, mirror) | written into the charstring | 0 in `hmtx` and the charstring, with a warning | `hmtx` holds no negative advance |
| The accent offset of a `seac` `endchar` | kept | turned by the linear part; refused when the glyphs do not all take one matrix | the accent stays on its base |
| `a = d = 0` with `b` and `c` of one sign (turn and mirror) | stops with a program error | every hint dropped | |
| `b = 0`, `d < 0` | horizontal edges written in reverse order | swapped so each stem keeps a positive width | |
| `--glyphs`, `--fd` | choose the glyphs written | choose the glyphs transformed; the others stay as they are | `--glyph-table` is the way to keep only some glyphs |

On a variable TrueType font a matrix transforms the `gvar` deltas by each glyph's linear part. A
turn or a shear on a simple glyph fills a sparse tuple in by interpolation (IUP) first, because
interpolation works on x and y apart. The x deltas of the two horizontal phantom points follow the
widths policy: multiplied by `a` when the widths are transformed, 0 when they are fixed, kept when
they are kept. `HVAR` is scaled when every glyph takes one positive horizontal scale with no turn
or shear, kept when the widths are kept, and dropped otherwise. No reference has a matrix on
`gvar`; the tests check that transforming and instancing commute within two units.

## 4e. TTX import against ttx -m

`tables import` (`glyphcraft_tables::ttx::import`) compiles each table of a dump as fontTools'
`ttx -m` does. The cases around the font's own outline table, with bounds recalculation on:

| Case | fontTools | GlyphCraft |
|---|---|---|
| A dump with `head` or `OS/2` but no `hhea`, `vhea` or outline table, read into a CFF font | compiling `head` reads the Top DICT's FontBBox; no charstring is drawn | the same: charstrings that cannot be drawn do not stop the import |
| The same with `hhea` or `vhea`, or into a CFF2 font | the extremes (and a CFF2 font's `head` box) draw every charstring; one that cannot be drawn fails the save | the import fails with the reason and changes nothing |
| A font with `maxp`, `post` and `CFF `, and a dump without `CFF ` | loading the glyph order decompiles `CFF `; the save compiles it again, its FontBBox recalculated | the table is written as TTX and read back. When a name or string holds a control character (TTX text writes it as `?`), or the round trip fails, the table keeps its bytes and the result has a warning with the reason, since going through text would change the strings |
| A font with `maxp` and `post` but no `CFF `, and a dump without `post` | the glyph order comes from `post`, so the save compiles that table again for the glyph order of the dump: names that are standard ones leave the name list, and a glyph the dump renames gets its new name | the same; a `post` table that cannot be read, or a dump that names another number of glyphs, leaves the table's bytes, with a warning, where fontTools stops |
| A dump whose glyph order renames glyphs, read into a CFF font without a `CFF ` element | the charset keeps its names; the extremes of `hhea` and `vhea` look the new names up in it and fail the save | the charset keeps its names; the glyphs are matched by position, so the import goes on |
| A font without `maxp` or `post` | `CFF ` is loaded only when `head` is compiled, after `CFF ` was written, so its bytes stay | the bytes stay; `head` and the extremes read them |

## 5. Commands and data touched

This chapter defines no commands of its own. The stages are driven by the import/export commands (`file.export` and its headless equivalents) and by `glyphcraft-cli`
subcommands defined elsewhere; each stage should also be reachable as an engine query for agents
(for example "give me the final glyph order" or "build only table X"), which the CLI should add.

Data read: glyph outlines, components and anchors per master; kerning and groups per master;
feature code; font info (names, metrics, OS/2 and head fields, vendor, fsType, gasp ranges, meta
values); axes, mappings, instances, STAT labels; glyph categories and export flags; production
name map; Unicode variation sequences; colour palettes and layers; hinting data. Data written:
the binary only; compilation never changes the source.

---

## Open questions

1. **Overlap flags in fontmake.** Answered (M9.38): neither fontc 1.0.0 nor fontmake 3.12.1 sets
   OVERLAP_SIMPLE or OVERLAP_COMPOUND in a variable font; `compile.overlapFlags` sets
   both as our choice.
2. **Mac names and Mac cmap.** Answered for the project compile (H.out.4): it writes what makeotf
   writes, Mac name records unless `--no-mac-names` and a Mac Roman `cmap` subtable (§ 4a,
   Project compile against makeotf). The ordinary export keeps neither unless asked.
3. **Measured versus fixed x-height and cap height.** The source model normally stores both, so the
   defaults matter only for sparse imports. makeotf measures glyphs; fontc uses fractions of the em.
   Pick one after checking what Glyphs exports for a font with no metrics set.
4. **Underline position default.** Answered for UFO sources: a UFO without the value gets
   ufo2ft's −0.075 em (thickness 0.05 em), as fontmake builds it (`compile.underlineDefaults`).
   Other sources get −100 and 50; confirm these against the reference app's output.
5. **fsType default per source format.** Answered: a UFO without `openTypeOS2Type` gets bit 2,
   as fontmake writes it, and other sources bit 3 (`compile.os2FsType`).
6. **Vendor id default.** Answered for M2: `NONE`, also for a source that sets four spaces
   (`docs/plans/M2.md` § 3). fontmake writes `NONE` when the source has none, fontc at the pinned
   commit four spaces, makeotf `UKWN`.
7. **CFF2 table order.** write-fonts and fontTools both pick the CFF physical order only when a
   `CFF ` table is present, so CFF2 fonts get the TrueType list. Harmless, but confirm that this is
   what fontmake-built CFF2 fonts look like before our oracle diff treats order as significant.
8. **post 3.0 for release TrueType fonts.** Answered: a release project compile writes `post`
   3.0 for TrueType outlines (§ 4a). Every other compile keeps the names unless `postFormat` or
   Post Table Type asks for 3, production renaming applying as usual.
9. **Subroutiniser parity.** compreffor, cffsubr and makeotf's subroutiniser produce different
   byte streams for the same outlines. The oracle can only compare decoded outlines and total size,
   not bytes; define the size budget we accept (for example within a few percent of cffsubr).
   Answer (M12.25): the subroutiniser (`crates/cff/src/subr`) follows compreffor's method; the
   measure compares outlines after expansion and the bytes of the CharStrings and subroutine
   INDEXes, with a budget of 2% above cffsubr (`crates/cff/crosscheck/subr_check.py`).
   Large fonts (M12.25b): like compreffor, one text holds the glyphs of every Font DICT, and the
   Font DICTs that reach a subroutine decide whether it is global or local. Memory grows linearly
   with the tokens:

   | Phase | Held per token |
   |---|---|
   | reading (one glyph expanded at a time) | text, stack depth, clears flag: 7 bytes |
   | suffix array (prefix doubling) | the text plus 16 bytes |
   | two walks over the tree of repeats | the text, suffix and LCP arrays, entry depths and prefix sums: 21 bytes, plus 16 per sequence that saves bytes in the first walk and about 100 per candidate kept |
   | market rounds | text, depth and deepest candidate: 10 bytes, plus about 80 per candidate |

   The tree is never stored. The candidates are kept best first until their tokens reach
   8,388,608 or the text's token count, whichever is larger, so the rounds stay proportional to
   the text. Limits: 67,108,864 tokens and 4 GiB on a 64-bit target, 16,777,216 tokens and
   512 MiB on a 32-bit one (wasm). A full CJK font (Source Han Serif TC Bold: 65,535 glyphs, 18
   Font DICTs, 25.5 million tokens) fits twice over on 64-bit.
10. **makeotf's "Development" wording.** The user guide says release mode removes the word from
    the version string; the exact non-release string was not located in the addfeatures source read
    (`name.cpp` builds `Version x.xxx;addfeatures <client>`). Observe makeotf output if we want the
    AFDKO preset to match byte for byte.
11. **Default and nominal width in fontmake.** fontTools ships an optimiser, but whether the
    ufo2ft pipeline calls it was not checkable here. Compare a fontmake OTF's Private DICT.
12. **Kerning quantisation and rounding order.** fontc rounds master values before computing
    deltas; with quantisation on, decide whether to quantise masters or the default plus deltas.
13. **USE_MY_METRICS with our own hinting.** fontc argues the flag belongs to the hinting stage.
    Once we emit instructions, decide whether the hinting stage owns the flag for variable fonts.
14. **Glyph order for sources without an explicit order.** fontc sorts by name with `.notdef`
    first. Our native format always has an order (Font View order), so this only matters for
    imports; confirm we persist the imported order instead of re-sorting at each compile.
15. **Instance extrapolation.** fontmake's default interpolator refuses it. Decide whether our
    instancer allows extrapolated static instances and how the compile preflight reports them.
    **Checked in the M9 planning pass:** fontmake clamps rather than refuses: ufo2ft's
    instantiator normalises with fontTools' `normalizeLocation`, which clamps to the axis range.
    The handbook says the reference extrapolates static instances. 25 static instances in 11
    corpus sources lie outside their masters. **Decided** (`docs/plans/M9.md` § 7, question 6 (a),
    decided by the orchestrator on the owner's behalf): the instancer extrapolates, the export
    report names each extrapolated instance, and variable fonts leave such instances out (§ 4a).
16. **VORG, hdmx in write-fonts.** Both have generated code that is not compiled into 0.54.0.
    Check newer write-fonts releases before writing our own.
17. **STAT format 4.** Answered: the font keeps names for combinations of axis values, read from
    and written to a designspace's `<labels>`, edited with `font.statLabels.set` and compiled as
    format 4, as fontTools' `varLib.stat` does. The other axis values come from the derivation fontc
    and glyphsLib share (`docs/plans/M9.md` § 3). The reference app has no such list, so a `.glyphs`
    file keeps them under the `org.glyphcraft.locationLabels` user data key.
18. **GDEF class inference.** fontc infers base and ligature classes from anchors for Glyphs
    sources only. Our native sources carry Glyphs-style categories, so we need to state which rule
    applies to them and to UFO imports.
    **Checked in the M6 planning pass (oracle):** for Glyphs sources both oracles make a glyph a
    mark when its category is Mark with subcategory Nonspacing or Spacing Combining, a ligature
    when its subcategory is Ligature and it has an attaching anchor, and a base when it has any
    anchor without an underscore after propagation (fontc `recompute_gdef_categories`); UFO
    sources keep the categories they state. The mark writer that uses them is M6.17 (the owner's
    answer to `docs/plans/M6.md` § 7, question 2).
