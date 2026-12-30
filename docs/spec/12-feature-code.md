# Feature Code

Sources: Glyphs 4 Handbook, chapter "Feature Code" (https://handbook.glyphsapp.com/feature-code/),
the Features section of chapter "Font Info", and the Appendix sections Text Tokens, Regular
Expressions, URL Scheme, Custom Feature Code Snippets and Automatic Feature Generation
(https://handbook.glyphsapp.com/appendix/), read 2026-10-07. Language reference: AFDKO
`docs/OpenTypeFeatureFileSpecification.md` v1.27, `Variable_Feature_Guide.md`,
`Feature_Parser_Notes.md` (Apache-2.0). Compiler reference: fea-rs in `fontc` (MIT OR Apache-2.0),
README, grammar and test data.

The Features tab and its commands are specified in `docs/spec/06-font-info.md`
(`fontInfo.features`, `font.features.*`). This document covers what the code means and how it is
turned into compiler input.

## 1. From stored code to compiler input

Stored data (per font): ordered lists of prefixes, classes and features. Each entry has a name
(features: a tag), code, an automatic flag and notes; ss01-ss20 also carry localised names.

GlyphCraft builds one standard feature file per export target. The steps below are our design
(`featureEditor.afdkoSyntax`, `token.expansionTiming`); the reference documents only the results.

1. Pick the target: a static instance, the variable font, or a master for the Edit View preview.
2. Regenerate automatic entries for the target's glyph set (`font.features.update` logic, section 8).
   Instance parameters Add/Remove/Replace Prefix, Class and Feature are applied to the manual
   entries (`fontInfo.features.exportSpecific`).
3. Resolve `#ifdef VARIABLE` / `#ifndef VARIABLE` blocks (section 5).
4. Expand tokens against the target (section 3).
5. Lower the syntax extensions to standard syntax (sections 4 and 5).
6. Assemble the file: classes as `@Name = [ ... ];`, prefixes (the language systems are in the
   automatic Languagesystems prefix), then `feature tag { ... } tag;` blocks in sidebar order, as
   both reference compilers do (`featureEditor.outputOrder`,
   `featureEditor.featureBody`, `featureEditor.classContent`).
7. Generate the implicit features and splice them in at `# Automatic Code` markers or as new
   feature blocks (section 7).
8. Compile with the feature compiler; map every diagnostic back to entry and text range so
   `font.features.listErrors` and the inline markers can show it.

`font.features.expandCode` returns the result of steps 1-7 for a target; it is the headless way to
see what the compiler receives. Source maps from expanded text back to entry offsets are required
for step 8 because steps 3-5 change line and column positions.

Edit View uses the same pipeline for the current master after `font.features.compile`
(`features.menuNeedsCompile`, `features.previewScope` in the Edit View notes).

Previews and checks run step 2 as an export does: not for a UFO or designspace, and not where Update Features or
DisableAllAutomaticBehaviour turns it off. So a glyph renamed after the last Update breaks nothing in the editor that
exports right. The font's stored code stays as it is, and the Features tab shows it. An error is placed in the stored
code; one in automatic code that differs from the stored code has no place, and its message starts with the entry's name.
`crates/compile/src/automatic.rs` keeps the last code written and says what it goes by.

A question of the window never writes automatic code, and the check of an edited rule only before it refuses one (§ 14). After an edit that may change it (an added anchor, component or
kerning pair, a drawing the code goes by) the last compile still counts, and the window compiles again once the document
stands still. It does so too after any other change that the last compile no longer describes, such as a renamed glyph.
Only the document shown is compiled, one compile at a time. One that is left before its compile landed, or whose code
changes while another one is shown, is compiled once it is shown again.

Every export command and the code editor's compile read `include` files from the same folder: the
folder that holds the UFO (for a designspace, its first UFO), else the source file's folder. Under
an automation read root, an include is resolved to its real path and checked before it is opened.
A local user who swaps a folder for a symbolic link between the check and the open can make that
one read land outside the root; we accept this window, since closing it needs a no-follow open of
every path component, which the standard library does not provide.

## 2. Editor additions

Beyond what `06-font-info` describes:

| Item | Id | Behaviour |
|---|---|---|
| Autocomplete menu | panel `fontInfo.featureAutocomplete`, query `font.features.complete` | Opens while a glyph, class or lookup name is typed; kind depends on position (glyphs after `sub`, lookups after `lookup`). Up/Down, type to narrow, Return to accept. |
| Glyph or class preview | panel `fontInfo.featureNamePreview`, `font.features.previewName` | Option-click on a name: glyph drawing, or every member of the class. |
| Token preview | panel `fontInfo.featureTokenPreview`, query `font.features.evaluateToken` | Option-click on a token: the computed number, or the list of glyphs a predicate matches. Evaluated for the master shown in the editor's context (which master that is: open question). |
| Error details | panel `fontInfo.featureErrorDetails`, `font.features.showErrorDetails`, `font.features.applyFix` | Click on an inline error icon: long description; errors with a wrench carry a fix. |
| Snippets menu | panel `fontInfo.featureSnippetsMenu`, `font.features.insertSnippet`, `font.features.showSnippetFolder` | See section 12. |
| Reordering | `font.features.reorder` (inferred) | Order of features = order of feature blocks; chained suffixes must follow it. |

### Renames followed into the code

`updateFeatureCode` (on by default where glyphs are renamed, off for entries and numbers) makes a rename follow into the prefixes, classes and features written by hand, disabled
ones included, in the rename's own undo step (`glyphcraft_features::rename`). The behaviour is ours; the reference's
release notes mention only a dialog about the uses of a renamed glyph.

| Command | Rewritten |
|---|---|
| `glyph.rename`, `edit.findAndReplace`, `glyph.updateGlyphInfo`, `font.renameGlyphsByNamelist` | glyph names and ranges, the glyph of `${glyph:…}` |
| `font.features.rename`, a class | `@Name`, its definitions in code too, and `class(Name)` in a predicate token |
| `font.features.rename`, a feature | `feature tag;` |
| `font.features.rename`, a prefix | the lookup of the prefix's name, when its code defines one: both names of the block, and the calls |
| `font.numbers.rename` | `$name`, and the name in `${…}` expressions |

- Names are found by tokens: a longer name that holds the old one, comments and quoted text stay.
- `updated` lists the places rewritten, with their lines. `stillUsed` lists those left: automatic entries (Update writes
  them), predicate tokens that spell a glyph's name, places the new name cannot stand in, the feature parameters of
  instances. Without the option every use is in `stillUsed`. Included files are never
  rewritten; a rename of glyphs reads them, as a compile does, and lists the uses in them in `stillUsed`, as in
  ``included file `classes.fea`, line 3``.
- A UFO master's own `features.fea` is rewritten with the entries, so it still counts afterwards. Its feature blocks are
  renamed with their feature.
- The whole command is refused when an entry to rewrite is or would be longer than the entry limit, or when the code
  defines a class or lookup of the new name itself. While a second entry has the old name, or code holds a block of the
  old feature, the references stay and are listed.

## 3. Tokens

Tokens begin with `$` and are replaced by text before compilation (`token.kinds`). They may appear
in prefixes, classes and features, and in the Anchor Context field of contextual anchors (Edit View
chapter).

### Grammar

```
token            = number-token | property-token | predicate-token

number-token     = "$" name
                 | "${" name { operator operand } "}"
property-token   = "${" glyph-name ":" key-path { operator operand } "}"
operator         = "+" | "-" | "*" | "/"
operand          = number | name
key-path         = identifier { "." identifier }

predicate-token  = "$[" predicate "]"
predicate        = term { "OR" term }
term             = factor { "AND" factor }
factor           = [ "NOT" ] ( "(" predicate ")" | comparison )
comparison       = key-path comparator value
                 | string "in" key-path                       ; "ipa" in tags
                 | key-path "in" "class(" class-name ")"      ; name in class(Narrow)
comparator       = "==" | "!=" | "<" | "<=" | ">" | ">="
                 | "endswith" | "beginswith" | "contains"
value            = string | number | "true" | "false" | enum-word
string           = '"' characters '"'
```

Handbook-attested: `==`, `>`, `endswith`, `contains`, `in`, `AND`, `OR`, `NOT`, parentheses,
`class()`. Added from fea-rs's reading of the same syntax (`token.predicate.stringOperators`): `=`,
`!=`, `<>`, `beginswith`, single-quoted strings, operator keywords in any letter case. The other
numeric comparators are assumed. Precedence NOT > AND > OR is assumed; fea-rs refuses mixed
AND/OR without parentheses, and refuses NOT and parentheses altogether.

### Number value tokens

- `$name` inserts the master's number value `name` (Font Info > Masters > Number Values);
  for an instance the value is interpolated (`token.numberValue.simple`, `.interpolated`,
  also `fontInfo.numbers.tokensInterpolate`).
- `${name*2}`: arithmetic with `+ - * /`; the name comes first (`token.numberValue.arithmetic`).
  Following fea-rs: several operators per expression, `*` and `/` bind tighter, decimal and negative
  literals allowed, spaces allowed, result rounded to an integer
  (`token.numberValue.expressionDetails`).
- Variable font: a token that reads only number values and gives different values at the
  masters stays in the code as written; fea-rs asks for the number values at every master
  location and builds a variable value (`token.numberValue.variable`, as fontc). A token with the
  same value at every master is expanded to that number. Glyph property tokens vary the same
  way. A token that is a whole value of a table field that can vary is written as a variable
  value too. fontmake cannot build such a source: glyphsLib expands the token per master, so the
  masters' feature texts differ, and ufo2ft then compiles each master's features on its own,
  which fails on any variable syntax.
- Unknown name: compile error at the token (`token.numberValue.unknownName`, inferred).
- Typical use: `pos @Uppercase <$tracking 0 ${tracking*2} 0>;` in cpsp.

### Glyph property tokens

- `${glyph:property}` with property one of `width`, `LSB`, `RSB`, `TSB`, `BSB`, or
  `anchors.<name>.x` / `anchors.<name>.y` (`token.glyphProperty.*`).
- Arithmetic as above: `${comma:RSB*3}`.
- Read from the glyph's layer for the target master or the interpolated instance
  (`token.glyphProperty.layerChoice`, inferred). For the variable font GlyphCraft emits a variable
  value built from the master layers, in metric statements and table fields that can vary.
- Anchors are read after propagation from components, with the mark writer's switch
  (`token.glyphProperty.anchors`); predicates read them too.
- Missing glyph, missing anchor or unknown property: compile error at the token (inferred).

### Glyph predicate tokens

- `$[predicate]` expands to the matching glyph names separated by spaces
  (`token.predicate.syntax`). In a class entry it stands among bare names; in prefix and feature
  code it must be inside class brackets (`token.predicate.inClassEntry`, `.inCode`).
- Result order: glyph order; non-exporting glyphs left out for export targets
  (`token.predicate.resultOrder`, inferred). Empty result: an empty class, which is an error where
  a rule needs members (`token.predicate.emptyResult`).

Attributes named in the handbook:

| Attribute | Type | Values / example | Row |
|---|---|---|---|
| `name` | string | `name endswith ".tf"`, `name in class(X)` | `token.predicate.string`, `.classFunction` |
| `script` | string | `script == "armenian"` | `token.predicate.string` |
| `category` | string | `category == "Mark"` | `token.predicate.string` |
| `note` | string | `note contains "todo"` | `token.predicate.string` |
| `tags` | set of strings | `"draft" in tags` | `token.predicate.tags` |
| `case` | enum | `noCase`, `upper`, `lower`, `smallCaps`, `minor`, `other` | `token.predicate.case` |
| `direction` | enum | `LTR`, `BIDI`, `RTL` | `token.predicate.direction` |
| `colorIndex` | number | colour label number | `token.predicate.colorIndex` |
| `countOfLayers`, `countOfUnicodes` | number | `countOfUnicodes == 1` | `token.predicate.numeric` |
| `isAligned`, `hasHints`, `isColorGlyph` | bool | `hasHints == true` | `token.predicate.boolean` |
| `layer.anchors.<name>.x/.y`, `layer.maxX` | number | `layer.anchors.center.y > 250` | `token.predicate.keyPaths` |

The reference evaluates predicates against its object model, so more attributes exist than the
handbook lists. GlyphCraft implements the table above first and reports any other attribute as an
error naming the attribute.

Compiler support: fea-rs evaluates only `name` predicates with string operators
(`token.predicate.compilerSupport`). GlyphCraft therefore expands every predicate itself in step 4
and never passes `$[...]` through.

## 4. Syntax extensions

The reference accepts these additions to the AFDKO language. "Lowering" is what GlyphCraft emits.

| Extension | Meaning | Lowering | fea-rs accepts as is | Rows |
|---|---|---|---|---|
| `delete g;` / `del g;` | Remove every `g` | `sub g by NULL;` | no | `featureCode.delete`, `.deleteLowering` |
| `delete g' ctx;` | Remove `g` in context | `sub g' ctx by NULL;` | no | `featureCode.deleteContextual` |
| `standalone lookup n { } n;` inside a feature | Define a lookup at this position in lookup order without registering it in the feature | close the feature block, define the lookup at top level, reopen the feature with its script, language and lookupflag statements repeated; with a `condition` in the feature, or a later `language` that inherits earlier rules, move the lookup before the feature block | no | `featureCode.standaloneLookup`, `.standaloneRedundant`, `.standaloneLowering` |
| `lookup n { ... };` | Closing name omitted | add the name | no | `featureCode.optionalLookupEndName` |
| `language A B C;` | Rules that follow apply to each language | repeat statement and rules per language, or pass through | yes | `featureCode.multipleLanguages`, `.multipleLanguagesCompiler` |
| `sub @A by @B @C;` (also contextual) | One-to-many with classes paired by position; equal sizes, singletons repeat | expand to one rule per member, or pass through | yes (classes on both sides) | `featureCode.multipleSubstitutionClasses`, `.multipleSubstitutionSingletons` |
| `lookupflag;` | Clear all flags | `lookupflag 0;` | no | `featureCode.emptyLookupflag` |
| `# Automatic Code` | Splice point for an implicit feature | handled in step 7 | yes (reported to the caller as an insertion marker) | `fontInfo.features.automaticCodePlaceholder` |

`featureCode.lookupflagReplaces` restates standard behaviour: each lookupflag statement replaces
the previous flags.

Contextual `delete` and class-based multiple substitution inside a context rely on in-line multiple
substitution in chaining rules, which fea-rs supports (`contextual_gsub2` tests).

## 5. Conditional feature code and variable positioning

### `#ifdef VARIABLE`

- `#ifdef VARIABLE ... #endif`: kept for the variable font only. `#ifndef VARIABLE ... #endif`:
  kept for static fonts only (`featureCode.ifdefVariable`, `.ifndefVariable`).
- The directives stand on their own lines. Only the symbol VARIABLE is documented; no `#else`,
  no nesting (`featureCode.ifdefOtherSymbols`).
- Because `#` starts a comment in standard syntax, a tool that does not know the directives sees
  both branches. GlyphCraft always resolves them before compiling.

### `condition`

```
#ifdef VARIABLE
condition 450 < wght < 800, 60 < wdth < 85;
sub yen by yen.heavynarrow;
#endif
```

- `condition range { "," range } ";"` with `range = [ min "<" ] tag [ "<" max ]`; at least one limit.
  All ranges must hold (`featureCode.condition`, `.conditionRange`, `.conditionMultipleAxes`).
- The lower limit is inclusive although written `<` (`featureCode.conditionLowerInclusive`).
- The rules after the condition apply only inside the region: an OpenType FeatureVariations record
  for the enclosing feature.
- Lowering (`featureCode.conditionLowering`): one `conditionset` per distinct condition and a
  `variation <feature tag> <set> { rules } <feature tag>;` block. Both are fea-rs / feaLib syntax,
  not part of AFDKO spec 1.27 (`fea.var.conditionset`, `fea.var.variation`).
- A named lookup block in rules that go into several `variation` blocks: lookups apply in the order
  in which the text defines them, and a reference (`lookup n;`) neither ends the lookup before it nor
  leaves the block's flags in force. So the first `variation` block defines the lookup, and a later one
  refers to it only where none of its own rules come before and no rule behind the block needs flags that
  the block sets; elsewhere it has a copy under another
  name (`n_gcRegion0`), which the `lookup n;` behind it names too. Another feature block that applies
  such a lookup by `lookup n;` is refused, as the lookup would apply twice where both features do.
- Within one feature block the variable font differs from the static font in three cases, as
  glyphsLib's conversion does: where one condition ends at the limit at which another begins
  (`500 < wght < 600`, `600 < wght`), it has the first one's rules exactly at that limit, the
  static font the second one's; the rules behind a bare `condition;` stand in the feature block, so
  they apply before the conditional rules ahead of them; and the rules of two conditions that hold together are two
  lookups, applied one after the other, where the static font has them in one: `sub a by b;` under
  `500 < wght` and `sub b by c;` under `600 < wght` make `a` into `c`, in the static font into `b`.
- Scope and coordinate scale are not in the handbook. GlyphCraft follows glyphsLib's converter
  (`featureCode.conditionScope`): a condition covers the rules after it up to the next
  `condition`, a bare `condition;` or the end of the feature block; it must stand in a feature
  block, outside any lookup block; its limits are internal coordinates, mapped to external ones,
  and a missing limit, or one past the axis's end, is the axis's end. A static target keeps the rules of a condition that
  holds at its location and drops the others.

### Variable GPOS

```
pos @Lowercase 8 (wght:700) 14 (wght:300 opsz:10) 22;
pos @Figure period' <12 0 24 0 (wght:700) 18 0 36 0 (wght:300 opsz:10) 6 0 12 0> @Figure;
```

- First value: default location. Each `(tag:coord ...)` group names a location in internal axis
  coordinates and is followed by the value there, one number or four inside a four-value record
  (`featureCode.variablePos`, `.variablePosMultiple`, `.variablePosFourValue`,
  `.variablePosCoordinates`).
- Lowering (`featureCode.variablePosLowering`): `(8 wght=700d:14 wght=300d,opsz=10d:22)` and, for
  records, either a variable value per metric or the per-location form (`fea.var.scalar`,
  `fea.var.valueRecordPerMetric`). fea-rs takes the unit suffix as optional; check which scale it
  assumes without one before relying on it.
- Static instance: interpolate to plain numbers, with the variation model the variable font uses
  at that location.
- Compiled (M9.12) by fea-rs with `glyphcraft_features::var_info::VariableFeatures` as its
  variation info: axes in user coordinates with their maps, so a scalar's or condition set's
  user values normalise through the axis mapping; values over the masters' locations resolve
  through the variable layout's model, so they share one `GDEF` variation store and one rounding
  with the generated kerning and marks; a value over other locations gets a model of its own.
  Condition sets become `GSUB` feature variation records; a record whose condition set equals
  one from alternate layers is one record holding both substitutions. Rules that can never
  apply (an inverted condition) are export warnings.
- Lowered by `features/src/fea_variable.rs` (M9.11) after the `#ifdef` pass of
  `features/src/lower.rs`; the output equals glyphsLib's converted text on the synthetic cases in
  `crates/features/tests/data/variable_syntax` (`crates/features/tests/oracle/convert.py`
  regenerates the expected texts).

## 6. Feature code across masters and instances

- One code base for all masters (`featureCode.mm.singleSource`). What varies per target: token
  values, implicit features, automatic entries regenerated for the instance's glyph set, and the
  instance parameters Add/Remove/Replace Prefix, Class, Feature.
- Static versus variable (`featureCode.mm.staticVersusVariable`):

| | Static instance | Variable font |
|---|---|---|
| `#ifdef VARIABLE` block | removed | kept |
| `#ifndef VARIABLE` block | kept | removed |
| `$number`, `${glyph:prop}` | interpolated number | variable value over master locations |
| `pos ... (axis:coord) value` | interpolated number | variable value |
| `condition` | not reachable (inside `#ifdef`) | feature variation |
| `(default axis=coord:value)` | interpolated number | variable value |
| `variation` block | its rules, where its condition set holds | feature variation |
| kern, mark, mkmk, curs | from interpolated kerning and anchors | variable values from all masters |

- Alternate layers in variable fonts use the feature from the Feature for Feature Variations
  parameter (see `10-interpolation`); hand-written conditions use the feature they sit in.

## 7. Implicit features

kern, dist, mark, abvm, blwm, mkmk and curs come from kerning and anchors, are produced per target
and never appear in the Features tab (`fontInfo.features.implicit`). Rows: `autoFeature.kern`,
`.dist`, `.mark`, `.abvm`, `.blwm`, `.mkmk`, `.curs`.

- Extending one: add a feature with the same tag and put `# Automatic Code` where the generated
  code belongs; code above it is emitted first, code below it after
  (`fontInfo.features.automaticCodePlaceholder`). Without the marker: a kern feature gets the generated lookups after its
  own code, and a mark-family feature gets none of the generated feature, as both reference
  compilers do (`implicit.markerMissing`).
- kern: kerning groups appear as `@MMK_L_<group>` (glyph on the left of the pair) and
  `@MMK_R_<group>` (glyph on the right); contextual kerning goes into an explicit kern feature
  (see `08-spacing-kerning`).
- mark / mkmk: anchors `name` on bases and `_name` on marks; marks with both feed mkmk. Marks are
  exported with zero advance (`implicit.markZeroWidth`). ccmp is generated alongside when dotless
  forms exist (`anchors.ccmpAlongsideMark`), and unlike mark it is listed in the tab. GlyphCraft's takes
  the dot off every soft-dotted letter the font has a form without a dot for, found by character
  (`autoFeature.ccmp`), and gives its lookups and classes names that code written by hand does not use.
  `font.features.takeDotsOff` adds it after a ccmp written by hand, whose list may lack a mark.
- GDEF: ligature carets come from `caret_*` anchors (Edit View chapter); glyph classes are expected
  to come from glyph categories (inferred). The user writes no GDEF block.
- With fea-rs, implicit features are supplied through its feature-provider hook, which inserts
  externally built lookups at the marker positions (provider_* compile tests).

## 8. Automatic feature generation

General rule (`autoFeature.generalRule`): a dot suffix, or a feature tag used as suffix, yields a
substitution from the unsuffixed glyph to the suffixed one; names joined by underscores yield
ligatures; some features need particular glyphs or anchors. Chained suffixes follow the order of
the features (x.sc.ss01). Generation needs standard glyph names.

Rules common to all suffix features (inferred unless the handbook is cited in the table):
- The source glyph is the name with the suffix removed; no rule is generated when it is missing.
- Rules of one feature form one single-substitution lookup, written class-to-class when more than
  a few glyphs are involved.
- Only exporting glyphs take part; the result is recomputed per instance.
- Entries appear on `font.features.update`; cpsp and the automatic classes only when added by hand.

† = the handbook gives only the trigger; the rule shape is our inference and must be checked
against the reference's output.

| Tag | Feature | Trigger (glyph naming or data) | Generated code | Listed in Features tab |
|---|---|---|---|---|
| `aalt` | All Alternatives | At least one other feature in the font substitutes glyphs. | Built from every substituting feature in the list; expected form is one `feature <tag>;` line per such feature, leaving the grouping to the compiler †. | yes |
| `liga` | Standard Ligatures | A ligature glyph, i.e. a name made of component names joined by underscores. Only f_f_i, f_f_l, f_f, fi, fl, f_i, f_l, lu_lakkhangyao-thai and ru_lakkhangyao-thai land here by default; any other ligature is forced in by a `.liga` suffix (f_b.liga, yi_yi-cy.liga). | One ligature rule per glyph, `sub <components> by <ligature>;`, with the components read from the name parts †. | yes |
| `dlig` | Discretionary Ligatures | Any underscore-joined ligature name that no other ligature feature claims, e.g. f_odieresis. Left out: a ligature with a mark among its components (n_dieresiscomb, a letter with its mark, which ccmp leads to), and an Indic conjunct (k_ya-deva) unless its name ends in `.dlig` †. | One ligature rule per glyph from its name parts †. | yes |
| `hlig` | Historical Ligatures | Ligatures that contain longs as a component, or ligature names ending in `.hlig` or `.hist`. | One ligature rule per glyph from its name parts †. | yes |
| `rlig` | Required Ligatures | Ligature names ending in `.rlig`, and the Arabic lam-alef set: lam_alef-ar, lam_alefHamzaabove-ar, lam_alefHamzabelow-ar, lam_alefMadda-ar, lam_alefWasla-ar and the `.fina` form of each. | One ligature rule per glyph from its name parts †. | yes |
| `c2sc` | Small Capitals from Capitals | Glyphs ending in `.sc`, `.c2sc` or `.smcp`. To keep two separate sets, put `.c2sc` on uppercase base names and `.smcp` on lowercase base names. | Single substitutions from each capital to its small-cap glyph, and from each glyph whose character has no case (zero, ampersand) to its own; with a shared `.sc` set the capital maps to the small cap named after the lowercase letter †. | yes |
| `smcp` | Small Capitals | Glyphs ending in `.sc` or `.smcp`. | Single substitutions `sub a by a.sc;` from each base glyph to its suffixed form. | yes |
| `c2pc` | Petite Capitals from Capitals | Glyphs ending in `.pc`, `.c2pc` or `.pcap`. | Single substitutions from each capital to its petite-cap glyph, and from each glyph whose character has no case to its own †. | yes |
| `pcap` | Petite Capitals | Glyphs ending in `.pc` or `.pcap`. | Single substitutions from each base glyph to its suffixed form †. | yes |
| `sups` | Superscript | Glyphs ending in `.sups`, or figure names with `superior` appended and no period (onesuperior). | Single substitutions from the default glyph to the superior form †. | yes |
| `subs` | Subscript | Names with `inferior` appended, or ending in `.sinf` or `.subs`. A single `.subs` set is enough: it feeds both subs and sinf. | Single substitutions from the default glyph to the inferior form †. | yes |
| `sinf` | Scientific Inferiors | Same glyphs as subs: `inferior` names, `.sinf` or `.subs`. | Single substitutions from the default glyph to the inferior form †. | yes |
| `afrc` | Alternative Fractions | The font has figures, slash or fraction and at least one nut-fraction glyph, named as numerator word, `over`, denominator word, from the fixed list (oneovertwo, zerooverthree, oneoverthree ... tenovereleven, elevenovertwelve, oneoveronehundred). | One ligature rule per nut fraction, replacing figures, bar (slash or fraction) and figures with the fraction glyph, and exceptions that keep it out of longer numbers, as in frac's fallback †. | yes |
| `frac` | Fractions | `.numr` and `.dnom` figures plus the fraction glyph. Without them, the feature falls back to whatever precomposed fractions exist. | With numerators and denominators: contextual rules that turn slash between figures into fraction, the figures after it into denominators and the figures before it into numerators (at most 10); other figures stay, so `2024 1/2` keeps its year. A run with a figure that lacks one of the two forms stays whole. In the fallback case: ligature rules onto the precomposed fractions, for slash and for fraction, and exceptions where a figure or a bar stands directly before or after, so `11/4`, `1/25` and `1/2/3` stay †. | yes |
| `dnom` | Denominators | Glyphs ending in `.dnom`. | Single substitutions from the default glyph to the `.dnom` form †. | yes |
| `numr` | Numerators | Glyphs ending in `.numr`. | Single substitutions from the default glyph to the `.numr` form †. | yes |
| `onum` | Oldstyle Figures | Glyphs ending in `.osf` (proportional oldstyle) or `.tosf` (tabular oldstyle); works for non-figures such as currency signs too. | Single substitutions from lining forms to the matching oldstyle forms, keeping the current width class †. | yes |
| `tnum` | Tabular Figures | Glyphs ending in `.tf` (tabular lining) or `.tosf` (tabular oldstyle); also for other characters. The default figure set carries no figure suffix at all. | Single substitutions from proportional forms to the matching tabular forms (`sub zero by zero.tf;`). | yes |
| `pnum` | Proportional Figures | Glyphs ending in `.osf` (proportional oldstyle) or `.lf` (proportional lining); also for other characters. | Single substitutions from tabular forms to the matching proportional forms †. | yes |
| `lnum` | Lining Figures | Glyphs ending in `.lf` (proportional lining) or `.tf` (tabular lining); also for other characters. | Single substitutions from oldstyle forms to the matching lining forms †. | yes |
| `ordn` | Ordinals | The default figures together with numero, ordfeminine and ordmasculine are present. | Contextual substitutions after figures that turn a and o into ordfeminine and ordmasculine, and a rule producing numero from N o period †. | yes |
| `ornm` | Ornaments | Glyphs named with `.ornm` on a base name from A-Z or a-z, and a bullet glyph in the font. | An alternate substitution offering all ornaments from bullet, plus single substitutions from each letter to its ornament †. | yes |
| `hist` | Historical Forms | Glyphs ending in `.hist`. | Single substitutions from the base glyph to the `.hist` form †. | yes |
| `case` | Uppercase Forms | Glyphs ending in `.case`, and figures ending in `.lf`. | Single substitutions from the default glyph to the `.case` form, and from default figures to lining figures †. | yes |
| `cpsp` | Capital Spacing | Uppercase letters exist and the user adds the feature by choosing Capital Spacing from the plus menu at the bottom left of the Features tab. Update never adds it by itself. | A single positioning rule on the uppercase class that widens both sides, of the form `pos @Uppercase <n 0 2n 0>;`; the amount is not documented †. | yes |
| `locl` | Localized Forms | Glyphs ending in `.loclXXX` where XXX is an OpenType language tag (`.loclENG`, `.loclSVE`). Built-in triggers: idotaccent, i.TRK or i.loclTRK with i (TRK, AZE, CRT, KAZ, TAT); Scommaaccent, Tcommaaccent and their lowercase with the cedilla forms present (ROM, MOL); periodcentered.loclCAT (plus `.case`), L_periodcentered_L.loclCAT, l_periodcentered_l.loclCAT or legacy Ldot, ldot with periodcentered and L or l (CAT); Iacute_J.loclNLD, iacute_j.loclNLD or Jacute, jacute with Iacute and J, or iacute and j (NLD); six-ar and `.urdu` figures such as four-persian.urdu (URD). | Per script and language, a `script`/`language` section holding single substitutions to the localised glyphs (ligature or contextual rules for the Catalan and Dutch cases); languages sharing rules are listed together †. | yes |
| `cv01-cv99` | Character Variants | Glyphs ending in `.cv01` to `.cv99`. | One feature per number with single substitutions from base to variant. Several variants of one glyph belong in one feature and need manual code such as `sub k from [k.loop k.open k.tall];`. | yes |
| `zero` | Slashed Zero | Zeros with a form ending in `.zero`, `.slash` or `.slashed` (ours, not in the reference documentation). | One single substitution from each zero to its slashed form. | yes |
| `ss01-ss20` | Stylistic Sets | Glyphs ending in `.ss01` to `.ss20`. | One feature per number with single substitutions `sub g by g.ss01;`; each set can carry localised names, written as a featureNames block. | yes |
| `salt` | Stylistic Alternates | An ss01 feature exists. | A copy of the ss01 rules; Adobe Illustrator and Photoshop read this feature for their OpenType panels. | yes |
| `swsh` | Swashes | Glyphs ending in `.swsh`. | Single substitutions from base to `.swsh` form †. | yes |
| `titl` | Titling | Glyphs ending in `.titl`. | Single substitutions from base to `.titl` form †. | yes |
| `isol` | Isolated Forms | Glyphs ending in `.isol`. | Single substitutions from the base glyph to the `.isol` form † (ours; the reference's documentation does not name it). | yes |
| `init` | Initial Forms | Glyphs ending in `.init`. | Single substitutions from the base glyph to the `.init` form †. | yes |
| `medi` | Medial Forms | Glyphs ending in `.medi`. | Single substitutions from the base glyph to the `.medi` form †. | yes |
| `med2` | Medial Forms 2 | Glyphs ending in `.med2`; Syriac only. | Single substitutions from the base glyph to the `.med2` form †. | yes |
| `fina` | Terminal Forms | Glyphs ending in `.fina`. | Single substitutions from the base glyph to the `.fina` form †. | yes |
| `fin2` | Terminal Forms 2 | Glyphs ending in `.fin2`; Syriac only. | Single substitutions from the base glyph to the `.fin2` form †. | yes |
| `fin3` | Terminal Forms 3 | Glyphs ending in `.fin3`; Syriac only. | Single substitutions from the base glyph to the `.fin3` form †. | yes |
| `fwid` | Full Widths | Glyphs ending in `.full` or `.fullwidth`. | Single substitutions to the full-width forms, plus space replaced by emspace. | yes |
| `hkna` | Horizontal Kana Alternates | Katakana or Hiragana glyphs ending in `.hori`. | Single substitutions from the kana to the `.hori` form †. | yes |
| `hojo` | Hojo Kanji Forms | Glyphs ending in `.hojo`, holding JIS X 0212-1990 shapes while the unsuffixed glyphs hold JIS X 0213:2004 shapes. | Single substitutions from the default kanji to the `.hojo` form †. | yes |
| `hwid` | Half Widths | Glyphs ending in `.half`, except those of the Indic scripts (`half`). | Single substitutions to the half-width forms, plus space replaced by enspace. | yes |
| `ital` | Italics | Glyphs ending in `.italic`. | Single substitutions from the base glyph to the `.italic` form †. | yes |
| `pkna` | Proportional Kana | Katakana or Hiragana glyphs ending in `.proportional`. | Single substitutions from the kana to the `.proportional` form †. | yes |
| `pwid` | Proportional Widths | Glyphs ending in `.proportional`. | Single substitutions from the base glyph to the `.proportional` form †. | yes |
| `qwid` | Quarter Widths | Glyphs ending in `.qartwidth` (the handbook's spelling; whether `.quartwidth` is also recognised is an open question). | Single substitutions from the base glyph to the quarter-width form †. | yes |
| `ruby` | Ruby Notation Forms | Glyphs ending in `.ruby`. | Single substitutions from the base glyph to the `.ruby` form †. | yes |
| `twid` | Third Widths | Glyphs ending in `.thirdwidth`. | Single substitutions from the base glyph to the third-width form †. | yes |
| `vkna` | Vertical Kana Alternates | Katakana or Hiragana glyphs ending in `.vert`. | Single substitutions from the kana to the `.vert` form †. | yes |
| `vert` | Vertical Alternates | Glyphs ending in `.vert`. | The rules of `vrt2`. The handbook lists `vrt2` only; HarfBuzz and the shapers ported from it turn on `vert` for vertical text and never `vrt2`, so without this feature they keep the horizontal forms. | yes |
| `vrt2` | Vertical Alternates and Rotation | Glyphs ending in `.vert`. | Single substitutions from the base glyph to the `.vert` form †. | yes |
| `abvs` | Above-base Substitutions | Certain pairings of a base with a mark, in the scripts of South Asia. | Ligature rules `sub X M by L;` for each unencoded glyph whose production name (`uni0C950CBF`) spells a letter and a sign with a `_top` anchor; the halant and nukta are left to their own features. The pairing rule is ours. | yes |
| `akhn` | Akhands | South Asian scripts only: a particular group of letters and ligatures (the classic akhand conjuncts). | Ligature rules of consonant, halant, consonant onto the akhand glyph †. | yes |
| `blwf` | Below Base Forms | South Asian scripts: a halant, glyphs suffixed `.below`, and various further glyphs present with them. | Ligature rules of halant plus consonant onto the `.below` form †. | yes |
| `blws` | Below-base Substitutions | South Asian scripts: particular sequences of letters, such as Gujarati glyphs suffixed `.straight`, or specific combinations with halant in Oriya. | The same ligatures as abvs for signs with a `_bottom` anchor, and `sub X-gujarati' [below forms] by X-gujarati.straight;` before the Gujarati rakar and `.below` glyphs. The Oriya combinations are not written. Both rules are ours. | yes |
| `cjct` | Conjunct Forms | Conjunct cluster glyphs in South Asian scripts (ligature names made of consonant names). | Ligature rules from half forms or consonant-halant sequences onto the conjunct †. | yes |
| `half` | Half Forms | Half forms (`k-deva`, `ka-deva.half`, `kHalf-deva`; names ending in `Halfform`), together with the script's halant. | Ligature rules of consonant plus halant onto the half form †. | yes |
| `nukt` | Nukta Forms | Nukta ligatures whose names end in `Nukta` plus the script suffix, provided the nukta-less counterparts exist too. | Ligature rules of consonant plus nukta onto the nukta form †. | yes |
| `pref` | Pre-base Forms | South and Southeast Asian scripts: particular letter combinations that include a halant. | `sub halant-S ra-S by rakar-S;` for a rakar the glyph database files as a spacing mark (Malayalam); blwf forms the other rakars. | yes |
| `pres` | Pre-base Substitutions | South Asian scripts: particular combinations of matras and conjuncts. Width variants of a matra are numbered, e.g. iMatra-deva.01 to iMatra-deva.20. | `sub iMatra-S' [bases] by iMatra-S.NN;` per variant. The reference's Devanagari tutorial says each variant carries an `imatra` anchor matched to the bases' `top` anchors; we pick, per consonant and conjunct, the variant whose anchor lands nearest the base's `top` anchor with the matra set before it (no `top` anchor: the right edge). | yes |
| `psts` | Post-base Substitutions | A halant together with base and matra arrangements that depend on the script, e.g. in Kannada, eMatra-kannada together with glyphs suffixed `.base` and `.base.e`. South Asian scripts only. | With halant-kannada present: `sub X-kannada' [halant-kannada eMatra-kannada] by X-kannada.base;` and, where it exists, `sub X-kannada' eMatra-kannada by X-kannada.base.e;`. The contexts are ours. | yes |
| `rkrf` | Rakar Forms | Devanagari, Gujarati and Malayalam only: rakar ligatures present together with their isolated letters and the halant. | Ligature rules of consonant, halant, ra onto the rakar ligature †. | yes |
| `rphf` | Reph Forms | The trio ra-deva, halant-deva, reph-deva, or its counterpart in another South Asian script. | A ligature rule `sub ra-deva halant-deva by reph-deva;` per script †. | yes |
| `vatu` | Vattu Variants | The rkrf feature contains particular lookups. | `lookup NAME;` for each lookup the font's rkrf entry defines or calls; nothing for an rkrf of plain rules. | yes |
| `ccmp` | Glyph Composition and Decomposition | Many constellations across scripts. Documented example: i and j, their dotless forms idotless and jdotless, and combining marks that sit on top. | For the Latin case, a lookup that swaps the dotted letter for its dotless form when a top mark follows; other scripts add their own lookups, which are not documented. Ours, before it: a letter and its marks become the glyph named after them (`sub a verticallineabovecomb by a_verticallineabovecomb;`), the longest first. The one version 4 source at hand has such a glyph (n_dieresiscomb) and no rule for it. | yes |
| `mark` | Mark to Base Positioning | Base glyphs carry anchors without underscore (top, bottom) and combining marks carry the matching underscore anchors (_top, _bottom). | Built at export only and never listed in the Features tab: mark classes per anchor name and mark-to-base lookups from the anchor positions of each master or instance. Mark glyphs get zero advance width at export. | no (implicit) |
| `mkmk` | Mark to Mark Positioning | Combining marks (U+0300 and above) that carry both an underscore anchor and its plain counterpart (_top and top). | Built at export only and never listed in the Features tab: mark-to-mark lookups from those anchors. | no (implicit) |
| `kern` | Kerning | Kerning values exist in a master (defined in Edit View or the Kerning window). | Built at export per master or instance and never listed in the Features tab: pair positioning rules using group classes named `@MMK_L_<group>` and `@MMK_R_<group>`; glyph pairs before class pairs is the expected order (inferred). | no (implicit) |
| `dist` | Distances | Same data as kerning for scripts that use dist instead of kern; the user cannot steer it. | Built at export like kern and never listed in the Features tab; which scripts are routed to dist is not documented. | no (implicit) |
| `curs` | Cursive Positioning | Glyphs carry `entry` and `exit` anchors. | Built at export and never listed in the Features tab: cursive attachment rules with the entry and exit anchor of each glyph. | no (implicit) |
| `abvm` | Above-base Mark Positioning | Same anchor convention as mark, for glyphs of scripts that use abvm. | Built at export like mark and never listed in the Features tab; the split between mark, abvm and blwm is not documented. | no (implicit) |
| `blwm` | Below-base Mark Positioning | Same anchor convention as mark, for glyphs of scripts that use blwm. | Built at export like mark and never listed in the Features tab; the split between mark, abvm and blwm is not documented. | no (implicit) |

Automatic classes (`autoClass.general`): the reference's menu under + offers `All`, `AllLetters`, `Uppercase`, `Lowercase`,
`ArabicLetters`, `DevaFullforms`, `DevaHalfforms`, `DevaIMatras`, `DevaIMatraRephs`, `DevaIMatraAnusvaras`,
`DevaIMatraRephAnusvaras`, `DevaIMatraCandraBindus`, `CombiningMarks`, `CombiningTopAccents` and `CombiningNonTopAccents`
(observed). GlyphCraft writes them all, `WordLetters` and `InsideWord` of its own (§ 14, "The start and end of a word"), and also `SmallCaps`, `Figures`, `Punctuation` and the letters of one script (`LatinLetters`, `GreekLetters`, `CyrillicLetters`, `ArmenianLetters`, `GeorgianLetters`, `HebrewLetters`, `DevanagariLetters`, `BengaliLetters`, `TamilLetters`, `ThaiLetters`), one glyph name per line in glyph order as the corpus has it. The menu lists those that have glyphs in the font. No source says which glyphs
the reference puts into those after `Lowercase`: the members, listed in `crates/features/src/auto/classes.rs`, are ours, by the
category, script and name of the glyphs. `font.features.addClass` with `automatic` adds one, Update brings it up to date, and
`font.features.listAvailable` gives them as `classes` with the number of glyphs each would hold.

`font.features.languageForms` lists the letters that languages write in another form: the glyphs `locl` is made from
(`X.loclSRB`), those with a name of their own (`idotaccent` for the i of Turkish, the comma-below letters of Romanian) and the
Urdu forms (`X.urdu`). Languages with one glyph stand together. Each form is `own`, `same` (one component in every master, of the
glyph `sameAs`), `empty` in at least one master, or `missing`; the last only for the names built in, since nothing says that a
font wants a `.locl` form it does not have. A form that is left out of exports has `exported: false`.

Languagesystems prefix (`autoFeature.languageSystems`): `languagesystem DFLT dflt;`, then for each
script the `locl` code names, a blank line, the script's `dflt` line and one line per language,
in the order `locl` names them. A Latin font without `locl` gets the `DFLT` line alone. A font
with glyphs of an Indic script the Indic generators serve also gets that script's group, after the
`locl` scripts and in the order its first glyph comes: the newer tag (`dev2`, `bng2`, `gur2`,
`gjr2`, `ory2`, `tml2`, `tel2`, `knd2`, `mlm2`) with its `locl` languages, then the older tag's
`dflt` line (`deva`…). Without them a shaper falls back to `DFLT` and skips its Indic engine, so
none of the Indic features apply. The tag order is that of fontTools' `ot_tags_from_script`; the
reference's own output for Indic fonts is unconfirmed (a guess).

A joining script needs its tag for the same reason: under `DFLT` alone a shaper gives only Arabic
its positional forms. So a font with an `.isol`, `.init`, `.medi`, `.med2`, `.fina`, `.fin2` or `.fin3` form
of a letter gets the group of the letter's script, with its `locl` languages: `syrc`, `nko`,
`mong`, `mand`, `adlm`, `chrs`, `mani`, `ougr`, `phag`, `phlp`, `rohg` or `sogd`. The script is that
of the letter's code point, else the glyph's effective script, else the one its name spells. These
groups and the Indic ones stand in the order of the first glyph that calls for each. Arabic gets no
line. This too is a guess.

Hebrew needs its tag for `GPOS`: a shaper ignores the whole table for Hebrew text when it has no
`hebr` record, so a font with Hebrew letters gets the `hebr` group, with its `locl` languages, in the
same order as the groups above. A letter whose name feature code cannot hold counts too, after the
others, since the generated kerning and marks need no name. The scripts are a table taken from
harfrust's shapers (`crates/features/src/auto/script_names.rs`).

A kerned script gets its tag when the font attaches glyphs: the generated kerning makes a `GPOS`
record for each script it kerns, and a shaper reads the one record of the text's script. GlyphCraft's
compiler puts the marks into that record whether the script is listed or not; other compilers put
them only into the scripts the code lists (`docs/spec/40-compile.md`), and the code may be compiled
with one of those. So a font with marks
or cursive attachment, from anchors or from a `mark`, `mkmk`, `abvm`, `blwm` or `curs` feature
written by hand, gets the group of every script its kerning makes a record for, in the same order as
the groups above: `latn` for a Latin font with pairs and combining marks. A script with two tags has
both lines. The kern writer itself says which scripts these are (`crates/features/src/auto/kerned.rs`):
it runs on the kerning of every master with the `GSUB` of the merged code, which tells the script of
a glyph without a code point (`beh-ar.init`, `a.sc`); when that code does not compile, there are no
such groups. A script no encoded glyph belongs to alone comes last, in tag order. Without kerning, or
without attachment, the prefix stays as in the reference's stored output. This is a guess.

Code written by hand is left as it is; `check.layout.scriptWithoutLanguageSystem` reports a font that
loses marks or kerning by it: one with Hebrew letters that has no `hebr` record, or one whose code
writes rules for a script without listing it. Release in the window with places writes its files from a copy of the
font, to which it gives the automatic prefix when the code lists no language systems.

Figures without a suffix (`autoFeature.onum`, `autoFeature.lnum`): where a font has `.lf` forms, the
drawings say what the plain figures are. When most of them are drawn like the forms of one suffix in
every master, they have that height, and that width too where the widths agree. So a font whose plain
figures are tabular lining ones gets `tnum` and `pnum`, and no `onum` or `lnum`
(`crates/features/src/auto/likeness.rs`). By the same comparison `font.features.listAvailable` leaves
out a feature whose rules all lead to a glyph drawn like the one they take; for features about
spacing another width is enough.

Update's merge rules: manual entries stay as they are; an automatic entry takes its regenerated
code, or is removed when its glyphs are gone; a missing entry is added in the reference's feature
order, unless it is optional (cpsp, the classes); aalt and the Languagesystems prefix are computed
last, from the merged list. The measure against the reference's stored code is
`crates/features/tests/corpus_auto.rs`.

## 9. Text tokens

`{{{token}}}` in supporting text fields is replaced when the field is used (`textToken.*`,
`font.expandTextTokens`).

| Token | Context | Result |
|---|---|---|
| `versionString` | any | application version |
| `buildNumber` | any | application build number |
| key path, e.g. `fullName` | font or instance | property of the font or instance |
| number value name | master or instance | the number value on that master, interpolated for an instance |
| `glyph:path`, e.g. `space:width` | font, master or instance | layer property of the glyph, as in section 3 |

The reference resolves key paths through its scripting API. GlyphCraft defines its own list of
paths (family name, style name, full name, version, designer and the other Font Info fields) and
reports unknown paths; fields that accept tokens are listed in `fontInfo.general.textTokens`.

## 10. Regular expressions

Used where a field has a Regex option (Font View search: `fontView.search.regex`; Find and Replace:
`findReplace.regexMode`).

| Syntax | Meaning | Row |
|---|---|---|
| `.` | any character | `regex.anyCharacter` |
| `[xyz]`, `[^xyz]` | one of / none of | `regex.characterClass` |
| `\d`, `\D` | digit / non-digit | `regex.digit` |
| `\w`, `\W` | letter, digit or underscore / anything else | `regex.wordCharacter` |
| `?`, `*`, `+` | 0-1, 0+, 1+ of the preceding item | `regex.quantifiers` |
| `{n}`, `{n,m}`, `{n,}` | counted repetition | `regex.countedRepetition` |
| `\.` `\?` ... | literal special character | `regex.escape` |
| `( )` with `\1`, `\2` in the replacement | captured parts | `regex.captureReplace` |

Search patterns must match the whole glyph name; find-and-replace patterns match any part of it.
Engine: Rust `regex`; `\N` in replacements is rewritten to `${N}` (`regex.engine`).

## 11. URL scheme

The reference registers a generic and a version-specific scheme with one documented action, `show`.
GlyphCraft proposal (`url.*`, all inferred):

```
glyphcraft://show/?path=/abs/One.glyphcraft&glyph=A&layer=<id>&layer=<id>&glyph=B
                 &path=/abs/Two.glyphs&glyph=Gbreve&production=uni01F4
```

- `path` (absolute, repeatable) starts a file; the `glyph` / `production` entries after it list
  glyphs by name or production name; `layer` entries after a glyph pick layers by ID (a master
  layer's ID is the master ID); no `layer` means the main master's layer.
- Each file is opened unless already open, then gets one new tab with the listed layers in order.
- `url.open` parses and dispatches; `url.show` is the action and can be called directly with a
  structured argument. Values are percent-decoded; unknown glyphs or layers are skipped with a
  warning. URLs never run other commands (`url.safety`).

## 12. Snippets

- Menu behind the snippets button: built-in snippets (including `# Automatic Code`) and one group
  per user file (`fontInfo.featureSnippetsMenu`, `font.features.listSnippets`,
  `font.features.insertSnippet`).
- User files: `FeatureSnippets<NAME>.plist` in the snippet folder (`font.features.showSnippetFolder`);
  content is an array of dictionaries with `title` and `code` (`snippet.fileNaming`,
  `snippet.fileFormat`). GlyphCraft also reads the same structure as TOML (`snippet.nativeFormat`).
- Insertion at the caret, replacing the selection (`snippet.insertion`, inferred).

### Importing a file (ours)

`file.importFeatures` compares a file with the font before it adds anything.

- Code the font has word for word stays out, also in the form an export gives it.
- A feature the font has with other code is added beside it, takes its place or stays out (`onSameTag`). A feature that is turned
  off altogether counts as there, and the file's takes its place. An entry that is off beside one that is on is kept.
- A class with the same glyphs as the font's class of that name is that class. The order counts only for classes the file's
  rules go through one by one (`sub @a by @b`, `sub a from @b`). A class with other glyphs gets a number, takes the place of the
  font's or stays out (`onSameClass`), and `sameClasses` names the glyphs that only one of the two has.
- Lines the compiler can't read come in as they are written. `unread` lists them with their line in the file, or in the
  included file. What the code names and nothing defines is no such line: `missingGlyphs` has the glyphs.

## 13. The feature-file language in brief

Section numbers refer to the AFDKO
specification v1.27.

- **Lexical** (§2): `#` comments; free white space; `;` ends statements; glyph names (63 chars,
  letters, digits, `.`, `_`; development names add `* + - : ^ | ~`); `\name` escapes keywords,
  `\123` is a CID; tags up to four characters; numbers decimal, with octal and hex in name and OS/2
  fields.
- **Classes** (§2.g): `[a b c]`, ranges `[A.sc - Z.sc]`, `[x.01 - x.58]`, named `@name = [...]`,
  nesting, alias `@a = @b;`.
- **Values** (§2.e): value record as one number, `<xPla yPla xAdv yAdv>`, with devices, `<NULL>`,
  or `<NAME>` from `valueRecordDef`; anchors `<anchor x y>`, with `contourpoint`, with devices,
  `<anchor NULL>`, `<anchor NAME>` from `anchorDef`.
- **Files** (§3): `include(path);` anywhere statements are allowed, resolved against UFO folder,
  main file, including file; depth limit 50.
- **Features** (§4): `feature tag { } tag;`; `languagesystem script lang;` at the top (implicit
  `DFLT dflt`); inside a feature `script`, `language [exclude_dflt|include_dflt] [required]`;
  `lookupflag` named or numeric; `lookup name [useExtension] { } name;` inside or outside features
  and `lookup name;` references; `markClass glyphs <anchor> @class;`; `subtable;`.
- **GSUB** (§5): type 1 `sub a by b;` (class forms; `by NULL` deletes); type 2 `sub a by b c;`;
  type 3 `sub a from [..];`; type 4 `sub a b by c;`; types 5/6 by marking input with `'`, with
  `lookup name` references or one in-line single/ligature substitution; `ignore sub`; type 7 via
  `useExtension`; type 8 `rsub`.
- **GPOS** (§6): type 1 `pos a <vr>;`; type 2 `pos a b n;` or with two records, `enum pos`,
  class pairs when any side is a class; type 3 `pos cursive g <entry> <exit>;`; type 4
  `pos base g <anchor> mark @c ...;`; type 5 `pos ligature g ... ligComponent ...;`; type 6
  `pos mark g <anchor> mark @c;`; types 7/8 with marked input, lookup references or in-line
  records, in-line cursive and mark forms; `ignore pos`; type 9 via `useExtension`.
- **Ordering** (§7): lookups in file order, aalt first; rule order matters only in chaining
  lookups; ligatures sorted longest first.
- **Special features** (§8): `aalt` (`feature tag;` references plus explicit rules), `size`
  (`parameters`, `sizemenuname`), `featureNames` in ssXX, `cvParameters` in cvXX.
- **Tables** (§9): BASE, GDEF, head, hhea, name, OS/2, vhea, vmtx, STAT blocks.
- **Anonymous** (§10): `anon tag { raw } tag;` passed through unparsed.
- **Variable** (§2.e.iia onward, Variable Feature Guide): locations `wght=700d, opsz=12u`
  (units `d`, `u`, `n`, optional `+`/`-` nudge), `locationDef ... @name;`, variable values
  `(default loc:value ...)` in value records, anchors and table fields. Feature variations
  (`conditionset`, `variation`) exist only in feaLib and fea-rs.

### Compliance checklist

177 constructs. fea-rs status from its sources and tests: 153 yes, 8 partial, 5 no,
11 unknown. Tick a box when GlyphCraft has a passing test for the construct.

**Lexical structure**

- [ ] `fea.comment` — `#` comments · fea-rs: yes
- [ ] `fea.whitespace` — Free-form white space · fea-rs: yes
- [ ] `fea.keywords` — Global keyword set · fea-rs: yes
- [ ] `fea.statementTerminator` — Semicolon and punctuation · fea-rs: yes
- [ ] `fea.number` — Integer literal · fea-rs: yes
- [ ] `fea.numberRadix` — Octal and hexadecimal numbers · fea-rs: yes
- [ ] `fea.float` — Decimal fractions · fea-rs: yes
- [ ] `fea.metric` — Metric value · fea-rs: yes
- [ ] `fea.glyphName` — Production glyph names · fea-rs: yes
- [ ] `fea.glyphNameDevelopment` — Development glyph names · fea-rs: yes
- [ ] `fea.glyphNameEscape` — Backslash-escaped glyph names · fea-rs: yes
- [ ] `fea.glyphNameVsRange` — Hyphenated name or range · fea-rs: yes
- [ ] `fea.cid` — CID glyph references · fea-rs: yes
- [ ] `fea.tag` — Bare tags · fea-rs: yes
- [ ] `fea.tagQuoted` — Quoted tags · fea-rs: unknown
- [ ] `fea.tagDefaults` — DFLT and dflt · fea-rs: yes
- [ ] `fea.lookupLabel` — Lookup block labels · fea-rs: yes

**Glyph classes**

- [ ] `fea.glyphClass` — Bracketed glyph class · fea-rs: yes
- [ ] `fea.glyphRange.letter` — Letter ranges · fea-rs: yes
- [ ] `fea.glyphRange.numeric` — Numeric ranges · fea-rs: partial
- [ ] `fea.glyphRange.cid` — CID ranges · fea-rs: yes
- [ ] `fea.glyphRange.missingMembers` — Ranges skip missing glyphs · fea-rs: unknown
- [ ] `fea.namedGlyphClass` — Named glyph class definition · fea-rs: yes
- [ ] `fea.namedGlyphClass.nesting` — Classes inside classes · fea-rs: yes
- [ ] `fea.namedGlyphClass.alias` — Class alias without brackets · fea-rs: yes
- [ ] `fea.classSharing` — Shared coverage and class definitions · fea-rs: unknown

**Value records, anchors and devices**

- [ ] `fea.valueRecord.single` — Value record format A · fea-rs: yes
- [ ] `fea.valueRecord.verticalSingle` — Single value in vertical features · fea-rs: yes
- [ ] `fea.valueRecord.four` — Value record format C · fea-rs: yes
- [ ] `fea.valueRecord.device` — Value record with device tables · fea-rs: yes
- [ ] `fea.valueRecord.null` — Null value record · fea-rs: yes
- [ ] `fea.valueRecord.named` — Named value record reference · fea-rs: yes
- [ ] `fea.valueRecordDef` — valueRecordDef statement · fea-rs: yes
- [ ] `fea.device` — Device table · fea-rs: yes
- [ ] `fea.device.null` — Null device · fea-rs: yes
- [ ] `fea.contourPoint` — Contour point reference · fea-rs: yes
- [ ] `fea.anchor.coordinates` — Anchor format A · fea-rs: yes
- [ ] `fea.anchor.contourPoint` — Anchor format B · fea-rs: yes
- [ ] `fea.anchor.device` — Anchor format C · fea-rs: yes
- [ ] `fea.anchor.null` — Null anchor · fea-rs: yes
- [ ] `fea.anchor.named` — Named anchor reference · fea-rs: yes
- [ ] `fea.anchorDef` — anchorDef statement · fea-rs: yes

**Including files**

- [ ] `fea.include` — include directive · fea-rs: yes
- [ ] `fea.include.contexts` — Where include is allowed · fea-rs: yes
- [ ] `fea.include.resolution` — Relative path resolution · fea-rs: yes
- [ ] `fea.include.depth` — Include depth limit · fea-rs: yes

**Features, language systems and lookups**

- [ ] `fea.featureBlock` — feature block · fea-rs: yes
- [ ] `fea.rule.autoType` — Lookup type inferred from rule shape · fea-rs: yes
- [ ] `fea.lookup.implicit` — Implicit lookups from runs of rules · fea-rs: yes
- [ ] `fea.languagesystem` — languagesystem statement · fea-rs: yes
- [ ] `fea.languagesystem.default` — Implicit DFLT dflt · fea-rs: yes
- [ ] `fea.languagesystem.order` — Ordering of languagesystem statements · fea-rs: yes
- [ ] `fea.script` — script statement · fea-rs: yes
- [ ] `fea.language` — language statement · fea-rs: yes
- [ ] `fea.language.defaultInheritance` — Two levels of default lookups · fea-rs: yes
- [ ] `fea.language.excludeDflt` — exclude_dflt · fea-rs: yes
- [ ] `fea.language.includeDflt` — include_dflt · fea-rs: yes
- [ ] `fea.language.deprecatedKeywords` — excludeDFLT and includeDFLT · fea-rs: yes
- [ ] `fea.language.required` — required · fea-rs: yes
- [ ] `fea.parameters` — parameters statement · fea-rs: yes
- [ ] `fea.lookupflag.named` — lookupflag with named flags · fea-rs: yes
- [ ] `fea.lookupflag.markAttachmentType` — MarkAttachmentType · fea-rs: yes
- [ ] `fea.lookupflag.useMarkFilteringSet` — UseMarkFilteringSet · fea-rs: yes
- [ ] `fea.lookupflag.numeric` — lookupflag with a number · fea-rs: yes
- [ ] `fea.lookupflag.scope` — Lifetime of the lookup flag · fea-rs: yes
- [ ] `fea.lookupBlock` — Named lookup block · fea-rs: yes
- [ ] `fea.lookupBlock.standalone` — Standalone lookups · fea-rs: yes
- [ ] `fea.lookupBlock.useExtension` — useExtension on a lookup · fea-rs: yes
- [ ] `fea.lookupReference` — Lookup reference statement · fea-rs: yes
- [ ] `fea.markClass` — markClass statement · fea-rs: yes
- [ ] `fea.markClass.rules` — Mark class restrictions · fea-rs: yes
- [ ] `fea.markClass.gdefInference` — GDEF built from mark classes · fea-rs: yes
- [ ] `fea.subtable` — subtable statement · fea-rs: yes

**GSUB rules**

- [ ] `fea.gsub1.glyphByGlyph` — Single substitution, glyph by glyph · fea-rs: yes
- [ ] `fea.gsub1.classByGlyph` — Single substitution, class by glyph · fea-rs: yes
- [ ] `fea.gsub1.classByClass` — Single substitution, class by class · fea-rs: yes
- [ ] `fea.gsub1.null` — Deleting a glyph · fea-rs: yes
- [ ] `fea.gsub2.multiple` — Multiple substitution · fea-rs: yes
- [ ] `fea.gsub3.alternate` — Alternate substitution · fea-rs: yes
- [ ] `fea.gsub4.ligature` — Ligature substitution · fea-rs: yes
- [ ] `fea.gsub4.classEnumeration` — Classes in ligature sequences · fea-rs: yes
- [ ] `fea.gsub4.sorting` — Automatic ligature ordering · fea-rs: yes
- [ ] `fea.gsub5.contextual` — Contextual substitution · fea-rs: yes
- [ ] `fea.gsub6.marking` — Chaining context and marked input · fea-rs: yes
- [ ] `fea.gsub6.lookupReferences` — Explicit lookups at input positions · fea-rs: yes
- [ ] `fea.gsub6.inlineSingle` — In-line single substitution in context · fea-rs: yes
- [ ] `fea.gsub6.inlineLigature` — In-line ligature substitution in context · fea-rs: yes
- [ ] `fea.gsub6.ignore` — ignore substitute · fea-rs: yes
- [ ] `fea.gsub6.ignoreList` — Comma-separated ignore sequences · fea-rs: yes
- [ ] `fea.gsub7.extension` — Extension substitution · fea-rs: yes
- [ ] `fea.gsub8.reverse` — Reverse chaining single substitution · fea-rs: yes
- [ ] `fea.gsub8.null` — Reverse substitution by NULL · fea-rs: no

**GPOS rules**

- [ ] `fea.gpos1.single` — Single adjustment · fea-rs: yes
- [ ] `fea.gpos2.formatA` — Pair adjustment with two value records · fea-rs: yes
- [ ] `fea.gpos2.formatB` — Pair adjustment, kerning form · fea-rs: yes
- [ ] `fea.gpos2.classVsSpecific` — Class pairs versus glyph pairs · fea-rs: yes
- [ ] `fea.gpos2.enum` — enum pos · fea-rs: yes
- [ ] `fea.gpos2.conflicts` — Duplicate glyph pairs · fea-rs: yes
- [ ] `fea.gpos2.subtableBreaks` — Class kerning subtables · fea-rs: yes
- [ ] `fea.gpos3.cursive` — Cursive attachment · fea-rs: yes
- [ ] `fea.gpos4.markToBase` — Mark-to-base attachment · fea-rs: yes
- [ ] `fea.gpos5.markToLigature` — Mark-to-ligature attachment · fea-rs: yes
- [ ] `fea.gpos5.nullComponent` — Component without marks · fea-rs: yes
- [ ] `fea.gpos6.markToMark` — Mark-to-mark attachment · fea-rs: yes
- [ ] `fea.gpos7.contextual` — Contextual positioning · fea-rs: yes
- [ ] `fea.gpos8.marking` — Chaining positioning context · fea-rs: yes
- [ ] `fea.gpos8.lookupReferences` — Explicit lookups in positioning context · fea-rs: yes
- [ ] `fea.gpos8.inlineSingle` — In-line value records in context · fea-rs: yes
- [ ] `fea.gpos8.pairShorthand` — Contextual kern pair shorthand · fea-rs: yes
- [ ] `fea.gpos8.inlineCursive` — In-line cursive rule in context · fea-rs: no
- [ ] `fea.gpos8.inlineMark` — In-line mark attachment in context · fea-rs: no
- [ ] `fea.gpos8.ignore` — ignore position · fea-rs: yes
- [ ] `fea.gpos9.extension` — Extension positioning · fea-rs: yes

**Ordering**

- [ ] `fea.order.lookups` — Lookup order follows the file · fea-rs: yes
- [ ] `fea.order.aaltFirst` — aalt lookups come first · fea-rs: yes
- [ ] `fea.order.rules` — Rule order inside a lookup · fea-rs: yes
- [ ] `fea.order.subtables` — Subtable order · fea-rs: unknown

**Specially handled features**

- [ ] `fea.aalt.featureReference` — aalt built from other features · fea-rs: yes
- [ ] `fea.aalt.extraRules` — Explicit rules in aalt · fea-rs: yes
- [ ] `fea.aalt.grouping` — aalt output shape · fea-rs: yes
- [ ] `fea.aalt.restrictions` — What aalt may not contain · fea-rs: yes
- [ ] `fea.size.parameters` — size feature parameters · fea-rs: yes
- [ ] `fea.size.sizemenuname` — sizemenuname · fea-rs: yes
- [ ] `fea.size.restrictions` — size feature restrictions · fea-rs: yes
- [ ] `fea.featureNames` — featureNames block · fea-rs: yes
- [ ] `fea.cvParameters` — cvParameters block · fea-rs: yes
- [ ] `fea.cvParameters.character` — Character entries · fea-rs: yes

**Table blocks**

- [ ] `fea.table.block` — table block · fea-rs: yes
- [ ] `fea.table.base.tagList` — BASE BaseTagList · fea-rs: yes
- [ ] `fea.table.base.scriptList` — BASE BaseScriptList · fea-rs: yes
- [ ] `fea.table.base.minMax` — BASE MinMax · fea-rs: partial
- [ ] `fea.table.gdef.glyphClassDef` — GDEF GlyphClassDef · fea-rs: yes
- [ ] `fea.table.gdef.attach` — GDEF Attach · fea-rs: yes
- [ ] `fea.table.gdef.ligatureCaretByPos` — GDEF LigatureCaretByPos · fea-rs: yes
- [ ] `fea.table.gdef.ligatureCaretByIndex` — GDEF LigatureCaretByIndex · fea-rs: yes
- [ ] `fea.table.gdef.ligatureCaretByDev` — GDEF LigatureCaretByDev · fea-rs: no
- [ ] `fea.table.gdef.derivedClasses` — GDEF mark attachment classes and mark sets · fea-rs: yes
- [ ] `fea.table.head.fontRevision` — head FontRevision · fea-rs: yes
- [ ] `fea.table.hhea` — hhea fields · fea-rs: partial
- [ ] `fea.table.name.nameid` — name table records · fea-rs: yes
- [ ] `fea.table.name.reserved` — Reserved name IDs · fea-rs: unknown
- [ ] `fea.table.name.strings` — Name string syntax · fea-rs: yes
- [ ] `fea.table.os2.fsType` — OS/2 FSType · fea-rs: yes
- [ ] `fea.table.os2.panose` — OS/2 Panose · fea-rs: yes
- [ ] `fea.table.os2.unicodeRange` — OS/2 UnicodeRange · fea-rs: yes
- [ ] `fea.table.os2.codePageRange` — OS/2 CodePageRange · fea-rs: yes
- [ ] `fea.table.os2.typoMetrics` — OS/2 typo metrics · fea-rs: yes
- [ ] `fea.table.os2.winMetrics` — OS/2 win metrics · fea-rs: yes
- [ ] `fea.table.os2.heights` — OS/2 XHeight and CapHeight · fea-rs: yes
- [ ] `fea.table.os2.classes` — OS/2 WeightClass, WidthClass, FamilyClass · fea-rs: yes
- [ ] `fea.table.os2.vendor` — OS/2 Vendor · fea-rs: yes
- [ ] `fea.table.os2.opticalSize` — OS/2 LowerOpSize and UpperOpSize · fea-rs: yes
- [ ] `fea.table.os2.scriptAndStrikeout` — OS/2 subscript, superscript and strikeout · fea-rs: no
- [ ] `fea.table.vhea` — vhea fields · fea-rs: partial
- [ ] `fea.table.vmtx` — vmtx overrides · fea-rs: yes
- [ ] `fea.table.stat.elidedFallbackName` — STAT ElidedFallbackName · fea-rs: yes
- [ ] `fea.table.stat.designAxis` — STAT DesignAxis · fea-rs: yes
- [ ] `fea.table.stat.axisValue` — STAT AxisValue · fea-rs: yes
- [ ] `fea.table.stat.locationFormats` — STAT location statements · fea-rs: yes
- [ ] `fea.anonymous` — Anonymous data block · fea-rs: partial
- [ ] `fea.legacy.except` — Legacy except clause · fea-rs: no
- [ ] `fea.legacy.bareValueRecord` — Legacy unbracketed value record · fea-rs: unknown

**Variable-font extensions**

- [ ] `fea.var.location` — Location literal · fea-rs: yes
- [ ] `fea.var.locationUnits` — Axis value units · fea-rs: partial
- [ ] `fea.var.locationNudge` — Smallest step above or below · fea-rs: no
- [ ] `fea.var.locationDef` — Named locations · fea-rs: no
- [ ] `fea.var.scalar` — Variable single value · fea-rs: yes
- [ ] `fea.var.valueRecordPerMetric` — Four-value record with variable members · fea-rs: yes
- [ ] `fea.var.valueRecordPerLocation` — Whole records per location · fea-rs: no
- [ ] `fea.var.valueRecordDef` — Variable named value records · fea-rs: yes
- [ ] `fea.var.anchorPerMetric` — Anchor with variable coordinates · fea-rs: yes
- [ ] `fea.var.anchorPerLocation` — Anchor pairs per location · fea-rs: no
- [ ] `fea.var.anchorDef` — Variable named anchors · fea-rs: partial
- [ ] `fea.var.tableValues` — Variable table fields · fea-rs: partial
- [ ] `fea.var.conditionset` — conditionset block · fea-rs: yes
- [ ] `fea.var.variation` — variation block · fea-rs: yes
- [ ] `fea.var.variationNull` — variation with NULL · fea-rs: yes

### Where fea-rs falls short of the specification

| Row | fea-rs | Detail |
|---|---|---|
| `fea.gsub8.null` | no | rsub_null is an expected parse error, as in feaLib; GlyphCraft's message says why |
| `fea.table.base.minMax` | partial | the extents are written, the per-feature ones dropped |
| `fea.table.gdef.ligatureCaretByDev` | no | the statement is parsed and discarded |
| `fea.table.hhea` | partial | CaretOffset, Ascender, Descender and LineGap only; the caret slope keywords are not in its grammar |
| `fea.table.os2.scriptAndStrikeout` | no | these keywords do not appear in its grammar |
| `fea.table.vhea` | partial | the three VertTypo fields; caret fields unknown |
| `fea.anonymous` | partial | the block is parsed and skipped, spec10 test; handing the content to a caller is not shown |
| `fea.legacy.except` | no | no such keyword |
| `fea.gpos8.inlineCursive` | no | a parse error; feaLib refuses it too |
| `fea.gpos8.inlineMark` | no | a parse error; feaLib refuses it too |
| `fea.var.locationUnits` | partial | the unit suffix is optional and described as experimental; how a value without unit is read is for the caller's variation info to decide |
| `fea.var.locationDef` | no | keyword not present |
| `fea.var.locationNudge` | no | a parse error |
| `fea.var.valueRecordPerLocation`, `fea.var.anchorPerLocation` | no | a parse error |
| `fea.glyphRange.numeric` | partial | the last member of the range is left out; GlyphCraft writes the members out |
| `fea.var.anchorDef` | partial | parsed; a variable coordinate panics where the anchor is used; GlyphCraft writes the anchor out there |
| `fea.var.tableValues` | partial | parsed; the validator rejects variable metrics in several table blocks as not yet supported |

GlyphCraft compiles what the table lists from `fea.table.*` down to `fea.legacy.except`:
`crates/fea/src/lift.rs` takes those statements out of the code before fea-rs parses it (keeping
message positions) and applies them to what fea-rs builds, and `base.rs` adds the per-feature
extents of `BASE`. An in-line contextual mark or cursive rule becomes a named lookup holding
the attachment without its context, written before the enclosing feature or lookup block with
that block's `lookupflag`, and a chaining rule applying it at the marked mark classes (merged
into one input class) or the marked cursive glyph. Its `GPOS` is byte-identical to the same rule
written by hand that way, which feaLib compiles to the same tables. A mark class or glyph class
defined inside the enclosing block, after its start, is not visible to that lookup. Measured against makeotf (the caret slope, `OS/2` and `except` statements) and
feaLib (`MinMax` extents); `LigatureCaretByDev` and per-feature extents exist in neither.

Rules that contradict each other (`crates/fea/src/conflicts.rs`, P12.tests.11): fea-rs keeps one
value for each glyph, pair, or base glyph and mark class of a lookup and drops the other without a
message (the later one counts; of two glyph pairs the earlier one). AFDKO reports such code as
warnings or errors and feaLib as errors; here it is a warning at the rule that takes the other's
place, or at the pair that is not used. A rule that repeats a result is not reported, nor is an
`enum` rule after its exceptions. Glyphs in two `MarkAttachmentType` classes are an error.

What fea-rs cannot be given as written is rewritten first. It follows `include` only outside every
block and directly in a feature block, so `splice.rs` puts the code of any other include (in a
lookup, table, `featureNames`, `cvParameters` or `AxisValue` block, or a name group) in the
statement's place; messages still name the included file and the place in it, and the include
limits hold. It knows a glyph by one name, so `splice.rs` writes the CIDs of a CID-keyed font as
glyph names and `alias.rs` replaces a production name by its glyph's own name, which wins when it
is also another glyph's production name. `lift.rs` writes `fsType` and octal or hexadecimal
`FSType` numbers as fea-rs reads them.

`fea.var.locationDef` and `fea.var.tableValues` are compiled the same way (H.fea.1): `lift.rs` reads the `locationDef`
names and writes each `@name:` as its location, and takes the variable values of the table blocks
out of the code; `var_values.rs` resolves them with the font's variation info. Fields of `hhea`,
`vhea` and `OS/2` give their default to the table and their deltas to `MVAR`; ligature carets and
`BASE` coordinates become format 3 values with variation indices into `GDEF`'s and `BASE`'s item
variation stores. The `vmtx` overrides (H4.fea.1) replace the glyph's vertical advance or origin
in `vmtx`, `VORG`, the vertical phantom points and `VVAR` (`docs/spec/40-compile.md` § variable
fonts). A static master or instance export reads each value at its own location.

The rest of the standard variable syntax (P12.layout.1). `lift.rs` first rewrites the variable
values outside table blocks: a record or anchor given per location becomes a variable value per
component, and a nudged coordinate the normalised one it stands for. A static font of a design
with axes gets each value's number at its own location instead, as the variable font interpolates
and rounds it, so no device table or variation store is written. Its `conditionset` and
`variation` blocks go through fea-rs with the design's axes, and `feature_variations.rs` then
gives each feature the lookups of the first record whose conditions hold at the location and
takes the feature variations out. `font.features.compile` and `font.features.check` read the code
the same way at the master or instance they check. A font without axes refuses variable values
and condition sets.

Glyphs extensions fea-rs lacks, to be handled by GlyphCraft's lowering step or contributed
upstream: `delete`, `standalone`, optional lookup end name, empty `lookupflag;`, `#ifdef`,
`condition`, the `(axis:coord) value` positioning form, glyph property tokens, and predicates
beyond `name`.

**Warnings** (§4.b, §6.b.iii and the table blocks). Beyond the compiler library's messages,
GlyphCraft warns of a `languagesystem` statement after a feature block, of `excludeDFLT` and
`includeDFLT`, of a `FontRevision` with fewer than three decimals and of a class pair an earlier
subtable of its lookup shadows. `features lint --warnings all` also notes contextual and `ignore`
rules that can never match. None of these changes a table.

## 14. Rules as data

Our own design; no reference app documents it. The code stays the only store of the rules: they are
read from it and written into it, so features made by hand, in another app and in the window are the
same thing. Code: `crates/features/src/rules/`.

### Reading (`font.features.rules`)

- Every rule of the prefixes and features, in the order they are compiled in, by pages of at most
  1,000 rules. A font's code is read up to 300,000 rules (`truncated` says that there are more).
- The stored code is read, not the assembled one: places are byte ranges of an entry's code, lines
  and columns count from 1. Included files are not read; the `include` statement is a `text` rule.
- With `included` each file is read in the place of its statement, found as the compiler finds it.
  Rules of an entry that holds text of files are `included` and not `editable`; their places count
  in the longer text. The reply lists the `files`, and for a `feature` the `file` with its block and
  its `code`. A file that can't be read refuses the query. The files themselves are never written.
- `kind`: `single`, `ligature`, `multiple`, `alternates`, `delete`, `contextual` (with `change`,
  what it does to its letters), `exception` (`ignore`), `position` (with `position`, what it moves),
  `lookup` (runs a named lookup) and `text` (not understood).
- `before`, `input`, `after`, `results`: each letter as written, the class when a class was written,
  and its glyphs. `complete` is false when part of a set could not be read: an unknown class, a glyph
  number, a set past the limits.
- `feature`, `lookup`, `script`, `languages`, `flags`, `condition`, `build`: what holds at the rule's
  place. A lookup in a prefix has no feature; `usedIn` lists the features that run it.
- `origin`: `generated` in an automatic entry, `app` between the marks below, else `hand`.
- `name` and `active`: see "Names" and "Rules that are off" below.
- `fits` says that three columns can show the rule: one glyph changes into one other, there is at most
  one place on each side and at least one, and no lookup runs. `form` is then `between`, `after` (only
  `before` is given) or `before` (only `after` is given). The `text` of a rule that does not fit is
  given up to 20,000 characters, of others up to 2,000.
- With `columns`, each place has its `members` as they are written (glyphs, classes, conditions), each
  with its glyphs and whether glyphs added later can join it (`live`), and each rule has `taken`.
- Not covered: kerning, marks and alternate layers, which become lookups when the font is built and
  stand in no entry (`font.features.expandCode` with `includeImplicit` shows what of them is code).

**Ids.** An id comes from the words of the rule, its feature, lookup, script, languages and
condition. It stays the same when other code changes or rules change places, and is another one when
the rule changes. An id that no longer exists names a rule that was changed or taken out. Equal rules
at places that hold the same are numbered in text order.

**Marks.** Rules made by the app stand between two comments in the same block:

```
# GlyphCraft rules: Features
sub f_f_i by f_f_i.swsh;
# GlyphCraft rules end
```

The name behind the colon is their maker, the part of the app they were made in. A mark without its
end marks nothing.

**Names.** `# GlyphCraft rule: Short f` right above a rule is its name, at most 100 characters. A rule
by hand can have one too. The comment moves, is copied and is taken out with the rule.

**Rules that are off** stand where they stood, each line behind a mark. For a compiler, in an exported
source too, they are comments:

```
# GlyphCraft off: sub f' [quoteright quotedblright] by f.short;
```

The app reads such a rule like the others, with its place, its name and its id, and its letters follow
a rename. Switching it on takes the marks out, and the code is byte for byte what it was. Where another rule or other
code stands behind the rule on its line, the first mark is `# GlyphCraft off, joined:`, and a line
break is put behind the rule, which goes again with the mark. A rule that is off takes no letters, and
an exception that is off keeps none.

### Never used (`taken`)

`by` lists the glyphs of a rule that an earlier rule of the feature takes: wherever the rule fits with
that glyph, the earlier one fits too. `neverUsed` says that this holds for every glyph of one column.

- In one lookup the first rule that fits wins, exceptions included.
- A rule in an earlier lookup counts when it surely puts another glyph there: it is for the same
  language, condition and build, its lookup flags see the same neighbors, and no lookup up to the
  rule's own gives the glyph or its neighbors again.
- `known: false`, with `why`, when an earlier rule may take everything and one of these does not hold,
  when the feature runs lookups that stand elsewhere, when glyphs can't be read, and for rules of
  another shape than one changing glyph with at most one place on each side.
- Not found: several rules that take a rule only together, each a part of its left and a part of its
  right glyphs. Rules of other features are not looked at, since a user can turn those off.
- The work grows with the glyphs of a rule, not with the pairs of them. A feature with more than 4,000
  rules gets no answer.

### The start and end of a word

`"<start>"` in `before` and `"<end>"` in `after`, alone or in one list with glyphs. Feature code has no
sign for the end of a text, so the rule is written the other way round, as a lookup of its own:

```
lookup wordEdge1 {
    lookupflag IgnoreMarks;
    sub f' [b h k l] by f.short;
    ignore sub f' @WordLetters, f' @InsideWord @WordLetters;
    sub f' by f.short;
    lookupflag 0;
} wordEdge1;
```

- It reads back as one rule. A block that was changed by hand to say something else reads as the single
  rules in it.
- **What counts as a letter.** `@WordLetters`: the letters of every script and the figures, without
  raised figures and fractions. `@InsideWord`: the same with the apostrophe (`'`, `’`) and the middle dot
  (`·`), which belong to a word between two letters. So `f1` and `don’t` are one word, the s of `dogs’`
  ends one, and a hyphen, a period, a space and every other sign ends a word. Marks are passed over,
  unless the rule names one.
- The two are automatic classes. The command adds those the font lacks in the same undo step, and
  Update keeps them up to date. A class of that name made by hand is left as it is and counts.
- **Order.** `ignore` ends the search of its whole lookup. In a shared lookup it would keep the letter
  from every rule below, therefore the lookup of its own. Rules below it see the text as it left it, and
  rules on its two sides are no longer in one lookup: a new one goes behind the rules an exception
  above it is for, and `warnings` names those that a `below` parts from their exception.
- **Exceptions** of the shared lookup do not hold for such a rule, and `warnings` names them when they
  keep a letter it changes.
- An exception can't have it, and it can't stand in a named lookup.

### Writing (`font.features.addRule`, `setRule`, `duplicateRule`, `moveRule`, `removeRules`, `holdException`)

Each command changes one stretch of one entry, one undo step; every other byte stays as it is.

- **Letters** are given as a glyph name, `"@Class"`, a condition such as `"$[category == \"Number\"]"` or a
  list of them. Substitutions of every kind
  can be written, with letters before and after, and exceptions. Moving and spacing rules can be
  read, moved and taken out, not yet changed; so can rules that run named lookups on their letters,
  of which `before` and `after` can be changed.
- **Groups that new glyphs join.** A condition or an automatic class. A kerning group is
  `$[rightKerningGroup == "O"]` beside the glyph on its right and `leftKerningGroup` beside the one on
  its left. `font.features.addClass` with `rules` writes a smart filter as such a class; a later change
  of the filter does not change the class. Beside other letters, none of them is taken for the letters
  that change or their results, unless all become one glyph: the two sides must stay equally long.
- **A name alone** is written without a check, so rules in broken code can be named.
- **Duplicate** writes the rule once more right below itself, with its name, and off when it is off.
- **Several edits in one undo step**, such as a class and the rule that uses it: `command.batch`.
- **A new rule** goes between the marks of its maker, in the entry of its feature, which is made
  when the font has none. Rules that look at neighbors go before the first rule of their language,
  others behind its last one: a general rule that comes first takes the letter away from the rule
  that needs it. Within a block: exceptions, contextual rules, ligatures, then `multiple` and
  `delete`, `single`, `alternates`; more letters first. A rule for a language goes to the rules of
  that language, which are started behind those of its script when there are none.
- An exception keeps its letters from the replacements the app writes for the same place, whichever
  is made first; see "Exceptions" below. To except a letter from one certain rule, put it `above`
  that rule.
- Rules of a language are written behind the rules for all languages and run after them.
- Where lookup flags are in force, a block turns them off for its rules and on again behind them.
- **Taking out** a rule takes its line when nothing else stands on it. The marks go with the last
  rule between them, and a feature entry that held nothing but rules of the app goes with its last.
- **Moving** is for two rules at places that hold the same.
- **The check.** The code is compiled for the first master, and for the variable font when the entry
  has code for it, before the font changes. An error refuses the edit; the message names the rule and
  quotes the compiler. Where the stored code has errors already, only one in the rule itself does,
  so that broken code can be mended. Warnings about the rule come back in
  `warnings`, for example that another rule for the same letter loses its effect. An entry that is
  turned off is compiled for the check as if it were on. An edit that is taken needs no automatic
  code written: the automatic entries that the edit leaves alone are compiled as an export wrote them
  last for the font, where that is kept, else as they are stored. An error in them refuses nothing:
  the code is compiled again without the lines it is in, at most three times, so that it hides no
  error of the other entries. The compile after the edit reports what is wrong in them. Before an edit
  is refused, the code is compiled with the automatic entries written anew, as an export builds it,
  and only an error found there refuses it: a class of an earlier state of the font may be shorter
  than the one it gets.
- **Generated code** is refused with the reason: Update would write it anew. `takeOver` makes the
  entry one written by hand in the same undo step.

### Exceptions

`ignore sub t' a;` holds only for the contextual rules behind it in its own lookup. A plain
`sub t by t.fina;` begins a lookup of its own and changes every `t`. Marked, `sub t' by t.fina;`
stands in the lookup of the exception and keeps to it.

- **What the app writes.** After each edit, a replacement between the marks of the app is marked and
  stands behind the exception when the first letter it takes is one the exception keeps, and both
  are for the same feature, lookup, languages, flags and condition. A replacement of the app between
  the two that takes or makes the same letters is marked with it. When the exception goes, so do the
  marks.
- **What stays.** A replacement is left as it is when marking it would change what another rule
  does: one in that lookup makes its letters or takes one of them, or a rule by hand for the same
  letters stands between. Exceptions to moving rules (`ignore pos`) are written as given.
- **What is said.** An edit warns, with both rules named, of each replacement at the same place that
  the exception does not reach. That includes a ligature with the letter in second place: an
  exception for `t` does not stop `sub s t by s_t;`, which is found at its `s`.
- **Code by hand** is not rewritten. `font.features.rules` gives an exception that no rule keeps to
  as `idle` with the reason (`why`) and whether it can be mended (`repair`).
- **`font.features.holdException`** mends one: it marks the replacements that change its letters,
  those by hand included, and brings them into its lookup. It refuses where the exception would
  still have no effect.

## Ligatures

A ligature is a glyph and the rule that joins its letters into it. The feature code says what is a
ligature. A glyph that no rule makes is one when generated code would read its name as one.
`glyph.makeLigature`, `glyph.setLigatureFeature` and `glyph.addGlyphs` with `ligatures` write the
rules.

- **The feature** is `liga`, `dlig`, `hlig` or `rlig`. A new ligature goes into `liga`, and a lam
  with an alef into `rlig`, unless another one is asked for. `dlig` and `hlig` are off until
  somebody turns them on.
- **The name** of a new ligature is the plainest one that generated code reads as these letters in
  this feature (`f_f_i`, `t_t.liga`), so that Update writes the same rule again. Where no name does,
  as for letters of two stylistic sets, the name has no dots before the feature's ending and the rule
  is written beside the generated code.
- **The glyph** has the glyphs that show side by side as its components. A ligature among them is one
  component, so `t_t_e.liga` made of `t_t.liga` and `e` has what was drawn in `t_t.liga`; its rule and
  its name go by the letters. The letters stand for a ligature that has nothing to show in some
  master, and where all of them join by their anchors and the ligature has none.
- **A generated entry** that can say the rule is generated again. A feature that has no entry gets a
  generated one.
- **A written entry** gets the rule among those of the app, and the rest of its code stays.
  Generated code is never taken over: a rule it can't say goes into a second, written entry of the
  same feature, behind the generated one.
- **Alternates.** Update puts generated `liga` and `dlig` before the features that make alternates, such
  as `ss01`, so a rule there for alternate letters would never apply. It goes into a written entry
  of the feature behind the one that makes the letters. Where a feature that is on joins the plain
  letters before the alternates are made, no rule can work, and the ligature is refused.
- **Letters that are joined already.** Lookups apply one after the other. Where an earlier one makes
  `t_t` of `t t`, a rule for `t t t` never meets three letters. Such a ligature gets a further rule
  for `t_t t`, behind the one that makes `t_t`. This holds for a new ligature, for one that moves,
  and for the longer ones either of them comes before. In one lookup the longest rule applies, and
  no further one is needed.
- **A rule that is there** for the same letters wins, in whatever feature it stands, and nothing is
  written. Added glyphs whose letters a rule joins already get none either.
- **Moving** a ligature to another feature takes its rules out of the code of the old one, renames
  the glyph where its name decides the feature (`t_t.liga` is `t_t` in `dlig`) and writes the rule
  into the new one as above. A generated entry that is left empty is taken out. A rule in shared or
  included code is not moved, and neither is a ligature that a rule of the same feature makes for
  one language, one script or one kind of build, under a condition or beside certain letters only. Every glyph a rule takes goes
  with it.
- **A feature that is turned off** takes no rule.

## Open questions

Editor
1. Which master does Option-click evaluation of a token use (the first master, the master selected
   in the main window, or all masters)?
   **Decision (M8 planning pass, guess on `token.numberValue.inspect`):** the master of the active
   Edit View tab, else the first master; to check in the reference app (`docs/plans/M8.md` § 8).
2. Does typing into an automatic entry switch it to manual, or is the editor read-only until the
   checkbox is cleared?
   **Decision:** the editor is read-only while Generate Feature Automatically is on, as the handbook
   has the user untick the box before editing; `font.features.setCode` refuses an automatic entry
   (a guess).
3. Which errors carry a Fix, and what do the fixes do?
   **Decision:** three fixes of ours: a glyph name that differs from an existing one only in case,
   a missing semicolon at the end of a statement, and a class used before it is defined (move the
   class entry up). Open for the reference's list (§ 8 of the plan).
4. Can sidebar entries be reordered by dragging, and is there a way to disable an entry without
   deleting it?
   **Partly answered:** the file format stores a `disabled` flag on prefixes, classes and features
   (corpus: 8 disabled entries, all in fixtures); both reference compilers leave disabled entries
   out. Dragging is our guess (`font.features.reorder`), and so is a Disable item in the sidebar's
   context menu (`font.features.setDisabled`, `fontInfo.features.contextMenu`).
5. The built-in snippet list and the location of the snippet folder.
   **Decision:** our own list and folder (guesses on `snippet.builtIn` and
   `font.features.showSnippetFolder`); to check in the reference app.

Tokens
6. Full list of predicate attributes, operators and their spelling variants; precedence of AND and
   OR; whether keywords are case-sensitive.
   **Answered from glyphsLib's `builder/tokens.py` (oracle) and the predicate format the
   reference's scripting layer is built on (Apple's documented predicate format strings):**
   comparators `==` `=` `!=` `<>` `<` `<=` `=<` `>` `>=` `=>` `beginswith` `contains` `endswith`
   `like` `matches` `in` `between`, keywords in any case, `AND`/`&&`, `OR`/`||`, `NOT`/`!`, values
   in double or single quotes, `true`/`yes`/`false`/`no`, integers, bare words. glyphsLib reads
   AND and OR right to left without precedence; GlyphCraft uses NOT before AND before OR with
   parentheses, as the documented predicate format does. Attributes: glyphsLib accepts about 60
   glyph properties; GlyphCraft implements the handbook's table plus `production`,
   `leftKerningGroup`, `rightKerningGroup`, `leftMetricsKey`, `rightMetricsKey`, `unicode`,
   `subCategory`, `export`, `hasComponents`, `hasCorners`, `isSmartGlyph`, and reports others
   by name.
7. Do predicates include non-exporting glyphs, and in which order are results listed?
   **Answered from glyphsLib:** non-exporting glyphs are left out; glyph order.
8. Which glyph property paths exist beyond metrics and anchors; rounding of arithmetic results;
   division by zero.
   **Decision:** only metrics and anchors (a guess). Results are
   rounded half away from zero to an integer, as fea-rs rounds (glyphsLib truncates); division by
   zero is a compile error at the token.
9. May a number-value expression contain a second number value, and may it start with a literal?
   **Answered from glyphsLib and fea-rs:** both accept further number values and literals anywhere
   in the expression; glyphsLib also accepts parentheses, which GlyphCraft accepts too.
10. How do number and glyph property tokens behave in a variable export: variable values, or the
    value of the default master?
   **M9.** fea-rs resolves `$name` to a variable value through its variation-info interface;
    GlyphCraft writes glyph property tokens as variable values itself
    (`token.numberValue.variable`).

Extensions
11. Scope of a `condition`: until the next condition, the end of the feature, or `#endif`? Is
    there a way to return to unconditional rules inside the same block?
   **Decision (M9.11):** glyphsLib's rule: up to the next `condition`, a bare `condition;`
   (which returns to unconditional rules) or the end of the feature block.
12. Coordinate scale of `condition` limits and of `(axis:coord)` locations (internal versus
    external), and whether the upper limit is inclusive.
   **Decision (M9.11):** internal, as the handbook says, mapped to external for the compiler.
   The handbook makes the upper limit strict; a feature-file condition set includes both ends,
   so the variable font applies the rules at the upper limit too (as glyphsLib's conversion
   does) and static targets keep it strict.
13. Are `#else`, nesting or symbols other than VARIABLE accepted?
   **Decision for the static half built in M8:** no; another symbol or `#else` is an error at the
   directive. The rest stays M9 (`featureCode.ifdefOtherSymbols`).
14. Does `standalone` work on lookups in prefixes only as a no-op, and can a standalone lookup be
    called before its definition?
   **Decision:** a no-op in prefixes (handbook); calling a lookup before its definition is an
    error, as in standard syntax. The lowering is in `featureCode.standaloneLowering`.
15. Class-based multiple substitution: exact error when class sizes differ.
   **Answered:** fea-rs's message, mapped to the entry.

Automatic features
16. The exact generated code for every † row, including lookup structure, class names used and the
    languagesystem list.
   **Partly answered from the corpus** (the reference's stored output in 27 sources): case, sups,
    subs, sinf, numr, dnom, tnum, pnum, ssNN, liga, dlig, frac (fallback), ordn, aalt, locl,
    ccmp and the Languagesystems prefix. The other † rows
    carry a guess and a check in `docs/plans/M8.md` § 8.
17. The complete list of automatic classes and of scripts routed to dist, abvm and blwm.
   **Partly answered:** automatic classes in the corpus are Uppercase, Lowercase, AllLetters and
    All (`autoClass.general`); dist, abvm and blwm follow fontc's writers (M5.17, M6.17).
18. Precedence when a ligature qualifies for several ligature features, and how liga's default list
    interacts with `.liga`, `.dlig` suffixes.
   **Decision:** the order liga list or `.liga`, then `.dlig`, then hlig, then rlig, then dlig
   (a guess).
19. Whether `.quartwidth` is recognised besides the handbook's `.qartwidth`.
   **Decision:** both are recognised (a guess).
20. Behaviour of an explicit kern or mark feature without a `# Automatic Code` line.
   **Answered from the oracles** (`implicit.markerMissing`): kern gets the generated code after its
    own; the mark family gets none.
21. How frac is built when numerators and denominators are missing, and which precomposed
    fractions it then uses.
   **Partly answered from the corpus:** ligature rules onto the precomposed fractions the font has
    (`sub one slash four by onequarter;`), from the afrc list and the Unicode vulgar fractions.
   **Decision:** ours add the context the stored rules lack, which make 1¼ of `11/4`.

Other
22. Which text fields expand `{{{...}}}` tokens, and the list of key paths users rely on.
23. Whether regex search is anchored in every field and which regex dialect features beyond the
    documented subset are used in practice (look-around, back-references).
24. Whether the reference URL scheme has actions other than `show`.

Language
25. fea-rs rows marked unknown in the checklist need a test each before they are relied on.
   **Planned:** M8.2 adds one test per such row through the wrapper.
26. AFDKO v1.27 variable syntax (units required, `locationDef`, per-location records) and the
    fea-rs/feaLib syntax differ; decide which GlyphCraft writes and whether it reads both.
   **Answered (open decision D5):** GlyphCraft writes what fea-rs accepts (the feaLib form) when it
    lowers the reference's variable syntax, and reads AFDKO's form where fea-rs does; built in M9.
