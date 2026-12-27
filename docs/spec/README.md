# Feature specification

What GlyphCraft is meant to do:

- **The list of features** is `spec/features/*.toml` (one file per area, numbered 1 to 24). Their status is
  `spec/status.toml`, and `cargo xtask features` checks both.
- **`docs/spec/*.md`: the behaviour notes** (this folder). How each feature behaves, in our own
  words, and, at the end of every file, the **open questions** the public documentation leaves
  unanswered.

Breadth is complete; depth varies. The notes are deep where the documentation is, and each file's
open questions say where it is not. Before starting a milestone, its notes get a planning pass
(`../execution-plan.md` § 3): open questions are settled by observing the reference app where that
is possible, by an oracle where there is one, or by a recorded decision of ours.

## Reading order

| Notes | Source | Open questions |
| --- | --- | ---: |
| [00 Open decisions](00-open-decisions.md) | ours | – |
| [03a Edit View: drawing](03a-edit-view-drawing.md) | handbook ch. 1–3 | 31 |
| [03b Edit View: display, text, measuring](03b-edit-view-display.md) | handbook ch. 3 | 17 |
| [04 Palette](04-palette.md) | handbook ch. 4 | 11 |
| [05 Font View](05-font-view.md) | handbook ch. 5, GlyphData | 20 |
| [06 Font Info](06-font-info.md) | handbook ch. 6 | 29 |
| [07 Import and export](07-import-export.md) | handbook ch. 7 | 20 |
| [08 Spacing and kerning](08-spacing-kerning.md) | handbook ch. 8 | 19 |
| [09 Reusing shapes](09-reusing-shapes.md) | handbook ch. 9 | 39 |
| [10 Interpolation](10-interpolation.md) | handbook ch. 10, designspace docs | 21 |
| [11 Filters](11-filters.md) | handbook ch. 11 | 15 |
| [12 Feature code](12-feature-code.md) | handbook ch. 12 and appendix, the feature-file spec | 26 |
| [13 PostScript hinting](13-postscript-hinting.md) | handbook ch. 13, otfautohint | 12 |
| [14 TrueType hinting](14-truetype-hinting.md) | handbook ch. 14 | 18 |
| [15 Colour fonts](15-color-fonts.md) | handbook ch. 15 | 22 |
| [16 Settings](16-settings.md) | handbook ch. 16 | 13 |
| [17 Extensions](17-extensions.md) | handbook ch. 17, our design | 10 |
| [18 Custom parameters](18-custom-parameters.md) | handbook appendix (all 205) | 44 |
| [20 Command line](20-cli.md) | AFDKO, fonttools, fontmake, fontc | 20 |
| [21 Quality checks](21-qa.md) | fontbakery, AFDKO, fonttools | 13 |
| [30 Source formats](30-source-formats.md) | format specifications, crate sources | 17 |
| [31 glyphsLib crosswalk](31-glyphslib-crosswalk.md) | glyphsLib 6.15.0 source | — |
| [40 Compiling](40-compile.md) | fontations, fontc, fontmake, makeotf | 18 |
| [90 Secondary references](90-secondary-references.md) | FontLab, RoboFont, FontForge and Fontra documentation | 12 |

## How much to trust a note

A statement comes from the primary reference's public handbook, from another public document or
permissively licensed source, from our own design (headless forms of pointer actions, queries,
GlyphCraft-only features), from recollection (**verify before implementing**), or from observing the
running reference: the app on our own synthetic fonts, the app in a public tutorial video (decision
D13), or a reference compiler's output. A behaviour confirmed by a tutorial video names the video:
title, channel, URL and the time in the video where the behaviour shows.

The notes were compiled on 2026-10-07 by reading each source once, in parallel, one chapter per
reader, and reviewed in samples, not line by line. Expect wrong details. When you find one, fix the
note in the same change as the code.

- **Shortcuts taken from another chapter.** The handbook sometimes states a shortcut in a different
  chapter from the feature, and contradicts itself in a few places
  (`00-open-decisions.md` › Contradictions).
- **Coined labels.** Many command labels are ours, because the action has no menu item in the
  reference (a panel control, a gesture, a headless form). Such a label is a proposal, not a fact
  about the reference.
- **Parameter scopes are mostly empty.** The handbook appendix says where a custom parameter
  applies (font, master, instance) for only some of them; the rest wait for observation.

## Conventions

- Shortcuts are in Mac notation, `Cmd+Ctrl+Alt+Shift+Key`. Per-platform mapping is the shell's
  job (`shortcuts.platformMapping`).
- Modifier-key alternates of a menu item ("hold Option for all masters") are aliases of the base
  command with an `allMasters`-style parameter
  ([decision 0004](../decisions/0004-commands.md)).
- A key sequence that maps to a family of actions (`Cmd+1` to `Cmd+9`) is one parametrised command
  holding the first shortcut.
- Custom parameter names are spelled exactly as the source files spell them. Built-in Font Info
  fields are prefixed with their scope (`font.unitsPerEm`) to keep them apart from custom
  parameters of the same name.
