# Edit View: info box, display, background, text, measuring, annotations, images, preview

Behaviour notes on display, text and measuring in Edit View.
Source: Glyphs 4 Handbook, chapter "Edit View", sections Info Box to Previewing & Testing
(https://handbook.glyphsapp.com/edit-view/), read 2026-10-07, with the PDF edition of 18 August
2026 where it says more. Drawing, path editing, components, anchors and guides are covered in the
other Edit View notes.

## Info box

**What it is.** A floating box under the current glyph, shown while `view.showInfo`
(Cmd+Shift+I) is on. The same toggle also shows or hides the context-dependent controls at the foot
of the Palette. Current glyph means the glyph open for editing; when text mode is on, it is the
glyph that comes right after the cursor.

**Glyph part, horizontal layout** (`infoBox.glyph`):

| Position | Field | Accepts |
|---|---|---|
| top centre | glyph name | text |
| top right | Unicode value, plus an arrow button | read-only here; button runs `glyph.openInUnicodeBrowser`, which shows `glyphData.characterInfo` |
| left of the metrics icon | left sidebearing | number or metrics key |
| right of the metrics icon | right sidebearing | number or metrics key |
| below the icon | width | number or metrics key |
| left edge | left kerning value and left kerning group | number / group name |
| right edge | right kerning value and right kerning group | number / group name |
| swatch | glyph colour (left half), layer colour (right half) | set from the context menu |

**Glyph part, vertical layout** (`infoBox.glyphVertical`), used when the text runs top to
bottom: T (top sidebearing), B (bottom sidebearing), O (vertical origin), H (vertical advance),
K (kerning, top and bottom), G (kerning group, top and bottom).

**Selection part** (`infoBox.selection`):

- X and Y give the position of the selection's bounding box, measured from the layer origin (0, 0)
  to one of nine reference points. The active point is blue; change it with
  `infoBox.setReferencePoint`.
- One node selected: its coordinates.
- One handle selected: its coordinates plus delta X, delta Y and the straight-line length to its
  on-curve node.
- Two nodes selected: the width (or height) field is their distance, the standard way to read a
  stem.
- Read with `selection.getInfo`; write with `selection.setPosition`. Size, scale and rotation
  fields belong to the Scaling & Rotating notes.

**Component part** (`infoBox.component`), a second box to the right while a component is
selected: base glyph name, X/Y offset, horizontal and vertical scale in percent, slant to the
right, rotation counterclockwise. Commands: `component.setTransform`,
`component.setBaseGlyph` (name click opens `infoBox.componentGlyphPicker`),
`component.editBaseGlyph` (arrow button: insert the base glyph left of the current glyph in the
tab text and start editing it; our difference from the reference app: in Edit of the window with
places an accent or a part with no place in text opens where the component stands,
`09-reusing-shapes.md` §3.4). Offset edits do nothing while the component is auto-aligned.

**Other contents.** Image selected: see Images. Guide selected: name and a measurement toggle
(`guide.toggleMeasurement`). Annotation tool active: the annotation palette.

**Field editing rules** (all Info box fields):

- click a number to edit; Return or leaving the field commits;
- Tab commits and moves to the next field, Shift+Tab to the previous;
- Escape leaves the field without moving to another;
- Up/Down change the value by 1, with Shift by 10.

**How GlyphCraft builds it (M3.15, our choices where the handbook is silent).**

- The selection part sits at the foot of the canvas, centred, and shows only while something
  is selected; the glyph part is M5.
- The reference point starts at bottom left. The lock between width and height
  (`infoBox.setSizeLock`) starts open; that of a placed image is a lock of its own and starts closed.
- Width and height edits run `selection.setBoxSize`, which scales about the reference point with
  `transform.scale`; with the lock closed the other side follows. A handle's dX, dY and length run
  `selection.setHandleVector`, which places the handle relative to its node through
  `selection.setPosition`; a length keeps the handle's direction. A side of size 0, or a length on
  a handle that lies on its node, is refused. A size of 0 typed for points brings them to one line
  through the reference point, handles moving with their nodes; shapes refuse it.
- Every number field of the Palette, the Info box and the bottom bar follows the rules above.
  Clicking a field selects its text. Up and Down commit at once. A field left with its text
  unchanged commits nothing, so tabbing through fields adds no undo step.

**Unicode browser.** The arrow next to the Unicode value opens the code point in an external
app (UnicodeChecker in the reference). If the app is missing, the reference shows a download
link; the first launch needs an OS permission. GlyphCraft must choose a portable equivalent.

## Zooming and panning

| Input | Effect | Id |
|---|---|---|
| pinch on trackpad | zoom | behaviour `zoom.gestures` |
| Alt + scroll | zoom | behaviour `zoom.gestures` |
| Z, then click / Alt+click / drag a box | zoom in / out / to the box | tool `zoom`, `view.zoomToRect` |
| hold Cmd+Space / Cmd+Alt+Space | temporary zoom in / out tool | tool `zoom` |
| Cmd+Plus, Cmd+Minus | step in / out | `view.zoomIn`, `view.zoomOut` |
| Cmd+0 | fit descender-to-ascender span in the window | `view.zoomToActiveLayer` |
| Cmd+Alt+0 | one font unit = one display point | `view.zoomToActualSize` |
| buttons and field, bottom right | step, or type a value | `view.setZoom` |
| two-finger drag, wheel, Shift+wheel, scroll bars | pan | behaviour `pan.scrolling`, `view.scrollTo` |
| H then drag, or hold Space | pan | tool `hand` |

The zoom value is the size in display points at which 1000 units are drawn (300 means a
500-unit path is 150 points long; actual size is 1000). A display point is density independent.

GlyphCraft's view commands take positions in the edited glyph's font units. `view.scrollTo`
`{x, y}` names the point shown at the window's centre and `{dx, dy}` moves the content by screen
points; `view.zoomToRect` fits a rectangle with 8% of the window free on each side, as
`view.zoomToActiveLayer` does. The wheel and gestures run the same commands.

In text mode Space types a space. To pan there, press Cmd+Space and release Cmd. If the system
grabs Cmd+Space, pressing Space first and then Cmd still gives the zoom tool.

## View options

All are View-menu toggles and engine commands taking `{on?: bool}`; omitted `on` flips the state.
`view.getDisplayOptions` reads them all.

The session holds one set of switches (`crates/engine/src/view_state.rs`), so a window, the control channel and an
agent on one session see the same state. A flip makes no undo step, does not mark the document modified, may happen
during a drag, and reaches hosts as a `session` event with `area: "view"`. A new session starts with the defaults; the
switches are not stored in the font or the settings. The metrics beam's height belongs to its document.

What follows them when a parameter is left out:

- `layer.display`: `nodeMarks` (Show Nodes, on the background In Background) with the places where the outline passes super-smooth nodes (`superSmooth: [{node, place}]`), `extraNodes`, `metrics`, and
  `fillPreview` together with the active `tool`.
- `layer.displayAids`: `aids` and `beamY`.
- `editView.layout`: `groupMembers` and `measurement`; `editView.pointer`: `measurementLine`.
- `menus.bar` and `commands.availability`: the check marks; in the window not that of Edit Background, which the window
  holds.
- The headless pointer tools: what shows and can be hit, Lock Outline, the snapping suggestions.

Commands that edit never read them: `matchLayers` stays a parameter that the caller passes while Match When Editing is
on.

| Command | Shortcut | Shows |
|---|---|---|
| `view.showNodes` (submenu: `view.showNodesInForeground`, `view.showNodesInBackground`, `view.showExtraNodes`) | | on- and off-curve points, per side, and Extra Nodes |
| `view.showMetrics` | | vertical and horizontal metric lines |
| `view.showMetricsNames` | | labels on the metric lines |
| `view.showAlignmentZones` | | the bands of the alignment zones in Edit, on by default |
| `view.showHints` | | PostScript hints only |
| `view.showAnchors` | | anchors of the current glyph |
| `view.showInfo` | Cmd+Shift+I | Info box and the Palette's contextual controls |
| `view.showBackground` | Cmd+Shift+B | the other side of the layer as an outline |
| `view.showImage` | | placed images |
| `view.showGuides` | | local and global guides |
| `view.showMeasurementLine` | | measurement line and spacing numbers, in text mode |
| `view.showAnnotations` | | annotations |
| `view.showBoundingBox` | Cmd+Alt+Shift+B | selection box with eight knobs |
| `view.fillPreview` | | closed paths filled with the foreground colour |

Edge cases:

- Fill Preview fills closed contours only. With it off, the tab's other glyphs are drawn as thin
  outlines (our decision).
- Fill Preview fills the glyph being edited only while one of the Text, Hand and Zoom tools
  is active. The fill colour is an Appearance setting.
- Images of glyphs without paths and components are shown even with Show Image off.
- Reporter plug-ins add their own entries to the View menu.

### Glyph and layer colours

Right-click (or Ctrl-click) the canvas of the active glyph and pick a colour: sets the glyph's
colour label (`glyph.setColorLabel`). With Alt held the entry becomes Set Layer Color and sets the
label of the active layer only (`glyph.setLayerColorLabel`). Both appear in the Info box swatch, glyph
colour left and layer colour right, as in Font View cells.

## Background

Every layer has one background that can hold paths and components. Uses: parking shapes,
before/after comparison, and non-destructive filters that keep the original there.

| Command | Shortcut | Effect |
|---|---|---|
| `view.showBackground` | Cmd+Shift+B | draw the inactive side as a faint red outline (colour is a setting) |
| `view.showNodesInBackground` | | also draw that side's points |
| `path.editBackground` | Cmd+B | toggle which side is edited; canvas darkens while in the background |
| `path.selectionToBackground` | Cmd+J | replace the background with the selection |
| `path.addSelectionToBackground` | Cmd+Alt+J | add the selection to the background |
| `path.swapWithBackground` | Cmd+Ctrl+J | exchange both sides |
| `path.clearBackground` | (menu, Alt held) | empty the backgrounds of the selected glyphs |
| `path.assignBackground` | | fill the backgrounds of the selected glyphs from another font file |

Rules:

- While the background is the active side, Selection to Background works in reverse (it writes
  to the foreground), and Show Background shows the foreground.
- While the background is displayed, its objects are snapping targets.
- Assigning the font to itself, or selecting all glyphs and running Selection to Background,
  snapshots the current outlines for later comparison.

GlyphCraft's rules where the handbook says nothing (our decisions):

| Command | Rule |
|---|---|
| Selection to Background | Copies shapes and anchors. A point or segment selects its whole path. The other side's shapes and anchors are replaced; its guides, hints, annotations and image stay. Without a selection the whole side is copied |
| Add Selection to Background | Appends the copied shapes; a copied anchor replaces the anchor of the same name |
| Swap with Background | Exchanges shapes, anchors, guides, hints and annotations. The placed image stays. A background the swap leaves empty is removed, so swapping twice restores a layer that had none |
| Clear Background | Removes the whole background, image included |
| Assign Background | Writes the master layers' backgrounds. Masters are matched by name, then by position; a source with fewer masters gives its first. Without `file` the source is the open font itself |
| All of them | With one glyph, a locked glyph or a missing layer is an error. With a `glyphs` list (Font View) such glyphs are skipped and listed in `skipped` |

How GlyphCraft draws the background and other layers (our decisions):

- Show Background draws the background's paths and components as a thin red outline behind the
  edited layer and the filled glyphs. Show Nodes › In Background adds its nodes and handles, drawn
  like the foreground's.
- A layer whose eye is on (`layers.toggleVisibility`) is drawn as a thin blue outline while
  another layer of the glyph is edited, whatever Show Background says.
- The background's nodes and handles are snap targets after the edited layer's own nodes and
  handles and before guides. They count whenever the layer has a background; the Show
  Background switch does not turn them off yet.
- Edit Background belongs to the tab: the side stays when another glyph, layer or master is
  edited. Switching sides clears the selection.
- While the background is edited, the canvas is a little darker, the background is drawn as the
  outline with its nodes, and the foreground is drawn as Show Background's thin outline. Show
  Nodes › In Background then shows the foreground's nodes, and the foreground's nodes are the
  snap targets.
- While the background is edited, the tools, the Palette and the Info box work on it, and every
  command the shell runs that takes `side` gets `side: "background"`. Commands that act on
  whole layers (Swap with Background, Clear Background) take no side and work as in the
  foreground. Audit markers describe the foreground and are not drawn.

## Text mode

**Entering.** Tool `text` (T) puts a text cursor into the tab's string. Escape toggles between
text mode and editing the current glyph (`editView.toggleTextMode`). The string may be a single
glyph or several lines; lines wrap at a maximum width taken from the settings.

**Editing.** Typing, arrow keys, selection and the clipboard behave as in a text field. Data
model: the tab holds a sequence of glyph references, placeholders and line breaks, plus a cursor
index. Commands: `editView.insertText`, `editView.setText`, `editView.getText`,
`editView.setCursor`, `editView.moveCursor`, `editView.delete`. They are engine commands on a
text session per tab (`crates/engine/src/text_session.rs`), keyed by a `tab` id the caller
chooses, so CLI and MCP can type, move the cursor and read the laid-out line without a window;
the window runs the same commands on its live tab, `editView.pointer` and `editView.key` apart. `editView.layout` answers with what
the window draws around the text (item places and layers, kerned gaps, selection boxes, cursor,
metrics labels, measurement line, group members) and `editView.hit` with where a click lands
(cursor index, item under the point); both lay out at `appearance.textViewWidth`.
`editView.pointer` and `editView.key` run the Text tool itself on a tab: clicks, drags,
Shift-clicks, double-clicks and the measurement-line drag, and typing, deleting, arrows by
writing direction and the spacing and kerning shortcuts of text mode.
`editView.copyText` and `editView.pasteText` move a tab's selection to and from clipboard text
(`/name` for a glyph without a character); `editView.setFeature`, `editView.clearTabFeatures`,
`editView.setTabLocalizedForms` and the query `editView.featureList` are the Features menu for a
tab's text session, which editView.layout then shapes; `editView.showPairInTab` is Show Pair in
Edit View on a tab. The window's own ids for these (`editView.toggleFeature`,
`kerning.showPairInEditView`) act on its tabs until it is replaced. The system character picker (`edit.emojiAndSymbols`, Cmd+Ctrl+Space)
and OS text services are platform features.

**Find glyphs** (`edit.find`, Cmd+F; panel `editView.findGlyphs`; query `glyph.search`):

- results update on each keystroke; the first result is preselected;
- a query with spaces is split and every term must occur in the glyph name;
- a literal character finds the glyph encoded with it;
- the magnifying-glass menu sets the mode: Name, Unicode (query compared with hexadecimal code
  points), or All;
- Shift+click selects a range, Cmd+click toggles single results, Return inserts all selected
  glyphs at the cursor.

**Stepping through the font.** Home and End replace the current glyph with the previous or next
glyph of the font (`editView.previousGlyph`, `editView.nextGlyph`); with Shift they step through
the glyphs as currently listed in Font View, honouring its filter
(`editView.previousVisibleGlyph`, `editView.nextVisibleGlyph`). Fn+Left/Right stand in for
Home/End.

**Placeholders** (`edit.addPlaceholder`, Cmd+Alt+Shift+P). A placeholder renders as the current
glyph, whatever that is. A tab can hold many; all change together when the current glyph
changes. This makes one spacing string serve every letter in turn.

**Writing direction** (`editView.setWritingDirection`): three buttons at the bottom right for
left to right, right to left, top to bottom. Top to bottom switches the Info box to the vertical
form.

**Lines of both directions.** An option of the tab, off by default
(`editView.setWritingDirection {bidi: true}`); off, every glyph follows the tab's direction. On,
horizontal lines are laid out as Text Preview lays them out (UAX #9, with the tab's direction as the
base):

- each run is shaped, kerned and joined by its cursive anchors in its own direction; no kerning
  applies where two runs meet. The join is that of the exported font: `entry` on `exit`, in both
  directions, by suffix (`exit.1` with `entry.1`), with the anchors that components pass on, across
  marks, and with the kerning of the two glyphs on top. Left to right the first glyph of a chain
  stands on the baseline, right to left the last one (`crates/textlayout/src/cursive.rs`);
- a glyph entered by name, or shown by a placeholder, counts as its code point, else by its stored
  direction, else as the glyph its name comes from (`alef-ar` for `alef-ar.fina`);
- the cursor stands on the leading edge of the glyph after it, the right edge in a right-to-left
  run, so where two runs meet one point is two cursor places; a click takes the nearer edge of the
  glyph under it;
- a selection is one box per glyph and can stand in several places on a line;
- the arrow keys go through the text in its own order, by the tab's direction;
- a kerning shortcut and the Info box take the pair, its sides and its kerning direction from the
  run of the current glyph.

Top-to-bottom text ignores the option.

**Sample strings.** Stored application-wide in Settings > Sample Strings.
`edit.selectSampleText` (Cmd+Alt+F) opens the list (`editView.sampleStrings`), chosen by click
or arrow keys; a pin keeps it open (`sampleStrings.togglePinned`).
`edit.selectNextSampleString` and `edit.selectPreviousSampleString` (Edit > Other) cycle without
the list and have no default shortcut.
Headless, `editView.setSampleText` puts a string into a tab and `editView.stepSampleText` goes to
the next or previous one. Each tab remembers its last string by its text, so stepping goes on from
it when the settings' list has changed around it.

**Display strings.** A document stores the texts of its tabs (`text.displayStrings`). Headless,
`editView.openDisplayStrings` makes one tab per stored string and `editView.storeDisplayStrings`
writes the tabs back; neither is an undo step.

**Renamed and removed glyphs.** The engine's text tabs follow every edit that renames or removes
glyphs, at the edit itself, so the next step of a batch already finds the new names. An edit that
renames reports its renames (`Session::edit_renaming`) and the undo step keeps them, because two
fonts compared by name cannot tell a swap of two names from two changed glyphs. Undo and redo
rename the items back and forth; items of a removed glyph do not come back. A changed file taken
in with `file.reviewExternalChanges` does not say what was renamed, so there a renamed glyph
counts as removed.

### Text Preview window

`window.textPreview` opens a separate window for long text; Edit View itself becomes slow with
much text. Controls: style pop-up (`textPreview.setStyle`), size field
(`textPreview.setFontSize`), pin (`textPreview.togglePinned`), text field
(`textPreview.setText`), context menu with Layout Orientation
(`textPreview.setLayoutOrientation`) and Writing Direction
(`textPreview.setWritingDirection`), and a find/replace bar (`textPreview.find`, Cmd+F) with
Insert Pattern (`textPreview.insertPattern`, Cmd+Ctrl+Alt+P).

The reference shapes this text with the operating system's engine, so it is a true preview of
all features, and draws unsupported characters in a fallback font. Until M8, GlyphCraft lays the
text out with the Edit View text layout (Unicode mapping, the document's kerning, the writing
direction) and draws characters the font lacks in the interface font (the owner's decision,
`docs/plans/M5.md` § 7 question 6). A shaping engine comes with M8's features.

Mixed directions in Text Preview follow the Unicode Bidirectional Algorithm, UAX #9
(`crates/textlayout/src/bidi.rs`), as an Edit View tab does whose option for lines of both
directions is on ("Lines of both directions" above):

- Letters of right-to-left scripts (Hebrew, Arabic, Syriac, Thaana, NKo and the other
  right-to-left blocks) form right-to-left runs; other letters form left-to-right runs.
- Digits, Arabic-Indic digits included, form left-to-right runs, one per number: "12 34" in
  right-to-left text reads "34 12".
- A neutral (space, punctuation, symbol) between two runs of the same direction takes that
  direction; otherwise it takes the base direction of the text or of its range.
- A combining mark takes the direction of the character before it.
- A range set with Writing Direction has its own base direction, one level inside the text's.
- On each line, the runs are ordered by their direction and the base direction; a run keeps its
  letters in their own order. Trailing spaces take the text's direction.
- Kerning applies between neighbours in the same run, from the table of that run's direction.

`textPreview.layout` answers the same layout without a window, for the CLI, MCP and the control
channel: the window's model and the query both call `crates/textlayout/src/preview.rs`, so they
break and order lines the same way. It takes a master, a static instance (shaped through a font
compiled as that instance, with the instance's kerning and marks) or a location (laid out by code
point), and lists each line's glyphs with origin, advance and source (`font` or `fallback`), the
bidirectional runs and why the line ends. Long texts come back in parts (`nextLine`).

Three more queries give the rest of the window without one:

- `textPreview.fontFiles` lists the font files of the session's last export or of a folder.
  `textPreview.layout {font}` lays the text out from such a file's own cmap, metrics and layout
  tables; the open document plays no part.
- `textPreview.waterfall` lays one line out at a list of sizes. With an `opsz` axis each line
  stands at its size on the axis: its outlines and widths are interpolated there, its
  substitutions, kerning and marks are the shown style's.
- `textPreview.render` draws the paragraph as PNG or SVG from the compiled font
  (`15-color-fonts.md` § 2, Preview).

## Measuring

**Info box.** See the selection part above.

**Measurement tool** (`measurement`, L):

- While active, every node and anchor of every visible glyph is labelled: on-curve coordinates
  blue, off-curve green, X/Y deltas between neighbouring on-curve nodes red.
- X deltas are taken relative to the master's italic angle; zero means the segment follows it.
- Dragging draws a ruler that prints the distance between consecutive crossings with the
  outlines; Shift constrains it to horizontal or vertical. The ruler's end shows its angle,
  counterclockwise, 0 for straight up.
- G during the drag leaves a measurement guide. Cmd held gives the Select tool.
- Holding Cmd+Ctrl+Alt with another tool gives the Measurement tool temporarily.
- Headless: `measure.ruler`, `measure.coordinates`.

**Measurement guides** (`guide.toggleMeasurement`): any local or global guide can be switched
to measurement mode from its Info box. It then prints the distances between its crossings with
paths and components whenever guides are shown, with any tool.

**Overlaps.** Rulers and measurement guides measure the merged shape; stretches inside
overlapping paths are skipped and drawn light grey.

How `measure.ruler` finds crossings (our design):

- Components are resolved and measured like paths. Paths that do not form a valid outline and
  components of missing glyphs are left out.
- The merged shape follows the non-zero winding rule: a crossing counts only where the line
  passes between outside and inside the outline. Crossings of open paths are all kept.
- A line that only touches a contour, at a node or along an edge, does not cross it.
- Each gap between two crossings reports its distance, `dx`, `dy`, `italicDx` (`dx − dy·tan` of the
  master's italic angle) and whether it lies inside the outline (a stem) or outside (a counter).
- With `guide` instead of `from` and `to`, the whole line of the guide is measured; this is what a
  measurement guide prints.
- With `placements` (glyph, layer, side and position of each glyph of a line, at most 200), the
  line crosses all of them. Their outlines are merged together, so glyphs that touch or overlap
  measure as one shape. Each crossing names the placement it belongs to.

How GlyphCraft's Measurement tool behaves (our decisions where the handbook is silent):

- The labels and the ruler cover every glyph of the tab's text, at most the 200 nearest the edited
  glyph. Past 500,000 outline elements in all, the farthest glyphs are left out (`truncated`);
  the overlap test also has one work limit for the line, spent on the nearest glyphs first. Each glyph is labelled in its own coordinates. A label shows at most two decimals.
  Deltas print `italicDx, dy`.
- The ruler's ends snap like a dragged point (`Ctrl` turns it off). With `Shift`, the ruler is
  horizontal or vertical, whichever is nearer to the pointer; it does not snap then.
- The ruler stays after the button comes up, until the next press, `Escape` or a tool change. A
  click without a drag removes it.
- `G` during the drag, with any modifiers, adds a local guide from the ruler's start along the
  ruler and turns it into a measurement guide, as one undo step (`command.batch` of `guide.add`
  and `guide.toggleMeasurement`). The guide's position is rounded to the grid like any new guide.
- While the tool is active, the stretches of outline that lie inside an overlap are drawn over
  the outline in light grey (`measure_overlap`). A stretch is overlapped where the outline is
  filled on both sides of it (non-zero winding), which covers a contour crossing itself.
  `measure.coordinates` returns them as polylines (`overlaps`).
- `Cmd` held in the Measurement tool gives the Select tool (with `Alt` too); `Cmd+Ctrl+Alt` held
  in any other tool but the Text tool gives the Measurement tool. Off the Mac the Control key
  reports Cmd as well, the Windows and Super keys do not reach the app, and `Ctrl+Alt` is also
  AltGr and the Select tool's mirror drag. There the keys are `Ctrl` (without `Alt`) for the
  Select tool and `Ctrl+Alt+Shift` for the Measurement tool. The held tool takes over when no gesture is in progress, does not see
  the keys that hold it (so the ruler still snaps), and gives way when they come up and its own
  gesture is over; its ruler goes with it. In the Text tool the keys move the measurement line.
- Measurement guides print each gap's distance at its middle, in the guide's colour, with a dot
  at each crossing.

**Measurement line** (`view.showMeasurementLine`, text mode):

- one horizontal line across the text at an adjustable height (`view.setMeasurementLineHeight`;
  Cmd+Ctrl+Alt+click or drag, or drag with the Measurement tool);
- per glyph it prints the distance from each side of the advance to the first outline crossing
  on that line (`measure.sidebearingsAtHeight`);
- thin grey lines mark the advance widths; negative kerning is tinted light blue, positive
  yellow (both settings).

## Annotations

Tool `annotation` turns the Info box into a palette of six sub-tools (`annotation.setTool`).
Annotations are stored on one glyph layer and never exported; `view.showAnnotations` hides them.

| Sub-tool | Click | Handle |
|---|---|---|
| `annotationSelect` | select; Shift+click adds | |
| `annotationText` | new note, a drag sets its width; double-click edits text (multi-line) | right handle sets box width |
| `annotationArrow` | new red arrow | handle on the stem rotates it |
| `annotationCircle` | new red circle | bottom handle sets the diameter |
| `annotationPlus` / `annotationMinus` | stamp a plus / minus sign | |

With the tool active: Cmd+A selects all annotations of the layer (`annotation.selectAll`),
arrow keys move the selected ones by 1, Shift 10, Cmd 100 units (`annotation.move`), Delete
removes them (`annotation.delete`). Data commands: `annotation.add`, `annotation.update`,
`annotation.list`.

How GlyphCraft stores and edits them (our decisions where the handbook is silent):

| Type | Stored as | Values | Default from `annotation.add` |
|---|---|---|---|
| `text` | `Text` | text (several lines), box width | width a fifth of the units per em |
| `arrow` | `Arrow` | angle in degrees, kept from 0 to 360 | 45° |
| `circle` | `Circle` | diameter, stored in the file's `width` key | 100 units |
| `plus`, `minus` | `Plus`, `Minus` | none | |

- Each layer side (foreground, background) has its own list, addressed by index like the
  other target lists. Deleting an annotation moves the later ones up.
- A value given for a type that does not use it is an error. An empty text removes the text.
- Positions are not rounded to the grid: they mark places on the drawing, not outline points.
- A width or diameter of 0 means the file stores none; the canvas then draws a note 160 points wide on
  screen and a circle 100 units across.
- The direction of a positive angle is open, as for every angle in the file format
  (`30-source-formats.md`, open question 1).

How the Annotation tool draws and edits them (our decisions; the handbook shows the marks but
gives no sizes):

- Each sub-tool is a tool of its own (`annotationSelect` … `annotationMinus`); `A` keeps the
  sub-tool in use, else returns to the one used last (Annotation Selection before any), and
  `Shift+A` steps to the next, as for every shared button. `annotation` names Annotation
  Selection.
- A note's position is the top-left corner of its box; its handle is the box's top-right
  corner. The text wraps to the box width; the box grows with the text.
- A note's text keeps its size on screen, so its box is never drawn narrower than 96 points; the file
  keeps the width it has. A click makes a note 160 points wide at the zoom of the click, but at least
  a fifth of the em and at most one em. A drag over empty canvas gives the note its own width; one
  shorter than 96 points counts as a click. The field one types in is as wide as the box, within the
  canvas.
- While a note is typed, Enter begins a line. Escape, Cmd+Enter and a click elsewhere end it and keep the text; that
  click begins no other note. A note without text goes.
- An arrow's position is its tip. Its angle runs counter-clockwise from the x axis and points
  from the tip to the tail; the tail is its handle. An arrow is 48 points long on screen at
  every zoom.
- A circle's position is its centre; its handle is the bottom of the circle, and dragging it
  sets the diameter to twice the handle's distance from the centre.
- Plus and minus signs are 16 points across on screen. A type GlyphCraft does not know is drawn
  as a dot with its name.
- A click on empty canvas with a drawing sub-tool runs `annotation.add` with the command's
  defaults, and for a note with the width above. A click on an existing annotation selects it instead, with any sub-tool. Dragging an
  annotation moves the selected ones (`annotation.move`); dragging the handle of a selected one
  runs `annotation.update`. Each drag is one undo step.
- Handles show and work on selected annotations only. A double-click on a text note with an
  annotation tool edits its text; headless, `annotation.update` with `text` does it.

## Images

**Adding.** `glyph.addImage` (Glyph > Add Image…), or drop a file on a Font View cell or on a
glyph in Edit View. The reference takes whatever its OS decodes (JPEG, PNG, PDF, TIFF, PSD
named). Only a path relative to the document is saved; a broken path shows a missing-image
symbol. One image per layer is implied.

**Defaults.** Placed at the layer origin, one DTP point of the image per font unit. A JPEG or TIFF
is turned as its orientation tag says, so its size, crop and pixels are those of the upright image
(ours; guess on `image-jpeg`).

**Editing.** Drag to move; resize with the bounding box or the Scale tool; rotate with the
Rotate tool; the Transformations palette also applies. Info box (`infoBox.image`): X, Y, width,
height, rotation (`image.setTransform`), reveal file (`image.revealFile`), lock (`image.lock`).
Locking makes an image unselectable on the canvas; unlock from its context menu (`image.unlock`). Its row in Layers still
selects it, to read its numbers. How strongly it is drawn is set with `image.setOpacity`, also while it is locked. Nothing else changes it
then, and the Transform panel, the Rotate tool and the Scale tool leave the letter alone while it is selected.

**Numbers (ours).** The control bar is about the frame around the part that shows: X and Y are the place of the chosen one of the
nine points, W and H run along the image's own sides, and the angle is the one the image has. A new size or angle leaves the chosen
point in its place. W and H keep their proportions until their lock is opened, which is so again for every image that gets selected.

**Flip and Transform (ours).** With an image selected the flips of the control bar, the Transform panel and Transform Again change the
image alone, in the open drawing, about the chosen center. The panel sizes a turned image along its own sides, so that it does not
lean; Transform Again after that repeats only the last turn of it. Slant, strokes and serifs are gray. An image at 30° that is flipped
either way is at −30°.

**Mask (ours).** What of an image shows is a mask: closed paths in font units, edited with the commands for outlines and
`side: "mask"` (`"backgroundMask"` for the image in the background). `image.addMask` makes a rectangle as large as the letter's
box, `image.setMask` hides it, `image.deleteMask` deletes it, `image.editMask` turns the tab to it. It moves with its image; edited,
it moves alone. It can be changed while the image is locked. A mask holds paths only, and one without a closed path shows
the whole image.

**Cropping.** A crop is a mask that is a rectangle of the image: `image.setCrop`, `image.setCropToLayerBounds` and `image.resetCrop`
make, replace and delete it. The crops of a file become masks when it is opened. The images of sbix and iColor layers keep their
crops, because they are a part of the exported glyph.

**Adjustments (ours).** `image.addAdjustment` adds *Levels*, *Invert*, *Even Paper* or *Straighten* to the page an image shows, for
every image of the font on that page. They are applied in their order (`image.moveAdjustment`), and can be changed and hidden
(`image.setAdjustment`) and deleted (`image.deleteAdjustment`) at any time, also while the image is locked. `onlyThis` gives one image
other values for one adjustment; which there are and their order is always the page's. Levels and tilt are percent. *Straighten*
turns the page around the middle of each letter, so the letter stays where it is. The font stores the numbers, never a second
picture.

**Files without masks.** A `.glyphs` file and a UFO hold a rectangular mask as a crop. An image with any other mask, with
adjustments or with a later page of a PDF gets a finished picture of its own in them. The open document keeps its masks and
adjustments after such a save, and stays marked as changed. When the scan is missing at a later save, the file keeps the picture it
has. A save never removes a picture, because another font may use it; one with the same content is used again.

**Display and export.** `view.showImage` toggles display, except that empty glyphs always show
their image. Images are skipped at export unless a bitmap colour font (sbix) is built; an iColor
layer's image is then exported as its crop shows it.

## Previewing and testing

**Kerning modes.** Three modes (none, kerning, locked); see the kerning notes.

**Masters.** Edit View draws in the selected master. `view.selectMaster`: Cmd+1 to Cmd+9 or
the master icons in the toolbar. Picking a master layer in the Layers palette changes only the
edited or selected glyphs.
GlyphCraft: the master belongs to the tab, and a new tab takes the master of the tab it was
opened from. Selecting a master drops the per-glyph layers chosen in the Layers section. The
toolbar icons wait for M9. See `docs/spec/04-palette.md` › Layers for the active layer.

**Features menu** (`editView.featuresMenu`, bottom left):

- lists the compiled features; choosing one toggles it (`editView.toggleFeature`); several may
  be on; the dash on top turns all off (`editView.clearFeatures`);
- the button shows the active tags and is accent-coloured when any is on;
- typing while the menu is open jumps to an entry, the dash included;
- Localized Forms plus a script and language choice at the bottom
  (`editView.setLocalizedForms`); needs a valid `locl` feature;
- new features appear only after recompiling in Font Info > Features;
- Edit View applies substitutions, kerning and cursive attachment; other positioning must be
  tested in an exported font.

**Preview Area and Preview Panel.** The eye button splits the tab (`view.togglePreviewArea`);
Window > Preview Panel (`window.previewPanel`) gives the same in its own window, which follows
the active Edit View tab and is blank otherwise.

- Instance pop-up (`preview.setInstance`): a named instance, the dash (mirror the Edit View
  master), or Show All Instances (`preview.showAllInstances`), which shows only the current
  glyph in every instance; eye icons pick which instances take part
  (`preview.toggleInstanceVisibility`).
- Otherwise the whole tab text is drawn on one line, current glyph centred. Drag to shift it
  (`preview.setOffset`); double-click a glyph to edit it.
- Context menu Always Center Active Glyph (`preview.alwaysCenterActiveGlyph`); when off, the
  text is fitted flush left or right to use the space.
- Invert (`preview.invert`), Flip upside down (`preview.flip`), blur slider
  (`preview.setBlur`).
- Rendering uses intermediate and alternate layers and some custom parameters.
- The line is shaped with the tab's features, script and language, as the edit view's text is; an instance's line
  through a preview font of the instance. While the edit view draws in colour, the line does too.
- `preview.render` (ours) returns the preview as an image for agents; `preview.compare` (ours) draws glyphs over the
  state they had at an earlier revision.

**Testing exported fonts** (behaviour rows only; the export dialog is specified elsewhere):

- OS and apps cache fonts; restart the testing app, or use the export dialog's Test Install,
  which activates the font from memory.
- Exporting into the Adobe fonts folder makes fonts available to Adobe apps at once.
- .woff2 / .woff export plus a minimal HTML page with `@font-face`; Shift-reload to skip the
  browser cache.

## Open questions

1. Submenu labels under View > Show Nodes: only "In Background" and "Extra Nodes" are confirmed;
   the foreground label is from memory. Shortcuts of most View toggles are not given.
2. Which Path menu item turns into Clear Background with Alt held, and whether it acts on the
   active layer only or on all layers of the selected glyphs.
   **Answered for M3 (our decision, 2026-10-09):** Clear Background is its own Path menu item
   (`path.clearBackground`); it acts on the active layer of the targeted glyphs.
3. Assign Background: how glyphs and masters are matched between the two fonts, and what happens
   to glyphs missing in the source.
   **Answered for M3 (our decision, 2026-10-09):** glyphs are matched by name, masters by name and
   then by order; glyphs missing in the source are skipped and listed in the result.
4. Which tool becomes active when Escape leaves text mode, and where the cursor lands when
   Escape returns to it.
   **Answered for M5 (our decision):** leaving text mode makes the Select tool active; returning
   puts the cursor before the glyph that was edited (`editView.toggleTextMode`).
5. Select Sample Text: replace the whole tab text or insert at the cursor? Does the string wrap
   around at the end of the list for Next/Previous?
   **Answered for M5 (our decision):** it replaces the whole tab text; Next and Previous wrap
   around (`edit.selectSampleText`, `edit.selectNextSampleString`).
6. Home/End at the first or last glyph: stop or wrap? Does Home/End act on a text selection of
   several glyphs?
   **Answered for M5 (our decision):** they stop at the ends of the glyph order, and with a
   selection of several glyphs they replace only the current glyph (`editView.previousGlyph`,
   `editView.nextGlyph`).
7. How placeholders serialise in the tab string of the file format and on the clipboard.
   **Partly answered (source), the rest our decision (M5):** display strings write a glyph without
   a character as `/name` (`/Smily` and `/_part.test` in corpus files the reference saved). Ours:
   an escape ends at the next slash, space or line break; a placeholder is `/Placeholder`; on the
   plain-text clipboard a placeholder is the current glyph's text (`text.displayStrings`,
   `editView.insertText`, `edit.addPlaceholder`).
8. Zoom step factor of Zoom In/Out and the minimum and maximum zoom values.
   **Answered for M3 (our decision, 2026-10-09):** a factor of √2 per step, within the existing
   `ZOOM_RANGE`.
9. Measurement line: visible with the Measurement tool as well as the Text tool? Default height?
   Is the height stored per tab, per document or per app?
   **Answered for M3 (our decision, 2026-10-09):** the line shows with the Measurement tool and
   stays until the next click or tool change. The text-mode measurement line (height, storage) is
   M5.
   **Answered for M5 (our decision):** the text-mode line height is kept per tab and starts at half
   the x-height of the tab's master (`view.setMeasurementLineHeight`).
10. Ruler: are components and other visible glyphs measured exactly like paths; is the ruler
    kept after the mouse is released?
    **Answered for M3 (our decision, 2026-10-09):** components are measured like paths; the ruler
    stays until the next click or tool change.
11. Keyboard shortcut of the Annotation tool; default width, angle and diameter of new
    annotations; the units and anchor point of each annotation's position.
    **Answered for M3 (our decision, 2026-10-09):** text width a fifth of the units per em, circle
    diameter 100, arrow at 45°. `annotation.add` applies them when the caller gives no value; a
    click with the Text sub-tool gives a width that suits the zoom. The Annotation tool's key is `A`.
12. Image crop: coordinate space of the stored rectangle; meaning of "layer bounds"; whether a
    layer can hold more than one image; which formats GlyphCraft decodes natively (PDF, PSD).
    **Answered for M11 (format, ours):** the crop is stored as origin and size, taken in image
    pixels from the bottom-left corner; layer bounds are 0 to the advance width by descender to
    ascender; a layer holds one image (Add Image replaces it), and the version 4 format's image
    shapes are read, drawn and kept; PNG, JPEG, TIFF and PSD (its merged image) are decoded on
    every platform, PDF drawn through `glyphcraft-io-pdf`, SVG kept as a reference (guesses on the
    image rows; M11 plan § 7, question 3; PSD added in H10.img.1).
13. Preview blur range and unit; which custom parameters the instance preview honours.
    **Answered for M5 (our decision):** blur from 0 to 10 screen points of radius
    (`preview.setBlur`). Instance parameters wait for M9, when instances are interpolated.
14. Exact order of the bottom-bar controls and where the kerning mode button sits.
    **Answered for M5 (our decision):** the Preview Area's eye button sits at the left end; at the
    right end, from left to right, the three writing-direction buttons, the zoom controls of M3
    and the kerning mode button last, at the bottom right as the handbook places it.
15. Info box: can the Unicode value be edited in place; how the box lays out when several
    glyphs are selected in text mode.
    **Answered for M5 (our decision):** the Unicode value is shown, not edited; with several glyphs
    selected in the text the box describes the glyph after the cursor (`infoBox.glyph`).
16. Edit > Info for Selection is given as Cmd+Alt+I in the guides section of this chapter but
    as Cmd+Shift+I (the Show Info shortcut) in the Palette chapter; one of them is a typo.
17. The portable replacement for the UnicodeChecker hand-off and for the OS character picker.
    **Decided for the hand-off** (the owner, 2026-12-22): the app shows the character's details, with a
    link to its page on the Unicode site. The picker is open.
