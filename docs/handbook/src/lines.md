# Edit view

The Edit view shows text set in your font. Draw letters, space them and kern them here, next to the letters around them.

<img src="pictures/edit-view.png" width="749" alt="The Edit view with an open glyph and the preview">

One letter is open for editing at a time. Click another letter to open it, or double-click to zoom in on it. To type, choose the **Text** tool.

## Nodes {#nodes}

| Symbol | Name |  |
|---|---|---|
| <img src="pictures/node-corner.png" width="34" alt=""> | Corner node | The outline changes direction |
| <img src="pictures/node-smooth.png" width="34" alt=""> | Smooth node | The outline continues without a corner |
| <img src="pictures/node-super.png" width="34" alt=""> | Super-smooth node | The curvature is even on both sides |
| <img src="pictures/node-start.png" width="34" alt=""> | Start node | Where the path begins, and its direction |
| <img src="pictures/node-handle.png" width="34" alt=""> | Handle | Shapes the curve beside a node |
| <img src="pictures/node-anchor.png" width="34" alt=""> | Anchor | Where accents and other marks attach |
| <img src="pictures/node-metric.png" width="34" alt=""> | Node on a metric line | Marked with a diamond |
| <img src="pictures/node-zone.png" width="34" alt=""> | Node in an overshoot zone | Marked with a circle |

| Action | Mac | Windows, Linux |
|---|---|---|
| Corner or smooth | Double-click a node | Double-click a node |
| Super-smooth | <kbd>⇧</kbd> double-click | <kbd>Shift</kbd> double-click |
| Next node | <kbd>Tab</kbd> | <kbd>Tab</kbd> |
| Delete, keep the path closed | <kbd>⌫</kbd> | <kbd>⌫</kbd> |
| Delete, open the path | <kbd>⇧⌫</kbd> | <kbd>Shift</kbd> <kbd>⌫</kbd> |

## Metric lines {#metrics}

<img src="pictures/edit-metrics.png" width="282" alt="Ascender, cap height, x-height, baseline, descender">

The bands beside the lines are the overshoot zones for round letters. Set both in **Font Info > Masters**.

## Move and drag {#drag}

| Action | Mac | Windows, Linux |
|---|---|---|
| Move only horizontally or vertically | <kbd>⇧</kbd> drag | <kbd>Shift</kbd> drag |
| Move a node without its handles; a smooth node slides between them | <kbd>⌥</kbd> drag | <kbd>Alt</kbd> drag |
| Move a node, adjust the curves beside it | <kbd>⌃⌥</kbd> drag | <kbd>Ctrl</kbd> <kbd>Alt</kbd> drag |
| Change a curve | Drag the curve | Drag the curve |
| Change a curve, keep the handle angles | <kbd>⌥</kbd> drag | <kbd>Alt</kbd> drag |
| Change only the length of a handle | <kbd>⌥</kbd> drag the handle | <kbd>Alt</kbd> drag the handle |
| Copy a shape | <kbd>⌥⇧</kbd> drag | <kbd>Alt</kbd> <kbd>Shift</kbd> drag |
| Move by 1 unit | <kbd>↑</kbd> <kbd>↓</kbd> <kbd>←</kbd> <kbd>→</kbd> | <kbd>↑</kbd> <kbd>↓</kbd> <kbd>←</kbd> <kbd>→</kbd> |
| Move by 10 units | <kbd>⇧</kbd> with an arrow key | <kbd>Shift</kbd> with an arrow key |
| Move by 100 units | <kbd>⌘</kbd> with an arrow key | <kbd>Ctrl</kbd> with an arrow key |

## Select {#select}

| Action | Mac | Windows, Linux |
|---|---|---|
| Select several | <kbd>⇧</kbd> click | <kbd>Shift</kbd> click |
| Select an area | Drag | Drag |
| Select only nodes in an area | <kbd>⌥</kbd> drag | <kbd>Alt</kbd> drag |
| Select a whole path | Double-click its outline | Double-click its outline |
| Edit a component | Double-click it | Double-click it |

## Draw {#draw}

With the **Pen** tool:

| Action | Mac | Windows, Linux |
|---|---|---|
| Corner | Click | Click |
| Curve | Drag | Drag |
| Horizontal or vertical | <kbd>⇧</kbd> click | <kbd>Shift</kbd> click |
| Move only the front handle | <kbd>⌥</kbd> while dragging | <kbd>Alt</kbd> while dragging |
| Add a node | Click an outline | Click an outline |
| Continue a path | Click its end node | Click its end node |
| Finish an open path | <kbd>Esc</kbd> | <kbd>Esc</kbd> |

## Spacing and kerning {#spacing}

With the **Text** tool. Hold <kbd>⇧</kbd> <small>(Shift)</small> to change by 10 units.

| Action | Mac | Windows, Linux |
|---|---|---|
| Right sidebearing | <kbd>⌘←</kbd> <kbd>⌘→</kbd> | <kbd>Ctrl</kbd> <kbd>←</kbd> <kbd>→</kbd> |
| Left sidebearing | <kbd>⌥⌘←</kbd> <kbd>⌥⌘→</kbd> | <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>←</kbd> <kbd>→</kbd> |
| Kerning | <kbd>⌃⌥←</kbd> <kbd>⌃⌥→</kbd> | <kbd>Alt</kbd> <kbd>←</kbd> <kbd>→</kbd> |

## Footer {#footer}

<img src="pictures/edit-footer.png" width="776" alt="Show Preview, OpenType features, Writing direction, Zoom">

The preview shows the line without nodes or metric lines, in any master or instance.

<img src="pictures/edit-footer-preview.png" width="776" alt="Master or instance, Invert, Upside down, Blur">

## Context menus {#menus}

| Right-click | Commands |
|---|---|
| Node | Make Node First<br>Open Corner<br>Connect Nodes<br>Add Corner Component<br>Add Anchor…<br>Add Guide |
| Path | Reverse Contours<br>Create Component from Selection…<br>Expand Outline<br>Focus on Selected Paths<br>Lock |
| Letter in the line | Add Form<br>Make Ligature<br>Open in New Tab<br>Show All Glyphs That Use This<br>Color Label |
| Between two letters | Use Another Form Here… |
| Empty area | Add Anchor…<br>Add Guide<br>Export<br>Lock |

## Navigate {#navigate}

| Action | Mac | Windows, Linux |
|---|---|---|
| Next or previous master | <kbd>⌥↓</kbd> <kbd>⌥↑</kbd> | <kbd>Alt</kbd> <kbd>↓</kbd> <kbd>↑</kbd> |
| Previous or next glyph | <kbd>Home</kbd> <kbd>End</kbd> | <kbd>Home</kbd> <kbd>End</kbd> |
| Move the page | <kbd>Space</kbd> drag | <kbd>Space</kbd> drag |
| Hide nodes and lines | Hold <kbd>Space</kbd> | Hold <kbd>Space</kbd> |
| Zoom | Pinch, or <kbd>⌥</kbd> scroll | <kbd>Alt</kbd> scroll |
| Zoom to letter | <kbd>⌘0</kbd> | <kbd>Ctrl</kbd> <kbd>0</kbd> |
| Actual size | <kbd>⌥⌘0</kbd> | <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>0</kbd> |
