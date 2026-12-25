# The window with places

A *place* is one kind of work on the font (Edit, Glyphs, Proof …). It fills the window except the bars, which are the
same everywhere. The code is in `crates/ui/src/places/`. Start it with `glyphcraft --new-window`, the setting
`appearance.newWindow`, or the shell command `window.newWindow {on}`; the window with panels is the default.

A font opens in the place its file showed last (`arrange::Visits`), the first time in Edit, and in Glyphs while none of its
letters is drawn. Going from one open font to another leaves the place.

The bar has Start, Glyphs, Edit, Marks, Features, Masters (`weights/`), Proof and Export (`release/`), the same for every
font. A place keeps its id when its name changes, so that commands and kept arrangements stay valid, and Search finds it by
the old name too (`frame/other_words.rs`). Batch Edit and Compare are panels of Edit; their ids as places, `change` and
`compare`, open Edit with the panel (`moved.rs`). The commands of the menus are in the menu bar and in Search (Ctrl K).

The menu bar (`frame/menu_bar.rs`) is a row of its own at the very top, over the row of the places, on Windows, Linux and in
the browser; on the Mac the menus are at the top of the screen (`app/native_menu.rs`) and the window has no such row. F10
puts the keyboard on File, where ↓ or Enter opens it, ← and → go along the bar and an underlined letter opens its menu. Alt
does nothing there: one holds it while drawing, and the next key is a tool's. Once a menu closes, the place has the
keyboard again. Titles that do not fit are in “…”, and in a very narrow window all of them are in one Menu.

The font's name lists the open fonts and projects, to go from one to another (`frame/font_menu.rs`); with one of them open it
is plain words.

The panes go off and on together with F, `\`, Window › Palette and a button, which is in the bar and in Edit in the row under
the canvas, and one by one with View › Left
Pane and Right Pane, which are greyed out in a place without that pane. View › Split Window shows a second place beside
the first, whose head has a list of the places and a button that closes it. View › Reset Window puts the window back to how
it starts and stays in the place (`frame/pane_switches.rs`). Edit has a dock with panels instead of the two panes
([`ui-canvas.md`](ui-canvas.md) › Panels).

Search (Ctrl K, `frame/search.rs`) finds letters, sets, languages and everything in `frame/finds.rs`: places and their pages,
commands, the panels and tools of Edit, every field and parameter of Font Info, settings. A thing is found by its name, by what
other apps call it (`frame/other_words.rs`: add a phrase there when somebody looked for something in vain) and by what it does
(`spec/help.toml`, a parameter's summary, a panel's purpose). What can't run now is gray and says why. A new command, panel,
parameter or setting is found without further work.
The answers stand under heads by what they are (commands, panels, glyphs, settings): the group with the best answer comes
first, and Enter takes the best one.

## Font Info

`font.info` (Cmd I) opens a window that stays beside the work (`info/window.rs`): the one place for names, credits and line
spacing. At the left are a search over every field and the pages; a sign stands at a page with something open.

| Page | Holds |
|---|---|
| Font | units, Scale Font, grid, naming, placing of components, steps of the arrows, file format |
| Names | the family and the styles, in every language, and which style is the bold or the italic one of which |
| Credits | who made the font, its version, its license, embedding |
| Line spacing | the room of a line for every kind of program, and where Windows cuts glyphs off |
| Files | the names in the file of every style |
| Note | the note of the font |
| All parameters | every other field and parameter of the font, of a master or a style, or of all of them, and a list that adds one |

- `font.info {key}` goes to a field, `{page, scope, target}` to the parameters of a master or style, `{field}` to what a check
  names, `{find}` searches. A new parameter or field of the engine appears on All parameters and in both searches by itself.
  One with a place on a page of its own needs a row in `OWN` (`info/mod.rs`), and its key in the calls of `info::fields::Fields`
  where it is drawn. The way to a parameter the font lacks leads to a button that adds it.
- A page is made of sections of the kit. `Fields` draws a control of the kit with the key of its field and runs its commands, so
  that a refusal stands at the field; `Fields::unfold` opens the section one is led into.
- The content is a value of the first slot, like a place that is not in the bar: `cx.ask` and `cx.go` work in it.
- The panel with tabs opens for `tab: masters`, `exports` and `features`, and from Window › More. It alone has the order of
  parameters, copying and pasting of rows, and As Exported.

## The test page of an export

With the option "Test page for the web", Export (`release/files.rs`) writes `Family-Test.html` beside the font files:
`file.exportWebPage` runs last, over the files that were written, and `glyphcraft_proof::WebPage` makes the page. The page
has no script. It links the fonts by relative paths, WOFF2 first, so it moves together with them. The button and the list
count it like a font file. After a stop, or when no font was written, there is no new page and an older one stays. If the
page can't be made, the fonts stay and the message stands under Last Export. The window passes the words of the page, the
names of the features and the sample text, in the language of the app; an agent that runs the command gets English words
and a sample from the letters of the font. "Open Test Page" goes through `Opener::open_page`, which opens only an HTML file
that exists.

## Typed feature code

What is typed in the code of an entry stays in the window until the font has it. `app/typed.rs` states the rule and has all of
it; the editor (`panels/font_info/code_editor.rs`) only says how its typing ended.

- The field is bound to what the text began from, never to newer code of the font. The text goes only when the font has it, its
  document was closed, or the person threw it away or came back to what it began from.
- It goes to its own document and entry (`FeaturesView::drafts`), also when the entry moved: when its field is left, when
  another entry or document shows, and before a person's Save, Save As, Close or Quit.
- It never goes over code that came meanwhile. Refused, it stays in its field with the reason, Discard and Use Mine. One whose
  entry is gone or does not show is listed over the code. Save, Save As, Close and Quit then ask: Go On Without It, which
  throws the text away, or Cancel.
- What one types on while a save waits goes on from the code that save gave (`typed::Given`).
- While a text is held, nothing works at a place of the shown text in the code of the font: no snippet, no Replace in this
  entry, no jump to an error and no mark.
- Escape leaves the field, and the font gets the text.
- A request (the control channel, an agent) gives no text, since the person may be in the middle of a word. For it such a text
  is unsaved work: `file.close` and `app.quit` are refused with the entry's name, or with `discard` throw the text away and list
  it as `discardedTyped`. `file.save` and `file.saveAs` write the font without the text, leave it in its field and list it as
  `stillTyped`. The window tells the engine what it holds (`Session::with_held_texts`), so this also holds for these commands as
  steps of a batch or macro.

## Included feature files

The section Files at the end of the left pane of Features lists the files the code includes, also those a file includes. A
press shows the text in the code editor (`features/included.rs`); Show File at a feature that stands in a file opens it there.
One reads it, selects and copies; the tooltip says that the file is changed in another program. The files are read again when
one comes back to the window.

- Typing in files is built and switched off: `EDITS_FILES` in `features/included.rs`. With it on, a typed text is kept with its
  document (`ViewState::typed_files`) by the rule above, and shows with Discard also when its file is gone. A test turns it on
  for its window with `typed_files.edits`. The rest holds either way.
- A text changed with `font.features.setIncluded` stays with the document, beside the font (`DocState::changed_includes`).
  Every compile reads it before the disk, so the letters, Proof, the checks and every export follow it. It is unsaved work,
  and a change is one step of the font's undo. What is remembered of a file, and the rules for it, stand at the top of
  `include_files.rs`.
- Save asks: Write, Font Only (the texts stay unsaved) or Cancel (`app/file_questions.rs`). A file that changed on disk too is
  named as such, and only Write replaces it. The files are checked before the font is saved and written after it.
- A save into another folder takes the files along (`include_files::bring_along`): each to the place it has beside the font,
  with its text as changed here. It asks only about those that stay unwritten and those whose place a different file has. A
  file outside the font's folder stays where it is; the message after the save names it. A change in a file that stayed is
  asked about by the next save, which names the file by its whole path.
- A file that can't be read shows the reason in place of its text. One that is not UTF-8 or
  can't be written can't be changed by a command either.
- Texts that are not written are lost in a crash: the recovery copy holds the font alone. Revert to Saved leaves them.

## Build a place

1. Work in `places/<id>/`. `change/` and `compare/` are no places: they hold what the panels Batch Edit and Compare run.
2. `pub const DEF: PlaceDef` says its id, title, plain key, group in the bar, and which fonts show it.
3. Implement `Place` (`places/mod.rs` documents each method). Only `middle` is required:

| Method | Gives |
|---|---|
| `options`, `left`, `middle`, `right` | what stands in the options row, the panes and the middle; `parts` turns them off |
| `right_panel` | the least width of a right pane that is one panel with a bottom row and scrolls by itself, as in Export |
| `weight_cluster` | glyphs that stand on each other, drawn at each stop of every axis instead of the letters |
| `has_foot`, `foot` | the row at the bottom of the window; without them it is not there |
| `key` | what a plain key does here. Name the key in the tooltip of the control that does the same, or in its row of a menu |
| `read` | making ready what you keep for each font, before anybody asks for it: called whenever the window reads the font while the place shows. Another font may come before you show this one, so give nothing up here. Edit gives the texts the state is to have of the font |
| `lead`, `go_with_linked` | for the place whose lines have places of their own on the axes, which is Edit: what the strip or a command asks of it (`edit/asked.rs`), and that a letter of the linked side waits for it |
| `carry` | taking along what you remember by its place on the axes, by a glyph's name or by its number in the font. Every place that was made is told of each change of the font once, in their order, with the font before and after (`FontChange`), also one that does not show. What has an id needs nothing; a row without one goes through `carry::row_in`, when `carry::moves_rows` says so |
| `another_font` | forgetting what is picked, open or half typed in the font of before: another one came to the front. Every place that was made is told, also one that does not show, after its `settle` |
| `open` | going to a thing of this place, from `cx.go("edit", json!({"tool": "space", "glyph": "n", "side": "left"}))` |
| `settle` | forgetting your drag: the window made the change you had open an undo step |
| `hidden` | stopping what works for you on other threads: the slot shows another place now |
| `answer` | the reply to a command you gave to `cx.ask`, over the font that was in front once the command had run: a new one after `file.new`. Once that font is closed it is a refusal |
| `follow` | what was to follow a command you gave to `cx.run_then`, with what the command made |
| `save`, `restore` | how this place looks: the page, the tool, sizes, folds. The arrangement of the window and every named workspace keep it |
| `work`, `take_work` | the work this computer keeps, in named parts: typed texts, marks, recipes, paths. The window keeps it once |
| `notes` | what the place noted about a font by itself, such as the kerning pairs one checked |
| `see` | what the state of the window has of this side, for Edit, which keeps it to read |

`features/` is an example of a place of its own, `edit/` and `glyphs/` of today's canvas and panels in the frame.

## Rules

- **State lives in your struct**, one value per slot of the window. No globals, no fixed egui ids: start ids from
  `cx.slot`. The letter is `cx.glyph`; change it with `cx.hold(name)`, or `cx.hold_several(name)` where
  several are chosen. The one a person picked opens in Edit when one goes there by the bar.
- **Read through `cx.view`**: `get(name)` is the letter at the held weight, `at(i)` the font at another weight, `doc`
  the font with its weights, order and facts. A letter between two drawings arrives one pass later, so ask
  `doc.font.glyph(name)` whether it exists. Shaped lines come from `cx.lines(&ask)`, which never waits for a font to be
  built (`docs/engine-api.md` › Lines of text). What an engine query knows comes from `cx.query(id, &params)`; it is
  worked out at each call, so keep it by the font.
- **Ask for a file through `cx.pick` or `cx.pick_for`**, never the host's file service. The path then goes to the font
  that showed when you asked, and to none once that one was closed.
- **Change through commands.** `cx.run(id, params)` or `cx.edit(command)` is one undo step, made after the pass.
  `cx.ask(tag, id, params)` does the same and brings the reply or the refusal to your `answer`. `cx.run_then(tag,
  command, then)` also takes what is to follow, such as selecting what the command adds (`follow.rs`): it comes to your
  `follow` with the reply, or never, so keep no wish of your own for a later pass. `cx.fire(command)` acts as a menu
  does: on the letter and weight one holds, with the command's dialog if it has one. The window shows every refusal by
  itself, until one presses it.
- **A repair that takes long** is `cx.repair(pressed)`: calls of `audit.fix`, made on a copy of the font on a thread of its
  own. The frame puts the result in as one undo step, wherever one is by then and also behind another font. When the font
  changed meanwhile, nothing is taken and the window says so. It also says what a repair did: how many glyphs it repaired,
  why others stay, and which faults of the outlines are new (`edit/checks/digest.rs`).
- **A drag** is `cx.begin`, `cx.preview` (each states the whole change from the start), then `cx.commit` or `cx.cancel`.
  You cannot lose it: any other command, another letter, weight or place, an undo, a save and closing the window make it
  an undo step first and then call your `settle`. Forget the drag there, or a button still held begins it again.
  `cx.changing()` says whether it is still open.
- **One place on the axes** for each side of the window (`frame/sides.rs`). `cx.stand()` says where that is, as a value on every
  axis and the master there (`shared/stand.rs`); `cx.move_to(stand)` and `cx.move_to_master(id)` go elsewhere. What is
  read from `cx.view` in the rest of the pass is of the new place. Edit stands where its line in use does, and so does a screen
  that is linked beside it: `cx.is_led()` says so, and `move_to` then moves that line. Any other screen has the place of its
  side, and two linked screens share one. While a value is dragged, call `cx.drag_to(stand)` in every pass instead: a line has
  the place once the drag ends. `cx.visit()` is a number for the going there: what is chosen for as long as one stays keeps it,
  since somebody who goes elsewhere and back gets another one. Whatever changes what shows where goes through
  `Places::hand_over`, so that no side jumps. Place and letter of each side stand in
  `app.view.state`, for each open font, and change through `app.act(&Action)` alone (`app/window_state.rs`). `cx.go_at(place, stand, at)` opens another place at a stand and moves no line.
- **One row of weights.** The strip at the bottom (`frame/weights_row.rs`, its
  axes in `frame/scales.rs`) shows every axis the font has drawings along in the same way: a head with name, number and
  reset, the held letter at every stop, a track. As many axes as fit stand open, the rest with head and track only; a press
  on a head opens its axis and closes the one unused longest. Animate Axes leads the axis used last to both ends and back,
  and in Edit the line in use goes along. The stops of the row's own axis are the weights in
  `doc.weights`; those of a further axis are the places where something is drawn. Along a further axis `doc.weights` and
  `doc.start` go along, and the held weight stays as heavy. In Edit the line in use goes along and no other
  ([`ui-canvas.md`](ui-canvas.md)). Don't make such a control in a place. `doc.scales` says where the row stands, `doc.names`
  what it calls each weight. Between the drawings of a further axis everything is calculated and cannot be drawn on.
  "Every weight" means those of the row. While one looks at a place between two weights, the row has one more, named by its
  number, at `doc.passing`; it goes once nobody holds it. Keep no place of a weight in the row over a pass: keep its
  location.
  Under a stop stands its name and nothing else. Where one name of an axis does not fit, every stop of it shows its number.
- **Moving a side** goes through `edit::space::links::shift`, which also updates the sides and widths that follow it.
- **Compute nothing over all letters in a pass.** Keep it by `Arc::ptr_eq` on the font, and draw only what is visible.
  Cap every count and text from outside with a named limit.
- **Reuse today's panels and dialogs** where they do the job. `cx.old_panel(ui, PanelId::FontAudit)` shows a panel over
  the whole of `ui`, so give it a room of its own with `kit::part`. It fills one pass after it first shows and needs no
  `uses_old_models`. In the right pane, which scrolls as a whole, it takes the height it has as a window. A dialog opens
  with `cx.fire(command)`. A view model asks `ViewState::panel_shows` whether its panel shows, never the layout.
- **What is typed stays with its font.** A field of the kit gives its text only while it shows. When a script brings
  another font to the front during the typing, the window shows the font of before for one more pass, in which the field
  gives its text to that one (`frame::show`). With a font that is closed the typed text goes. A field that changes its text
  with every key (`kit::find`, `typed_live`) keeps the text and the keyboard.
- **A field for a number** is `kit::typed_number`, never `kit::typed`: Up and Down move the number and give it as entered.
  `Typed::stepped` says so: what closes after Enter stays open then, and where presses can be joined into one undo step,
  join them.
- **Escape in a field** is the kit's work: it puts back what is typed, or empties a search, and one that finds nothing to put
  back lets go of the field. The next Escape is the place's. A text of several lines, or code, stays as typed: there Escape
  only leaves the field, which enters it. With craft's own `TextField` say so with `escape_keeps()`. In a form with OK and
  Cancel, Escape is Cancel, whatever the field.
- **A press ends the typing in a field** in its own pass, as the field is drawn, for whatever is held then. A place that
  holds something else as the button goes down waits for `Place::after` while `WindowHost::typing` says that a field has
  the keyboard.
- **Delete and Backspace are for what was used last** (`places/used.rs`): the middle of a place, one of its panes, or a panel
  of Edit, also in a window of its own. A press says which one it is. The options row and the tools are the middle's. The
  menus, the row of weights, the edges one drags, popovers and dialogs are no parts. The middle is used too by a command that
  selects on the canvas or pastes there (`used::SELECTS`, `used::PASTES`), and by no other, whatever it leaves selected; the
  keys of your place that work on the middle, and a press in a panel that goes on there, say so with `cx.uses_middle`; so does
  Enter in a field of Properties in Edit. A part that is no longer drawn is forgotten, and the middle has the key. For the
  middle it comes to `Place::key`.
  - Once the middle is used its canvas asks for the keyboard (`used::canvas_asks`), and so it does when a panel comes out of its
    icon by a press or a command: the panel is not used yet. A field that is typed in, a menu, a dialog and a list with
    `kit::keep_keys` keep it. One who opens the panel with a key on its icon goes on in the panel.
  - Tab, F6 and the arrows use the part they lead to, as a press does. On a control reached in this way Delete never takes
    anything of the drawing (`used::walked`, and `used::walked_there` in the window of a panel).
  - A key from the window of a panel has `Press::handed`: the canvas did not hear it, whatever has the keyboard in the main
    window. A place that reads keys of its own from the input takes these in `Place::key` and `Place::typed`.
    `Press::control` says that a control in that window had the keyboard: an arrow does not move the drawing then.
  - A control that reads keys itself takes them out of the input (`kit::take_keys`), so that nothing else acts on them too.
  - In a pane or panel the key deletes only the very thing the person picked there, while the panel shows it as selected. A
    pick is a `used::Thing`: everything that names what the pressed row stands for (the id of a master or a layer, a color
    with its palette; for several rows all of them). Say it with `used::picks(ui.ctx(), thing)` for a press on a row, once or
    twice, and with `cx.picks_in` for a key that goes along the rows.
  - The pick is gone after the next press anywhere but on the menu bar and its menus (one that only closes a menu
    counts), typing, any change of the font (a
    command, Undo, an agent), another glyph or weight, and the deletion itself. Where the press itself leads to another glyph after some passes, as a pair does, say
    `used::goes` until it is there. Don't pick for a row that is let go, for what is always selected or for what only shows
    the selection of the canvas.
  - Say which trash can the key presses, and what it deletes now: `HeadIcon::deletes(thing)`, or `IconButton::deletes` in
    place of `show`. Do so only where the deletion can be undone or asks first. If the trash can also takes what was not
    picked, as in Layers, show it as usual and ask `used::takes` for the key. A list that is given Delete itself asks
    `used::takes_own`.
  - With nothing picked, or with a trash can that is off, the key does nothing and never goes on to the canvas; the command
    Delete says so. Don't read Delete in a panel yourself. A command that names what it deletes, as Delete in All Masters,
    always runs on the canvas from a menu or Search.
- **From the right.** In Arabic and Hebrew the window mirrors. Parts of the kit do so by themselves. Where you lay out by
  hand, count from the left and take each rect, point and anchor through `kit::Way::of(room)` as you draw it or let it be
  pressed; rows beside each other are `kit::from_start` and `kit::from_end`, and Left and Right in a list go through
  `kit::way::key`. The canvas, letters, sidebearings, axes, numbers and code stay as they are
  ([decision 0011](decisions/0011-interface-languages.md#from-the-right)).
- **All masters.** A command that changes how a glyph is built goes to every master that matches by itself: send it for the
  layer in hand and no more. For one master alone send `matchLayers: false` with it. A button for such a command takes
  `IconButton::reach` or `HeadIcon::only`, so that Alt and a right click offer the master in use. A new command that builds gets
  a line in `crates/engine/src/cmd/every_master.rs`.
- **A panel nobody built into a place** opens in a window of its own from its command (the menu bar, Search, `cx.fire`)
  and closes by its cross, Escape or Close. While your place lends the same panel room, the command opens no second one.
- **If the engine lacks something, leave the control out** and note it.

## What stays, and where

- **Made by a person, kept in the font** (a set, a text): an undo step, saved with the font in every source format. Use
  `shared/mine.rs` for texts, the filter commands with a path under `fontFilters` for sets of letters, `font.record.set`
  for anything else. Offer the choice "Kept in this font / Kept on this computer" where it is made, for a set of
  letters where it shows.
- **Noted by a place** (looked at): `notes`. No undo step, and it does not mark the font as changed. Give nothing when
  the person did nothing: opening and saving a font must leave no trace of the window in it.
  The window puts the notes of every place into every open font (`frame/notes.rs`) before a command that can write a font
  (a save, a close, a UFO, a batch with one of these, any macro), and when a side, an arrangement or the window goes. So
  `notes` is asked for fonts that show nowhere now, and again for the same notes. Two places may note under one name: the
  value given takes the place of the one in the font, so join them.
- **How the place looks** (page, tool, sizes, folds, switches): `save` and `restore`, on this computer. It is part of the
  arrangement, so a named workspace has it too: nothing in it may be of a font or typed by the person. The state of one
  place has at most 8 KB. The one path of a file in it is that of the text file of Proof, since each side has its own: a request
  hands over none outside its folders (`work::without_outside`).
- **Work kept on this computer** (own texts, what was looked at, recipes, files compared, folders): `work` and
  `take_work`, outside every arrangement. Taking, saving or deleting a workspace leaves it alone.
  - A new part needs a row in `PARTS` (`frame/work.rs`): its name `<place>.<thing>`, where `ui.inspect` shows it in the
    state of the place, its limit in bytes and its rule. The limits of all parts are added up when the app is compiled:
    with the arrangements they must fit into the 2 MB of the layout file.
  - Settings kept as `change.used`, one for each ready change, are not taken over: Batch Edit keeps one recipe,
    `edit.batch`.
  - The panel Scripts shows the one editor of the Macro Panel wherever it stands, so no place gives its texts:
    `app/script_texts.rs` has them, and `user_store` puts those the scripts folder lacks into the part `edit.scripts`.
  - A part that is too large costs only itself. Marks drop the oldest, lists of texts leave out what does not fit, and
    of anything else the last value that fitted stays. The window says so once, until all of it fits again. Quit names the
    unsaved scripts that are left out, each time (`app/close.rs`).
  - When both sides of the window have the part, the rule says what is kept: marks and texts are joined, lists of
    entries by name (`Rule::Each`) follow the side that changed the entry last, and of anything else the side that changed
    it last counts. A place that is made later, on either side, is handed the work as it is then. `work` gives only what
    somebody set: a default given there would take the place of what the other side has.
- A name in the record is `<place>.<thing>`. What a font holds there is untrusted: read it with `font_record::get`, which
  checks sizes and depth, and check the rest yourself.

## Shared pieces

Add to them rather than making a second one.

| Piece | Use |
|---|---|
| `tokens.rs` | `Look::of(ui)` for the colours and corners of the theme that shows, `gap`, `size`, `font`, `bold`. What follows the interface size of the settings is a function: `size::control()`, `size::icon()`, `size::row(32.0)` for a row 32 high in Compact. No literal colour elsewhere: a test fails on one |
| `theme.rs`, `looks.rs` | GlyphCraft's own theme, whose values are `LIGHT` and `DARK`; how any other theme becomes a `Look`. A new colour needs a field, its two values and its line in `looks.rs` |
| `kit/` | buttons, segments, lists, slider, fields, chips, words, and signs (`kit/sign.rs`): an icon with a number where a sentence would stand. The name you give a control is how tests and agents find it |
| `kit/panel/` | what panels, popovers and dialogs are made of: the body with its bottom row, sections, fields for numbers and text, lists, sliders, segments, switches, chips, rows, the rows of layers, the strip of glyphs, a list with search. Its sizes are in `tokens::part`. The head of `kit/panel/mod.rs` has the rules all of them keep |
| `properties/` | the values of what is selected, the same in every place: say what it is as a `Thing`, and `Properties` shows its form. One file for each kind of thing; the head of `properties/mod.rs` says how to fill one |
| `shared/stand.rs`, `shared/rows.rs` | `Stand` is a place on the axes, with a value for each of them and the master one stands at. `cx.view_at(&stand)` is the font there, whatever the window holds: its row of weights always has that place in it, a master past the end of the row and a place where the masters don’t blend too. The window keeps the rows, so ask in every pass |
| `shared/followed.rs` | Which one of a list is the same thing once the list changed, for what has no id: a style, an axis, a point of a map. `followed(before, now, i, called, akin)` gives its place, and `None` where nothing tells which one it is: several steps can be taken back at once, so that another one has its number. Whoever keeps a choice by its number asks it at every change of the font |
| `shared/line.rs` | a line of letters with kerning, given as they stand from left to right: draw it, and ask which letter or side a point is on. A letter whose masters don’t match stands pale as the nearest master has it (`View::shown_at`), so that it keeps its room. It does not shape |
| `shared/cell.rs` | a letter in a cell of a list, pale or by its name while it is not drawn: `letter` on a baseline, `fitted` for a mark, `line` for several. Every list of letters draws with it |
| `shared/order.rs` | the letters by kind; `Order::reads` says which of two letters side by side is read first and which direction kerns them |
| `shared/letters.rs` | the list of letters on the left |
| `shared/pan.rs` | moving and zooming the letters by hand: call `Pan::read` before you lay them out, `Pan::place` with where they usually stand, and leave the letters alone while `Pan::busy`. `pages` gives a list Page Up and Page Down |
| `shared/mine.rs` | what a person made, in this font or on this computer: `choice` for the control, `Texts` for the texts of a place |
| `shared/rulers.rs` | the rulers at the top and the left of a paper, in font units from the point you call zero. They know of no tool and no letter; `band` is their depth |
| `shared/scripts.rs` | the script of a letter by its Unicode property, the main script of a font, and the straight and round letter another one is judged by in its script (`beside` for a glyph, `plain_beside` for text), and the one its stems are measured by (`straight`). No script or language is a special case: ask here instead of naming one |
| `cx.languages` (`shared/languages.rs`) | the languages the person chose for the font, by their keys; `None` until then |
| `cx.language_list()` (`shared/language_list.rs`) | the one list of languages: the order, "More languages", the search; see below |
| `shared/ready_sets.rs` | the ready-made sets of letters: `Ready::sets` with their letters, `rows` for a list with the usual ones first and the others behind "More sets", `ReadySet::about` for the line that says what a set covers, `share` for "84 / 312". See below |
| `suggested` in `glyphs/data.rs` | the up to eight languages Glyphs shows until the person chooses. See below |
| `shared/words.rs` | real words that hold a letter or a pair and that the font can set (`Words::holding`), words to read (`Words::text`), and the choice of the word list (`Words::picker`). Automatic takes the languages the person chose for the font, else all it covers, in turn. Keep one `Words` in your struct and save its `choice` |
| `cx.ink.letter(…)` | fills a letter at any size and keeps the fill |
| `cx.section(…)` | a section of the right pane that folds |

### Chips of features

Wherever one switches features of a text, the buttons are `kit/panel/features.rs`: `feature_chips` draws them, and
`head` and `head_pressed` are the buttons of their section. A place gives each feature's tag, the font's name for it,
whether it is on and whether its code is out of date. The part has the order, the short names, the hint, the right click
and the setting of "Show Codes"; a panel with chips adds `codes_row` to its menu. A chip's id comes from its tag and its
accessible name is the full name, so both are the same while it shows the code.

### Lists of languages

Every place that lists languages takes `cx.language_list()` (`shared/language_list.rs`) and keeps one `Finder`. The rule and
the ranking by speakers are the owner's decision; keep them.

- **Reason.** There are about 2,000 languages, and hundreds need only the letters a to z. By name the list begins with
  languages few people look for, whatever the font is for.
- **First** the languages the person used last (six, in any font whose scripts fit), the ones chosen for the font, and the
  person's own. A pick is noted with `cx.languages.used(key)`; the list moves only the next time one comes to a place.
- **Then the usual ones** of each script of the font, together by number of speakers: those with ten million or more. A
  script with fewer than five of these shows the ones with a million, and with fewer than five of those all it has. The
  variants of a language (Swahili, Congo Swahili) share one row, the plainest. No script or language is a special case.
- **Then "More languages"** with all others by name, those in scripts the font lacks at the very end.
- **The search** finds every language by its English name, its own name and its code. A place that has nothing to show for some
  languages leaves them out and says how many of them a search found (`Row::LeftOut`).
- **A script of the font** is one with a language the font has half the letters of, or the one it has the most letters of.
  Greek signs among the symbols make no Greek font.
- **Short lists** (the word lists, the languages a font's feature code names) hide nothing and only take the order
  (`Listing::usual`).
- **The left pane of Glyphs** shows the languages one follows, whose letters count as missing. Until the person chooses, the
  font suggests up to eight (`suggested` in `glyphs/data.rs`): only languages whose letters are drawn or nearly are, by
  speakers. After the first language of a script stand up to two that the font has in full and that need more letters: a
  font with every Czech letter also has English and Swahili, but Czech says what it was drawn for.
- **Numbers.** `Language::speakers` is CLDR's count and includes those who use it as a second language. 0 means "not counted",
  not "few".

### Many letters in Glyphs

- **One pane for one and for many.** `glyphs/fields.rs` works out what letters share (`Common`, `room_of`) and holds the one
  way each value is set. A new field of a letter goes there, so that it works for many letters too: `None` is a dash.
- **The table** (`glyphs/table.rs`) is a third way to lay the same sections out: `Grid` gives the rows and draws those in view.
  A new column is a value of `Col`, with the engine's name of it. Its order is worked out when a head is pressed or the
  letters there are change, not when a value does: a row must not leave from under the cell one types in.
- **What is typed in a cell** belongs to the letters it was begun for (`Writing::names`). The press that ends the typing may
  already choose another letter.
- **The dialogs** (`glyphs/dialog.rs`): Add Glyphs, New Smart Set and Rename Glyphs. One is open at a time (`Glyphs::open`).
  Its body may run twice in a pass, so it gives back what was pressed and changes nothing itself. A set or new names wait
  for the engine's answer: the dialog closes with it, or says why not. `{"add": true}`, `"languages"`, `"sets"` or `"font"` (with a
  file at `path`) opens Add Glyphs from another place. From Font (`glyphs/add/from_font.rs`) compares the fonts on a thread of
  its own and takes the glyphs with `document.takeFrom`.
- **Rules** (`glyphs/rules.rs`) are the engine's `RuleTree` and make a set of one's own that fills itself. Empty, Changed
  since and Width have no property of the engine and are kept as rules in its rule language. Empty means still to be drawn:
  it leaves out what is meant to be blank (`isBlank` there, `glyphdata::is_blank` for a character), as Checks and Export do.
- **Sets together** (`Showing::also`): sets of one group of the left pane add up, groups narrow each other (`Set::group`).
- **What looks at every letter** (sets that fill themselves, letters out of step, letters whose masters don't match) waits
  while a button of the pointer is down. The masters are compared in parts, one in each pass (`Known::check_masters`).
- **Typing over the grid** finds a letter or a sign: `Press::text` is what a key typed, and `Place::typed` gets a character that
  came without a key the window knows. Figures are the weights; `+ / , .` keep their own work. A sign that comes less than
  a second after another one goes on with it (`Glyphs::sign`): both go into the search field, which has the keyboard from
  there on. In such a name figures and `.` count as signs. Enter opens the first letter found of those
  that show; Escape empties the field and gives the keyboard back to the letters.
- **A letter the font lacks** is added by Enter, over the letters and in the search field. While Enter does it where the
  keyboard is, a button under the letters names what is added and does the same (`Glyphs::says_adds`), unless Properties
  shows with its own button for it. What a person may
  not have wanted is told with `PlaceCx::say_undo`: its button takes that step back while it is the last one. What a
  place says in `Place::answer` stands in the place of the notice of the command, unless the command failed.
- **Enter and Space on the paper count as a click** for egui: ask `canvas.clicked_by(PointerButton::Primary)` for a press.
- **A letter in a cell** stands where `cell::stand` says: on the line, or in the middle of the cell when it would leave it.
- **A search field owns what is typed for it.** What comes after the press on it, or after the key that asks for it, waits
  until it holds the keyboard (`craft_ext`'s `keys::gate`). Use `kit::find` for every field of that kind.
- **Search** (`Order::search`) finds the letters a text means: by sign, name, code point and Unicode name (`alef`, `ka`), and
  the forms of a letter. `Order::find` adds in groups of their own what is built with the best one ("Built with l", over
  several levels, whichever part comes first) and, among letters without case, what stands on the same part. Lists of
  letters show the groups (`LetterWords::finds`); Enter and Search (Ctrl K) take only the letters.

- **The five color labels** (`shared/labels.rs`) have one set of names in the whole window: To check, To redraw, Done, Blue,
  Purple, or the name the person gave one in Settings. Take them from `LabelNames::of(ui)` or `cx.app.labels`, and read a
  glyph's color with `Marked::of`. The colors of a file that are near a label read as that label; pink, the grays and a color
  of its own are none of them and show as themselves, with the name of the color. Giving a label leaves a glyph alone whose
  color reads as it already (`labels::without`). In the rules of a smart set a label of several colors is a group with a rule for
  each, drawn as one rule (`label_node`, `label_in` in `glyphs/rules.rs`); a rule with one color finds that color alone.

### Sets of letters

- **Ready-made sets** come from the glyph data (`glyphData.glyphSets`), one per script marked as the one to begin with. They
  name joined forms, small capitals and alternates besides the characters. A script without a set has its languages.
- **Every set says in a line what it covers** (`ReadySet::about`): the number of languages it has every letter of and up to
  four of them, and whether it has joined forms. A set without a language of its own says that it adds to the others. The
  engine works this out from the language data (`ready_letters::covers`).
- **Sets for a region** (Western Europe) are made from the language data when it is read (`glyphdata/src/regions.rs`).
- **Sets of signs** (Figures, Punctuation, Currency, Arrows and others, `glyphdata/src/signs.rs`) stand after the sets of the
  scripts, and other words for them find them too. They never stand at the top. The capitals and the small letters A to Z are
  sets of the same kind behind the other Latin ones.
- **Languages** hold characters only. Joined forms and conjuncts are not counted.
- **At the top** of a list stand the sets the scripts of the font begin with and those it has half of. No script is a special
  case.
- **A letter is there** when the font has its character, under any name; one without a character goes by its name or the
  glyph data's name for it (`Known::letters_of_set` in `glyphs/data.rs`).
- **A joined form is there** too when the rules of the font give it, whatever it is called (`glyphs/forms.rs`): the letter is
  shaped as it joins and compared with its parts shaped alone. Only a font made for a joined script is built for this. Parts
  that are not typed by themselves, such as the dots of a letter, are not asked for in such a font.
- **Drawn** counts letters with something in them, and blanks such as the space once they are there. Of a set whose script
  the font is not made for, only the letters of that script count, not the figures and signs it shares with others.
- **"Missing"** under Status counts what the followed languages lack. In the grid the missing letters are a group of their own:
  before "Present" when one language or set shows, else after the last group. A plus adds one letter or the whole group.
- **Spaces and joiners** are letters of the lists (`Kind::Blank` in `shared/order.rs`), with a bracket drawn by
  `shared/cell.rs`. What looks at shapes goes through `Order::letters`, which leaves them out: All glyphs in Batch Edit, which
  lists them as skipped, and the effects of Proof. The lists of letters without a kerning group leave them out too.
- **A new letter that joins** brings the forms Unicode's joining type asks for (`engine::joined_letters`): initial, medial and
  final, only a final one for a letter such as reh, none for hamza. It holds for typed letters, languages and lists of one's
  own, in every joining script; a ready-made set names its forms itself. Names are of the kind most letters of that script
  have in the font: `uni067E` beside `uni0628` (`glyphs/joins.rs`). Dotted Arabic letters are built from the font's letter
  without dots and its dots, by a list of our own, because Unicode has no decomposition for them; what lacks a part is to be
  drawn. The features `init`, `medi`, `fina` lead to the new forms in the same undo step (`joins` of `glyph.addGlyphs`).
- **A letter the font's rules put together** (`ccmp` replaces it by a letter without dots and the dots) comes alone, under the
  name and with the parts of the rule: forms of its own would never be reached.
- **Ranges** are two code points or two letters or figures of one kind: `U+1E00-1EFF`, `A-Z`, `а-я`, `0-9`, `A-Za-z`.
- **Adding** is one `glyph.addGlyphs`: `Plan` in `glyphs/data.rs` puts parts before what is built from them and counts both
  kinds for the dialog.
- **`f_i` and `f_l`** typed in Add Glyphs propose `fi` and `fl` first, built from the same letters: only under
  those names the generated `liga` takes them. The joined name stands beside, left out until one presses it.

## Who owns what

- Your folder `places/<id>/`, with its tests, and your rows in a file of your own, `spec/inventory/19-places-<id>.toml`.
- **Icons** are SVG files in `assets/icons/`, on a grid of 16 units with a stroke of 1, listed in
  `crates/ui/src/icons/set.rs`, each with its row in `ASSETS.md`. A place names one by what it says (`kit::Icon`), a
  control of craft takes `icons::button("plus")` or `icons::id("lock")`. An icon shows at `size::icon()` in every place,
  16 points in Compact and 18 in Comfortable: centre lines of straight strokes on .5 and edges of fills on whole units
  keep it sharp. A sign has one meaning, and a meaning one sign; draw a new one rather than use one that says something
  else.
- `places/mod.rs`, `tokens.rs`, `kit/`, `properties/mod.rs`, `shared/` and `frame/` belong to everybody. A small addition (an icon, a method, a
  control) goes there in a commit of its own, without changing what is there. A change to what is there goes through
  the coordinator.
- `docs/status.md`, `ROADMAP.md`, new engine commands (`cmd/mod.rs`, `command_ids.txt`) and the list of places are
  merged by the coordinator.

## Test it and look at it

- Tests stand in your folder: `edit/space/tests.rs` is an example, `places/testing.rs` has a small font (`font`), the window
  as `--new-window` opens it (`started`), `go`, `key`, `chord`, `enter`, `element`, `said`. Act through them, then look
  at the font.
- While you work: `cargo check -p glyphcraft-ui --tests` and one named test.
- Pictures: run with `--new-window --control 7985` and send `places.go`, then `ui.resize` and `ui.screenshot {path}`
  ([`control-protocol.md`](control-protocol.md)). Look at 1440 × 900, 1180 × 760 and dark.

## Known limits

- **One way leads to drawing** (`PlaceCx::open_in_edit`). A place hands it what the person looked at (`Seen`): the letters in
  the form they show in, the word, the features it is set with, the drawing, and the tool Edit opens with; the place
  on the axes goes along by itself. Edit puts the word, or several letters side by side, into a line of its own unless a text there has the word.
  An Edit that already shows beside takes the letters itself.
- **Escape in Edit leads back** to a place that `returns`, once nothing is selected, and only when something pressed there led
  to Edit. Who came by the bar stays: Escape lets go of the selection, then of the letter.
- **Only one Edit can draw.** Canvas, tools and text line read one `ViewState`. A second one needs camera, edited
  glyph, selection, tool and gesture in one value per slot.
  Beside Edit, another place has that `ViewState` only while its commands run (`frame::take_old_window`).
- **The drawing tools edit drawings.** At a weight between two it goes to the drawing that weight takes most from, and says so.
- **A second place beside the first** and arrangements kept under a name exist as data (`frame/arrange.rs`,
  View › Split Window, `places.go {second}`, `places.arrange`). Window › Workspace saves, takes and deletes the kept ones, and Search finds them.
  There is room for 64, with 304 KB together.
- **Templates of Proof** (`proof/templates.rs`) are part of the work, `proof.templates`: `places.proofTemplate` takes, keeps and
  deletes them on both sides at once (`Places::keep_work`). A template names the text file by its path.
- **What the settings file has of the window** (`ui.json`, under `places`): `last`, the arrangement as it was left;
  `named`, the workspaces; `work`; `languages`; `places`, where each font was last. An entry that cannot be read costs
  only itself. Files with the work inside the arrangements open too: that of `last` goes over into `work`, and of a named
  workspace only the marks. A build that knows no `work` opens the file without texts and marks, and its next write
  leaves them out.
