# Reusing shapes: components, smart components, corners, caps, segments, brushes, pixels

Source: Glyphs 4 Handbook, chapter "Reusing Shapes" (public web handbook), read 2026-10-07.
Ids in `code` are command, tool, panel or behavior ids. Statements tagged **[stated]** come straight from
the handbook; **[inferred]** are our reading; **[oracle]** come from fontc and fontmake output.

Commands this chapter leans on but which are defined in the Edit View notes (03a/03b):
`component.setTransform`, `component.setBaseGlyph`, `component.editBaseGlyph`, `selection.selectNext`,
`edit.selectAll`, `edit.delete`, `path.alignSelection`, `glyph.setAnchors`, panels `infoBox.component`
and `infoBox.componentGlyphPicker`.

## 1. Data model

What the chapter implies each object must store.

| Object | Fields |
|---|---|
| Component (a shape on a layer, ordered among the layer's shapes) | base glyph name; offset x, y; scale x, y (percent); slant; rotation; automatic alignment setting (per component: off, by layer, forced, horizontal only); locked flag; chosen attachment anchor name (optional); smart values: property name → number |
| Smart glyph | list of properties (name, min, max); per layer and property a pole: `min`, `max` or none |
| Corner component (attached to one node or one extra node) | corner glyph name; scale x, y; alignment mode `left`, `right`, `both`, `none` |
| Cap component (attached to two adjacent nodes of one path) | cap glyph name; Fit flag; scale x, y; alignment mode (stored keys: § 8.5) |
| Segment component (attached to one path segment) | segment glyph name |
| Brush (attached to one path segment) | brush glyph name |
| Font | Disable Automatic Alignment option; `Propagate Anchors` parameter; Grid Spacing |
| Instance | `Keep Overlapping Components` parameter |

Terms: the *base glyph* of a component is the glyph it references. A *composite* (compound) glyph
is one built from components.

Glyph roles are decided by name prefix:

| Prefix | Role | Exported by default |
|---|---|---|
| `_` (any) | part glyph | no |
| `_smart.` , `_part.` | smart glyph | no |
| `_corner.` | corner glyph | no |
| `_cap.` | cap glyph | no |
| `_segment.` | segment glyph | no |
| `_brush.` | brush glyph | no |
| `pixel` (exact name) | pixel shape used by the Pixel tool | not stated |

CJK radical glyphs and Korean base glyphs are also smart glyphs, whatever their names. GlyphCraft
reads these as the glyphs of U+2E80 to U+2FDF and the Hangul Jamo (U+1100 to U+11FF and the extended
blocks A and B), with their suffixed variants.

## 2. Building composites

### 2.1 Automatic composition (`components.autoComposeOnAddGlyph`)

- Adding a glyph that the glyph info database describes as a composite creates it with its
  components already in place, in database order (eacute → e, acutecomb).
- All-or-nothing: if one required component glyph is missing from the font, nothing is inserted
  (`components.autoComposeNeedsAllParts`). For an accented letter GlyphCraft adds the missing components first, empty:
  the accent, the dotless i (ours; `parts` of the answer). It adds none when the glyph data does not know one of them.
- Mark substitution while composing, when the preferred glyph exists in the font and has a drawing. The plain mark stands
  until then. When a form gets its first drawing, in every master the plain mark is drawn in, the letters that have the
  plain mark take the form in the same undo step (ours; `glyphcraft_components::forms`): capitals `.case`, letters with a
  suffix the form with that suffix, i and j the narrow one. Locked letters keep theirs, and so does a letter that is given
  the plain mark again afterwards.
  1. a mark with the same dot suffix as the composite (`agrave.sc` → `gravecomb.sc`)
     (`components.preferMarkWithSameSuffix`);
  2. for uppercase composites, the `.case` mark (`Agrave` → `gravecomb.case`)
     (`components.preferCaseMarksForUppercase`);
  3. for composites based on i or j, a mark ending in `.i` or `.narrow`
     (`components.preferNarrowMarksForIJ`).
- A part is found by its character first, then by its usual names (the database's, `uniXXXX`, the
  production name), whatever the font calls it: in a font with U+0307 as `uni0307`, Ṅ is N and
  `uni0307`, or `uni0307.case` when there is one. A name a person wrote (a glyph data file, a
  recipe, a ligature's name) is the glyph of that name when the font has it (ours).
- i and j themselves compose as `idotless` / `jdotless` plus `dotaccentcomb`
  (`components.ijBuiltFromDotless`).
- An Arabic letter with dots is composed from the letter without them and the dots, in each form: `beh-ar.fina` is
  `behDotless-ar.fina` and `dotbelow-ar`. Unicode has no decomposition for these letters, so they are a list of our own
  (`glyphcraft_components::dotted`), checked against Unicode's joining groups. The shape differs by the form: noon, yeh and qaf stand on
  the shapes of beh and feh where another letter follows. A dot below hah and ain is `dotcenter-ar` in the bowl of the form
  that ends a word when the font has it, else `dotbelow-ar`. A letter drawn with its dots is not taken for the shape of
  another; the missing shape is named and added empty, as the dotless i is. Letters with a hamza, a small tah and other small signs
  are on the list; those whose sign is joined to the letter, such as kaf with a ring, are not.

- Circled numbers (0 to 50) and ready fractions are composed from the figures, which Unicode decomposes only for
  compatibility (`components.figureComposites`, ours). `onehalf` is `one.numr`, `fraction`, `two.dnom`;
  `one_zero.circled` is `_part.circle` with `one.numr` and `zero.numr` scaled into its middle. A numerator takes `.numr`,
  superior or `.sups` figures, a denominator `.dnom`, inferior, `.sinf` or `.subs` figures, a circled number `.numr`,
  superior or plain ones. The circle is `_part.circle`, else the glyph of U+25EF or U+25CB. A missing part, and for a circled number a part without a drawing, leaves
  the glyph empty.

### 2.2 Create Composite (`glyph.createComposite`, `glyph.createCompositeAllMasters`)

- Glyph › Create Composite, Cmd+Ctrl+C. Deletes every path and component on the current layer and
  inserts the database components.
- With Option (Cmd+Ctrl+Alt+C) it does so on all masters of the glyph.
- A letter without components takes the drawn letter of the same shape in another script: Latin o for the
  Cyrillic and the Greek o (`glyphcraft_components::compose::twin_of`; ours).
- In Properties an empty letter says what it can be built from (ours):
  "Build from components", "Build from o" for a letter of the same shape in another script, or "Add acute accent and
  build", which adds the missing base glyphs empty and builds the letter in every master, in one undo step. Where nothing is
  known it says so and leaves "Add Component…". It offers no building while a master has an outline of the letter.
- Components that an accented letter needs and the font lacks are added empty, as in Add Glyphs (ours). A letter with no
  known components, or with one nobody knows, stays as it is and is named in the answer (`notComposed`). When none of the
  letters can be built, a message says so and nothing changes.
- Han characters and Korean syllables are built of components in boxes, in every master: 2.7 (ours).
- Reads: glyph info database, font glyph set. Writes: the layer's shapes.

### 2.3 Add Component (`glyph.addComponent`, `glyph.addComponentAllMasters`)

- Glyph › Add Component, Cmd+Shift+C; Option variant Cmd+Alt+Shift+C adds on all masters.
- Opens `dialog.componentPicker`, which matches by glyph name or Unicode value and is the same picker
  the Text tool uses.
- Each row of the picker shows its glyph at the weight one holds. A glyph without a drawing shows the sign of its
  character pale. `editView.chooseGlyph` takes a `title`: the words of the button that opened the picker.
- The component is appended to the layer's shapes; order matters for alignment (section 5). One that
  alignment leaves in its place (AA-9), such as a second period, begins where the layer ends, and the
  layer grows by its width. Where alignment gives the layer its width, as in a row of forced periods, it
  joins the row with a forced alignment.

### 2.4 Component from Selection (`glyph.componentFromSelection`, `dialog.componentFromSelection`)

- Glyph menu and canvas context menu. Input: selected paths and components on one layer.
- A dialog asks for the new glyph's name, pre-filled with a suggestion; any name is accepted.
  A leading underscore makes the new glyph non-exporting.
- On OK: a glyph with that name is created holding the selected shapes; the selection in the
  original layer is replaced by one component referencing it; the new glyph is appended to the
  current Edit View tab and becomes the active glyph.
- Ours: every master with the same shapes and node types takes part. The dialog names the masters that don't match before OK
  and has a button for the master in use alone; those masters keep their drawing.

### 2.5 Recipes in Add Glyphs

Recipe syntax accepted by Glyph › Add Glyphs (the command belongs to the Font View notes):

| Form | Example | Result |
|---|---|---|
| `component=glyph` | `Delta=increment` | `increment` with one component `Delta` (`components.recipeSingleComponent`) |
| `base+mark=glyph` | `q+tildecomb=qtilde` | components in the written order; marks anchor-aligned to the base (`components.recipeBasePlusMarks`) |
| `base+base=glyph` | `t+s.join=ts` | several base components side by side, for ligatures (`components.recipeMultipleBases`) |

The left side lists components separated by `+`; the right side of `=` is the new glyph's name.

### 2.6 Underscore glyphs (`components.underscoreNameNotExported`)

A glyph named with a leading underscore is non-exporting by default and exists to be used as a
component (for example an `_f.connect` shared by `fl` and `f_f`). The glyph's exports property is
the real switch; the name only sets its default.

### 2.7 Characters and syllables: components in places (ours)

`glyphcraft_components::build` builds glyphs whose parts stand in boxes. It answers three questions apart, so that a new
script needs only a new answer to the first.

1. **What does the glyph consist of?** A *source* answers with a recipe: a layout with a name (or none), and parts. A part has
   - the letter or component it is, and its kin: letters that behave alike in a layout;
   - its places, from the general to the specific: `initial`, `initial/right`, `initial/right/final`, `initial/right/final/ㅏ`;
   - its proposed box, measured in the face box of the source;
   - how it comes about without a drawing: it is drawn; or it is built of parts as a glyph of its own, which all share (ㄲ, ㅐ,
     ㄺ); or its parts stand in the glyph themselves (ㅘ below and at the right).
2. **Which drawing?** The form for the most specific place the font has a drawing for, else for a more general place, else the
   normal drawing. For a part whose parts stand in the glyph themselves, only a form for its place stands for the whole.
3. **Where?** As in a reviewed glyph of the same layout, else in the proposed box, brought to the face box of the font. A drawing
   narrower than 13 % of the em, a single stroke, keeps nearly its thickness. Strokes take 30 % of the scale.

Steps 2 and 3 know no script. `build::sources` lists the sources: `han.rs` and `hangul.rs`.

**Reviewed glyphs.** Of several with the same layout the one with the most similar letters counts: 3 points for the same letter
in a place, 2 for one of its kin; the first of equals. A part takes over how far each side of the box in the reviewed glyph
is from the proposed one: the same letter stands exactly as there, ㄴ in the place of ㄱ is corrected by as much from its own
proposed box, and ㅡ in the place of ㅗ keeps its own height. A reviewed glyph whose components are not those of its recipe gives no places.

**What a form is for** is stored with its glyph, `com.glyphcraft.formFor`: the letter, and the places, of which there can be
several. The name decides only where nothing is stored, and only by the convention of the source: `kiyeokCho-ko`, `aJung-ko` and
`kiyeokJong-ko` are the initial, the vowel and the final; `kiyeokCho-ko.man` is the initial for the place it has in 만. Any other
ending says nothing.

**Adding a form** (`glyph.addForm`). The source says which places a letter stands in and in how many characters each
(`glyph.formPlaces`); the commands and the window know none of them. The new glyph is named after the letter and the place, is
not exported and starts as the letter stands in the glyph it was asked for. A component that showed what the build step chose
before the new form existed shows what it chooses afterwards, in the box it has; a form chosen by hand (`component.setForm`)
and *Reviewed* glyphs stay. A glyph made of parts that all share (ㅔ) gets a form of its own when one of its parts (ㅓ) has one
for the place the glyph is in. `glyph.setFormPlaces` adds and removes places, by the same rule.

**The box of a form.** `formFor` also keeps, per master, the box the form was begun with (`boxes`, in the form's own
coordinates). Building, linking and choosing a form bring that box, not the ink, to the box of the component, so what is drawn
beyond it, such as a longer branch, shows in every syllable. A glyph built of a form keeps the box of its components.
- A master without a box, such as one added later, or a form without any, such as one made in another app, goes by its ink.
- A change of units per em scales the boxes. Transforming the drawing of a form does not move them: it changes what is drawn.
- A reviewed glyph that shows a form is measured by the same box, so its corrections carry over as with the normal drawing.

A letter that a glyph holds twice (the two ㄱ of 곡) is told apart by where its components stand, each going with the part
whose proposed box is nearest, in any order of the shapes.

**What is replaced.** An empty glyph, and one To Review that holds components alone. Reviewed glyphs and those with a path stay
and are named in `kept`. What is built is marked To Review.

**Korean.** A syllable is split by the formula of the Unicode standard (3.12). Six layouts: the vowel at the right, below or on
both sides, each without and with a final. Letters made of two stand side by side in a layout of their own, so a reviewed ㄲ
gives ㄸ its places. The proposed boxes go by the layout, by the kind of letter (ㄱㅋ, ㄴㄷㄹㅌ, ㅁㅂ, ㅍ, ㅅㅈ, ㅇ, ㅊㅎ, two in one)
and by how many strokes a final has one above the other; they were measured in an open-source font. The set *Hangul › Components* lists the 24 letters everything is made of.

## 3. Editing components

### 3.1 Selection

- Click selects (`components.clickSelects`).
- A rubber-band drag with the Select tool ignores components unless Option is held
  (`components.rubberBandIgnoresComponents`).
- Tab / Shift+Tab step to the next / previous component (`components.tabCyclesComponents`).
- Select All is two-stage on layers that contain paths: first press selects paths only, second
  press adds components (`components.selectAllTwoStage`).

### 3.2 Transforming

- Three routes: component Info box fields, bounding box, Palette transformations
  (`components.transformVia`).
- Info box fields (panel `infoBox.component`, 03b): base glyph name, X, Y, horizontal scale %,
  vertical scale %, slant to the right, counter-clockwise rotation, arrow button; plus an anchor
  menu and a Smart badge under the conditions in `components.infoBoxExtraControls`.
- Scale Strokes (ours; `scaleStrokes` of `component.setTransform`, 0 to 100 %, reported by
  `component.describe`): how much of a component's scale the strokes in its base glyph take. At 0, the
  start, they keep their thickness under any scale or slant; at 100 their outline is scaled with the
  component; between, the pen interpolates. Turning and mirroring change no thickness. The canvas, static
  and variable exports, Decompose and Flatten agree. An export writes a component whose strokes are not
  simply scaled as paths. Decomposed, a stroke stays a stroke where a width and a height can say how thick
  it is, else it becomes its outline. The layers of a glyph that are decomposed in one step and are built alike all get
  outlines then, with the same nodes, so that they still interpolate; `warnings` name a layer that is left behind. The value is kept in the component's user data
  (`com.glyphcraft.scaleStrokes`), so every source format saves it.
- Scale Strokes for outlines (ours): a component that states a share under 100 % whose glyph is drawn as closed
  paths without a stroke is drawn along the medial axis (the `medial` crate), upright and level strokes following
  the scale by that share, with the same nodes in the same order. Without a share the outlines are scaled as a
  whole. A stroke that is a path of its own and ends inside another one gets shorter with the scale and keeps ending
  there. Nested components are drawn once, with the whole scale. Where the drawing would bend or cross itself, the
  strokes follow the scale further (`scaleStrokesGot` of `component.describe`). Fonts hold such a component as
  paths; `.glyphs`, UFO and designspace saves keep the component and report it among the losses, for other
  programs scale it as a whole. Smart components are scaled as a whole.
- Move by mouse or arrow keys (`component.move`): 1 unit, Shift 10, Cmd 100
  (`components.arrowKeyIncrements`).
- Auto-aligned components do not move, except the blue single-number case, which moves vertically
  only (rules AA-7, AA-8). In GlyphCraft a drag or an arrow key also moves
  one that nothing but its neighbours places (AA-7).
- Option-drag duplicates (`components.optionDragDuplicates`); Delete removes
  (`components.deleteKeyRemoves`).
- Flipping a component vertically swaps the roles of its top and bottom anchors (rule AP-5).
- The Info box data is a query: `component.describe` returns the component part, `corner.describe` the corner,
  cap, segment component and brush parts, and `smart.describe` the Smart Component rows, the smart handles and
  the Width and Height extents, each for explicit targets (`crates/components/src/describe.rs`).

### 3.3 Swapping the base glyph

Click the glyph name in the component Info box and choose another glyph
(`component.setBaseGlyph`, 03b). What else is preserved is not stated
(`components.swapBaseKeepsPlacement`, inferred).

### 3.4 Navigating between base glyph and composites

- Double-click a component, or press the arrow button of its Info box, to edit the base glyph
  (`component.editBaseGlyph`, 03b; `components.doubleClickOpensBase`). A base glyph that is a letter
  joins the tab text next to the composite and becomes the edited one.
- Our difference from the reference app: in Edit, a mark (other than a
  Spacing Combining one, which has a width of its own in the text) and a glyph that is neither
  exported nor encoded open in place, over the letter that has the component and where it stands.
  A spacing accent (Mark, Spacing) opens in place too. A component of one that is scaled to nothing
  has no place to draw in: its base opens alone (below).
- Corner shapes, stroke ends, segments and brushes open in place too (`cornerComponent.editGlyph`,
  `segmentComponent.editGlyph`, `brush.editGlyph`), over the letter they are attached to. The test is
  the same for the four: every node of the copy lies within a unit of where moving, scaling, turning
  and mirroring alone would put it. One that is cut or stretched to a leaning or curved stem, bent
  along a curve, calculated for its size or not fitted at all opens alone.
- Alone means that the shape is edited as it is drawn, unscaled and unturned, with its origin at the
  node it is attached to. No letter of the text shows; a cross marks the origin, and for corners and
  caps two short pale lines stand for the stem. The text keeps its letters, and the way back is that
  of a shape in place. Which of the two it is, is asked on opening and at each other weight. Only a
  shape whose hint names no node joins the text.
- Context menu "Show all glyphs that use this glyph as a component"
  (`glyph.showGlyphsUsingAsComponent`); headless query `glyph.listComposites`, which with
  `attachments` also lists the glyphs that use the glyph as a corner, cap, segment component or
  brush.

### 3.4a The same change in other glyphs (ours)

`component.sameChange` does to a component in other glyphs what was done to it in one, such as an
accent that sat too high: the difference in position, size, slant, angle and axis values.
`component.sameChangeGlyphs` lists the glyphs that have the component in the same place.

With `members`, the command changes exactly those components, wherever they stand. The panel Used In (20.1.12) calls it
so while its link is on: the members are fixed when the component is first shown, so a long move loses none of them, and
its step is folded into the step of Undo that changed the component.

- The font keeps no time at which a glyph was opened. *Before* goes back through Undo: to where the
  component came into the glyph, or to the last step that changed it in another glyph as well. A
  glyph that has had a part of the change through an earlier Same Change gets only what was done
  since. `undoSteps` says it exactly.
- Without `glyphs`, the glyphs marked Reviewed stay as they are; the changed ones are marked To Review.
- What can't be changed is named in `skipped`. A command that fails changes nothing, and one undo step
  takes all back.

### 3.5 Locking (`component.lock`, `component.unlock`)

Context menu on a component that is not auto-aligned. A locked component cannot be moved
(`components.lockedCannotMove`). The handbook presents locking as the per-component counterpart of
disabling alignment font-wide.

### 3.6 Decomposing

| Command | Scope | Depth | Output |
|---|---|---|---|
| `glyph.decomposeGlyph` (Glyph › Decompose Glyph, Cmd+Shift+D) | all components of the layer | fully recursive | paths and anchors |
| `component.decompose` (context menu Decompose) | selected components only | one level; nested components stay components | not detailed |

Locked components (our rule): one named by its index, or as the selection, is refused with a message. A command given
a whole layer or many glyphs (`glyph.decomposeGlyph`, `glyph.decomposeGlyphForAllMasters`, `component.decompose`
without indices) leaves it as it is and lists it in `skipped`. `component.flatten` follows the same rule. The lock
covers a component on its own layer: inside a base glyph it is decomposed like the others, and one that a one-level
decompose brings onto the layer is unlocked there. Removing a glyph with `components: "decompose"` and exporting
decompose locked components too.

### 3.7 Placeholders

Three error states, each drawn as a placeholder in place of the component:

| State | Condition | Row |
|---|---|---|
| empty base glyph | base glyph exists, its layer has no shapes | `components.placeholderEmptyBase` |
| no base glyph | the referenced glyph name is not in the font | `components.placeholderMissingBase` |
| bad reference | circular: the base glyph contains, at some depth, the glyph holding the component | `components.placeholderCircularReference` |

A placeholder is still clickable, and the Info box shows the referenced glyph name.

### 3.8 Paths and components on one layer

- Any path on the layer turns automatic alignment off (rule AA-2).
- While dragging a node or anchor, nodes inside components appear as snap targets
  (`components.nodesInsideComponentsSnap`).
- `path.alignSelection` with exactly one node and one component selected moves the component so its
  origin sits on the node; the node stays (`components.alignOriginToNode`). Origin = baseline ×
  left sidebearing for italic angle 0, or the base glyph's `origin` anchor when it has one.

## 4. Nested components and anchor propagation

- Components may nest to any depth (`components.nestingAllowed`).
- Circular nesting is an error state (3.7).
- Propagation rules are AP-9 to AP-11 below.
- On an intermediate layer, a component reads its base glyph at the layer's design location (empty
  coordinates taken from its master): the base's intermediate layer at that location with the same
  alternate ranges, under whichever master, else the base interpolated there from its master and
  intermediate layers. Propagation, alignment and derived metrics all read it this way; a pinned
  component or a base layer with the same id comes first, and a base that cannot be interpolated
  there is read at its master layer. Inferred, not stated by the handbook.
  (`components.braceLayersReadBaseAtLocation`)

### Listing the parts (ours)

`glyph.listComponents` lists the glyphs that serve as parts alone (a name with a leading underscore, no code point) by kind: shapes,
serifs, stroke ends, brushes, segments, and parts of characters (an ideograph or its code point in the name, or the script Han).
Order: most useful first, by the number of glyphs that need the part, or by name. A drawn glyph needs the parts it uses, also
through other glyphs; an empty one needs those Create Composite would make it of. Accents and letters used as components are not
listed.

## 5. Automatic alignment: testable rules

Each rule states only what the handbook states. Anything needed for an implementation but missing
is listed under Open questions and cross-referenced as (Q-n).

### 5.1 When alignment applies (AA)

- **AA-1** A layer whose shapes are all components has automatic alignment on by default.
  (`components.autoAlignDefaultOnWhenComponentsOnly`)
- **AA-2** A layer that contains at least one path has automatic alignment off.
  (`components.pathOnLayerDisablesAutoAlign`)
- **AA-3** Context menu Disable Automatic Alignment on an auto-aligned component turns alignment
  off for it; Enable Automatic Alignment on a component turns it back on.
  (`component.disableAutomaticAlignment`, `component.enableAutomaticAlignment`)
- **AA-4** The Font Info › Other option Disable Automatic Alignment turns off both automatic
  component placement and automatic metrics synchronisation for all composites of the font.
  (`components.fontWideDisableAutoAlign`)
- **AA-5** The user setting Disable Automatic Alignment for Imported Files decides the state of
  components in fonts opened from OpenType or UFO files.
  (`components.importedFilesDisableAutoAlignSetting`)
- **AA-6** Display: auto-aligned components are green, manually placed ones gray, and the case of
  AA-8 blue. (`components.autoAlignColors`)
- **AA-7** An auto-aligned component cannot be moved, and position values typed into its Info box
  have no effect. (`components.autoAlignedCannotMove`) GlyphCraft makes one exception: a drag or an
  arrow key on a component that only stands beside other shapes turns its alignment off and moves it, as one undo
  step, on the edited layer, and with Select All Layers on every matching layer. One that an anchor holds
  stays, and one that is alone on its layer moves up and down only (AA-8). Turning, scaling, slanting, mirroring, a new width or height,
  aligning and Transformations are about a point the person chose: a component that alignment would
  put back elsewhere afterwards leaves automatic alignment in the same undo step, whatever placed it,
  and the window says so; one that stands where alignment has it stays aligned.
- **AA-8** Exception to AA-7: if the composite has exactly one component and that component's glyph
  has category Number, the component can be moved vertically; its horizontal placement stays
  automatic. (`components.singleNumberComponentShiftsVertically`) In the reference app's files a letter
  alone, and a forced component of any category, keep their height the same way. In an italic the
  component stands on the slant: x is its height times the tangent of the italic angle, rounded to the
  grid, and the width does not include it. A mirrored or turned component, alone or in the row, stands so
  that its two sides, measured at half the x-height, are those of its base glyph changed round (ours: the
  reference app was not watched).
- **AA-9** Alignment 0 covers letters and numbers (measured on public sources, not stated by the
  handbook; `components.autoAlignMixed`). A component of any other category that hangs on no anchor
  counts as placed by hand: colon, quotedblleft, hyphen.case. Only alignment 1 or 3 places it. The
  category set in the font counts before the glyph data. A number alone on its layer counts as placed by
  hand too when its glyph has a metrics key other than an offset or is named as a tabular or full-width
  figure (`.tf`, `.tosf`, `.tnum`, `.full`). When it loses that key or name its alignment is turned off, so
  a width typed over the key stays. On an automatic layer alignment 0 covers every category.

### 5.2 Metrics of an auto-aligned composite (AM)

- **AM-1** The composite's sidebearings are derived from its base components and follow any change
  to those glyphs' sidebearings. (`components.autoAlignMetricsFromBase`)
- **AM-2** Components placed through anchors (marks) do not change the composite's sidebearings; a
  mark may extend past the advance width. (`components.anchoredMarksDoNotAffectSidebearings`)
- **AM-3** Ordinary metrics keys cannot be used on an auto-aligned composite. The metrics fields
  show `auto` followed by the derived value in parentheses.
- **AM-4** The only accepted keys are `=+N` and `=-N`, which add N to or subtract N from the derived
  sidebearing. (`components.autoAlignMetricsOffsetKeys`)
- **AM-5** A single-component composite takes its metrics from that one component (stated through
  the examples Alpha/A/A-cy and nine from a flipped six). (`components.autoAlignSingleComponent`)
- **AM-6** On a layer where some components are aligned and some are placed by hand (measured on public
  sources, not stated by the handbook; `components.autoAlignMixed`):
  - The aligned bases stand side by side from the left edge, and the end of that row is the width. A
    component placed by hand adds nothing to it, and a base placed by hand ends the row: a later base
    stays where it is.
  - Beside a component placed by hand, or one that counts as such (AA-9), a base with alignment 0 is not in the row. Only one with 1
    (forced) or 3 (horizontal) is.
  - When the first component is not in the row, the width is the designer's: no edit of a base changes
    it, it can be typed, and metrics keys apply. A key such as `=+20` gives no value then, and is a number
    (`metricsKey.constant`) where the alignment of the first component is off.
  - Aligned marks follow their anchors in every case, also on a base placed by hand.

### 5.3 Anchor pairing and component placement (AP)

Shape order is the order components were added; it is the only ordering the rules use.

- **AP-1** A component whose glyph has an anchor named `_X` is placed so that this anchor coincides
  with the anchor named `X` of the base component: `_top` → `top`, `_bottom` → `bottom`, and so on
  for any name X. The result equals what mark-to-base positioning would give.
  (`components.underscoreAnchorSnapsToPlainAnchor`) GlyphCraft leaves a mark that finds no such
  anchor where it is, adds nothing for it to the width and reports it in the alignment audit
  (`unattached-mark`); this is a guess. On a layer with paths, where Enable Automatic Alignment turns a
  component on by itself, the drawing is the first base: a mark that finds no counterpart among the
  components before it goes onto the layer's own anchor `X`, also as it is added; this is a guess too.
- **AP-2** The base component comes first; mark components follow it.
  (`components.autoAlignBaseThenMarks`)
- **AP-3** Marks stack in the order added: a later mark attaches to the mark placed before it. For
  this a stacking mark glyph must have both `_X` and `X`. (`components.marksStackInOrder`) (Q-2)
- **AP-4** Alternative anchors: a layer may have `X` and any number of `X_suffix` anchors (`top`,
  `top_alt`, `top_viet`), with a free suffix. The anchor a mark component attaches to can be changed
  with the anchor menu of the component Info box (`component.setAnchor`); the menu is shown only
  when more than one anchor is available. (`components.alternativeAnchorSuffix`,
  `components.anchorMenuOnlyWhenChoiceExists`) (Q-3)
- **AP-5** Flipping a component vertically swaps its top and bottom anchors, so that after the
  flip the anchor that is physically on top is treated as the top one. A flipped
  `commaaccentcomb` therefore attaches to the other side of the base.
  (`components.verticalFlipSwapsTopBottomAnchors`) (Q-4)
- **AP-6** Several base components are placed side by side as the same glyphs would be when typed
  one after another. (`components.multipleBasesSetSideBySide`) (Q-5)
- **AP-7** With several bases, each base is followed in shape order by its own marks; a mark
  attaches to the base that precedes it, not to a later one.
  (`components.marksBelongToPrecedingBase`)
- **AP-8** If a base component's glyph has an anchor `#exit` and the next base component's glyph has
  an anchor `#entry`, the second component is positioned so the two anchors coincide. A glyph may
  carry both, so the chain can continue (`_part.stem`, `_part.arch`, `_part.arch` → m). The chain
  is as wide as from the leftmost to the rightmost advance box of its bases. One that joins towards the
  left, as in a right-to-left ligature, is moved right with its marks, so that it starts at 0 (or where
  the bases before it end) plus the left offset; components that are not aligned stay where they are,
  and so does a chain whose first base is not in the row of AM-6 (ours).
  (`components.exitEntryAnchorsConnectBases`) (Q-6)
- **AP-9** Anchors named `top` and `bottom` of a component's glyph propagate to the composite: the
  composite behaves as if it had those anchors, for further composition and for mark attachment.
  (`components.topBottomAnchorsPropagate`) (Q-7)
- **AP-10** An anchor defined in the composite itself overrides a propagated anchor of the same
  name. (`components.ownAnchorOverridesPropagated`)
- **AP-11** Propagation is on by default and is switched off by a font-level `Propagate Anchors`
  parameter set to false. (`components.propagateAnchorsParameter`)
- **AP-12** An anchor named `origin` in a glyph redefines the origin used when a component of that
  glyph is aligned to a node (3.8). The same name redefines the origin of a corner glyph (7.1) and,
  in cap glyphs, marks the first stem node (8.1).
- **AP-13 [oracle]** In a composite of category Ligature, the anchors propagated from each base are
  numbered by base (`top_1`, `top_2`, …), and a mark component whose anchor attribute is a
  numbered name attaches there. The handbook documents only `caret_1`, `caret_2` … for ligature
  carets; under AP-4 a numbered anchor is an alternative of the plain one.
  (`components.ligatureNumberedAnchors`) (Q-1)

### 5.4 The three supported setups

| Setup | Shape order | Placement |
|---|---|---|
| single component | `base` | AM-5; AA-8 if category Number |
| base and marks | `base, mark, mark…` | AP-1 to AP-5 |
| multiple bases | `base, marks…, base, marks…` | AP-6 to AP-8 |

## 6. Smart components

### 6.1 Smart glyph setup

- Detection by name or script category (`smart.glyphDetection`).
- Variants are extra layers on the smart glyph (`smart.layersHoldVariants`). They are created with
  the Layers palette plus button, get a date-and-time name and should be renamed.
- Smart layers must be compatible with the master layer (`smart.layersMustBeCompatible`).
- Settings window `dialog.smartGlyphSettings`, opened by `smartGlyph.showSettings` (context menu
  Show Smart Glyph Settings, or Edit › Info for Selection, Cmd+Alt+I). Two tabs:
  - **Properties**: plus button adds a property (`smartGlyph.addProperty`). Each has a name, a
    minimum and a maximum (`smartGlyph.setProperty`). Rules: min < max; negatives allowed; default
    range 0–100 (`smart.propertyRangeRules`); name is free (`smart.propertyNamesFree`).
  - **Layers**: for the selected layer, at first the one the glyph shows, tick per property whether it is the minimum or the maximum,
    or neither (`smartGlyph.setLayerPole`).

### 6.2 Interpolation model

- Each property is an axis local to the glyph (`smart.axesAreLocalToGlyph`).
- Layers are not needed at every corner of the property space. For example, Width 200–600 and
  Height 50–250 need Base (200, 50), Broad (600, 50), High (200, 250); the shape at (600, 250) is
  derived from Broad and High. A layer at the combined extreme may be added to override it
  (`smart.cornerLayersInferred`).
- Values outside [min, max] extrapolate (`smart.valuesExtrapolate`).
- An auto-aligned composite advances past a smart base component by the pole layers' widths
  interpolated at the component's values, and its sidebearings come from the interpolated outline
  (guess; unobserved). A part that cannot be interpolated uses its layer's stored width.
- A 0–1 range is an on/off property (`smart.zeroOneRangeIsToggle`).

### 6.3 Using a smart component

- Added like any component (2.2, 2.3).
- The Info box shows a Smart badge (`smart.badgeInInfoBox`); clicking it or Info for Selection opens
  `dialog.smartComponentSettings` (`smartComponent.showSettings`). The same controls sit at the
  bottom of the Palette when it is open and Show Info is on (`palette.smartComponent`).
- Controls per property: slider (min…max), number field (any value), or a checkbox for 0–1 ranges.
- All routes write through `smartComponent.setValue`.

### 6.4 Width and Height (`smart.widthHeightFollowBoundingBox`)

Properties named exactly `Width` and `Height` are driven by the bounding box (View › Show Bounding
Box): horizontal resize changes Width, vertical resize changes Height. A smart component with
neither cannot be resized by its bounding box.

### 6.5 Smart handles (`smart.handlesFromPropertyAnchors`)

- In the smart glyph, put an anchor named exactly like a property (case-sensitive) on every layer;
  on layers that vary that property, move the anchor along with the outline.
- Selected components of that glyph then show gray handles; dragging one changes the property.
- Optional per property.

## 7. Corner components

### 7.1 Corner glyph

- Name `_corner.<name>` (`corner.glyphNaming`).
- One open path lying around the origin. Origin = (0, 0), or the `origin` anchor
  (`corner.originPoint`).
- Direction: same as the path would have in the host outline. Start node normally shares X or Y
  with the origin; the end node's side decides the direction of growth (end node right of the
  origin → corner grows to the left of the stem). Wrong growth direction is fixed by reversing
  the contour (`corner.pathDirection`).
- Additional closed paths are allowed; the open path must be shape 1
  (`corner.closedPathsAllowed`).

### 7.2 Attaching and managing

- `cornerComponent.add`: select a node → context menu Add Corner Component → picker
  (`dialog.cornerPicker`) → Return.
- Extra nodes at path intersections also accept corners (`corner.extraNodesAcceptCorners`). Such
  a corner is fitted on the outline of its two paths with their overlap removed.
- Displayed with a faint blue background; click / Shift-click to select; Delete removes
  (`corner.highlightAndSelection`).
- Copy a selected corner and paste it onto other selected nodes (`corner.copyPasteOntoNodes`). Ours: it stands there as it stood
  where it was copied, so between a left and a right foot it is mirrored and its left and right alignment trade places; one that
  would reach past the end of a side is refused. The paste goes onto the same nodes of all masters (`matchLayers`, or a batch with
  `everyMaster`), as do caps, segment components and brushes; the reply names a master without these nodes.
- Corners are fitted in the order of the layer's hints. Of several on one node the first that fits is
  drawn; the others are reported and stay stored. Decomposing the drawn one removes them too.
- `cornerComponent.decompose` (context menu Decompose Corner) bakes it into the path.
- The corner glyph is a reference: renaming it (`glyph.rename`) renames it in every layer and
  background that uses it, and removing it (`glyph.removeGlyph`) asks whether its corners go or are
  fitted first. An export with a corner whose glyph is missing leaves it out and warns once per
  missing glyph; what another master holds in its place goes with it, so the masters stay
  compatible, and a warning says so. Caps, segment components and brushes work the same way.

### 7.3 Info box (`infoBox.cornerComponent`)

| Control | Command | Notes |
|---|---|---|
| name | `cornerComponent.setGlyph` | click to choose another corner glyph |
| arrow button | `cornerComponent.editGlyph` | opens the corner glyph in the tab; in Edit over the letter, where it stands there (section 3) |
| horizontal / vertical scale | `cornerComponent.setScale` | negative flips (−100 mirrors); Palette mirror buttons do the same (`corner.mirrorViaPalette`), for caps too; with Fit on a horizontal flip leaves a cap's outline as it is (ours) |
| alignment mode | `cornerComponent.setAlignment` | see below |

Alignment modes, relevant on diagonal stems:

| Mode | Icon | Effect | Typical use |
|---|---|---|---|
| `left` | left arrow | start node follows the diagonal, end node stays | bottom-left, top-right serifs |
| `right` | right arrow | end node follows the diagonal, start node stays | bottom-right, top-left serifs |
| `both` | left-right arrow | blend of the two | ink traps |
| `none` | x-mark | neither node is adjusted | |

### 7.4 Entry and exit anchors

- **Entry** (`corner.entryAnchor`): where the stem meets the corner. Default: the origin. Override
  with an anchor `left`; if the open path faces right, name it `right`. It must lie on the line
  through the origin and the start node. Moving it from the start node toward the baseline widens
  the corner on the wide-angle side of a diagonal and shortens it on the narrow-angle side; the
  other direction reverses that.
- **Exit** (`corner.exitAnchor`): where the outline continues after the corner. Default: the end
  node. Override with an anchor `right` (`left` for a right-facing corner). The end node may then sit
  above or below the baseline (cupped serifs).

The reference app's stored outputs do not show the names swapped for a right-facing glyph: `left`
belongs to the start of the open path and `right` to its end, whichever way the path faces.

- An end with an anchor is turned by the anchor's direction from the origin, about the anchor.
- A corner aligned left slides along the outgoing stroke until its `left` anchor is on the incoming
  one; a corner aligned right slides along the incoming stroke until its `right` anchor is on the
  outgoing one.
- A mirrored corner (one negative scale) exchanges its anchors with its ends, since its path runs the
  other way round. The result is the mirror image of the plain corner on the mirrored stem, with left
  and right alignment exchanged. Without alignment it is not turned.

These are the rules of glyphsLib's corner filter (Q-26). fontc ignores both anchors and turns some
mirrored corners by a quarter or by half a turn.

### 7.5 Scaling (`corner.scaleStretchesByDefault`, `corner.scaleInterpolatesWithIntermediateLayers`)

- Default: geometric stretch.
- If the corner glyph has Intermediate layers given as Width % and Height %, scaling interpolates.
  Stated example: a layer at 150 % × 100 %; a component at 125 % horizontal gets an interpolated
  outline; vertical scaling still stretches because no layer has a height other than 100 %.
- Ours: the origin, entry and exit anchors are interpolated with the nodes. The differences of the width
  layers and the height layers are added, and a layer that varies both overrides the sum at its size.

## 8. Cap components

### 8.1 Cap glyph

- Name `_cap.<name>` (`cap.glyphNaming`).
- Attaches to two neighbouring nodes of one path (`cap.attachesToTwoAdjacentNodes`).
- The glyph's first path is open. Its first and last nodes are the points that join the stem
  (W4), and they should reach past the butt line into the stem; otherwise `left` and `right`
  anchors give the directions in and out, as for corners (forum 18125).
- Anchor setups, pick one:
  1. `origin`: position of the first stem node relative to the cap (`cap.originAnchorSetup`).
     This runs the fitting of versions before 3.0.3, kept for cap glyphs without `node1` and
     `node2` (W5). Staff answers say the glyph is then drawn upside down around the origin, as
     for the bottom end of a stem (forum 7812, 11603, 17009).
  2. `node1` and `node2`: both stem nodes, the butt line of the receiving shape; they control
     position and scaling against both, for stems of varying width (`cap.node1Node2AnchorSetup`).
     W5 advises keeping them horizontal or vertical.
- Handbook tip: put these anchors on a known metric (baseline, x-height) so the host stem does not
  depend on the cap's overshoot.

### 8.2 Using

- `capComponent.add`: select the two nodes (or the straight segment between them, W5) → context
  menu Add Cap Component → `dialog.capPicker` (cap glyphs only) → Return.
- Blue highlight, click / Shift-click, Delete, copy and paste onto other segments
  (`cap.highlightAndSelection`, `cap.copyPasteOntoSegments`). The highlight is a wide, faint blue
  band along the fitted cap outline (W5 screenshot).
- `capComponent.decompose` (Decompose Cap) gives the fitted path (forum 20115).
- Caps are "replaced, transformed and aligned like corner components": `capComponent.setGlyph`,
  `capComponent.setScale`, `capComponent.setAlignment`.

### 8.3 Info box (`infoBox.capComponent`)

From the 3.0.3 release-notes screenshot (W5), a still image:

| Control | Command | Notes |
|---|---|---|
| name, arrow button | `capComponent.setGlyph`, open the cap glyph | as in the corner Info box |
| ↔ horizontal scale | `capComponent.setScale` | computed and greyed while Fit is on (forum 22406) |
| ↕ vertical scale | `capComponent.setScale` | applies with Fit on or off (W3) |
| four alignment buttons | `capComponent.setAlignment` | left arrow, double arrow (centre), right arrow, x |
| fit checkbox | `capComponent.setFit` | sizes the cap to the stroke it sits on |
| place along the stem (ours) | `capComponent.setPlace` | font units out of the stem, negative into it (§ 8.4) |

With several caps selected, a field whose values differ shows `Multi`.

### 8.4 Fitting

What written sources state:

- With Fit on, the horizontal scale comes from the stroke and the stored horizontal scale is not
  used; the vertical scale still applies (W3). A horizontal scale such as -50 % cannot be combined
  with Fit (forum 30927).
- With `node1` and `node2` and centre alignment, the cap's angle and position follow the line
  between the two stem nodes, not the angles of the neighbouring segments (forum 18125).
- Alignment x keeps the cap's drawn orientation (forum 17009).
- Caps do not fit slanted stems seamlessly; two corners are the advice there (forum 21665, 2022).

What stays our choice: the cut points on the stem sides
(`capComponent.add`), the origin-setup mapping (`cap.originAnchorSetup`), the reference width of
an origin-only cap under Fit (`capComponent.setFit`), the point scale applies about
(`capComponent.setScale`), left and right alignment and the default alignment
(`capComponent.setAlignment`).

GlyphCraft fits caps in `crates/model/src/attach.rs`, from those guesses, until an export of the
cap test font (`docs/plans/M13.md` § 8) settles them:

- The cap glyph's first path is placed with its reference point (`node1`, else `origin`, else
  the layer origin) on the first host node and the `node1` to `node2` line along the stem end; it
  is scaled in its own frame, then turned by the alignment.
- Place along the stem (ours; `capComponent.setPlace`, reported by `corner.describe`): before the
  fitting each of the two nodes moves by that many units along its own side of the stem, out of it or,
  negative, into it. Out goes straight on from the end of the side; in follows it, curves too. Fit takes
  the width there. An end without a side (an open path) goes along with the other; a lone segment
  moves square to itself, to its right. A place past the other end of a side is refused, so the cap
  is left out and reported. The stored nodes do not move, no node is added, and the length is scaled
  with the units per em. No source shows such a setting in the reference app.
- That path replaces the straight segment between the two nodes. The side before the first node
  is cut at its point nearest the cap's start node and ends there; the side after the second node
  starts at the cap's end node, cut the same way. Inserted nodes are rounded to whole units.
- The cap glyph's other paths are added to the layer, placed the same way.
- Left and right alignment lay the cap's y axis along the side they follow. On a clockwise path the
  side lies on the other hand of the stem end, so the axis points away from it: the cap's x axis
  runs from the first node to the second on every path.
- Fit on an origin-only cap: the horizontal scale is the stem end over the distance between the two
  ends of the cap path along x, so both ends land on the stem's sides. When the ends lie over each
  other the width of the drawn path counts, and the advance width when that is 0. A cap with its
  ends at x 0 and 200 and an advance width of 600, on a 400-unit stem end from (550, 550) to
  (150, 550):

  | Fit | Scale | Cap ends at x |
  |---|---|---|
  | on | 400 / 200 = 2 | 550 and 150: both sides stay straight |
  | off | 1 | 550 and 350: the side after the cap slants to it |

  The handbook says that Fit matches the size of the cap to the size of the stroke, not how the
  size of an origin-only cap is measured; the distance between its ends is the plain reading. The
  observe steps of `capComponent.setFit` tell it apart from the width of the drawn path and the
  advance width.
- Outline resolution fits caps first, then moves the corner hints of the layer to the nodes they
  sat on and fits the corners. A cap, segment component, brush or corner that cannot be fitted is
  left out on its own and reported; its nodes stay as they were. An export leaves it out on every
  layer that interpolates with that layer.
- Limits: a scale (stored, or computed by Fit) beyond ±100 (10,000 %), a stem end shorter than
  10⁻⁶ units and more than 50,000,000 node moves per layer are refused with a message.

### 8.5 Stored form of caps, segments and brushes

Each is a hint on the layer, as a corner is (§ 7). The file-format specification (W1) lists the
hint `type` strings `Corner`, `Cap`, `Brush` and `Segment`, in both the Glyphs 2 and the Glyphs 3
format. `horizontal` is not written for these hints (W1).

| Key | Cap | Segment component | Brush |
|---|---|---|---|
| `type` | `Cap` | `Segment` | `Brush` |
| scripting constant (W2) | `CAP` = 17 | `SEGMENT` = 19 (since 3.1) | `BRUSH` = 18 (since 3.1) |
| `name` | the cap glyph | the segment glyph | the brush glyph |
| `origin` | first of the two nodes, in path order; the second is the next node (W4) | on-curve node ending the host segment (W4, forum 19101) | on-curve node ending the host segment (forum 21893) |
| `options` | alignment: left 0, right 1, centre 2, none 4; plus 8 for Fit (W2, W3) | not described | not described |
| `scale` | horizontal and vertical factors, default (1, 1) (W1, W3) | not described | not described |
| `settings` (ours) | `com.glyphcraft.capPlace`: the place along the stem in units, left out when 0 | – | `com.glyphcraft.brushCopies`: how many copies, left out when it is stretched |

`settings` is a dictionary that TrueType hints have in every version of the format. A UFO keeps it in
`com.glyphcraft.layer`, since glyphsLib's hint form has no key for it.

glyphsLib's table of numeric hint types stops at `Cap` = 17; the two later values come from W2.
No source shows `options` or `scale` on a segment or brush hint; the guesses of
`segmentComponent.add` and `brush.add` record that GlyphCraft writes only `type`, `name` and
`origin` for them, and `settings` for a brush that repeats.

### 8.6 Written sources for § 7 to § 10

Read for M6.25. Facts only; none of their text is copied.

| Label | Source |
|---|---|
| W1 | GlyphsSDK file-format specification, versions 2 and 3 (`GlyphsFileFormat/GlyphsFileFormatv3.md`, hint and `indexPath`) |
| W2 | Glyphs scripting API documentation, `GSHint` and the hint-type constants (docu.glyphsapp.com), and the GlyphsSDK `ObjectWrapper` |
| W3 | mekkablue Glyphs-Scripts, *Cap and Corner Manager* (Apache-2.0) |
| W4 | mekkablue Glyphs-Scripts, *Convert Cap to Segment Component* (Apache-2.0) |
| W5 | Glyphs 3.0.3 release notes, section *Cap components*, with its two screenshots (glyphsapp.com/news/glyphs-3-0-3-released) |
| W6 | Tutorial *Reusing shapes: segment components* (glyphsapp.com/learn/reusing-shapes-segment-components) |
| W7 | Tutorial *Reusing shapes: brushes* (glyphsapp.com/learn/reusing-shapes-brushes) |
| W8 | Tutorial *Reusing shapes: corner components* (glyphsapp.com/learn/reusing-shapes-corner-components) |
| forum N | Thread N on forum.glyphsapp.com (`/t/N`); a staff answer is marked as such where cited |

Forum threads cited: 7812, 10109, 11603, 15594, 16992, 17009, 18125, 19101, 20115, 21014, 21665,
21893, 22406, 23125, 25610, 26036, 26221, 30927, 33636.

## 9. Segment components

- Glyph: `_segment.<name>`, one open path along the baseline, anchors `start` and `end`
  (`segment.glyphNaming`). The fitting assumes `start` on the left and `end` on the right
  (forum 26036).
- `glyph.setAnchors` places `start` / `end` on the path's first and last node. If the anchors are
  not on those nodes, the component will not match the host segment's length. The two end nodes
  should be on the baseline or equally far from it (`segment.startEndAnchors`).
- Works on straight and curved host segments (`segment.appliesToStraightAndCurved`). A 2025 staff
  answer says the menu item is not offered on smooth curve segments while pasting onto them works
  (forum 33636); GlyphCraft follows the handbook and records the conflict as a guess.
- The component is squeezed or stretched to the host segment's length; its height is not scaled
  (W6). It follows the host path's direction, so on a counter-clockwise outline the segment glyph
  is drawn turned 180 degrees (forum 26036).
- Bending never adds nodes: lower accuracy on tight curves, but a constant node count across
  masters (`segment.bendingAddsNoNodes`). Each point, handles included, keeps its own
  perpendicular distance from the host segment, so smooth handle-node-handle triples can kink (W6).
- `segmentComponent.add`: select a segment (click it, or select both its nodes) → context menu Add
  Segment Component → `dialog.segmentPicker` → Return.
- Blue highlight (a faint band along the fitted outline, W6), click / Shift-click, Delete, copy
  and paste onto other segments.
- `segmentComponent.decompose` (Decompose Segment Component) gives the fitted path (forum 20115).
- Info box (`infoBox.segmentComponent`): name (`segmentComponent.setGlyph`), arrow
  (`segmentComponent.editGlyph`). No scale, alignment or fit controls are mentioned; a 2021
  request to mirror applied segment components (forum 21014) agrees.

## 10. Brushes

- Glyph: `_brush.<name>`, one closed path, anchors `start` and `end` (`brush.glyphNaming`).
  Further shapes are ignored (W7); merge several shapes with Remove Overlap first.
- `glyph.setAnchors` puts `start` / `end` at the left and right of the layer; normally on the
  baseline or at equal height (`brush.startEndAnchors`).
- The outline between `start` and `end` stretches and bends; outline outside them keeps its shape
  (`brush.stretchZoneBetweenAnchors`). The host segment runs through the brush at the anchors'
  height (W7 screenshots).
- Only curve segments (with handles) bend; Option-click a line segment to give it handles
  (`brush.bendingNeedsHandles`). A brush wraps one host segment only (forum 23125).
- `brush.add`: select one or more segments → context menu Add Brush → `dialog.brushPicker` → Return.
  With nodes selected instead, a brush goes on each segment ending at a selected node, with its end
  anchor on that node (W7). Typical host: an open path of one segment (`brush.expandsSegments`).
- Blue highlight (a faint band along the brush outline, W7); click on the brush outline to select;
  Shift-click; Delete; copy and paste onto other segments. Cmd-A pressed repeatedly reaches all
  brushes (forum 21893).
- `brush.decompose` (Decompose Brush) gives the brushed outline (forum 20115).
- Info box (`infoBox.brush`): name (`brush.setGlyph`), arrow (`brush.editGlyph`); ours: stretch or
  repeat (`brush.setRepeat`).

### 10.1 How GlyphCraft bends segment components and brushes

`crates/model/src/attach.rs` bends both from our guesses until an export of the segment
and brush test fonts (`docs/plans/M13.md` § 8) settles them:

- The glyph is read in a frame running from its `start` anchor to its `end` anchor: a point's
  position is its fraction of that length and its distance to the left of the line. Without
  anchors, a segment glyph uses its path's end nodes and a brush glyph (0, 0) and (advance
  width, 0).
- The host segment is measured by arc length. Each point, handles included, goes to the host
  point at the same fraction of the length and keeps its distance along the host's left normal.
  Only existing points move, so the node count never changes and a line stays a line.
- A segment component's open path replaces the host segment; its end nodes take the places of
  the host's end nodes. Points past `start` or `end` keep scaling along the host's end
  directions.
- A brush's closed path is added to the layer beside the host path, which stays. Outline before
  `start` and after `end` moves rigidly with the host's direction at that end.
- A brush can repeat (ours; `brush.setRepeat`, reported by `corner.describe`): the host's length is
  divided into as many equal parts as there are copies, and the closed path is drawn along each part
  in this way, so all copies are whole and meet. Every copy is a path of its own. The number, 1 to
  1,000, is stored on each layer and does not follow the path: masters whose hosts differ in length
  need as many paths each to interpolate. Counted by the command, it is the host's length over the
  distance of the anchors, rounded, on the first master that has a brush there. No source shows a
  brush that repeats in the reference app.
- Outline resolution fits caps, then segment components, then brushes, then corners.
- Limits: a glyph whose start and end lie on one point, a host segment of zero length, a glyph
  path of more than 500,000 nodes and more than 50,000,000 node moves per layer are refused with a
  message; a brush draws the glyph's first closed path and ignores further shapes. The arc length is
  sampled at most 4,096 times per host segment, 64 times per curve piece.
- Hints store `type`, `name` and `origin` (the on-curve node that ends the host segment, in file
  order), and a brush that repeats its number of copies (§ 8.5).

## 11. Pixel tool and pixel fonts

- Tool `pixel`, shortcut X; Shift+B when the Pencil tool is active.
- Precondition: Grid Spacing ≥ 2 (Font Info › Other) (`pixel.requiresGridSpacingTwoOrMore`).
- Pixels are components of the glyph named `pixel` (`pixel.usesGlyphNamedPixel`).
- If `pixel` is missing, the first click offers to add it (`dialog.addPixelGlyph`); Add runs
  `pixel.addPixelGlyph`, which creates a square with side = grid spacing
  (`pixel.defaultShapeIsGridSquare`).
- Ours: round pixels are components of a second glyph, `pixel.round`, the circle in that square, so that both kinds
  can stand in one font. A cell with either kind is filled. The options bar says which kind the tool paints.
- Gestures:

| Input | Effect |
|---|---|
| click empty cell | add a pixel |
| click existing pixel | remove it |
| drag from an empty cell | add pixels along the drag |
| drag from an existing pixel | remove pixels along the drag |

- Headless equivalent: `pixel.setPixels` (inferred design).
- The `pixel` glyph may hold any shape. To draw sub-pixel detail in it, lower the grid spacing
  (default 1), then raise it again before using the tool (`pixel.customShape`).

## 12. Export

| Condition | Result | Row |
|---|---|---|
| Remove Overlaps on | all components decomposed to paths | `export.componentsDecomposedWithRemoveOverlap` |
| TrueType flavour, Remove Overlaps off (e.g. variable fonts) | non-overlapping components kept as composite references; overlapping ones decomposed | `export.trueTypeKeepsNonOverlappingComponents` |
| same, plus instance parameter `Keep Overlapping Components` | overlapping components kept too | `export.keepOverlappingComponentsParameter` |
| CFF flavour | `Keep Overlapping Components` has no effect | same row |
| glyph name starts with `_` | glyph not exported by default | `export.underscoreGlyphsOmitted` |

With `Propagate Anchors` off, composites get no inherited `top` / `bottom` anchors and therefore no
mark / mkmk rules from them (AP-11).

## Open questions

The M6 planning pass (2026-10-11, `docs/plans/M6.md`) answered each question below, next to it.
Kinds: **handbook** (documented, not yet observed), **format** (the GlyphsSDK file-format
specification v3, Apache-2.0), **oracle** (fontc 1.0.0 and fontmake 3.12.1, which gave identical
results on every probe), **corpus** (to be checked against what corpus files saved by the
reference app store, a measure of `docs/plans/M6.md` § 5) and **ours** (a guess). Nothing here was settled by watching the reference app.

Alignment and anchors

- **Q-1** Numbered ligature anchors (`top_1`, `top_2`, `bottom_1` …): absent from the handbook.
  **Answered (oracle, handbook):** in a composite of category Ligature, propagation numbers the
  anchors of each base (`top` of the second base becomes `top_2`); a component's anchor attribute
  `top_2` attaches it there. Under the handbook's alternative-anchor rule `top_1` is an alternative
  of `top`, so the anchor menu offers it. Set Anchors adds only caret anchors to ligatures (ours)
  (`components.ligatureNumberedAnchors`, `glyph.setAnchors`).
- **Q-2** Exact target search for a mark's `_X`. **Answered (oracle, ours):** the anchors that
  propagation gives the components placed so far; a later component overwrites a name, so the most
  recent component that offers `X` wins (`components.marksStackInOrder`).
- **Q-3** Anchor menu contents and storage. **Answered (format, oracle, ours):** stored as the
  component's `anchor` attribute; the menu lists `X` and `X_suffix`; a vanished name falls back to
  `X` and is kept (`component.setAnchor`, `components.alternativeAnchorSuffix`).
- **Q-4** Scope of the top/bottom swap. **Answered (oracle):** every name containing `top` or
  `bottom` swaps under a negative vertical scale; left/right and entry/exit swap under a negative
  horizontal scale; a 180° rotation does both (`components.verticalFlipSwapsTopBottomAnchors`).
- **Q-5** "As if typed". **Answered (ours, corpus):** each base at the sum of the advances before
  it plus the kerning of each pair, width the end of the last, shape order for right-to-left glyphs
  (596 of 601 kerned pairs in public sources stand so; group pairs, pairs of a glyph and a group, and
  pairs of value 0 among them). An edit of the kerning, of a kerning group or of the linked master moves
  the parts in the same undo step. On a layer between masters the kerning is interpolated. A mirrored or
  turned part has no kerning, and contexts don't count (guesses: no public source shows either). An
  opened UFO whose parts stand without the kerning keeps them until a part or that pair is edited
  (`components.multipleBasesSetSideBySide`).
- **Q-6** `exit` / `entry` against `#exit` / `#entry`. **Answered (oracle, ours):** only the `#`
  names connect components; both oracles copy `#` anchors into composites and their mark writers
  ignore them, so they never reach `curs` (`components.exitEntryAnchorsConnectBases`).
- **Q-7** Which anchors propagate and how. **Answered (oracle, ours):** GlyphCraft runs fontc's
  propagation in the editor and the compiler: every name, `_` anchors only from the first
  component, `entry` only from the first, `*origin` shifts the others, the component's full
  transform applied, later components overwrite, the composite's own anchors win. The handbook
  names only `top` and `bottom` (`components.topBottomAnchorsPropagate`).
- **Q-8** Metrics of a flipped or transformed single component. **Answered (ours, corpus):** the
  base's width, the transform kept, a horizontal flip shifted to mirror the sidebearings
  (`components.autoAlignSingleComponent`).
- **Q-9** Vertical placement of a base. **Answered (ours, corpus):** offset (0, 0) for the first
  base, its scale, slant and rotation kept (`components.autoAlignBaseThenMarks`). One that is alone on
  its layer keeps its height (AA-8).
- **Q-10** Where alignment is stored. **Answered (format):** per component, as `alignment`: −1 off,
  0 decided by the layer (AA-1, AA-2, AA-9), 1 forced, 3 horizontal only. Enable stores 0, or 1 beside a
  path or a component that stays placed by hand, and for one that 0 leaves in its place (ours,
  `component.enableAutomaticAlignment`). Corpus: 7,097 components with 1, 6,041 with −1, none with 3.
- **Q-11** Positions after a path is added. **Answered (format, handbook):** they stay as stored;
  the file always holds placed positions (`components.pathOnLayerDisablesAutoAlign`).
- **Q-12** Lock on an aligned component. **Answered (ours):** offered only for components that are
  not aligned; the command refuses aligned ones; a lock blocks moves, Info box positions and
  Palette transformations (`component.lock`, `components.lockedCannotMove`).
- **Q-13** Font-wide option against per-component enable. **Answered (ours):** the font option wins,
  forced components included (`components.fontWideDisableAutoAlign`).
- **Q-14** Arrow button position and insertion side. **Answered (handbook, ours):** top right, base
  glyph inserted to the left, as the Measuring page says (`components.infoBoxExtraControls`,
  `components.doubleClickOpensBase`). A base glyph that opens in place does not join the text (§3.4).

Composition and editing

- **Q-15** Create Composite without database data or with a missing part. **Answered (ours):**
  refused with a message naming the missing parts; anchors and metrics keys kept. The component
  list comes from Unicode canonical decomposition and our tables (open decision D6,
  `docs/plans/M6.md` § 7, question 3) (`glyph.createComposite`).
- **Q-16** Component from Selection details. **Answered (video for all masters, ours for the
  rest):** a Glyphs 3 tutorial shows the dialog stating it applies to all master layers; suggested
  name `_part.` plus the glyph name; a taken name is refused; shapes keep their coordinates and the
  component sits at zero; anchors stay (`glyph.componentFromSelection`).
- **Q-17** Recipe grammar. **Answered (ours):** names only, no spaces, any number of `+` parts; a
  part of category Mark attaches to the base before it (`components.recipeBasePlusMarks`).
- **Q-18** One-level decomposition. **Answered (ours):** no anchors added; smart components become
  their interpolated outline; attachments inside the base are applied first (`component.decompose`).
  Decompose Glyph adds the propagated anchors the layer lacks, those of a locked component that stays included
  (`glyph.decomposeGlyph`).
- **Q-19** Where "Show all glyphs that use this glyph" shows them. **Answered (ours):** a new Edit
  View tab (`glyph.showGlyphsUsingAsComponent`).
- **Q-20** Tab order with components and anchors. **Answered (ours):** nodes, components in shape
  order, anchors, guides (`components.tabCyclesComponents`).

Smart components

- **Q-21** Interpolation formula. **Answered (oracle):** glyphsLib's variation model, already ported
  in `model/smart.rs` (M2): the master's first pole layer is the default, other pole layers sit at
  ±1 per property, and a missing corner is the sum of the per-property differences
  (`smart.cornerLayersInferred`).
- **Q-22** Default value and removed properties. **Answered (oracle, ours):** a component with no
  stored value draws at its master layer's poles, as glyphsLib does; values of a removed property
  stay stored and are ignored (`smartComponent.setValue`, `smartGlyph.removeProperty`).
- **Q-23** Smart glyphs with several masters. **Answered (format):** properties per glyph
  (`partsSettings`), poles per layer (`partSelection`), each smart layer tied to one master
  (`smart.layersHoldVariants`).
- **Q-24** Smart handle drag. **Answered (ours):** the pointer projected on the line between the
  anchor's positions at the two poles (`smart.handlesFromPropertyAnchors`).
- **Q-25** Export of smart components. **Answered (oracle):** drawn as outlines, as both oracles do;
  a plain component stays when no layer maps to a pole (`smart.axesAreLocalToGlyph`).

Corners, caps, segments, brushes

- **Q-26** Corner fitting geometry. **Answered for corners (oracle):** GlyphCraft ports glyphsLib's
  `filters/cornerComponents.py` at the commit `xtask/corpus.toml` pins, which follows the output of
  the reference app's version 3.5: scale; mirror to fit an inside corner; rotate by the alignment mode
  (left: outgoing segment; right: incoming; both: the middle of the two; none: no rotation); turn or
  shear each end towards its stroke; slide by the anchors; cut the host's strokes at the ends'
  distance from the origin, measured along the curve. fontc's `corner_components.rs` follows an
  earlier version of the filter (`cornerComponent.setAlignment`, `corner.entryAnchor`,
  `corner.exitAnchor`).
- **Q-27** Facing of a corner glyph. **Answered (handbook, oracle):** from the order of the open
  path's nodes and the end node's side of the origin (`corner.pathDirection`). The anchors do not
  depend on it (§ 7.4).
- **Q-28** Intermediate layers for corner scaling. **Answered (ours):** percentages read from the
  layer name, linear per axis, the axes added (`corner.scaleInterpolatesWithIntermediateLayers`).
- **Q-29** Cap fitting maths. **Partly answered (written sources, § 8.4 and § 8.5):** the stored
  keys, the Fit bit, the alignment values, what Fit does to the two scales, how centre alignment
  with `node1` and `node2` turns the cap, and that the cap glyph's open path joins the stem at its
  two end nodes. Still provisional: the cut points on the stem sides, the
  origin-setup mapping, the reference width of an origin-only cap, the point scale applies about,
  and left and right alignment (`capComponent.add`, `cap.originAnchorSetup`,
  `capComponent.setFit`, `capComponent.setScale`, `capComponent.setAlignment`). Neither oracle
  supports caps and no corpus source uses them; the exports listed in `docs/plans/M13.md` § 8
  settle the rest. If the trial ends without them, M13.40 to M13.42 build on the recorded guesses
  (`docs/plans/M13.md` § 7 question 6).
- **Q-30** Further controls in the cap, segment and brush Info boxes. **Answered for caps (W5
  screenshot, § 8.3):** name and arrow, horizontal and vertical scale, four alignment buttons, fit.
  **Open for segments and brushes:** the handbook lists only the name and the arrow; recorded as a
  guess in `infoBox.segmentComponent` and `infoBox.brush`, settled by a screenshot of each.
- **Q-31** Segment and brush bending maths. **Partly answered (written sources, § 9 and § 10):**
  segment components stretch to the host length without scaling their height, follow the host
  path's direction, and keep each point's perpendicular distance from the host; brushes keep the
  outline beyond `start` and `end`, wrap one host segment each and bend only curve segments. Still
  provisional: the fraction-of-length mapping and the rigid ends (`segmentComponent.add`,
  `brush.add`), settled by exported segment and brush test fonts (M13.41 and `docs/plans/M13.md`
  § 8).
- **Q-32** Paste onto a selection of the wrong kind. **Answered (ours):** refused with a message
  (`corner.copyPasteOntoNodes`).
- **Q-33** Attachments across masters and the order at export. **Answered (oracle, ours):** both
  oracles apply corner components when the source is loaded, before decomposition and overlap
  removal; GlyphCraft applies them in the model's outline resolution, so the editor, measurement and
  export agree. Matching across masters is checked with interpolation (M9).

Pixel tool

- **Q-34** Grid spacing below 2. **Answered (ours):** a message, nothing changes
  (`pixel.requiresGridSpacingTwoOrMore`).
- **Q-35** Cell origin and snapping. **Answered (ours):** pixels at multiples of the grid spacing,
  found by exact offset (`pixel.setPixels`).
- **Q-36** Export and alignment of pixels. **Answered (ours):** pixel components are written with
  alignment off; the `pixel` glyph exports; components follow the usual export rules
  (`pixel.usesGlyphNamedPixel`).
- **Q-37** Pixel and Pencil on one toolbar button. Open; it blocks nothing (the tool row's `group`
  value is our reading of the Shift+B shortcut).

Export

- **Q-38** How overlap is tested for keeping TrueType components. **Ours:** two components overlap
  when they share more than one square unit, each drawn in full (`compile.overlappingComponents`,
  `docs/spec/40-compile.md` § 3.8). Neither oracle tests overlap; both keep every component that is
  not mixed with contours, not out of the F2Dot14 range and not different between masters,
  transformed and nested ones included. GlyphCraft keeps the same ones but for those that overlap
  under Remove Overlap. What the handbook says of the other cases differs (§ 4a there).
- **Q-39** Composites referencing a non-exporting glyph. **Answered (oracle, M2):** that component
  is inlined with its transform composed (`export.underscoreGlyphsOmitted`).
