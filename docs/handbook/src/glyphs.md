# Glyphs view

The Glyphs view shows every glyph in the font. Use it to add glyphs, find and sort them, and open them for editing.

<img src="pictures/glyphs-view.png" width="773" alt="The Glyphs view">

Double-click a glyph to open it in the [Edit view](lines.md). Several selected glyphs open together in one line.

## Add glyphs {#add}

**By language, script or region:** click **+** beside **Glyph Sets**.

<img src="pictures/glyphs-add-sets.png" width="343" alt="The Add Glyph Sets window">

A set you add appears in the sidebar with the number of its glyphs in the font, such as 383/678. To add the missing ones, right-click the set and choose **Missing Glyphs…**.

**One by one:** choose **Glyph > Add Glyphs…**.

<img src="pictures/glyphs-add.png" width="365" alt="The Add Glyphs window">

| Type | To add |
|---|---|
| `é` | The glyph for a character |
| `a.sc f_i` | Glyphs by name |
| `uni0410:uni044F` | A range |
| `E+acutecomb=Eacute` | A glyph built from two others |

## Find glyphs {#find}

Search by character, name, Unicode value or description, such as `small a`. Click an entry in the sidebar to show only its glyphs.

| Sidebar | Shows |
|---|---|
| Categories | Letters, marks, numbers, punctuation, symbols |
| Glyph Sets | Languages, scripts and character sets |
| Components | Glyphs that exist only as parts: shapes, corner, cap and brush components |
| Tags | Your own keywords, set in **Properties** |
| Filters | Glyphs that match a condition |

## Filters {#filters}

| Filter | Shows glyphs |
|---|---|
| Unspaced | Whose sidebearings were never set |
| To Review | Marked for review |
| Changed | With unsaved changes |
| Exporting glyphs | Included in the exported font |
| Incompatible masters | Whose outlines don’t match between masters |
| Metrics out of sync | Whose linked sidebearings need an update |
| Paths and components | That contain both |
| Paths only | Without components |

To make your own, click **+** beside **Filters**.

<img src="pictures/glyphs-filter-menu.png" width="325" alt="List Filter, Smart Filter, New Folder, Add Ready Filters, Copy from Other Font">

- **List Filter:** a fixed list of glyphs. It starts with the selected ones.
- **Smart Filter:** all glyphs that match your rules. It updates as the font changes.

<img src="pictures/glyphs-smart.png" width="462" alt="The Smart Filter window">

## Signs on glyphs {#signs}

<img src="pictures/glyphs-signs.png" width="770" alt="Note, Locked, Not exported, Masters don’t match, Unsaved changes, Color label, To review">

## Display {#footer}

<img src="pictures/window-footer-glyphs.png" width="776" alt="Selected and total, Size, Grid, Details, Table">

The table shows spacing, kerning groups and other values for all glyphs. Click a heading to sort, or a value to change it.

<img src="pictures/glyphs-table.png" width="749" alt="The glyphs as a table">

## Context menu {#menu}

Right-click a glyph for these commands, among others.

| Command | Effect |
|---|---|
| Add Form | Adds a variant, such as a small capital or superscript |
| Show All Glyphs That Use This | For a glyph used as a component |
| Copy Glyph Names | As text, for example for feature code |
| To Review, Reviewed | Marks glyphs to check, and removes the mark |
| Export | Includes the glyph in the exported font |
| Lock | Prevents changes |
| Tags, Color Label | Marks glyphs for sorting; never exported |

## Shortcuts {#shortcuts}

| Action | Mac | Windows, Linux |
|---|---|---|
| Open | <kbd>Return</kbd> | <kbd>Enter</kbd> |
| Search | <kbd>⌘F</kbd> | <kbd>Ctrl</kbd> <kbd>F</kbd> |
| Go to a glyph | Type its name | Type its name |
| Rename | Click the name | Click the name |
| Rename several | <kbd>⇧⌘F</kbd> | <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>F</kbd> |
| Add glyphs | <kbd>⇧⌘G</kbd> | <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>G</kbd> |
| Duplicate | <kbd>⌘D</kbd> | <kbd>Ctrl</kbd> <kbd>D</kbd> |
| Delete | <kbd>⌘⌫</kbd> | <kbd>Ctrl</kbd> <kbd>⌫</kbd> |
| Mark as reviewed, go to next | <kbd>⌘Return</kbd> | <kbd>Ctrl</kbd> <kbd>Enter</kbd> |
