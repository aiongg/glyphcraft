# Edit View: drawing, editing paths, strokes, compositing, anchors, guides

Behaviour notes on drawing and editing in Edit View.
Source: Glyphs 4 Handbook, chapters "Glyphs", "Create" and "Edit View" up to and including
"Guides" (web pages, 2026-10-07; the PDF edition of 18 August 2026 where it says more). Info Box,
glyph display, background, text entry, measuring, annotating, images and previewing are in the
sibling notes for the second half of the chapter.

Notation: ids in `code` are command, tool, panel or behaviour ids. Shortcuts use Mac notation (`Alt` = Option).
"Inferred" means the command is our own headless form of something the reference only offers as a
pointer gesture or a palette field.

---

## 1. Application basics

- Starting the app with `Alt+Shift` held disables all plug-ins for that session
  (`app.launchWithoutPlugins`). This is the recovery path for plug-in crashes.
- After a crash, the next launch offers to send a crash report (`app.crashReportOnNextLaunch`).

## 2. Creating and saving documents

### Start Window (`window.start`, `window.startWindow`)

Appears at launch when no document is open, and on demand from Window › Start Window.

- Left: recent documents. Double-click opens. Context menu: Show in Finder (`file.showInFinder`).
- Right: version information and website links; a "Show window on startup" checkbox (persisted;
  when off the window is not shown at launch, see `start.shownAtLaunchWithoutDocuments`).
- Plus button: replaces the list with the script chooser. The chooser is also what the window
  shows when there are no recent documents.

### Script chooser (`file.newFromGlyphSets`, `start.scriptChooserRules`)

- List of writing scripts; a search field filters by script name.
- Clicking a script shows its glyph sets on the right. A No/Yes toggle includes the script;
  included scripts get a coloured icon. Checkboxes switch individual glyph sets on or off.
- Create Document makes a new document with one **empty** glyph per glyph of the chosen sets.
- File › New from Glyph Sets… opens the same chooser at any time and restores the previous
  selection of scripts and sets.
- Headless: `file.newFromGlyphSets {scripts: [{script, glyphSets?}]}` skips the chooser.
- A chooser starts from the `picks` of `glyphData.glyphSets`: the last picks, without scripts and
  sets that no longer exist, else Latin with its default sets.

### New, Save, Save As

- `file.new` (`Cmd+N`): opens a new document holding the basic ASCII glyphs, no questions.
- `file.save` (`Cmd+S`): first save asks for name, folder and one of three source formats; the
  native single-file format is the default. So does the next save once the file was moved or deleted (ours).
  A path with the ending of a finished font is refused (ours): fonts are exported.
- `file.saveAs` (`Cmd+Shift+S`): also the way to change an existing document's source format.

## 3. Tabs and Edit View modes

A window is a tab strip: Font View is always tab 1, Edit View tabs follow
(`tabs.windowHoldsFontViewPlusEditTabs`).

| Action | Command | Input |
|---|---|---|
| Open selected glyphs in a new tab | `view.newTab` | `Cmd+T` |
| Open Font View selection for editing | `view.editSelectedGlyphs` | double-click, `Cmd+Down` |
| Go to Font View | `fontView.show` | `Cmd+Alt+1` |
| Go to tab n (2–9) | `view.showTab {index}` | `Cmd+Alt+2` … `Cmd+Alt+9` |
| Next / previous tab | `view.showNextTab`, `view.showPreviousTab` | `Ctrl+Tab`, `Ctrl+Shift+Tab` |
| Close tab | `view.closeTab` | `Cmd+Shift+W`, hover close button |
| Close all other tabs | `view.closeOtherTabs` | `Alt`+click on close button |
| Reopen last closed tab | `view.reopenLastClosedTab` | `Cmd+Alt+Shift+W` (Option alternate) |

Our decisions for the tab commands (M3.2):

- Tab commands name a tab by its position in the strip, counting Font View as 1. View commands
  name a tab by its stable `id`, which `view.newTab` returns.
- A tab holds a list of glyphs, the edited one, its camera and its selection. Until text mode
  (M5) the first glyph of a new tab is the edited one.
- `view.editSelectedGlyphs` shows the tab that holds exactly the given glyphs, else opens one.
- Next and previous wrap around, Font View included. Closing the showing tab shows the tab to its
  left. The last 32 closed tabs can be reopened, each at its old position.
- A glyph that is removed leaves every tab; a tab left with no glyph closes.

The engine session keeps a tab strip per document (`crates/engine/src/edit_tabs.rs`), so every host of a session sees the
same tabs through `tabs.list`:

- A tab holds its text, current master, the layers picked for single glyphs, the edited side, and the settings of its
  two previews. Camera, scroll position and selection belong to the host.
- A tab's `id` is the `tab` of its text in the `editView` commands, which work on the showing tab when they name none.
- A picked layer that is deleted gives way to the layer of its master; undo brings it back. Choosing a master drops the
  picked layers.
- While Font View shows, `view.selectMaster`, `layers.select`, `path.editBackground` and the `preview` settings change
  the tab shown last. With no tab, only the master can be chosen: Font View's.
- None of this is an undo step or marks the document modified. A change reaches hosts as a `session` event with
  `area: "tabs"`. Closing the document drops its tabs.
- `preview.line`, `preview.render`, `preview.editViewLine` and `editView.layout` take what a call leaves out from the
  showing tab; the headless pointer tools edit what it edits.
- `file.open` opens no tabs by itself: `editView.openDisplayStrings` opens those the file stores, and `url.show` does it
  for the files it opens.

Edit View has two modes (`editView.textModeAndEditMode`, `editView.enteringEditMode`):

- **Text mode**: active while the Text tool (`T`) is chosen. Typing inserts glyphs; spacing and
  kerning are adjusted here.
- **Edit mode**: entered by choosing any other tool, by double-clicking a glyph in the tab, or by
  pressing `Escape` in text mode (the glyph after the cursor becomes the edited glyph).

Option alternates: several menu and context-menu items change while `Alt` is held
(`menus.optionRevealsAlternateItems`). In our registry each alternate is its own command.

## 4. Data model facts the chapter fixes

- **Points**: node = on-curve, handle = off-curve, point = either (`points.terminology`).
- **Node type**: smooth or corner, plus an independent super-smooth state (section 8). A smooth
  node forces its two handles onto one line; a corner node does not
  (`nodes.smoothAndCornerTypes`).
- **Paths** store points in direction order from the start node
  (`paths.pointsStoredInDirectionOrder`), can be open or closed, and carry: a locked flag, stroke
  attributes, pen points, and a mask flag.
- **Layer** holds an ordered list of shapes (paths and components), anchors with layer-unique
  names, and local guides. **Master** holds global guides. **Glyph** holds a locked flag and its
  own undo history.

Display conventions:

| Item | Drawn as | Row |
|---|---|---|
| Smooth node | green circle | `nodes.smoothAndCornerTypes` |
| Corner node | blue square | same |
| Handle | small circle with thin grey line to its node | `handles.display` |
| Open path ends | short blue strokes across the path; first node also a blue triangle | `paths.openEndMarkers` |
| Start node of closed path | arrowhead in path direction (green if smooth) | `paths.startNodeDisplay` |
| Node on a vertical metric line | beige diamond behind it | `nodes.metricLineHighlight` |
| Node in an alignment zone | beige circle behind it | same |
| Coincident neighbouring nodes | red circle | `nodes.duplicateHighlight` |
| Point of a locked path under the pointer | red | `paths.lockedPointsHoverRed` |

`view.showNodesInForeground` (`Cmd+Shift+N`, View › Nodes › In Foreground) toggles node display.

How GlyphCraft reads the conventions (M3.2, our decisions where the handbook is silent):

- Each item has its own colour and size in `theme::Tokens`, so a headless test can count them.
- The start node is the first on-curve node of the node list.
- A cubic segment's handles are joined to their own end nodes; a quadratic segment's handles are
  joined in order, as its control polygon.
- "Vertical metric lines" are the master's height metrics (ascender to descender, every metric
  but the italic angle). A node on one gets the diamond; a node inside a zone and on no line
  gets the circle.
- Coincident neighbours are consecutive on-curve nodes, the last and the first included on a
  closed path, with equal coordinates.

### Addressing (our design)

Every editing command names what it acts on; none reads the shell's selection. The full rules
are in decision 0004 › How commands name their targets. In short:

- `glyph` and `layer?` name one layer (default: the first master's layer); `side?` picks the
  foreground (default) or the background. Batch commands take `glyphs`.
- `points: [[shape, node]]` are indices in the layer's shape list and the path's node list, off-curve
  points included. A segment is named by the on-curve node that ends it. `shapes`, `anchors` (by
  name), `guides` (`{scope, index}`) and `annotations` complete the target object.
- `segment: [shape, node]` is a list of one. Each list holds at most 100,000 entries; repeated
  entries count once. Target lists need `glyph`; with `glyphs` they are an error.
- An address that does not resolve is an error and changes nothing. Commands that change a
  layer's structure return the new `selection`. Created or moved points are rounded to the grid.
- `layer.inspect` returns a layer with every address, so an agent can read before it edits.
- An editor turns its selection into these parameters with `crates/editing`, which needs no
  window: an `EditTarget` (glyph, layer, current master, side, path focus) resolves to the edited
  layer and the tools' scene; `selection_targets` fills each target kind a command declares; and
  `KeptSelection` empties the selection when the glyph, layer or side changes, keeps it on the same
  things after an edit, and brings back what was selected around the undo steps that undo or redo takes.
- A glyph lock (`glyph.toggleLocked`) keeps every command from changing the glyph's drawing
  (its layers, with their outlines, anchors, guides and width, and its metrics keys).
  - Named on its own, in a `glyph` parameter, a locked glyph is refused with a message naming it.
  - A run over several glyphs skips the locked ones and lists them in the reply's `skipped`, with
    the reason. A `glyphs` list, one name included, and the glyphs a command picks itself are such
    a run. When every glyph is locked, the run succeeds, changes nothing and makes no undo step.
  - A change that must reach every glyph to keep the font valid is refused while a glyph it would
    change is locked: masters, axes, units per em, and zone, stem and glyph names other glyphs use.
  - Unlocking, renaming and re-encoding the glyph stay allowed. Removing it does not: `glyph.removeGlyph` skips it.
- A drag or a dialog preview is one interaction: begin, any number of previews, then commit or
  cancel. While it runs, other editing commands are refused until it ends; queries still run. A
  preview that fails leaves the previous preview in place.

## 5. Drawing tools

### Draw (`draw`, `P`)

- Click: add a node; consecutive nodes form one path.
- Drag: add a node and pull out two handles (curve). Handle length sets curvature.
  - `Alt` during the drag: only the outgoing handle follows the pointer; the incoming handle
    stays as it was (gives a corner with handles).
  - `Cmd` during the drag: only the outgoing handle's length changes; both handles keep their
    common angle (asymmetric smooth node).
  - `Space` during the drag: move the node instead of shaping handles.
- In a glyph (else a font) with quadratic curves, the drawn curves are quadratic
  (`draw.curveTypeFollowsGlyph`).
- Undo and redo keep the drawing; `Backspace` removes its last node (`draw.undoKeepsDrawing`).
- Click the path's first node: close the path.
- Click a node of an existing closed path: open the path there (`paths.openAtNodeWithDrawTool`).
- `Shift`+click a segment: insert a node at the nearest extremum or inflection (section 14).

Headless: `path.addPath`, `path.insertNode` (inferred).

### Pencil (`pencil`, `B`)

Freehand drag converted to a Bézier path with few nodes. Works with tablets and styluses.

In GlyphCraft the options bar has Smoothing and a stroke thickness. While the line drawn last is the
one path selected and nobody has touched its nodes, Smoothing changes it, fitted anew to the
positions of the hand (`path.setNodes`). For any other path there is Simplify. With the Pencil and
the pens alike the thickness is that of the selected path when it has a stroke (`path.setStroke`).
Both numbers also hold for the next line.

Headless: `path.drawFreehand` with the positions of the hand. It fits them as the Pencil does, closes a line that ends
within 6 screen points of its start, and goes on from the end of an open path named in `continue`.

### Primitives (`rectangle`, `ellipse`, `F`)

One toolbar button with two modes. `Shift+F`, click-and-hold on the button, or the context-menu
items `tool.drawRectangle` / `tool.drawCircle` switch mode.

- Drag: draw the shape. `Shift` = square/circle. `Alt` = draw from the centre.
- Click without dragging: a dialog (`dialog.primitiveMeasurements`) takes typed measurements and
  creates the shape at the click. Ours has Width and Height fields (opening at 100 units) and puts
  the shape's bottom-left corner on the click; the handbook names neither.

Headless: `path.addRectangle`, `path.addEllipse` (inferred).

### Shared toolbar buttons (`tools.sharedButtonCycling`)

Tools sharing a button share a shortcut letter; `Shift`+letter switches to the other one, and
click-and-hold on the button lists them. Groups seen in this chapter: Select/Lasso (`V`), the two
Primitives modes (`F`), Erase/Knife (`E`). The appendix adds Select All Layers to the Select button.

**The toolbar in GlyphCraft (`editView.toolbar`, M3.2).** A row above the canvas with one button
per toolbar group of `tool.list`, in its order; an ungrouped tool has a button of its own.

- A shared button shows the active tool when it is one of its group, else the group's tool used
  last, else the first. It carries a small triangle in its corner.
- Click: `tool.select` for the tool the button shows. The active tool's button is highlighted.
- Holding a shared button for 0.4 s, or clicking it with the secondary button, opens a menu of
  the group's tools (icon, name, key). Releasing the hold selects nothing; choosing a row runs
  `tool.select`. A click outside the menu or `Escape` closes it.
- Hover text: name and key, as in `Knife (E)`.
- The buttons never take the keyboard focus, so the tool keys keep working after a click.
- The icons come from the framework's icon catalog.

### How GlyphCraft builds the drawing tools (M3.13)

Our decisions where the handbook is silent. Gestures the handbook documents and no video shows
follow the handbook.

- **One step per node.** Each node the Draw tool places is one interaction of existing commands,
  so one undo step: `path.addPath` for a path's first node; for the others a `command.batch` that
  adds the new segment as a path of its own and joins it with `path.connectNodes`, then
  `path.closeOpenPaths` to close. Continuing a path at its first node adds `path.reverseContours`
  so the path keeps its direction.
- **The path being drawn** is the open path the tool last added to. `Escape`, another tool, another
  glyph, or any other change to that path (an edit, an undo) ends it.
- **Handles.** The handle a drag pulls out of a node towards the next segment stays with the tool
  until the next node uses it, and is drawn as an overlay with the segment the next click would
  add. When a curved segment has a handle at one end only, the other handle stays in its node.
- **Drag modifiers.** `Alt` held from the press gives a corner with an outgoing handle only.
  `Alt` back on the node (a zero-length outgoing handle) keeps only the incoming handle. `Cmd`
  keeps the direction the outgoing handle had when it went down. `Space` moves the node and both
  handles.
- **Clicks on objects.** A click on a segment adds a node to its path there, without changing the
  shape; every weight gets it. While a path is being drawn, the click
  places its next node on the segment and leaves the clicked path alone (question 3). A click on an open end continues that path; while drawing, it joins the
  two paths. A click on a node of a path, while not drawing, opens a closed path there or splits
  an open one (`path.deleteAndBreak` on the segment ending there, then the segment added back
  and joined, so the outline does not change). `Shift`+click on a segment inserts at an extremum
  or inflection even while drawing; a segment that has neither takes a plain click.
- **Closing on the start node by a drag** shapes the start node's handles as a drag shapes a new
  node's: the closing segment's handle mirrors the pointer, the start node's existing outgoing
  handle follows it.
- **Pencil.** The hand's positions are averaged along the line (10 screen points to either side) and
  fitted with cubic curves within 2.5 screen points (a quadratic spline through the samples,
  simplified with kurbo); a piece that stays that close to its chord is a straight line. Turns of 60°
  or more, read 8 screen points before and after, stay corners, and curves get nodes at their extremes
  by the rules of Add Extremes. Of two nodes nearer than 14 screen points one goes, unless both are
  corners. Smoothing scales the fit and the averaging. A stroke that ends on
  its start, within the hit tolerance, gives a closed path. One stroke is one undo step.
- **Primitives.** The press and the pointer snap like dragged points (`Ctrl` suspends it). A click
  asks for `dialog.primitiveMeasurements` with the click's position.
- **Shared buttons.** The letter returns to the group's tool used last (the first one before any
  was used); `Shift` with the letter steps to the next one. The tool table's shortcut letters
  define the groups, so a new tool only needs its entry in that table.

## 6. Selecting

Tools: `select` (`V`), `lasso` and `selectAllLayers` (`V` / `Shift+V`).

- Marquee drag selects nodes **and** handles inside it; `Alt` restricts it to nodes
  (`selection.marqueeSelectsNodesAndHandles`).
- `Ctrl` during a marquee drag rotates the marquee; release `Ctrl` to continue resizing at that
  angle (`selection.slantedMarquee`).
- Click a point or segment to select it; `Shift` toggles membership
  (`selection.shiftExtendsOrReduces`). Handles are selectable independently of their nodes.
  A `Shift` press on an unselected object adds it and can drag the selection; on a selected one
  the toggle waits for the release (`selection.shiftPressDrags`).
- Double-click near a segment selects the whole path (`selection.doubleClickSelectsPath`).
- Lasso: drag a free-form region.
- A segment counts as selected when both end nodes are selected or one of its handles is
  (`selection.segmentCountsAsSelected`). This definition is used by Shift+Delete and Open Corner.

- After an edit the same things are selected as before it, whatever their numbers are now. They are
  found by their ids (`glyphcraft_tools::Held`); what is gone is no longer selected. A command that returns a `selection` says itself what is selected.
- Undo and redo bring the selection back only if the steps taken changed the open letter or its global guides: undo what
  was selected before the oldest step taken, redo what was selected after the newest. A step made in another tab, or while
  another glyph, layer or side was shown, brings nothing back; the selection then stays on its things as after an edit.
- A drag or a dialog that ends without an undo step leaves selected what was selected when it began, or what was selected
  last while it ran, also when a preview took that away. A drag that `Escape` cancels always goes back to its beginning.
- A name typed for a new anchor or note belongs to the step that added it. A new note left empty goes with its step, and
  what was selected before it is selected again.
- Of a batch's steps, one that is alone in returning a `selection` of the open layer says what is selected. When several
  do, each names only its part, and the selection stays on its things.

Commands:

| Command | Shortcut | Notes |
|---|---|---|
| `edit.selectAll` | `Cmd+A` | Two-stage: first all paths; if all paths are already selected, anchors and components too |
| `edit.deselectAll` | `Cmd+Alt+A` | |
| `edit.invertSelection` | `Cmd+Alt+Shift+I` | |
| `selection.selectNext` / `selection.selectPrevious` | `Tab` / `Shift+Tab` | Needs exactly one node or handle selected; also steps through anchors and through guides |
| `selection.set`, `selection.selectInRegion` | – | Inferred headless forms of click / marquee / lasso |

These commands, `edit.recallSelection`, `annotation.selectAll` and the path focus commands (§ 16) act on editor
state, which the engine does not hold. The window runs them as shell commands; a headless tool session
(`crates/editing/src/commands.rs`) takes the same ids, parameters and messages from tool keys, menu shortcuts and
`edit.command`.

### Select All Layers (`selectAllLayers`, M3.28)

The handbook names the tool only in its appendix: `Shift+V`, with every master's outline drawn in its
`Master Stroke Color`. What it selects is our guess (question 32). It is the Select tool with its edits made
on every layer that matches the edited one, in one undo step (`crates/tools/src/all_layers.rs`).

- A press, a marquee, `Tab` and the selection commands work on the edited layer. The selection holds its
  addresses, which are the same points on the matching layers.
- The matching layers are those of `matchLayers` and the "in All Masters" commands (§ 11): master,
  intermediate and alternate layers with the edited layer's shapes and node types. The others stay as they
  are; a master or intermediate layer among them is named in the status line after each edit.
- Moves, copies, nudges and the arrow keys use the same offset on every layer. Each layer's handles follow
  its own smooth nodes. Reshaping a segment moves its point at the same `t` by the same offset.
- Toggling a node, converting a line, deleting, and deleting with a break run the forms for all masters.
- On the edited layer only: guides, annotations, PostScript hints, smart handles. Not in this tool: the
  bounding-box knobs, Tunni lines, sliding, and joining an open end to another by dropping it there.
- On the background or a backup layer it edits that layer alone.

`layer.displayAllLayers` gives a canvas what to draw: each layer's outline, its master's stroke colour,
whether it follows or why not, and where the selected points lie on it.

### Canvas context menu

The handbook says only that a right-click or `Ctrl`+click opens the context menu for the item
under the pointer (`select` row). Tutorial videos show which items appear for a selected corner
node, segment or path (rows `path.reconnectNodes`, `path.openCorner`, `path.sharpenCorner`,
`path.makeNodeFirst`). The rest is our design, documented but not yet observed:

- Any tool opens it, unless a drag is in progress. On the Mac, `Ctrl`+click opens it and
  `Ctrl`+drag still reaches the tool.
- The click is hit-tested like a tool click. An object that is not selected becomes the
  selection; a selected one keeps the whole selection. A click on empty canvas keeps the
  selection, and so does one on something locked: its section (`canvas.locked`) holds only the
  command that unlocks it.
- Sections, split by a separator: first the object's (`canvas.node` for a node or handle,
  `canvas.segment`, `canvas.anchor`, `canvas.component`, `canvas.guide`; `canvas.path` when the
  object's path has every on-curve node selected), then the glyph's (`canvas`). On empty canvas
  the object section follows the selection: a whole path, else nodes, guides, anchors,
  components. A command listed for both sections shows in the first.
- Items keep a fixed order. They are greyed out as menu items are (below).
- An item runs with targets from the selection, plus what the click adds: the clicked segment
  (`segments`, and `near` for `path.insertNode`), the clicked node for `path.makeNodeFirst`, the
  clicked guide for `guide.toggleMeasurement`, and the click position (a clicked node's position)
  for `guide.add` and `guide.addGlobal`. `guide.add` with exactly two nodes selected goes through
  them. `path.setMask` masks the selected paths, or unmasks them when all are masks.

**Menu greying.** An item is enabled when its command's own check passes and the selection
supplies its targets. A command that takes selection targets (`points`, `segments`, `shapes`,
`anchors`, `guides`, `annotations`) needs at least one of them, unless it also takes `glyphs`
(it then acts on whole glyphs) or acts on the whole layer without them (`edit.copy`, `edit.cut`,
`path.expandOutline`). Segments come from § 6's rule; a command that takes `shapes` but not
`points` also gets the paths with every on-curve node selected.

## 7. Moving

Implemented by `selection.move {dx, dy, mode}`; arrow keys call it with ±1, `Shift` ±10,
`Cmd` ±100 (`move.arrowKeyIncrements`).

Nodes:

- Unselected handles attached to a moved node travel with it (`move.nodesCarryHandles`).
- `Alt`: move only the selected points (`mode: pointsOnly`).
- `Ctrl+Alt`, or `Alt` pressed after a drag has started: **nudge**. Selected nodes move and the
  neighbouring unselected handles are rescaled proportionally so adjacent curves adapt
  (`move.nudge`, `mode: nudge`).
- `Shift` during a drag: horizontal or vertical only, whichever is nearer, for everything the drag
  moves; a lone handle keeps to the axes through its node. Snapping works along the drag only
  (`move.shiftConstrains`).

Handles (`move.handles`, `move.mirrorHandleAcrossSmoothNode`):

- Drag or arrow keys; all selected handles move together.
- A dragged handle snaps level or upright with its own node, and to nothing else.
- `Alt`+drag from a corner beside a straight segment pulls a handle out of it, on the side of the drag; the segment becomes a
  curve in all masters. The Draw tool does the same from every node it would not go on from (`crates/tools/src/pull.rs`).
- `Alt`: angle preserved, only length changes (`mode: pointsOnly`).
- `Ctrl+Alt` on a handle of a smooth node: the opposite handle takes the same length and the
  matching angle (`mode: mirror`).

Segments (`move.dragSegment`):

- Drag: both end nodes and their handles move.
- `Alt`+drag: handle lengths change along their existing angles (`path.reshapeSegment`).

Dragging is subject to magnetic guides and snapping (section 20); `Ctrl` suspends both.

Construction details where the handbook is silent (our design, `inferred`):

- Nudge scales each unselected handle of a segment with one moved end, per axis, between the
  fixed end and the moved one. Horizontal and vertical handles stay so. When the two ends line
  up on an axis, the handle next to the moved node moves with it and the other one stays.
- Moving a handle of a smooth node that stays turns the opposite handle onto the same line,
  keeping its length. When the other side of the node is straight, the handle slides along that
  line instead.
- Moved points are rounded to the grid; points that do not move keep their coordinates.
- `duplicate` with part of a path selected copies the segments whose two end nodes are selected,
  as open paths. A copied anchor gets the first free name of the form `top.1`. Corner, cap and
  segment components and brushes are copied with the nodes they sit on.
- The Select tool reads `Alt` at mouse-down by what is selected. Something to copy (a whole
  path, a segment with both end nodes selected, a component, an anchor, a guide): a duplicate.
  Lone nodes with nothing to copy: `pointsOnly`. Handles only: `pointsOnly` while `Alt` is held,
  `mirror` while `Ctrl+Alt` is held. A cubic segment pressed on its own: `path.reshapeSegment`.
- In every mode but `pointsOnly`, a smooth node with a line on one side keeps the handle on the
  other side in line with it: when the node, the line's far end or (nudging) the handle moved, the
  handle turns about the node onto the line and keeps its length (`nodes.tangentFollowsLine`).
- `mirror` puts the opposite handle of a smooth node at the moved handle's mirror image through
  the node. A corner node's other handle stays. When the other side is straight, the handle
  slides along that line as in `normal`.
- `path.reshapeSegment {segment, t, to, matchLayers?}` keeps the end nodes and both handle directions. The
  point at `t` is linear in the two handle lengths, so it solves a 2×2 system for them; with
  parallel handles it takes the smallest change that gets nearest to `to`. Each length stays
  between 1 unit and 10 times the larger of the end nodes' distance and the current lengths;
  when one is held, the other is solved again with it fixed. The tool keeps `t` from 0.01 to
  0.99, where the point depends on the handles.
- `selection.setPosition` and `selection.getInfo` measure a whole path (every point named) and a
  component by their outlines, and anything else by its points.

## 8. Converting nodes and segments

- `path.toggleNodeType` (`Return`, or double-click a node): smooth ↔ corner for the selected
  nodes. A straight segment stays straight. In the editor, a node between two straight segments gets both
  handles instead (`path.convertNodes`), unless other nodes are selected with it. Corner → smooth lines up the two handles, or turns the
  handle beside a straight segment onto that line, which can change the outline. That handle
  stays where it is when it is the only one of a curve between two smooth nodes.
- `path.toggleNodeTypeKeepingOutline` (`Alt+Return`, `Alt`+double-click): same, but nothing moves.
- `path.convertSegmentToCurve` (`Alt`+click a line segment): adds a handle at each end node. With
  `Shift` too, one handle is horizontal and the other vertical (`orthogonal: true`,
  `segments.orthogonalHandles`).
- Curve → line: delete one or both handles of the segment (`segments.deleteHandleMakesLine`).

### Tidy up Paths (`path.tidyUpPaths` `Cmd+Shift+T`, `path.tidyUpPathsForAllMasters` `Cmd+Alt+Shift+T`)

Scope: selected nodes, else all nodes of the layer; the all-masters form covers every master of
the selected glyphs. It

1. sets each node's smooth/corner type heuristically,
2. removes handles of segments that are in fact straight,
3. removes on-curve nodes lying exactly on the straight line between their neighbours,
4. merges adjacent nodes with identical coordinates.

Caution carried by the reference: removing "redundant" points in one master can break point
compatibility with others (`tidyUp.mayBreakCompatibility`). The all-masters form takes a node out only
where no master needs it, so masters that matched still match.

### Simplify (`path.simplify`)

Our own: the curves of the selected paths, else of all, are drawn again with as few nodes as stay
near them. Corners, straight segments, the ends of an open path and the first node of a closed one
stay; a run of curves between two of them that would not lose a node is left alone. `smoothing`, 0
to 100, stands for a distance from 0.5 to 8 thousandths of the em. Like Tidy up Paths it can break
point compatibility, and says so.

### Super-smooth nodes (`path.toggleSuperSmooth`, `Alt+Shift+Return` or `Shift`+double-click)

A per-node state whose effect depends on the neighbouring segments:

- **Curve–curve** (star icon, `nodes.superSmoothBetweenCurves`): the rendered outline has G2
  continuity at the join (same tangent and same curvature radius on both sides). The effective
  on-curve position differs from the drawn node; the drawn path shows grey underneath and a
  small grey dot marks the effective node. Built: the two handles stay, and the outline passes
  the node on the line between them where both curvatures are equal (`crates/model/src/super_smooth.rs`).
  A node for which there is no such place is drawn as the ordinary node it is, with a gray star
  outline behind it; Properties says why. It keeps its state and works again once the handles
  allow it.
- **Line–curve** (half square / half circle icon, `nodes.superSmoothBetweenLineAndCurve`): the
  curve begins earlier on the straight segment and runs to the same handle. Built, by our own
  construction: it begins as far before the drawn node as the handle is beyond it, which makes the
  curvature there a quarter of the drawn one (not zero). The handle must continue the line, and the
  line must be long enough (at most 0.9 of it, or 0.45 when a curve begins on it from both ends);
  otherwise the command refuses the node. The canvas draws the node as a drop, the drawn course
  pale and a mark on the line where the curve begins.
- The exported font contains ordinary points (`nodes.superSmoothResolvedAtExport`).

## 9. Scaling and rotating

- **Bounding box** (`view.showBoundingBox`, `Cmd+Alt+Shift+B`): shown for multi-node selections,
  eight knobs. Drag a knob: scale about the opposite knob; `Shift` proportional; `Alt` about the
  box centre (`boundingBox.scaleKnobs`). `Cmd` on the knob of a side: skew, the opposite side stays,
  with `Alt` the box centre (`boundingBox.skewSides`). Drag just outside the box: rotate about the opposite
  knob; `Shift` in steps of 90°; `Alt` about the selection centre (`boundingBox.rotateOutside`).
- **Rotate tool** (`rotate`, `R`) and **Scale tool** (`scale`, `S`): click sets the origin, drag
  transforms the selection. `Shift` = 90° steps (rotate) or proportional (scale).

How GlyphCraft does it (our design):

| Part | Behaviour |
|---|---|
| box | the box a box origin uses (`04-palette` › Transformations), drawn 6 screen points outside the selection with the knobs on it, so knobs do not cover nodes; shown with the Select tool for more than one item or a whole shape |
| rotate band | 16 screen points around the drawn box, outside the knobs and away from any object the Select tool could hit; the side of the box the press is on names the grabbed knob |
| drags | one interaction each; every preview runs `transform.scale` or `transform.rotateCounterclockwise` with the fixed point as `origin` (`[x, y]` for a knob and a placed point; a point of the box, a metric or the layer's centre by name for the Rotate and Scale tools), measured from the press |
| proportional | both axes take the factor that differs more from 1 |
| tool origin | the origin of the transformations (`transform.setOrigin`, `04-palette.md`), one for the tools, the buttons and the menu: one of the nine points of the selection's box, its centre at first, or the point a click with the tool places; drawn as a red ring with a crosshair |
| Scale tool factors | the pointer's distance from the origin over the press's, per axis; an axis on which the press lies within the drag threshold of the origin keeps its size |
| nothing selected | the tools transform the whole layer, as the Palette does |
- **Info box** with several nodes selected (`infoBox.selectionGeometryFields`,
  `infoBox.pointCounts`): X, Y, width, height; a reference-point grid choosing the origin; a lock
  linking width and height; counts of selected points and of all points on the layer.
- All numeric fields step with `Up`/`Down`, ×10 with `Shift` (`numberFields.arrowKeyStepping`).
- Further transforms live in the Palette (documented with the Palette).

## 10. Aligning (`path.alignSelection`, `Cmd+Shift+A`)

General case: selected nodes, handles and anchors are brought to one shared X or Y. The axis is
chosen automatically, flattening whichever extent (width or height) of the selection is smaller.
Which coordinate they land on (min / centre / max) follows the transformation origin currently
set in the Palette's transformations section.

Special cases:

| Selection | Result | Row |
|---|---|---|
| 1 anchor + 1 point | anchor moves horizontally over the point, italic-angle corrected | `align.anchorToPoints` |
| 1 anchor + 2 points | anchor centred between the points, italic-angle corrected | same |
| 1 node + 1 component | component moves so its origin point is on the node; node fixed | `align.componentOriginToNode` |
| 1 node only | node moves onto the nearest background-layer node | `align.singleNodeToBackground` |

Component origin point (`align.componentOriginPoint`): the `origin` anchor of the referenced
glyph if present; else baseline × left sidebearing for upright masters; for italic masters,
baseline × the vertical through the point where the slanted LSB crosses half the x-height.

Equivalent manual route: set width or height to 0 in the Info box (`align.viaZeroDimension`).

Headless form (our design): `axis` is `auto`, `vertical` (the points share one x) or
`horizontal` (they share one y). The coordinate is the origin's: for a box origin, the left,
centre or right (bottom, centre or top) of the box around the points; for the other modes, the
origin point's x or y. Whole paths named in `shapes` take part with all their points; a single
node with no background node to go to, or fewer than two points, changes nothing and the result
carries a message. The anchor and component cases are M6.

## 11. Duplicating and deleting

- `Alt`+drag a selection drags a copy (`duplicate.optionDrag`). With a partial path selected the
  selected segments are copied. Works for anchors and guides too. Copy/paste is the alternative.
- `edit.delete` (`Delete`): removes selected nodes while keeping the path closed, refitting the
  neighbouring handles to approximate the old segment. Also removes anchors and free pen points.
- `edit.deleteInAllMasters` (`Alt+Delete`): the same in every master ("In all masters" below).
- `path.deleteAndBreak` (`Shift+Delete`): removes the node **and** both adjoining segments,
  opening the path. With whole segments selected, only those segments go; a selected handle
  selects its segment.
- `path.deleteAndBreakInAllMasters` (`Alt+Shift+Delete`).

Construction details (our design): `edit.delete` removes a path left with fewer than two on-curve
nodes. `path.deleteAndBreak` removes only the segment between two neighbouring selected nodes (or
a segment named in `segments`, or one with a selected handle); a selected node at neither end of
such a segment goes with both its segments. What is left becomes open paths, in the place of the original.

### In all masters

The node commands have a form that acts on every compatible layer of the glyph (release notes of
the reference app, builds 3806 to 4002): Delete, Delete and Break, Insert Node, Convert Segment to
Curve, Toggle Node Type, Make Node First, Connect Nodes, Close Open Paths, Open Corner, Reconnect
Nodes, Align Selection, Cut with Line. The ids end in `InAllMasters`. Holding Option changes the
menu or context menu row to the form; `Alt+Delete`, `Alt+Shift+Delete`, `Alt+Shift`-click on a
segment with the Draw tool and `Alt` at the end of a Knife drag run it directly.

- The layers are the master, intermediate and alternate layers whose shapes and node types (on the
  edited side) equal the edited layer's; a layer is compatible when it has the same paths with the
  same node types in the same order of the node lists, and the same components. Backup layers take no
  part.
- The addresses are the edited layer's. One undo step holds the whole edit.
- A master or intermediate layer that differs is left alone and named in the status line; one
  without any shape is left alone silently.
- What depends on the drawing is settled on the edited layer: the `t` of an inserted node and of a
  cut, the new type of each toggled node, the corners that open, how nodes pair up, Align
  Selection's axis. Two open ends become one node only where they meet on every layer.
- Where the edit would still leave a layer incompatible, or a layer refuses it, nothing changes
  and the message names the layer.

## 12. Opening, closing and cutting paths

- Open: Draw tool click on a node (section 5). Then pull the ends apart with Select.
- Close by hand: drag one open end onto another with Select (`paths.closeByDraggingEnds`).
- `path.connectNodes` (context menu, two open ends selected): adds a straight segment between them.
- `path.closeOpenPaths` (context menu): closes each selected open path.
- Ends within half a grid step of each other become one node when connected or closed; otherwise
  a straight segment joins them (our design). Dragging an end onto another runs the move and
  `path.connectNodes` as one step. Two joined paths become one at the lower shape index, keeping
  that path's direction.
- **Knife** (`knife`, `E` / `Shift+E`): draw a cutting line over a path with a drag; the path is
  split and each piece closed along the cut. Across several overlapping paths the cut pieces are
  rewired with one another, each on one side of the cut. Headless: `path.cutWithLine` (inferred). `Shift`
  keeps the line level or upright, in an italic also along the slant or at right angles to it (ours).
- **Erase** (`erase`, `E` / `Shift+E`) shares the button. In the PDF edition of the handbook (August
  2026), § 3.2.10, a click deletes a node and `Alt`+click a segment. Ours takes away the area it
  covers (`path.erase`), by click or drag, one undo step on release; `Shift` keeps the way horizontal
  or vertical. A closed path stays closed, a piece cut off becomes a path of its own, a line loses
  the part the eraser passes over. With paths selected only those change. Locked glyphs and paths,
  and paths outside the path focus, are left alone.

## 13. Open corners and reconnecting

- `path.openCorner` (context menu): a selected **corner** node becomes two nodes with a small
  crossing overlap, making the two segments independently editable and easing interpolation.
  No effect on smooth nodes. With a segment selected, or one of its handles, both of its end nodes
  are opened.
- `path.reconnectNodes` (context menu): on the two nodes of an open corner, restores the single
  corner. On any even number of selected nodes, pairs each with its nearest selected neighbour
  and rewires through the pairs.
- Overlap size ≈ half the master's first vertical stem and half its first horizontal stem
  (`openCorner.overlapSize`). Reads master stem values from Font Info.
  A master with stems of one direction only uses that stem for both; a master without stems
  uses 4% of the em (our choice); `path.openCorner`'s `overlap` parameter overrides both.
  `path.setCorner` with the kind `open` and no `size` opens a corner by the same two lengths.
- An opened corner whose triangle is small relative to the adjacent visible segments is treated
  as invisible in the result, so it may also sit on the outside of a shape; above the threshold
  it shows (`openCorner.invisibleWhenSmall`). The size test is glyphsLib's, and only a corner whose
  loop lies on the outside and is closed by a straight segment counts (`40-compile.md` § 1.2). An
  export erases such corners where the source asks; Fill Preview, the Preview panel and the preview
  command fill the outline without them; and Remove Overlap erases them first in a font whose
  export erases them in every glyph.
- `path.sharpenCorner` (context menu, below Open Corner): seen in tutorial videos with nodes, a
  segment or a path selected; what it does is unknown (question 31).

## 14. Path direction

Rule (`paths.directionConvention`): outer contours counter-clockwise, enclosed ones clockwise.

- A closed path drawn or pasted wholly inside another becomes a hole in it, and is filled inside a hole
  (`paths.insideIsHole`, our choice). Only the new path turns.
- `path.makeNodeFirst` (node context menu): choose the start node of a closed path.
- `path.reverseContours` (Path menu; context menu "Reverse Selected Contours" / "Reverse All
  Contours"): reverse every selected path; with no selection, every path on the layer.
  `Alt` → all masters (`path.reverseContoursForAllMasters`). A closed path keeps its start node.
- `path.correctPathDirection` (`Cmd+Shift+R`): for the current layer or every selected glyph
  layer, derive directions from nesting. Side effects: shape order is rearranged and each start
  node moves to the path's bottom-left node. Pressing it on two overlapping paths is the quick
  way to punch a counter.
- `path.correctPathDirectionForAllMasters` (`Cmd+Alt+Shift+R`): all master layers plus alternate
  and intermediate layers; other non-master layers are left alone.

## 15. Extremes and inflections

Definitions in `extremes.definitions`.

- Draw tool `Shift`+click on a segment: node at the nearest extremum **or** inflection.
- `path.addExtremes`: all paths of the active layer. Skips an extreme that would leave a very
  short segment. A node just off an extreme is moved onto it, shape preserved as well as
  possible, and its handles made exactly horizontal/vertical.
- `path.forceExtremes` (`Alt` alternate): no short-segment exception.
- Export-time alternative: Filter custom parameter `AddExtremes`
  (`extremes.addedAtExportByFilter`).

## 16. Focusing and locking

| Feature | Commands | Effect |
|---|---|---|
| Path focus | `path.focusOnSelectedPath`, `path.clearFocusOnPaths` | View state: only paths with a selected point keep their on-canvas controls. Scripts and filters unaffected. |
| Path lock | `path.lockPath`, `path.unlockPath` | Stored on the path: its points cannot be selected or edited in Edit View. Scripts and filters can still change it. The same holds for a locked component, guide, anchor and image: a press goes through it to what lies beside or under it, Select All, Invert Selection, Tab and a selection box leave it out, and what is locked while it is selected leaves the selection, so no key reaches it. |
| Glyph lock | `glyph.toggleLocked` ("Locked" in the glyph context menu) | Stored on the glyph: **nothing** may modify it, including filters, plug-ins and scripts. Lock icon top-right in Edit View and Font View. |

Path focus ends when the edited glyph, layer or side changes. A headless session reports it as `focus`.

Engine consequence: every engine command must check the glyph lock and refuse or skip the glyph (§ 4,
"Addressing", gives the rule); the path lock is
enforced by the interactive tools, and by Remove Overlap and the booleans, which leave a glyph alone in
which they would change a locked path. The engine checks the lock on every edit, whichever
command makes it, so a command that forgets the check still cannot change a locked glyph.

## 17. Strokes

Panel `palette.stroke` (bottom right of the Palette; visible only with Show Info on and a path
selected). Headless: `path.setStroke` (inferred).

- Width and height in font units; no height → width used for both
  (`stroke.nonDestructiveAttribute`). Applies to open and closed paths.
- Fill (closed paths): also fill the interior (`stroke.fillForClosedPaths`).
- Position in percent: 0 centre, −100 fully left, 100 fully right, any value between
  (`stroke.position`).
- Join: four styles. Caps (open paths, start and end separately): five styles, including round
  inset and axis-aligned. Axis-aligned snaps to X or Y, whichever is nearer the cap's
  orientation; click-and-hold forces an axis (`stroke.joinsAndCaps`).
- Display: source path light grey, stroke outline black (`stroke.display`).
- `path.expandOutline` (context menu) bakes the stroke into normal outlines;
  `path.expandOutlineForAllMasters` with `Alt`.

How GlyphCraft builds a stroke (our construction, `glyphcraft_pathops::stroke_outline`):

| Part | Geometry |
|---|---|
| Band | Between two offset curves of the path (kurbo's offset curves), `width` across; `position` p puts the edges at (p − 1) and (p + 1) half widths to the right of the path |
| Elliptical pen | Width is the pen's horizontal size and height its vertical size. The band is built with a round pen in a space squeezed along the longer axis, then stretched back, so round parts become elliptical. The two sizes may differ by a factor of at most 100 |
| Miter join | The outer edges extended until they meet; beyond 4 half widths, a bevel |
| Bevel join | A straight line across the outer side of the corner |
| Round join | A circular arc around the node on the outer side |
| Round full join | Round on the outer side; the inner corner is filled with an arc of half the stroke width |
| Butt cap | Square across the band at the end node |
| Square cap | The band extended by half its width |
| Round cap | A half circle beyond the end node |
| Round inset cap | The band shortened by half its width, then a half circle, so the stroke ends at the end node |
| Axis-aligned cap | Cut along the X or Y axis through the middle of the band at the end node: the axis nearer the butt cut (vertical for a path that ends at 45°), or the forced one. A path that ends within about 6° of a forced axis gets a butt end |
| Fill | A closed path's own area is added to the ring |

A straight end, butt or axis-aligned, cuts the whole stroke along its line where the path turns
shortly before the end: the band before the turn would otherwise reach past the end as a spike.
That holds for turns up to about 75°; a sharper one is a foot of the drawing and stays. The rest of
the path may pass in front of its own end. The strokes of a variable font and those with node
widths keep the plain construction, one piece per segment, without this cut.

The pieces (one per segment, join and cap) are united with the nonzero rule, so the outline has no
overlaps. A curve that turns tighter than the band reaches is cut into stretches that turn by about
a quarter turn at most, and each stretch's band is united on its own first, so no part of the stroke
cancels another. Expand Outline on a layer drawn with quadratic
curves (a quadratic segment among its paths, or no curve in a font drawn with quadratic curves)
rewrites the outline's cubics, caps and joins included, as quadratic splines within 0.25 units.

Contours less than half a unit thick on average, left over where pieces almost meet, are dropped.

Expand Outline draws the united outline again with few nodes (`glyphcraft_pathops::redraw_stroke`):

- Nodes stay across from the nodes of the stroked path, at the tips of round caps and at corners.
- Between two of them an edge is one curve, or as many as keep it within about half a unit.
- Steps shorter than 1.5 units between two pieces go. Straight edges stay as they are, and a curve
  within 0.05 units of a straight line becomes one.
- For strokes under 8 units these distances, and the one for dropped contours, shrink with the width.
- Expand Outline for All Masters does this only where the masters agree in points before and after.

**Between masters** (`stroke.interpolates`, `crates/interp/src/stroke.rs`): a static instance and
an interpolated layer blend the strokes of matching paths before the outline is built.

| Value | Rule |
|---|---|
| Width, position | Weighted as horizontal coordinates |
| Height | Weighted as vertical coordinates. A master without a height counts its width. Written when a master states one, or when the two directions' weights give a height other than the width |
| Node widths | Weighted as horizontal coordinates, when some master gives the node its own. A master that does not counts the path's |
| Width points | Place and widths weighted as horizontal coordinates. A master without any on a segment counts the widths its stroke has at the others' points. With different numbers of points the heaviest master's stay |
| Master without a stroke on the path | Width 0; its position is that of the heaviest stroked master |
| Join, caps, fill, mask | The heaviest master's |
| Angle of the nib | Weighted as horizontal coordinates, the short way round. A master with an even stroke takes the angle of the heaviest master with a nib |
| Tip | The heaviest master's. Masters with other tips are named in the export report |
| Expression that is not a number | The heaviest master's value |
| Limits | Widths from 0 to 10,000; height within a factor of 100 of the width; position from −100 % to 100 % |

A command that adds or takes away nodes on several layers at once keeps their numbers of width points alike: where a new node
would leave one layer with fewer points on a segment than another that has some there, it gets more, as wide as its stroke is
there. When the numbers differ on some segment before the edit, nothing is added.

The export report of an instance names the glyphs whose masters disagree on having a stroke, on a
join, cap, fill or mask or on the number of width points of a segment, those with such an
expression, and those whose width comes out as 0.
Values are not rounded.

**In variable and interpolatable fonts** (`stroke.variableFonts`,
`crates/compile/src/var/strokes.rs`): a stroked glyph whose outline, as described above, is the same
in every source keeps it. Where it differs, each source layer (masters, intermediate layers and the
locations where the glyph is drawn inside another) has its stroked paths replaced by compatible
strokes (below), so the glyph has overlapping contours. A glyph whose outlines differ and cannot be
built that way is refused:

- a mask whose results have different points (mask results with the same points are used);
- a stroke on some sources only, or on different paths;
- different numbers of width points on a segment, when more than one source has some there and the
  united outlines differ;
- an oval nib against a flat one, when the united outlines differ in points;
- a flat nib whose path has widths of its own at nodes or width points, in more than one source;
- joins, caps or fill that differ, when the united outlines differ in points. When they happen to
  have the same points they are used as they are, with a warning.

Static fonts and instances keep the united outline.

The offsets, the mitre, the arcs, the cap edges and the axis-aligned cut are the ones Offset
Curve's Make Stroke uses (`crates/pathops/src/stroker.rs`). A centred stroke with equal width and
height and round caps covers the same area as Make Stroke with equal distances, position 50 and
round caps.

How GlyphCraft's Stroke section works:

- A path counts as selected when it is selected whole or one of its nodes or handles is. With
  several, a field shows a value only when every selected path has it.
- First come four buttons: *No Stroke*, *Even Stroke*, *Oval Nib*, *Flat Nib*, and the angle of a nib. They act on every
  matching master in one undo step (`matchLayers`), each with its own sizes, since the masters need the same kind of stroke
  for a variable font. The numbers belong to the master one works on.
- A new stroke begins as wide as the one selected last, in each master; else as wide as the first vertical stem of the
  master; else as a twelfth of the em. A nib begins at 30° and a quarter as thick as it is wide.
- With a stroke: width (empty or 0 removes the stroke in every matching master), height (empty means an even stroke),
  position with the presets −100, 0 and 100, Fill for closed paths, the joins, and for open paths the five start caps and
  the five end caps. A flat nib has no position, joins and caps; what was set comes back with another tip.
- Each control runs `path.setStroke` with only the key it changes.
- A click on the axis-aligned cap uses the automatic axis. Holding it for half a second opens a
  menu: automatic, X axis, Y axis. The forced axis is stored once per path, so it serves both
  ends.

Storage: the path attributes `strokeWidth`, `strokeHeight`, `strokePos`, `lineJoin` (0 miter,
1 round, 2 bevel, 3 round full), `lineCapStart` and `lineCapEnd` (0 butt, 1 round, 2 square,
3 round inset, 4 axis-aligned) and `fill`, as `docs/spec/30-source-formats.md` § 2.7 lists them.
`strokePos` follows the format version (version 3: 0 right, 0.5 centred, 1 left; version 4: −1
left, 0 centred, 1 right); a document not read from a `.glyphs` file is saved as version 3 and uses
that form. No stored position is a centred stroke. Cap code 4 and the forced cap axis (the native
key `lineCapAxis`, `x` or `y`) are not confirmed against the reference's files. A UFO keeps these
attributes in the glyph lib (`com.glyphcraft.pathAttributes`).

### Nibs

A stroke with a height of its own is drawn with a nib (`crates/model/src/nib.rs`, `crates/pathops/src/nib.rs`): as wide as
the stroke, as thick as the height, and held at one angle all along the path. Thick and thin follow from the direction of
the line. Our design, after the calligraphic brushes of drawing apps.

- **Angle:** degrees counter-clockwise from level, above −90 and at most 90, since a nib looks the same after a half turn.
- **Oval tip:** the elliptical pen of the table above, turned. The path is turned by minus the angle, stroked and turned
  back. Level and upright ends stay level and upright on the page. At 0° it is the stroke of a width and a height.
- **Flat tip:** a rectangle with sharp corners. The stroke is the area it covers on its way. It lies centered on the path
  and makes the ends and corners; position, joins and caps are stored and not used. Each curve is split where it runs along
  a side of the nib, and each stretch between is one contour: the path moved by two corners of the nib, joined by the
  nib's own corners. Masters that turn in other places get stretches without length, so that all have the same nodes.
- **Widths at nodes and width points:** they scale the nib there, thickness included. The angle of a width point does not
  turn a flat nib. An oval nib at 0° keeps its thickness there when its tip is stored with the path, as it
  is for every nib made here; without the key, the stroke is even.
- **Transforming:** turning a whole path turns its nib; mirroring mirrors it; scaling and slanting leave it, as they leave the
  width. Moving nodes leaves it. A component turned or mirrored with its strokes turns and mirrors their nibs.
- **Storage:** the native keys `nibAngle` and `nibTip` (`oval` or `flat`) of the path's attributes, in `.glyphs` and UFO.
  *Oval Nib*, a height given to an even stroke and a given angle write the tip. A path that came without a key gets none.
- **Variable fonts:** points move on straight lines while a nib turns, so a stroke is thinner halfway between two angles, by
  3 % for a turn of 30°. A wider turn gets a warning.

### Compatible strokes

`glyphcraft_pathops::stroke_outlines_compatible` strokes one path as several masters draw it, so
that every master gets the same points:

- Each segment is split at equal parameters into the number of parts (a power of two, at most 32)
  that the master needing the most takes to stay within 0.05 units.
- Each band, corner, cap and fill is its own path with a fixed number of points; round arcs are two
  cubics. A piece that covers nothing stays.
- A corner that turns left in one master and right in another has a piece for each direction.
- The paths overlap and are not united. All of them run counter-clockwise.
- A line in one master may be a curve in another. Joins, caps and fill must agree. With node widths
  on only some masters, the others may not use a different height, the round full join, or the
  round inset or axis-aligned cap.

`path.expandOutline` with `keepCompatible` writes these paths. On a quadratic layer each curve
becomes the same number of quadratic curves in every master. `path.expandOutlineForAllMasters`
writes them only where the united outlines of the masters would differ in points. Mask paths are
not expanded this way. Variable and interpolatable fonts are built from the same contours
(`stroke.variableFonts`).

### Pen points

Local overrides along a stroked path (`penPoints.overrideStrokeLocally`).

- On a node: select the node and fill the pen-point fields in its Info box. Remove by clearing
  those fields.
- Between nodes: `path.addPenPoint` (Select tool, right-click on the stroked path). Remove by
  selecting it and pressing `Delete` (`penPoints.deleting`).
- Fields: width, height, angle (pen rotation), position, progression in, progression out.
  Headless: `path.setPenPoint` (inferred).
- Progression range −1.0 … 2.0; low pulls the change close to the pen point, high spreads it
  along the segment; "in" governs the approach, "out" the departure (`penPoints.progression`).
- Open paths: end nodes keep path settings by default. Closed paths: one pen point overrides the
  whole path; two or more are needed for modulation (`penPoints.openVersusClosedPaths`).

How GlyphCraft does it (`crates/model/src/width_points.rs`; the choices are ours, no source shows
how the reference works them out):

- A point has a width on each side of the path, as a node has (`path.setNodeWidths`): together its
  width and its position across. Both have an angle of the line across the path and a rate before
  and after (`angle`, `rateBefore`, `rateAfter`). There is no height yet.
- It stands at a parameter of its segment and moves along with the segment. `path.addPenPoint`
  puts it there, `path.setPenPoint` moves it as far as its neighbours and sets its widths,
  `path.removePenPoints` removes it, and the query `path.penPoints` lists the points with their
  places and the edges of the stroke there.
- From one place with values of its own to the next (a width point, a node with widths, angle or
  rates, an end of an open path) the stroke changes smoothly, over the nodes between and round the
  start of a closed path (`crates/geom/src/width_law.rs`). A rate of 1 is smooth; toward -1 the
  stroke keeps the other value and jumps next to the place; above 1 counts as 1.
- Up to 16 points on a segment, at least 0.001 of its parameter apart and away from the nodes.
- For the stroke outline the path is cut at its points. The drawing, Expand Outline, Decompose and
  every export read the same cut path (`crates/compile/src/thickness.rs`). As with node widths, the
  pen is round and the stroke height is not used. Between masters the points of a segment go with
  each other in their order. Where they cut different curves of a segment of several quadratic ones,
  every master is cut at the places of the points of all of them.
- Turning a path round and mirroring it keep left and right as node widths do. Points of
  a segment that is cut or fitted anew go to the segment that passes them, and a node added on a
  segment whose widths vary gets the widths there (`crates/engine-base/src/cmd/keep_widths.rs`).
  A path gets only the points of the paths it was made from.
- Scaling the font scales their widths; `transform.scale` leaves them, like the stroke's width.
- With `matchLayers` a point is added, moved or removed on the matching masters too, in the same
  order along the segment; widths stay each master's own.
- Stored on the node that ends the segment, in its user data: `com.glyphcraft.widthPoints`, an array
  of `{at, left, right}`. Every source format keeps it; other apps do not draw it.

## 18. Compositing and masks

- The layer outline is the composite of its shapes in order (`compositing.shapesCombineInOrder`).
- `path.setMask` (Palette "Mask" checkbox): the path is subtracted from all shapes **below** it.
  Non-destructive; the mask path stays editable.
- Display: removed parts light grey, result black (`mask.display`).
- `filter.shapeOrder` (Filter › Shape Order, `dialog.shapeOrder`): reorder shapes by dragging,
  confirm with OK.

How GlyphCraft composites a layer (`glyphcraft_pathops::composite`, and in the engine
`cmd::stroke::layer_outline`, which resolves components first):

1. Shapes are taken in their stored order; the first is at the bottom.
2. A stroked path counts as its stroke outline.
3. A mask shape draws nothing. It subtracts its outline from everything before it, components
   included (version 4's intersecting mask, value 2, keeps only what lies inside it instead).
   Open paths without a stroke fill nothing and are dropped once a mask applies.
4. A layer with no stroke and no mask is passed on contour for contour.

The canvas fills this composite and draws it in black, and export compiles it before overlap
removal. When the layer has a stroked or a mask path, the paths themselves are drawn in light grey
under it: the centre lines of strokes, the parts masks cut away and the mask paths. Lists, words and previews
fill it too, with corners, caps and smart components fitted (`cmd::stroke::shown_outline`), so a
hole cut into a letter shows wherever the letter stands. The canvas keeps each glyph's composite until the glyph's shapes change (or, for a glyph with components,
until any edit).
`path.setMask` writes mask value 1, which every format version reads as a subtracting mask;
with `mode: "intersect"` it writes value 2, and in a document of format version 3 or earlier,
which reads value 2 as subtract, also the native path attribute `maskMode: intersect`. That
attribute decides the mode whatever the version; a UFO keeps it in
`com.glyphcraft.pathAttributes`.
`filter.shapeOrder` takes the new order as a list of every shape index; hints that refer to a path
by index follow it (`crates/hinting/src/remap.rs`).
The Shape Order dialog lists the layer's shapes with the bottom shape (shape 0) first; each row
names the shape's index and kind (`2: Path (4 nodes)`, `3: Component A`). A row dragged onto
another takes its place, the canvas previews the order, and OK is one undo step.

## 19. Anchors

Purpose and naming conventions: `anchors.purpose`.

### Editing

| Action | How | Row |
|---|---|---|
| Add | canvas context menu › Add Anchor; named `new anchor`, name in edit state; `Return` or canvas click confirms | `anchor.add` |
| Rename | double-click, or select + `Return`, or Info box name field | `anchor.rename` |
| Select | click the orange dot; `Shift`+click for several; `Tab` / `Shift+Tab` | `anchors.selection` |
| Select all | `Cmd+A` (second stage) | `edit.selectAll` |
| Move | drag, arrow keys, Info box coordinates | `anchors.moveLikeNodes`, `anchor.setPosition` |
| Duplicate | `Alt`+drag; copy gets a trailing underscore | `anchors.uniqueNamesPerLayer` |
| Delete | `Delete` | `edit.delete`, `anchor.remove` |
| Align to nodes | `Cmd+Shift+A` | section 10 |
| Add defaults | Glyph › Set Anchors `Cmd+U`; all masters `Cmd+Alt+U` | `glyph.setAnchors`, `glyph.setAnchorsForAllMasters` |
| Rebuild defaults | Glyph › Reset Anchors `Cmd+Shift+U`; `Alt` for all masters | `glyph.resetAnchors`, `glyph.resetAnchorsForAllMasters` |

- Names are shown only for selected anchors.
- Marker shape: diamond on a metric line, square in an alignment zone, circle otherwise; with a
  hole when the name starts with `_` (`anchors.shapeShowsMetricPosition`).
- Set Anchors reads the glyph info database; for ligature glyphs named from parts joined with
  underscores it adds caret anchors.

### What anchor names generate

| Names | Result | Row |
|---|---|---|
| `_name` on a mark, `name` on a base | `mark` feature | `anchors.markToBase` |
| same, with `idotless` / `jdotless` present | also `ccmp` | `anchors.ccmpAlongsideMark` |
| `_name` and `name` on one mark | `mkmk` feature | `anchors.markToMark` |
| `exit`, `entry` | cursive attachment; live preview in the text, in both directions | `anchors.cursiveAttachment` |
| `caret_<suffix>` on the baseline of a ligature | GDEF `LigatureCaretByPos` | `anchors.ligatureCarets` |
| `origin` | component origin for alignment | `anchors.originAnchor` |
| `*name[.suffix]` | contextual replacement of `name` | `anchors.contextual` |

### Contextual anchors (`palette.anchorContext`, `anchor.setContext`)

- The Anchor Context field sits at the bottom of the Palette and needs Show Info on.
- Content: feature-code glyph sequence; `*` = the glyph that owns the anchor; classes and tokens
  allowed; optional `&` = position of the mark (required when it is not right after the base);
  optional leading `lookupflag …;` (`anchors.contextSyntax`).
- When the context matches, the starred anchor's position is used instead of the plain one.
- Several contexts per base name: `*bottom.noon`, `*bottom.reh`, each with its own context.

## 20. Guides and snapping

### Automatic aids

- **Magnetic guides** (`guides.magnetic`): red lines that appear during a node drag whenever the
  node lines up with another node or with a vertical metric.
- **Snapping** (`snapping.toNodesAndHandles`): dragged objects snap to nodes and handles of paths
  and of components; component nodes fade in as small markers when the pointer is near.
- `Ctrl` held during the drag turns both off.

How GlyphCraft does this while the Select tool drags (our decisions where the handbook is silent):

- The grabbed point snaps first. An axis it leaves free takes the nearest match of the dragged
  on-curve nodes (2,000 at most) and of the corners and centre of the selection box, against the
  on-curve nodes that stay, those of components, the metric lines and the sidebearings.
- Every match at the final place draws a line (64 at most). A drag `Shift` holds to an axis fills
  that axis only. A drag of handles alone lines nothing else up.
- A drag that starts on a segment or inside a shape grabs no point, so the pointer lining up with
  a node does not count.
- While the background shows, its nodes, handles and anchors, those of its components too, are
  snap targets.

### Local and global guides

| | Local | Global |
|---|---|---|
| Owner | glyph layer | master |
| Colour | blue | red |
| Visible on | that layer | all glyphs of the master, or a filtered subset |
| Add | context menu › Add Guide (`guide.add`) | `Alt` + context menu › Add Global Guide (`guide.addGlobal`) |
| Undoable | yes | **no** (section 21) |

Ownership, colour and visibility are in `guides.localVersusGlobal`. The chapter does not say how a
guide is deleted; `guide.remove` is our inferred command for it.

- A new guide is horizontal through the click; with two nodes selected it passes through them.
- Measurement tool: while dragging a measurement line, `Cmd+Ctrl+Alt+G` makes a guide of it
  (`guides.fromMeasurementTool`).
- `view.showGuides` (`Cmd+Shift+L`) toggles display.
- Select by clicking anywhere on the guide; selected = filled knob. Drag the knob to move, drag
  elsewhere on the guide to rotate, double-click the knob to turn 90° (`guides.knobAndSelection`).
- `Tab` / `Shift+Tab` step through guides; arrow keys move (1 / 10 / 100) (`guides.keyboard`).
- `Alt`+drag duplicates (`guides.optionDragDuplicates`).
- `guide.makeGlobal` / `guide.makeLocal` (context menu) convert between the kinds.
- `guide.lock` ("Lock Guide"): not selectable, lock icon instead of knob. `guide.unlock`
  ("Unlock Guide") from the context menu on that icon.

Info box fields for a selected guide (`guides.infoBoxFields`; headless `guide.setProperties`):

- Position and angle. Angle lock keeps the angle fixed against dragging (`guides.angleLock`).
- Sidebearing reference: left (default), right, or both (`guides.sidebearingReference`).
- Measurement toggle: makes it a measurement guide (`guides.measurementFlag`).
- Name: shown at the guide's left end (`guides.names`).

Global guide scope (`guides.globalScopeFilter`): Edit › Info for Selection (`Cmd+Alt+I`) on a
selected global guide defines Smart-Filter-style rules for the glyphs that show it.

### GlyphCraft's guide commands

| Command | Does |
|---|---|
| `guide.add`, `guide.addGlobal` | Add a guide through `x, y` at `angle`, or (local) through two points |
| `guide.makeGlobal`, `guide.makeLocal` | Move guides between the layer and its master, keeping every property |
| `guide.lock`, `guide.unlock` | Lock or unlock guides |
| `guide.setProperties` | Position, angle, angle lock, sidebearing reference, measurement, name, colour, filter |
| `guide.toggleMeasurement` | Measurement guide on or off |
| `guide.remove` | Remove guides |
| `guide.list` | Every guide the layer shows, with all properties |
| `guide.displayLines` | The grid, metrics, zones and CJK grids Edit View draws for the layer |

Rules (our design where the handbook is silent):

- Angles are degrees counter-clockwise from horizontal, kept from 0 to 360. Positions given as
  numbers are rounded to the font's grid; a guide through two points keeps their positions.
- A locked guide refuses every change but `guide.unlock`, since the reference keeps it from being
  selected. A locked glyph refuses changes to its local guides; global guides belong to the
  master, so a glyph lock does not block them.
- An angle-locked guide refuses a new angle unless the same call sets `angleLocked: false`. A drag
  that rotates goes through `guide.setProperties`, so the lock holds whatever tool calls it.
- The sidebearing reference is the guide's `orientation` key in `.glyphs` data from version 3 on
  (`alignment` in version 2): absent for left, `right`, or `center` for both. A right-referenced
  guide's position counts from the right sidebearing, local and global alike, in the public SDK's
  sample file; what `center` counts from is not documented. In the version 3 sources of Inter the x of a
  local guide with `center` is its place: of the 68 upright ones near their letter, 54 run through the outline so,
  and 11 when counted from the middle. GlyphCraft keeps both as the file has them. Where a guide lies in a layer comes from its stored x and the layer's width
  (`glyphcraft_model::guide_follow`): a right-referenced one at the width plus x, a global one
  referenced to both at half the width plus x (our choice), the others at x. A local guide referenced to both
  keeps its fraction of the width when the width changes (our choice).
  Commands take and return that place, the one in the layer they name, and a change of reference
  leaves the guide where that layer shows it. `guides.sidebearingReference` lists our choices.
- A global guide's `filter` is kept as predicate text. Showing a global guide only on the glyphs
  its filter selects waits for the Smart Filter rules (M4).

How GlyphCraft draws guides and snaps to them (our decisions where the handbook is silent):

- A guide is a line across the whole canvas: blue when local, red when global, or the guide's
  own colour when it has one. Its knob is a ring at its position, filled while the guide is
  selected; a locked guide shows a padlock instead. The name sits at the guide's left end (the
  lower end of a vertical guide).
- View › Show Guides hides guides and the numbers of measurement guides.
- A dragged point near a guide lands on it. Where the guide crosses another guide, a metric line
  or a sidebearing within the snap distance, the point lands on the crossing.
- The canvas also draws the font's grid once a grid step is at least 8 points on screen, the
  metric lines that parameters set (`shoulderHeight`, `smallCapHeight`, per-script values) while
  metrics show, and the CJK grid, CJK guide box and design grid as dotted lines. The design grid
  reads its values as a horizontal and a vertical step in units, drawn over the CJK box, or over
  the glyph's width and metric span when no CJK grid is set: our reading of a parameter the
  handbook does not explain. These three parameters without a script prefix are drawn only in
  glyphs of the han, hangul, kana or bopomofo script (as stored, else as the glyph data gives it);
  a prefixed one is drawn in glyphs of its script.
- `shoulderHeight` takes the place of the x-height line, its zone and its snapping in glyphs of
  Middle Eastern, South Asian and Southeast Asian scripts; an entry with a script prefix does so in
  glyphs of that script. `smallCapHeight` does the same in small caps. Script and case are the
  stored ones, else those the glyph data gives.

How GlyphCraft edits guides on the canvas (Select tool; documented, not yet observed):

| Gesture | Result |
|---|---|
| drag the knob | `guide.setProperties` with the new `x`, `y`, one undo step. The knob snaps like a node, never to its own guide; `Ctrl` suspends snapping |
| drag the guide elsewhere | `guide.setProperties` with a new `angle`: the guide turns about its knob, and the side that was pressed follows the pointer |
| the same on an angle-locked guide | the guide moves, as a knob drag moves it |
| double-click the knob | the angle grows by 90°; an angle-locked guide does not turn |
| double-click the guide elsewhere | as a click: the guide is selected, and its numbers are in the control bar and Properties |
| `Alt`+drag | a copy (`selection.move` with `duplicate`) |
| knob drag with other objects selected | everything selected moves (`selection.move`) |
| right-click off a guide | Add Guide through the click, or through the two selected nodes; `Alt` held: Add Global Guide. The new guide is selected |
| right-click a guide | its `canvas.guide` commands (Make Global or Make Local, Lock or Unlock, Measurement Guide, Remove) and Guide Properties… |

A locked guide refuses every gesture above, and so does a local guide of a locked glyph. A
global guide belongs to the master, so a glyph lock leaves it free.

## 21. Undo (`undo.perGlyphHistory`)

Each glyph has its own undo stack, in both Edit View and Font View. Edits to data outside a
glyph are not captured; the reference calls out global guides (owned by the master).

GlyphCraft keeps one history per document (decision 0004 item 4, D4). Every edit is undoable,
global guides included: a deliberate difference from the reference, noted on
`undo.perGlyphHistory`. There is no per-glyph filter in M3. A drag, a dialog run and a filter run
over many glyphs are one undo step each.

---

## Open questions

Settle by observing the reference app, on our own fonts or in a tutorial video. An answer marked "for M3" is our decision, unconfirmed until an observation settles it. Questions 25, 26 (M6) and 30 (M4) stay open; they block nothing in M3.
Question 31 stays open and blocks only `path.sharpenCorner`.

1. **Option-drag conflict**: `Alt` while moving nodes is documented both as "move only the
   selected points" and as "drag a duplicate". Which wins when (key pressed before vs after
   mouse-down, whole path vs partial selection, mouse vs arrow keys)?
   **Answered for M3 (our decision, 2026-10-09):** `Alt` held at mouse-down on a selection drags a
   copy; `Alt` pressed after the drag started switches to nudge; `Alt` with an arrow key moves only
   the selected points. A tutorial video showing it would confirm or correct this.
2. **Nudge with arrow keys**: is `Ctrl+Alt`+arrow a nudge, and with which increments?
   **Answered for M3 (our decision, 2026-10-09):** `Ctrl+Alt` with an arrow key nudges, with the
   arrow increments (1, 10, 100). A tutorial video showing it would confirm or correct this.
3. **Draw tool on a segment** without Shift: does a plain click insert a node? What does a click
   on an open path's end do (continue the path)? How is an unfinished path ended?
   **Answered for M3 (our decision, 2026-10-09):** a click on an open end node continues that path;
   `Escape` or another tool ends the path. A plain click on a segment adds a node to the clicked
   path there; while a path is being drawn it places that path's next node on the segment. A tutorial video
   showing it would confirm or correct this.
   **Video evidence (Glyphs 3):** "Design Amazing Fonts | The Best Beginners tutorial to Glyphs 3
   and Type Design" (https://www.youtube.com/watch?v=VGe96Qjlvvc) shows at 22:56–23:04 that a
   click on the open end node of another path continues that path. At 22:57 a click on a segment
   of another path starts the new line at that point; whether it also inserts a node into the
   clicked path is not visible. That part stays open, and so does ending a path.
4. **Draw tool `Shift`**: is there angle constraint while placing nodes or dragging handles?
   **Answered for M3 (our decision, 2026-10-09):** `Shift` constrains the new node or handle to 45°
   steps from the previous node.
5. **Primitives dialog**: field names, defaults, remembered values, anchor point of the shape,
   and node structure of the ellipse (four nodes at extremes assumed).
   **Answered for M3 (our decision, 2026-10-09):** width and height, created with the click as the
   lower-left corner; the ellipse has four nodes at its extremes; the values are remembered for the
   session. A tutorial video showing it would confirm or correct this.
6. **Erase tool**: purpose and gestures. Also confirm the toolbar grouping of Rotate and Scale.
   **Answered:** the PDF edition of the handbook (August 2026), § 3.2.10, describes Erase: a click
   deletes a node, an Option-click a segment (§ 12). Open: what a click on a handle or a drag does.
   Rotate and Scale are separate tools with `R` and `S`, as their rows say (our decision,
   2026-10-09).
7. **Marquee and segments**: does a marquee select handles whose nodes are outside it; what
   exactly does clicking a segment select (both nodes, the handles)?
   **Answered for M3 (our decision, 2026-10-09):** a marquee selects the handles inside it whatever
   their node; clicking a segment selects its two end nodes.
8. **Tab navigation**: does `Tab` wrap at path end, cross to the next path, and how does it order
   anchors and guides?
   **Answered for M3 (our decision, 2026-10-09):** nodes in path order, then the next path, then
   anchors, then guides, then back to the start.
9. **Corner → smooth conversion**: the exact rule for placing the new handles and which points
   move; and the heuristics Tidy up Paths uses to classify nodes (angle tolerance).
   **Answered (our decision; a tester who knows the reference app says a straight line stays
   straight there):** no handles are added; two handles that are not collinear are turned to the
   bisector of their directions, and a handle beside a straight segment onto its line, keeping
   their lengths. Tidy up Paths classifies a node as smooth within 1° (the
   `kinkedSmoothNode` threshold). A tutorial video showing it would confirm or correct this.
10. **Delete with reconstruction**: fitting method and tolerance; behaviour when the selection
    includes handles only, or all nodes of a path.
    **Answered for M3 (our decision, 2026-10-09):** the new segment keeps its two end nodes and the
    directions the old curve leaves and enters them in, so the neighbouring segments still meet it
    as before. The two handle lengths are fitted by least squares over samples of the removed
    segments (P. J. Schneider's method, Graphics Gems, 1990); when the removed segments are one
    cubic split in two, the unsplit cubic is used. A node that was inserted into a curve and is
    then deleted gives the curve back within 0.5 unit; one cubic cannot always follow several
    segments that closely. With only handles selected, the segment becomes a line. With every node
    of a path selected, the path is removed.
11. **"All masters" variants**: how nodes are matched across masters (by index?) and what happens
    with incompatible masters; whether alternate and intermediate layers are included for
    commands other than Correct Path Direction.
    **Answered for M3 (our decision, 2026-10-09):** nodes are matched by address. A layer whose
    structure differs is left alone; a master or intermediate layer among them is listed in the
    result (`skipped: [{glyph, layer, reason}]`). Intermediate and alternate layers that match take
    part (§ 11 › In all masters).
12. **Super-smooth**: the construction used for star and raindrop nodes, the minimum straight
    length, and what points export emits.
    **Answered for a node between two curves (our decision, 2026-12-25):** built from the public
    description, equal tangent and equal curvature at the join. That the reference, too, slides the
    node between handles that stay put is a guess; `nodes.superSmoothBetweenCurves` has the step
    that would settle it. Export emits the same points with the node at that place.
    **Between a line and a curve (our construction, 2026-12-29):** section 8; how far the reference
    lets the curve begin earlier is not known.
13. **Align Selection**: the tie-break when width equals height; how the transformation origin
    maps to the target coordinate; which point moves when handles of smooth nodes are involved.
    **Answered for M3 (our decision, 2026-10-09):** when width equals height, the selection aligns
    on one X. The transformation origin's column or row picks min, centre or max. Handles of smooth
    nodes move with their nodes.
14. **Open Corner**: the exact overlap geometry, the invisibility threshold, behaviour when stem
    values are missing.
    **Answered for M3 (our decision, 2026-10-09):** the overlap is half the master's first vertical
    stem by half its first horizontal stem, or 4% of the em when the master has no stems (§ 13). The
    invisibility threshold stays open; overlap removal at export takes the small triangle away.
15. **Reconnect Nodes** on four or more nodes: pairing rule when distances tie.
    **Answered for M3 (our decision, 2026-10-09):** ties go to the lower address first.
16. **Correct Path Direction**: the resulting shape order (sort key) and tie-breaks for the
    bottom-left start node.
    **Answered for M3 (our decision, 2026-10-09):** outer contours counter-clockwise and counters
    clockwise, decided by nesting; shapes sorted from the bottom left to the top right, by the sum of the
    coordinates of the bounding box's bottom-left corner, then by its left edge; the start node is the
    lowest, then leftmost, on-curve node (the `startPointPosition` rule). A path is inside another
    when that one is larger, holds its bounding box and none of its nodes and segment midpoints lies
    more than a unit outside it; a holder does not count for a path that crosses one of the holder's
    counters. So a patch drawn over the foot of a stem, or a bar across the counter of an O, is outer:
    the reference app saved them counter-clockwise in Oswald (Ge-, Ka-, Che-descender, Obarred,
    M3.32). What saved sources say is in docs/plans/M3.md › M3.32.
17. **Add Extremes**: the "very short segment" threshold and the "slightly off" tolerance; whether
    a selection limits the command; whether inflections can be added in bulk.
    **Answered for M3 (our decision, 2026-10-09):** an extreme is skipped when it would leave a
    segment shorter than 3 units (the `shortSegments` threshold), or shorter than both 10 units and a
    tenth of the curve's chord. A smooth node between two cubics within 2 units or 1% of the curve's
    chord of an extreme moves onto it and the two curves are refitted, when they stay within half a
    unit of the old ones. Any other node within 2 units and 2° of an extreme keeps its place and its
    handles are made exactly horizontal or vertical, which puts the extreme on the node (the
    `almostOrthogonalHandle` thresholds). The command acts on the
    targets given, else the whole layer. Inflections in bulk: `path.addInflections`, our command,
    also the audit's fix.
18. **Reverse Contours**: shortcut (none stated in this chapter) and the label of the Option
    alternate; same for Reset Anchors and Expand Outline alternates.
    **Answered for M3 (our decision, 2026-10-09):** the alternates are labelled "… for All Masters",
    with the shortcuts their rows give.
19. **Path focus**: is it persistent view state per tab or per layer; does it survive switching
    glyphs?
    **Answered for M3 (our decision, 2026-10-09):** path focus belongs to the tab and is cleared
    when the tab's edited glyph changes.
20. **Locks**: are path locks and glyph locks stored in the file; does glyph lock also block
    metrics, anchors and kerning edits?
    **Answered for M3 (our decision, 2026-10-09):** locks are stored in the file (the model and both
    source formats hold them). A glyph lock refuses every command that changes the glyph's own data:
    layers, outlines, anchors, guides, width and metrics keys. Kerning is font data and is not
    blocked.
21. **Stroke**: names and geometry of the four joins and five caps; whether the Fill checkbox
    and Mask checkbox sit in the Stroke section; whether left/right follows path direction; how
    strokes export (auto-expanded?) and interpolate.
    **Answered for M3 (our decision, 2026-10-09):** joins: miter, round, bevel, round full. Caps:
    butt, round, square, round inset, axis-aligned. A positive position is to the right of the path
    direction. Every join and cap is our construction on kurbo's offset curves (§ 17). Export
    expands strokes; static instances interpolate them first (§ 17). A tutorial video showing it
    would confirm or correct this.
22. **Pen points**: units and zero direction of the angle; interpolation law behind the
    progression values; default progression.
    **Deferred** to the interaction-fidelity pass. The owner keeps them deferred (2026-12-22).
23. **Mask**: interaction with components and with stroked paths; export behaviour.
    **Answered for M3 (our decision, 2026-10-09):** a mask subtracts from every shape below it,
    components included (decomposed for the operation); stroked shapes are expanded first; export
    applies masks while it prepares outlines.
24. **Shape Order dialog**: what each row shows, and whether it applies to all masters.
    **Answered for M3 (our decision, 2026-10-09):** one row per shape (kind, component name or path
    index, a thumbnail); the dialog acts on the current layer.
25. **Anchors**: placement rules of Set Anchors (database positions relative to metrics and
    outline), whether Set Anchors keeps existing anchors untouched, and renaming to a name that
    already exists.
    **Answered for M6 (ours, `docs/plans/M6.md`):** Set Anchors adds only missing anchors from our
    own table (top at the x-height or cap height, bottom on the baseline, centred on the bounding
    box and corrected for the italic angle; marks get the underscore anchor at the matching metric), by the names the font's
    marks attach by, such as `UCtop` for its capitals; renaming to an existing name is refused (`glyph.setAnchors`, `anchor.rename` guesses).
26. **Anchor context**: storage key in the file format and validation of the code.
27. **Guides**: how a guide is deleted; rotation pivot when dragging; whether angle-locked guides
    still move; exact semantics of the "both sidebearings" reference; snapping of nodes to guides.
    **Answered for M3 (our decision, 2026-10-09):** `Delete` removes the selected guide
    (`guide.remove`). Dragging off the knob rotates the guide about the knob. Angle-locked guides
    move but do not rotate. Sidebearing reference: left keeps x, right moves with the width, both
    keeps the guide's fraction of the width. Guides are snap targets. A tutorial video showing it
    would confirm or correct this.
28. **Magnetic guides / snapping**: snap distance in screen pixels, priority among targets, and
    whether metrics and guides are snap targets.
    **Answered for M3 (our decision, 2026-10-09):** snap distance 4 screen points (a `theme::Tokens`
    value). Priority: nodes, handles, guides, metric lines. `Ctrl` suspends snapping and magnetic
    guides. A tutorial video showing it would confirm or correct this.
29. **Undo**: what else besides global guides escapes per-glyph undo (font info, kerning,
    classes), and whether there is any document-level undo.
    **Answered for M3 (our decision, 2026-10-09):** one history per document, global guides included
    (decision 0004 item 4, D4). No per-glyph filter in M3.
30. **Start Window**: the list of scripts and glyph sets comes from the app's glyph data; we need
    our own data source for it.
    **Answered for M4 (the owner's decision, 2026-10-10, `docs/plans/M4.md` § 7, question 3):**
    languages from the Unicode CLDR exemplar characters (Unicode License v3), glyph sets from the
    Google Fonts glyph sets (Apache-2.0, confirmed in `docs/references.md`), both turned into glyph
    names through GlyphCraft's glyph database.
31. **Sharpen Corner**: what does it do, and on what selection? Tutorial videos show the item in
    the canvas context menu with corner nodes, a segment or a path selected, below Open Corner, but
    never run it. The handbook does not describe it. The name suggests it turns an opened or
    rounded corner back into one sharp corner.
32. **Select All Layers**: what does it select across the layers, does a drag move every layer by the
    same distance or in proportion, can a node of a master other than the current one be clicked, and
    what happens to a layer drawn differently? The appendix gives only the name, `Shift+V` and the
    colours. **Built on guesses (§ 6, M3.28)**, still to be checked in the reference app.
