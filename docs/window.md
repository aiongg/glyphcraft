# The window: how to add a part

The window is made of small crates. A part (a panel, a window, a dialog, a half of the control bar) depends on
`glyphcraft-kit` and never on the shell or on another part. After an edit, `cargo check -p glyphcraft` takes seconds.
What to check and test, and when, is in `docs/development.md`.

| Crate | Holds |
|---|---|
| `state` | tabs, lines, text cursor, open letter, selection, tool; no drawing |
| `kit` | the interfaces (`part`, `cx`), the list (`list`), controls, colors and sizes (`look`), icons, drawing letters |
| `canvas`, `glyphs`, `bars` | a tab with lines; the overview; the control bar |
| `panels` | area 20, a file or folder for each panel |
| `shell` | title bar, tabs, tools, docking, menus, windows, dialogs, files, the control channel; it knows no feature |
| `apps/glyphcraft` | `registry.rs`: what stands in the window |

`spec/features/*.toml` (areas 18 to 24) is the list of everything in the window. Titles, menu rows, keys and buttons are read
from it when the app starts. A part or row that nobody registered is there anyway: a part shows the names of its rows, a
menu row is gray. So a change to a name, key or order is a change to the list, not to code.

## A panel

`crates/panels/src/layers.rs` (20.1.6) is the example.

1. Make a file or folder named after it, with its number in the first line.
2. Implement `Part`. The struct holds only what the panel itself remembers, such as a search text.
3. Add a line to `PARTS` in `crates/panels/src/lib.rs`: `PartDef::new("20.1.6", || Box::new(layers::Layers))`.

```rust
impl Part for Layers {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        section(ui, "Masters", |ui| { … });
    }
}
```

## Reading and changing: `Cx`

A part reads the font and the window and changes neither. It asks, and the shell does it after the frame is drawn.

| To | Use |
|---|---|
| read the font, tab, letter, master, tool | `cx.font()`, `cx.tab()`, `cx.letter()`, `cx.master()`, `cx.tool()` |
| change the font | `cx.run("glyph.rename", json!({…}))`, an engine command; it is one step of Undo |
| change it while the pointer is down | `cx.ask(Ask::Live(…))`: `Begin`, `Preview`s, then `Commit` or `Cancel` |
| change tabs, lines, selection | `cx.change_tab(\|tab\| …)`, `cx.desk(\|desk, stand\| …)` |
| open a panel, window or dialog; run a menu row | `cx.open("22.1")`, `cx.row("view.zoom-in")` |
| say something at the foot | `cx.say("…")`; with a button `cx.say_with("…", "Undo", \|cx\| …)` |
| show a file in its folder, a page of the web in the browser | `cx.show_in_folder(path)`, `cx.open_page(address)`: only after a click |
| open a file in the app the system has for it | `cx.open_file(path)` |
| print a finished PDF | `widgets::print::Print`: keep it in the part and call `show` until it gives `false` |
| run a command for what was typed into a field | `cx.enter("unicode of A", command, params)`; `message::refused` under the field says why not |
| ask for a file, then do something with it | `cx.pick(FilePick { saves, title, kinds, name }, \|session, path\| …)` |
| ask for one or more files, then ask on with them | `cx.pick_files(FilePick { .. }, \|cx, files\| …)` |
| ask for a folder, then do something with it | `cx.pick_folder(title, \|session, path\| …)` |
| more than one command on the session, as the tools need | `cx.work(\|session, desk, stand\| …)` |
| the same, then ask for something with the result | `cx.work_then(\|session, desk, stand\| …, \|cx, result\| …)`; also `cx.pick_folder_then` |

State belongs to the tab (`state::Tab`), the window (`state::Stand`) or the part, never to a global. What the font knows is an
engine command or query, not code in the window.

The session comes in two types. `Session` is what the app holds; `BaseSession`, inside it, is what the engine works with:

- The closure of `session.one_step(…)` gets the `BaseSession`. A helper that is called there takes `&mut BaseSession`; it can be
  called with a `Session` too.
- `session.detached()?.session()` gives a `BaseSession`. To keep the copy or pass it on as a `Session`: `Session::from(copy.session())`.
- Make a new one with `Session::new()` or `Session::with_document()`: that installs the commands. `BaseSession::new()` does not.

Both are in `glyphcraft_kit::engine`.

A file dropped on the window: a font opens. Drawings and pictures (`INTO_A_FONT` in `crates/shell/src/menus.rs`) go to the part
under the pointer, which reads them from `raw.dropped_files`.

Each font has a window of its own, and *Window › New Window* shows the same font once more. `cx` is always about the font of the
window that is drawn, and a command a part asks for goes to that font. The windows of a font share its tabs (`Desk`), not the
place and zoom in them nor what else belongs to the window (`Stand`).

egui can draw a frame twice, with the same keys and clicks. Whoever reads keys or clicks from `ui.input`, or adds something for
each click, asks `controls::fresh(ui)` first. Esc comes from `controls::escape(ui)`: craft takes it out of the input.
For a part of our own (`ui.interact`) a mouse press that stayed in its place is a click however long it lasted, and one that
moved is a drag (`crates/shell/src/presses.rs`): don't wait for a drag to start by time alone. Parts of craft that take both
clicks and drags follow craft's own limit, `MAX_CLICK_TIME`.

A key pressed in Font Info, a dialog or a pulled-out panel never changes the font behind it. Of the menu rows only those of
`rows::beside` in the shell run there: File, Window, Help, Font Info, Undo and Redo, and in a pulled-out panel View. Cut, Copy
and Paste go to the part itself. A part that has something to copy reads `Event::Cut`, `Event::Copy` and `Event::Paste(text)`
from `ui.input` while `controls::keys_free(ui)`; `crates/panels/src/kerning/pairs.rs` does it. A menu row Paste calls
`controls::ask_paste(ctx)`, which works in every window; `ViewportCommand::RequestPaste` works in the first one only.
The text goes to the window that is drawn while it is asked for, and the first frame of a dialog is drawn in the window that
opened it: a dialog that pastes by itself asks once its own window is there.

Two controls with the same name in one place need `ui.push_id(at, …)`, such as the rows of a list: in a debug build craft
ends the app over two equal ids.

A field in which one names a glyph is always the name field of `crates/widgets/src/name_field.rs`: a character, a name, plain
words or a Unicode number, with the glyphs that fit under it. A dialog holds a `NameField`, calls `show` and takes `named()`
when its button is pressed (`crates/dialogs/src/glyphs/find.rs`). Beside a field for one name in a bar or a page stands a
`NameButton`, which opens the same in a popover. `name_field::put` puts glyphs into the line and adds those the font lacks.

A button that is only an icon always comes from the kit (`controls::icon_button`, `menu::menu_button`), and an icon a part
paints itself is `size::ICON` high: 16 points, the grid the drawings are made on. Only small arrows are smaller.

The drawing area stays light in a dark app. `Look::of(ui)` knows it; what stands in the page but belongs to the window, such as
its foot, is drawn inside `theme::as_window`.

A person can choose the colors of the drawing area and the size of nodes in Settings. While the page is drawn, `look.drawn` has
them, for nodes, outlines, heights, zones, background and other layers. Take them from there and not from the other colors of
`Look`.

Controls come from `kit::controls`; colors from `Look::of(ui)`, distances from `gap`, sizes from `size`. A row allocates its
full height at once, because a section is measured before it is shown.

## How it looks

Each of these is a choice with a reason. Whoever changes one changes it here too.

- In the ready workspaces *Properties* and *Glyph Info* are tabs of one group at the top right, *Properties* in front, and
  *Layers* has the rest of the column below. No tab comes to the front by itself; ⌥⌘I brings *Glyph Info* forward.
- The row of tabs is a step darker than the panels, in light and in dark, as in the other Craft apps. The tab in front has the
  color of a panel, a little lighter in the dark, and a semibold name in the color of text; the others are clear, with quiet names.
  A tab takes nothing from the page, which can be light in a dark window: a white tab would be the brightest spot there. A thin
  line stands between the tabs and under the whole row. The rows of the panel tabs have the same ground, `Look::shade`. With
  High Contrast a bar of the accent marks the tab in front.
- The line in hand has a pale neutral ground and its master and size in the color of text. A colored bar at its side would say
  the same a second time.
- The accent is the wine red of the app icon, so that the app has a color of its own. It is for what one acts with: the chosen
  tool, main buttons, check boxes, links, group names, focus, and the letters one selected. The theme alone has its value
  (`kit/src/theme.rs`): `Look::hold` for words and lines, `fill` under white words, `soft` for a pale ground. What is
  wrong, and the button that destroys something, have a brighter red, `bad`, which leans to orange in the dark, where the accent is
  pink.
- A person can choose another accent. It is one color for light and dark: `kit/src/accent.rs` makes it darker or lighter until words
  in it and on it have a contrast of 4.5, or 7 with High Contrast. So nobody has to choose four colors that fit together.
- The chosen row, page or option is gray, `Look::chosen`, with its words in the color of text: a window full of accents would
  hide the one button that matters.
- The drawing has colors of its own, `Look::hand` for what is chosen or dragged in it. The letter that is open stands on the plain
  paper: one judges a drawing on a neutral ground.
- The window is written in Source Sans 3, as its sibling app is, so that the two look related. Its small letters are low, so the
  face is drawn 8 % larger (`shell/src/faces.rs`). Take the height of a line from the font, never from a number.
- *Settings › Appearance › Density* makes rows, fields and gaps higher and wider, and leaves words, icons and the drawing as they
  are. `kit/src/look.rs` has the sizes: `size::control()`, `gap::s()` and the others that are functions follow the density,
  `size::row(28.0)` is a row 28 high in Compact, and `size::opening(480.0)` is how high a window opens. Never keep one of them in a
  constant. A column with a fixed width takes a fixed distance beside its words, else they are cut off in Comfortable. The canvas
  is drawn in Compact in both densities (`theme::page`).
- No window or panel explains itself in a sentence that is always there: one reads it once and looks past it every day after. What has
  to be explained stands behind a sign, `message::sign`, or in the tip of its field. What is wrong, what is missing and what happens to
  one's work is still said in words.
- A box stands only where one can type or click. A small letter in a row has none. Only the picture at the head of Glyph Info and
  Properties lies on paper, `crates/panels/src/head.rs`: it says what the whole panel is about.
- A panel for what is selected has icons in place of labels, with their names as tips, and no headings.
- There are two looks for one of several. The pages of a window or a panel are `page_tabs`, or
  `PageMenu` at the left where a window has many; a choice is `Tabs`, or `segments` with a
  given width. A third look would have to mean something else.
- The windows carry the app's icon (`apps/glyphcraft/src/app_icon.rs`). In an app bundle of a Mac the system draws the icon itself,
  in its own style, and the app sets none.

## A menu row

The row stands in `spec/features/menus.toml`; its id is made of the menu and the label: *Path › Remove Overlap* is
`path.remove-overlap`. Add a `RowDef` to the crate it belongs to and hand it to the registry, as `canvas::ROWS`:

```rust
RowDef::new("view.zoom-in", |cx| …).when(in_tab).needs("Open a tab first")
```

`when` says whether it can be used and whether it is ticked, `needs` what the gray row says under the pointer. `names`
gives what the label names at its end, as in *Rerun: Offset Curve*. A row with …
opens the window or dialog of the same name by itself, once that is registered; until then it is gray.

A row that is one engine command on what is chosen, the glyphs selected in the Glyphs view or the open letter with its
selected nodes, needs no `RowDef`: it is one line in `ROWS` of `crates/shell/src/commanded.rs`, with the command that runs
with ⌥ held. The engine fills in what is chosen and says why the row can't be used. Rows about tabs, workspaces and files are in `crates/shell/src/rows.rs`.

## Keys

A row's key stands in `menus.toml` as a Mac writes it, `⇧⌘Z`; elsewhere ⌘ is Ctrl. When that would clash off the Mac, the row
gets another key there in `OFF_MAC` of `crates/shell/src/keys.rs`. The person can change the key of every row in Settings, so a
part never looks for the key of a row in `ui.input`: the row runs. A key that is no row, such as an arrow or a letter of the
drawing, stands in 19.3 of the list and in `keys::all()`, so that Settings knows it is taken. `menu::key_here("⇧⌘Z")` writes a key
for this computer in a tooltip or a menu.

## A window or a dialog

The same as a panel, with a number of area 22 or 23. There are three kinds:

- A **window** (22) has the title bar of the system and no buttons at its foot; it stays open during the work. One with pages
  registers its own content for the whole window.
- A **dialog** (23) has the title bar of the system with only the close button, and ends with *Cancel*, Esc or its action.
- A **question** (23, `kind = "question"` in the list) has no title bar. It hangs in the window it is about and ends with one of
  its buttons. The button named in `loses` is red and at the left.

A dialog is made in four layers. Each uses only those before it:

| Layer | Where | Does |
|---|---|---|
| `Dialog` of craft | craft-libs | the window of the system, focus, Return and Esc |
| The frame | `crates/shell/src/dialog.rs` | title bar, distances, place and order of the buttons, height |
| The blocks | `crates/widgets` | everything a dialog draws: forms, lists, pictures of glyphs |
| The dialog | `crates/dialogs` | what is asked, which blocks, and the engine command |

Nothing but the frame calls craft's `Dialog`. The distances are in `glyphcraft_kit::dialog`: 20 points around; in Compact 8 between
rows, 16 between groups and above the buttons. A dialog sets none of them, draws nothing itself and has no color and no size of its
own. `cargo layers` fails on a file of `crates/dialogs` that does; those that are not built from blocks yet are listed in
`xtask/features/src/dialogs.rs`.

The names of the fields come from `form::row`. In a dialog they share a column that is as wide as the longest of them, so that each
stands close to its field; it gets no narrower while the dialog is open. No dialog says how wide it is.

The blocks are in `crates/widgets/src/blocks`. Look here before drawing something; a need that is new becomes an option whose
default leaves the other dialogs as they are:

- `Tabs`: segments side by side, across the width or `fitted` to their words, or with `icons` or `letters` of the font in place of
  words; those that are `off` are gray. In a panel `each` gives the segments a width, `drawn` paints them, and
  `derived` shows in gray a choice that is the app's own; a click on it makes it the person's. ← and → go through them. With `or_menu` a menu takes
  their place where they don't fit.
- `PickList`: rows to tick, or to take `one`; `searched`, with `tabs`, headings and a count at the end (`71/77`, ✓). A `Fill` puts
  something `beside` the list, or a `picture` in the place of the names. `head` is the name above what stands beside it.
  `row_ticks` ticks by a click anywhere, `marked_by_keys` marks a row only for the keys, `plain_end` puts a name at the end,
  `narrow` is for short names with much beside them, `leaving` makes it as high as its rows with room under it.
- `PageMenu`: the pages of a window in a menu at its left, an icon and a name each; narrow, the icons only.
- `axis_places`: a line with a dot, a letter and a number for each place, and small lines for others.
- `FindHere`: the search behind a **+** that opens under it, a picture of what each choice does beside its name.
- `sample`: a word of a font, as large as its place allows; `sample_word` puts one together from `font.glyphOutlines`.
- `signed_rows`: rows of a sign (crossed circle, half circle, ✓) and words, with a note in gray at the end.
- `then_now`: letters as they were, in black, over how they are now, in pale blue.
- `GlyphStrip`: letters side by side, black in the font, gray missing. `show` has small ones that scroll in the room there is,
  `show_large` the font's own drawings on paper, three lines and then it scrolls, or as many `lines` as asked for; `empty` words
  stand on paper without letters, and a `bad` one has a red ring. Only those that are seen are drawn.
- `GlyphRows`: glyphs one under the other: picture, name, code and what becomes of each, with its parts or a `Remark`, red for one
  that can't be and a yellow sign for a remark that doesn't stop it. `also` offers others under them; `pick` makes them a list in
  which one is chosen. It ends with a whole row.
- `MetricRows`: glyphs one under the other with numbers before and after, a picture above each column.
- `PairRows`: kerning pairs one under the other: the two letters as they will stand, both sides by name, the value or `Kern::To` with
  the old one before it. With `ticks` ↑ ↓ and Space go through them, and ⌥ ticks all or none; a side that is `gone` is red and
  crossed out, `same_as` names a group with the same value, `note` stands before the value. `unnamed`, and `bare` for a question.
- `Gathered`: many small sets of letters under one box, in a line that opens to a list with a box for each set.
- `LetterOverlay`: rows of letters that could be a group, in a list for the left glyph of a pair and one for the right: a box,
  the name, the letters over each other and then one by one, the edge that meets the neighbor in blue. Members of a group that
  is there are gray and give way to a count; new ones are black, all shown, and a click leaves one out.
- `Joined`: the letters of one group, an arrow and the letters of the group they go to.
- `TickCount`: a box to tick, what belongs to it, and how many it is about. `side_mark`: A and V, the glyph in question in
  bold.
- `TextPreview`: letters of the font in a line, before in pale blue and after in black.
- `CellGrid`: letters in cells to click, each in or left out, under a heading for each `GlyphState`. It keeps what is left out. `drawn` shows the
  font's own drawings, `fitted` makes it only as high as its lines, `still` only shows them.
- `Changes`: old and new names side by side, with the reason in red where one can't be.
- `BuiltFrom`: a letter as it is drawn, an arrow, and the parts it is built from, each in a box.
- `GlyphState`: a letter in a box for *From components*, a dashed box for *Empty*, ✓ for *In the font*, a plus for *Add to
  Font*; `count` with a number.
- `warning`: the yellow sign, with what is wrong under the pointer. `headline_quiet`: a number beside the buttons.
- `AllMasters`: the button nn at the right end of a dialog's first row, with the yellow `sign` beside it.
- `StepList`: steps to drag into order, each with its value, one of them in hand. ↑ ↓ take another, ⌥↑ ⌥↓ move it,
  Delete removes it.
- `step_choices`: names on one paper to take one of, such as what the "…" of a filter offers, a line above one of them.
  ↑ ↓ go through them, Return takes one.
- `dial`: the small dial of an angle. `ringed`: a red ring around a field that lacks its value. `line`: a line between groups.
- `headline`: the name of what a dialog is about, and how much of it there is at the end of the line, or ✓.
- `axis_line`: an axis as a line with its numbers at both ends and a dot for each instance or master.
- `AxisMap`: the numbers inside a font against those users see, as a line in a graph with points to add, drag and remove, by keyboard
  too. `MapRows`: the same points as pairs of numbers. Both share a `MapHand`, the point in hand.
- `NameGrid`: names side by side on paper, in so many `columns` when they fit; those already there are gray, with ✓.
- `ValueTable`: numbers in rows and columns, one that changes as old → new; under them what is `gone`, crossed out.
- `CodeText`: lines of code to read, six and then it scrolls, with `remarks` under the pointer.
- `signed_rows`: rows with a crossed circle, a half circle or ✓, a few words and a note at the end; `signed_rows_told` has
  words under the pointer for each.
- `sides`: things side by side, each under its name, such as what was changed here and in the file.
- `from_to`: what there is, an arrow and what takes its place.

Beside the blocks: `fields::names_page` is a text of glyph names with some of them red, `choose::radios_signed` and
`choose::symbol` put a picture after the words of a choice, and `rules::Rules::matching` has *Match All, Any or None* first and a
**+** on every rule.

What shows glyphs of a font gets a `Drawn`: the font or a copy of it on which something was tried, and the master. Lists on paper
scroll with the arrows, Page, Home and End when they go on.

A block that takes the arrows itself has the focus of egui, and craft gives such a one Return and Esc too. It calls
`glyphcraft_kit::dialog::pass_on`, and the frame does what the dialog does with these keys.

What a dialog says about itself, in `Part`:

- `room`: `Room::Wide(440.0)` makes it as high as its content, for a question or a few fields. `Room::Size([width, height])`
  does too, but no higher than `height`; it gets higher when content arrives later, and lower again when there is less, but not
  while one types. It can be made larger, and then doesn't get lower than that. No dialog gets higher than the screen. A list in
  it comes from `form::listing`, which says how high all its rows are and scrolls when there are more. A `ScrollArea` with
  `auto_shrink(false)` takes the whole height at once.
- `title`, when it isn't the name in the list. For a question it is the question: *23 glyphs use A*.
- `options`: what applies to the whole action, such as *Add missing glyphs*. It stands at the left in the row of the buttons.
- `ready` and `label` for a button; one that isn't ready is gray, and Return does nothing.
- `press` gets the label the button has in the list and returns `false` to stay open.

The buttons come from the list. A dialog that a part opens by itself, such as the one before all shortcuts are replaced, is asked
for with `cx.dialog` and a `glyphcraft_kit::dialog::Dialog`.

A question the shell asks by itself is drawn from blocks all the same: the shell has no block, so it gets what stands in it
from `Registry::asked` (`Asked`, `crates/dialogs/src/files/asked.rs`) and keeps the buttons and what they do.

## A message

Each stands where it helps, from `glyphcraft_kit::message`: `at` a letter or a spot of it, `under` a field, `strip` across a
panel, window or dialog. A part draws them as long as their reason is there. After a step it is `cx.say`.

## A tool

The button, its group and its key come from `19.1.4` in the list.

1. Add it to `Tool` in `crates/state/src/lib.rs`, with whether it draws in the open letter.
2. Give it an icon in `crates/kit/src/icons.rs`.
3. Name the tool of `glyphcraft-tools` it runs in `id_of`, `crates/canvas/src/hand.rs`. What the tool asks to draw is painted
   in `marks.rs`.

## A right half of the control bar

Implement `Part` in `crates/bars` and add a `BarDef` to `BARS`: its number, when it applies, and how it is made. The first that
applies is shown.

## What comes back at the next start

Nothing here needs a line in a part: the shell keeps it, in the window's own settings folder (`--settings <folder>` names
another; the settings of the earlier app are read once and never written).

| Kept | Where |
|---|---|
| panels, workspaces, Auto-Collapse, place of the control bar, which fonts are open | `Arrangement.json` |
| the tabs of a font with lines, cursor, open letter, zoom and place; the master of the Glyphs view | `Fonts/`, a file for each font |
| size and place of each window | `window.json` |

A new field of `Tab` or `Stand` that should come back goes into `crates/state/src/kept.rs`. A field that only the engine's
settings should have is a setting there.

## Looking at it

`cargo run -p glyphcraft -- --control 7985 font.glyphs` opens the control channel; the table at the top of
`crates/shell/src/control.rs` has its methods, such as `ui.screenshot`, `ui.click` and `app.open {"part": "20.1.6"}`. The
client signs in with the token from `GLYPHCRAFT_CONTROL_TOKEN`. In a debug build the menu *Parts* opens every part.

`app.times` gives how long each part of the window and each query took since it was asked last, in milliseconds: by the clock,
and what the app itself computed, which other programs on the computer change far less. The first call starts the measuring.
With `--times` the app writes the same for the frames of each drag into its log. Put `times::timed("name", || …)` around what you want to see in it.

With `--watch` beside `--control` a person can follow what an agent does over the channel (`crates/shell/src/watching`): a
drawn pointer goes to the place of each `ui.` request, in a slight arc, before its input is sent, rings show clicks, a drag is
sent along the way the pointer shows, text comes letter by letter, and keys and menu rows are written near the foot of the
window: held keys, such as Option in a drag, for as long as they are down. Requests run one
after the other, and each is answered once its input is done. A strip at the foot of every font window has the task from `app.caption
{title, text?, number?, of?}`, for example `{"title": "Draw an A", "text": "Click the Pen", "number": 12, "of": 100}`, and the
buttons *Pause* and *Stop*. While the run is paused or the real mouse is over the strip, the next request waits; after 45 s it is
answered with an error that starts with `paused:`, and can be sent again. After *Stop* every request gets one that starts with
`stopped:`. `app.watch {"speed": 2}` sets the pace, from 0.25 to 4. No request can click the strip.

Inside `ui.data(…)`, `ui.input(…)` and the like the context is locked: a call in there that asks `ui` or `ctx` for anything stops
the app. Work it out before.

A window of the system that a part, a dialog or a pulled-out panel stands in can close in any frame. Asking egui about a closed one
(`input_for`), sending it something (`send_viewport_cmd_to`) or asking for its next frame (`request_repaint_of`) makes it again,
empty, and it stays on the screen. Ask for a frame of `ViewportId::ROOT`, which draws every window, or ask `is_there` first
(`crates/shell/src/windows.rs`). On a Mac no font stands in the root window; `--bare-root` with `--control` does the same on Linux,
and `app.mac-key` then presses a key such as ⌘V the way a Mac's menu bar does. AppKit takes such a key before any window has it.
eframe answers `ViewportCommand::RequestPaste` for the root window only; `crates/shell/src/pastes.rs` does it for all others.

## Faults

A part that panics is closed, and the font and the other parts go on (`crates/shell/src/faults.rs`). A panel, the page and the control
bar say so in their place, with *Copy Report* and *Open Again*, which makes the part anew. A window or a dialog closes, the change it
was showing is taken back, and the foot says it. A step that panics is stopped the same way. After a fault of the window itself,
or in a window of the system that a part has opened, such as a long list, the app copies all unsaved work and ends.
`app.fault` makes each of them happen on purpose.

## Saving

A font with more than 1,000 drawings (glyphs times masters) is saved on a thread of its own (`shell/src/saving.rs`, the engine's
`save_beside`). *Save* lets people go on: what they change meanwhile stays unsaved. *Save As* and a save before closing keep the
font still with a dialog until they have ended.
