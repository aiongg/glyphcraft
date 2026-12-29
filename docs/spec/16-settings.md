# Settings: behaviour notes

Source: Glyphs 4 Handbook, chapter "Settings".

## Settings window

- Opened with `app.settings` (Cmd+Comma). On macOS 12 the reference's item is named Preferences. In GlyphCraft it is
  Settings… in the application menu on the Mac, and Preferences… at the end of the Edit menu on Windows and Linux.
- The reference has seven sections (`window.settings` and one `settings.*` panel each): Updates, Appearance, User
  Settings, Sample Strings, Sharing, Addons, Shortcuts. GlyphCraft lists General (id `userSettings`), Appearance,
  Editing, Export, Sample Strings, Sharing, Extensions and Keyboard Shortcuts at the left, and the chosen one's groups
  at the right. Updates is not built: it is not listed, and `app.settings` refuses it with the reason.
- A change applies at once, through `settings.set` or a command of its own. OK keeps the changes; Cancel puts the
  settings back as they were when the window opened. The devices trusted to see External Preview stay as they are.
- Preferences persist across installing a newer or older version (`settings.surviveVersionChange`).
- Headless access is our addition: `settings.get {id?}` and `settings.set {id, value}` address any
  setting by id. Button actions have their own commands. `settings.schema` describes the
  whole screen: the sections in order, and each preference's label, help line, group and order. It marks the preference that
  takes a restart and the ones stored without effect.

### Settings in the window with places

The window with places has its own Settings window (`crates/ui/src/dialogs/prefs/`); it reads and writes the same
settings. The window without places keeps the one above.

- 760 × 620. A search field and the list of sections at the left, the section at the right, Cancel and OK below. Below
  640 points wide the list is a field at the top.
- Sections: General, Theme, Appearance, Canvas, Editing, Export, Keyboard Shortcuts; Sample Texts, Word Lists,
  Languages; Device Preview, Extensions. `app.settings {section}` takes `theme` and `canvas` here too.
- A change applies at once. OK keeps the changes; Cancel, Escape and the close box put everything back.
- Escape while one types leaves the field, and the next one is Cancel. During a drag of a slider, a number or a colour it
  gives up the drag: what the row writes is stored as it was before, and a setting nobody set is unset again.
- A row whose value differs from its default has Reset beside it, and the sign beside the section's title resets the
  section. The two sets of themes have no Reset of their own: one picks another, or resets the section. In Keyboard
  Shortcuts a command's default is taken back from another command that has it by now, and a line under the table names
  that command until the next change of a shortcut.
- Search finds rows by title, group, section and keywords, in the window's language and in English. A section that holds a
  list is found as one row that opens it. The search of the window leads to the same sections and rows, by the names of the
  window without places too.
- `settings.editShortcuts` while this window is open shows its section Keyboard Shortcuts, at the command it names.
- Keyboard Shortcuts is the table the Craft apps share, as it stands: its own search field and Reset All above,
  groups that open and close, and a reset at every row.
- Files compressed above another size than the ones offered show it in MB, KB or bytes; Slow drag and Sidebearings show the
  decimals that are stored.
- Theme holds mode, contrast, which apps the choice is for, the themes as pictures (one for light, one for dark) and
  import. Appearance holds text size, control spacing, motion and the names of the five color labels of glyphs. While Paper in dark mode is on, the themes for light
  show in mode Dark too: they colour the paper there.
- Sample Texts, Word Lists and Languages: the list at the left, its signs below it (add; bring back and remove), what the
  shown one holds at the right. Up and Down on a row pick the one beside it. More Languages is the last row of the
  languages.
- Canvas holds node size, one opacity for guides and hints, marks at the selected anchor, Paper in dark mode and seven
  colours: Canvas, Outline, Corner nodes, Smooth nodes, Height lines, Background, Other layers. A colour field and the
  drawing (beside the fields where there is room, else below them) show what Edit draws with, for light and for dark; Reset takes the choice away for light and dark together.
- The height lines show with `appearance.guideOpacity.metricLines`. A colour picked for them is drawn as picked: the opacity
  goes into the colours of both sets and its setting is cleared. Reset clears it too, and is offered for it alone.
- Guides and hints writes `appearance.guideOpacity` and clears its values for local guides, global guides and hint
  bands.
- Paper in dark mode writes both `appearance.alwaysLightModeEditView` and `…FontView`; neither choice is marked while
  they differ. It keeps the middle of Edit and of Glyphs light under a dark window: the paper and what is drawn on it, in
  the theme chosen for light, or in GlyphCraft's own light look where that theme has no light side. Menus, popovers and
  dialogs opened there stay as dark as the window.
- General ends with New window design while the window without places exists. It shows the window that is up, takes effect
  with OK and has no Reset.
- Not in this window: Display Unicode Value, Power Nudge and Move Along Slant (they stand in Glyphs' display options and the Path menu),
  Text View Width, the opacity of each kind of line, the colours of alignment zones and of the old Kerning window, and
  the settings stored without effect.

## Updates

| Item | Id | Notes |
|---|---|---|
| Check Now | `settings.checkForUpdatesNow` | immediate check; a found update is offered for download together with its change list |
| Automatically check for updates | `updates.automaticallyCheck` | periodic background check; recommended on |
| Show cutting edge versions | `updates.showCuttingEdgeVersions` | include frequent, less-tested beta builds |

Going back to a stable build is done by downloading it again; there is no in-app downgrade. Users on
beta builds should work on copies of their files.

## Appearance

| Setting | Id | Kind | Effect |
|---|---|---|---|
| Display Unicode Value | `appearance.displayUnicodeValue` | bool | Font View cells of encoded glyphs show either a generic Unicode badge or the code point, bottom right |
| Always use Light Mode (Font View) | `appearance.alwaysLightModeFontView` | bool | light content under a dark system appearance |
| Always use Light Mode (Edit View) | `appearance.alwaysLightModeEditView` | bool | same for Edit View |
| Text View Width | `appearance.textViewWidth` | number | wrap width of Edit View text in 1/1000 em, independent of UPM |
| Handle size | `appearance.handleSize` | choice | drawn size of nodes, handles and anchors |
| Names of labels | `appearance.labelName.orange`, `.red`, `.green`, `.blue`, `.purple` | string, at most 40 characters | what the window with places calls the five color labels of glyphs; empty: To check, To redraw, Done, Blue, Purple in the language of the window. The font keeps the number of the color |
| Dimension Targets | `appearance.dimensionTargets` | bool | the panel Dimensions shows the targets below the measured numbers; off at first |
| Display Mark Cloud | `appearance.displayMarkCloud` | bool | overlay of all attaching combining marks while an anchor is selected |

Mark cloud: shown on every glyph as soon as an anchor is selected; which marks are shown per glyph
and anchor is defined by the glyph info database.
The published data defines none, so a glyph without a list in a custom database shows every
exporting mark with the anchor's underscore partner (a guess).

Colours: twelve colours, each stored for the light and for the dark appearance
(`appearance.color.<name>.light` / `.dark`, 24 settings):

| `<name>` | Used for |
|---|---|
| `cornerNodes` | corner nodes |
| `smoothNodes` | smooth nodes |
| `alignmentZones` | alignment zones |
| `metricLines` | the lines at the baseline, x-height, cap height, ascender and descender, wherever they are drawn (ours); with the theme until chosen |
| `foregroundStroke` | outline of the foreground layer |
| `backgroundStroke` | Not in Font: what is never exported, such as backgrounds and versions |
| `otherLayersStroke` | outlines of other layers made visible with the eye toggle |
| `canvas` | Edit View canvas |
| `kerningNegative` | negative-kerning indicator, default light blue |
| `kerningPositive` | positive-kerning indicator, default yellow |
| `kerningGroupText` | group names in the Kerning window, default blue (ours) |
| `kerningGlyphText` | glyph names in the Kerning window, default gold (ours) |

`settings.resetColors` (the Standard button) restores all of them.

In GlyphCraft all 24 are live settings (`crates/engine-core/src/settings.rs`) that take `#rrggbb` or
`#rrggbbaa` and refuse anything else with a message. Their defaults are the colours the canvas drew
before the settings existed, the same for light and dark, except the dark canvas (`#1e1e1e`) and
the dark foreground stroke (`#e6e6e6`). The canvas tokens (`crates/ui/src/canvas/tokens.rs`) read
the set for the appearance content is drawn in, and scale node, handle, anchor and Extra Node
sizes by the `appearance.handleSize` step (0.75, 1 and 1.5). `appearance.guideOpacity` (a number
from 0 to 100) fades zones, guides and hint bands. Those item types and the metric lines also have
a setting of their own: `appearance.guideOpacity.metricLines`, `.zones`, `.localGuides`,
`.globalGuides` and `.hintBands`. `.metricLines` is 100 until set, and the shared value does not
fade the metric lines. One of the other four that was never set reads as `appearance.guideOpacity`;
`null` returns it to the shared value. `view.getDisplayOptions` reports the five under
`guideOpacity`. The canvas paints the metric lines by their own value and the rest by the shared one.

`appearance.resolve {view, dark?, master?}` gives the colours, canvas, handle size and guide
opacities a view is drawn with, by the rules below and the master's background parameters.

Which appearance is in use (`crates/ui/src/app/appearance.rs`):

| Part | Light or dark |
|---|---|
| window chrome, panels, sidebars | the mode chosen with the theme (`app.appearance`), by default the system's |
| Font View cells | the window's mode; light while `appearance.alwaysLightModeFontView` is on |
| Edit View canvas | the window's mode, with that colour set; light, with the light set, while `appearance.alwaysLightModeEditView` is on |

The theme comes from the choice the apps of the family share (`crates/ui/src/app/suite.rs`). The canvas, the foreground
stroke and the words of the Kerning window have the theme's colours until the person chooses one; a chosen colour stays
under every theme. `appearance.resolve` does not know the theme and answers with the defaults of the settings.

`settings.resetColors` is an engine command: it sets every `appearance.color.*` id back to its
default and leaves the other Appearance settings as they are.

## User Settings

| Setting | Id | Effect |
|---|---|---|
| Keep Glyph Names from Imported Files | `user.keepGlyphNamesFromImportedFiles` | opened files keep their glyph names instead of being renamed to the default scheme; in GlyphCraft this is about compiled fonts, since a UFO or designspace always keeps its names |
| Disable Automatic Alignment for Imported Files | `user.disableAutomaticAlignmentForImportedFiles` | components of imported fonts are not auto-aligned |
| Language | `user.language` | GlyphCraft's own: the language of the window, `system` or a code such as `de`; it changes at once |
| Disable Localization | `user.disableLocalization` | UI stays English; needs a restart |
| Use Versions | `user.useVersions` | system versioned saving: autosave on close, browsable history; off avoids writes on open/close |
| Send Crash Reports | `user.sendCrashReports` | send diagnostics after a crash |
| name, email | `user.crashReportName`, `user.crashReportEmail` | contact details attached to crash reports |

GlyphCraft stores Disable Localization, Send Crash Reports and the two contact fields without
effect: Language has English, and there is no crash-report service. The window has no control for the crash-report
settings; a line says that reports are saved on this computer and nothing is sent.

Use Versions works as follows. Each save of a document that has a file first keeps what the file
held, as a native-format copy in a `Versions` folder beside the recovery folder (`file.listVersions`
lists them, `file.revertTo` puts one in the document as unsaved changes and one undo step). Per
document at most 20 versions, 256 MiB and 90 days are kept; the newest always stays. Closing a
document that has a file saves it first (`file.close`). Off, nothing is kept and closing never
saves. The system's own version browser is a macOS service and is not used.

## Sample Strings

Data: an ordered list of groups, each a list of strings (`sampleStrings.groups`). Edit View offers
these strings for insertion (see the Edit View text notes).

- Plus adds a group (`settings.addSampleStringGroup`), minus deletes the selected group
  (`settings.removeSampleStringGroup`).
- The window with places names the shown group in a field above its strings
  (`settings.renameSampleStringGroup`).
- The text field shows the selected group, one string per line (`settings.setSampleStrings` headless).
- Default (`settings.resetSampleStrings`) restores the built-in strings and keeps custom groups.
- Undo and Redo on the page take back and repeat what was done to the lists since the window opened.

String syntax:

| Written | Result |
|---|---|
| any Unicode text | those characters, including combining marks |
| `\n` (backslash, n) | line break |
| `/name` + space | the glyph with that name; the space ends the name and is not output |
| `/a/b` | consecutive names need no space between them |
| `/Placeholder` | a placeholder that always shows whichever glyph is currently selected |

A literal space after a word is kept: a name-terminating space is only the one directly after a
slash-name.

## Sharing

`sharing.enableExternalPreview` lets a companion viewer app on a phone or tablet in the same network
mirror the active Edit View.

- The viewer lists computers; picking one triggers a confirmation on the computer. Approved devices
  are trusted from then on.
- The viewer follows the active Edit View and updates on every edit. Pinch zooms, one-finger drag
  pans, touch-and-hold opens the viewer's menu.
- `settings.resetTrustedDevices` (Reset) clears the trusted list; the button appears only after a
  first connection.
- Connection problems: same wireless network, restart both, try another network, avoid routers
  running mixed wireless standards.

### External Preview in GlyphCraft

GlyphCraft has no companion app. While `sharing.enableExternalPreview` is on (off by default), the
desktop app serves a page that any browser on the local network can open
(`crates/host/src/external_preview.rs`). `glyphcraft-cli control` serves it too, unless it was started
with an automation root; its page shows the text session `1` in the first master.

| Step | What happens |
|---|---|
| Turn on | The app listens on a free port of every IPv4 interface, under a random path. `sharing.status` gives the address to type on the device. When it cannot start (no network), `sharing.status` says why and the app tries again every 30 seconds. |
| First visit | The device, known by its IP address, gets a page asking it to wait. The page reloads every 2 seconds. `sharing.status` lists the device as waiting. |
| Answer | `sharing.answerDevice {device, trust}`. Trusted devices are kept in the user's settings (`sharing.trustedDevices`). Refused devices are turned away while the preview runs. |
| Watch | A trusted device gets the active tab's glyphs, filled on one line in the tab's master, as SVG inside the page. The page reloads every second with a meta refresh and has no script. The browser's own zoom and scrolling apply. |
| Reset | `settings.resetTrustedDevices` forgets every trusted device, or the one named in `device`. |
| Turn off | The port closes; the address and the waiting and refused devices are forgotten. |

Limits: 64 trusted devices (the oldest go first), 8 waiting at once, 64 refused. The page is drawn
at most 4 times a second, and only while a device is trusted. The HTTP server is the hinting
preview's (`crates/host/src/server.rs`): `GET` and `HEAD` only, one request per
connection, 4 connections, 64 KB of headers, 50 requests a second.

While automation roots are in force, turning the preview on and trusting a device are refused, so a
confined agent cannot send the open font to the network.

## Addons

| Setting | Id | Effect |
|---|---|---|
| Python version | no row | interpreter for scripts and plug-ins; Python 3+; relaunch to apply |
| Use system console for script output | `addons.useSystemConsoleForScriptOutput` | script log output is routed to the system console, not the Macro Panel |
| Alternate Plugin Repos | `addons.alternatePluginRepos` | extra repositories, one per line |

- If no interpreter works, install Python from Plugin Manager › Modules and choose the entry marked
  "(Glyphs)".
- GlyphCraft embeds no Python, so the Python version setting, the need for an interpreter, its
  installation from Modules and the relaunch after a change have no counterpart
  (`docs/plans/M13.md` § 7 question 2); see the Extensions notes.

Alternate repositories:

- Added to the main public repository, never replacing it.
- Entry forms: HTTPS URL, optionally protected by HTTP Basic authentication; or a full local path.
- Definition file: a dictionary `packages` with lists `plugins`, `scripts`, `modules` (unused lists
  may be omitted). Each entry: `titles` and `descriptions` (dictionaries by language code), `url`,
  `path`, `screenshot`. More fields exist in the main repository's file.
- The screenshot URL is requested with `Accept-Language` so servers can localise it.

## Shortcuts

Data: `shortcuts.custom`, a map from action to key combination (or none).

- A shortcut is one or more modifiers (Command, Option, Control, Shift) plus a regular key such as a
  letter, digit, Return or Escape. Displayed with key symbols.
- Record: select an action, click Record shortcut, press the keys (`settings.recordShortcut`).
  While recording, the curved arrow keeps the existing shortcut
  (`settings.cancelShortcutRecording`) and the cross removes it (`settings.removeShortcut`).
- List filtering (`settings.filterShortcuts`): All, Customized (changed shortcuts only), Menu
  (menu-bar actions), Commands; plus a search field.
- Actions are grouped in collapsible sections (`settings.toggleShortcutSection`).
- Scripts can be given shortcuts here (stated in the Extensions chapter).
- Ours: the list is generated from the command registry and keyed by command id
  (`shortcuts.oneRegistry`); `settings.listShortcuts` and `settings.resetShortcut` are additions. An entry
  may carry `params`, so each macro (`script.run {macro}`) and filter module (`plugin.runFilter {id}`) has a
  shortcut of its own; one whose macro or module is gone is kept and named in `problems`.

## Open questions

- Default value of every checkbox and number (the chapter states none except the two kerning colours).
- Handle size: the list of choices and its default.
- Display Unicode Value: which state shows the code point.
- Text View Width: default, limits, and whether it applies to all tabs immediately.
- Exact default colours for both appearances; whether further colours exist that the chapter omits.
- Update check interval and where the change list is shown.
- Labels of the crash-report name and email fields; whether they are sent when the option is off.
- Whether a Reset Warnings control still exists and in which section.
- Sample strings: how groups are named and reordered; whether a literal slash or backslash can be
  escaped; what happens to an unknown glyph name; whether the group list has a fixed first group.
- Sharing: default state, discovery protocol, and whether the trusted list is shown.
- Python version: how interpreters are discovered and what the list shows when none is found.
- Alternate repositories: how credentials are entered (in the URL or prompted), and when the list is
  refreshed.
- Shortcuts: what the Commands scope really contains (the chapter's wording is unclear), whether a
  shortcut without a modifier can be recorded, how conflicts between two actions are reported, and
  whether there is a reset-to-default control.
