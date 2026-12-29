# Layers

> **Specification.** The pictures are mockups until the panel is built.

<img src="pictures/layers-overview.png" width="477" alt="The Layers panel with the name of each layer type">

| Icon | |
|---|---|
| <svg width="18" height="18" style="vertical-align:-4px" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"><path d="M1.5 8C4.5 3.500 11.500 3.500 14.500 8C11.500 12.500 4.500 12.500 1.500 8Z"/><circle cx="8" cy="8" r="2" fill="currentColor"/></svg> | Visible. Doesn't affect export. |
| <svg width="18" height="18" style="vertical-align:-4px" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"><rect x="3.500" y="7" width="9" height="7" rx="1" fill="currentColor"/><path d="M5.500 7V5a2.500 2.500 0 0 1 5 0v2"/></svg> | Locked |
| <svg width="18" height="18" style="vertical-align:-4px" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"><rect x="4" y="4" width="8" height="8" fill="#1d5fd0" stroke="none"/></svg> | Selected |
| <svg width="18" height="18" style="vertical-align:-4px" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"><path d="M8 1.800L15 14H1z" fill="#f2b632" stroke="#8a6410"/><path d="M8 6v4.200M8 11.700v1" stroke="#4a3505" stroke-width="1.400"/></svg> | Doesn't match the other masters |

## Footer {#foot}

<img src="pictures/layers-footer.png" width="318" alt="Filter, Keep Version, Add, Delete"><br>
<img src="pictures/layers-footer-menus.png" width="400" alt="The Filter and Add menus">

## Alternate shapes {#shapes}

An alternate shape replaces the default shape within a range on one or more axes.

<img src="pictures/layers-alternate.png" width="318" alt="Ø at weight 699 and 700, with its two shapes in Layers">

## Background layers {#backgrounds}

Background layers may have images, other glyphs or drawings. They are never exported.

<img src="pictures/layers-in-background.png" width="318" alt="Editing a background layer">

Change the color in **Settings > Colors > Not in Font**.

## Isolation {#isolate}

Double-click a component or path to edit it on its own. Press <kbd>Esc</kbd> to exit.

<img src="pictures/layers-isolated.png" width="318" alt="The component O in isolation">

## Shortcuts {#shortcuts}

| Action | Mac | Windows, Linux |
|---|---|---|
| Rename | Double-click the name | Double-click the name |
| Change the range | Double-click the range | Double-click the range |
| Copy to another layer | <kbd>⌥</kbd> drag | <kbd>Alt</kbd> drag |
| Show or lock all others | <kbd>⌥</kbd> click | <kbd>Alt</kbd> click |
| Keep a version of every master | <kbd>⌥</kbd> click **Keep Version** | <kbd>Alt</kbd> click **Keep Version** |
| Edit Background | <kbd>⌘B</kbd> | <kbd>Ctrl B</kbd> |
| Show Background | <kbd>⇧⌘B</kbd> | <kbd>Ctrl Shift B</kbd> |
| Replace the background with the selection | <kbd>⌘J</kbd> | <kbd>Ctrl J</kbd> |
| Add the selection to the background | <kbd>⌥⌘J</kbd> | <kbd>Ctrl Alt J</kbd> |

## Context menus {#menus}

| Layer | Commands |
|---|---|
| Master | Keep Version<br>Replace Drawing With<br>Show in Font Info |
| Default shape | Rename |
| Alternate shape | Rename<br>Change Range…<br>Duplicate<br>Delete |
| Intermediate layer | Change Place…<br>Calculate Again<br>Calculate Only the Width Again<br>Turn into Version<br>Delete |
| Color layer | Delete |
| Axis layer | Change Value…<br>Delete |
| Background layer | Rename<br>Duplicate<br>Show Behind<br>Swap with the Letter<br>Delete |
| Image | Trace…<br>Delete |
| Versions | Keep Version<br>Delete All Versions |
| Version | Use as Master<br>Use As<br>Rename<br>Delete |
| Path | Isolate<br>Rename<br>Duplicate<br>Mask<br>Create Component…<br>Delete |
| Component | Edit Component<br>Open in New Tab<br>Replace…<br>Mask<br>Decompose<br>Show All Glyphs That Use This<br>Delete |
| Corner, cap or segment component, brush | Open in New Tab<br>Replace…<br>Decompose<br>Show All Glyphs That Use This<br>Delete |
| Anchors | Select All<br>Set Anchors |
| Anchor | Rename<br>Delete |
