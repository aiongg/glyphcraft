# One canvas: Edit

Edit is the place where one types, draws, spaces and kerns on the same texts. The code is `crates/ui/src/places/edit/`; the contract of a place is [`ui-places.md`](ui-places.md).

## The model

- **A canvas is a stack of texts** from top to bottom. They never overlap. A text has lines (Return), a size, a line
  spacing (1 is the font's ascender to descender), a place on the axes, height lines on or off, features, a language and a
  direction. A row can have a place and features of its own (`Own`): Show All Masters, "without and with".
- **The texts, the held letter, what is open in it, the line in use and what waits are in the state of the window**
  (`crates/window/src/edit.rs`), for each font and side. The canvas reads its copy (`Canvas::mine`, `Canvas::texts`) and changes it by
  `Canvas::act(cx, EditAct::…)` alone. The canvas itself has only how one looks at them: the view, what comes into it, one glyph alone.
- **One letter is held** (`Canvas::held`), by what was typed (`Spot`), so it stays the same through edits and layout, also
  when its character goes to another glyph or to none. It is the letter open for drawing, the one Space moves, and Kern's
  gap is the one before it as one reads (`Line::gap_of`).
  `cx.glyph` and `cx.stand()` follow: its name, and the place of its line on the axes. After Escape no letter is held (`Canvas::let_go`) until one is
  pressed or asked for.
- **Every line has a place of its own on every axis** (`shared::stand::Stand`): a value for each axis and the master that is
  drawn there, if one is. No axis is special. Each line reads the font at its own place (`Rows::view`): `Line::view` is what is
  right for a line, for its letters, sides, kerning and heights. An index into `doc.weights` counts in the row of one place
  alone: compare weights by `View::key`. A new line, a copy, an offered text and the parts of a line that is broken in two stand
  where the line does that they come from; a line that is joined goes where the one over it stands. A master that is moved
  on the axes takes the lines along that stand at it, and Undo brings them back (`Action::Changed` in `crates/window`).
- **A line moves only when somebody moves that line**: with the strip, the key of a master, a number at its label or in
  Properties (`Canvas::lead_line`), all of which end in `Canvas::move_to`. There is no way to lead all lines at once. Opening a
  letter, a pair or a word at a place moves none (below). Undo and Redo of a drawing out of sight are the exception: where no line
  stands at that drawing, a line that has the letter goes there (`PlaceCx::move_to`), without an undo step.
- **A text whose rows have places of their own** (Show All Masters): on an axis where all rows have the same value a change moves
  all of them. Where they differ, a row that stands at the new place is held instead, and without one the held row goes there
  (`Stack::move_to`). A drag counts at its end: until then the row shows the value and passes over the others
  (`Stack::drag_to`), so two rows never end at one place.
- **The window stands where the line in use does** (`PlaceCx::stands`), in the same pass in which the line comes into use, and after
  Undo. The panels, Proof and Compare read `cx.view` and so the drawing of that line.
- **One line is in use** (`Canvas::in_use`): that of the held letter, or with the caret. A band, an edge at the left and its
  label in the accent show it. (On the screen a text is called a line; Enter breaks it in two and Backspace at its beginning joins it to the one
  over it, `Stack::split` and `Stack::join`; each row of a pasted text becomes a line too, `Stack::part`, as
  far as the canvas has room.) A click beside its letters or on its
  label selects it as a whole (`Canvas::whole_line`): Backspace deletes it, Ctrl D copies it, Enter puts the caret at its end.
  A click beside all lines deselects (`Canvas::deselect`): then none is in use. The one that was last is remembered, or the
  one that stands in its place now (`Canvas::text`): the strip shows where it stands (`Canvas::line_in_use`), a change there or a key of a
  master moves it and takes it into use without a letter, and a new line takes its size and its place on every axis.
- **A press in Glyphs follows one rule** with every tool, the same as typing (`Canvas::pick`): the caret takes the letter; else
  it takes the place of the held one and the view stays; with nothing selected it begins a new line.
- **An offered text** (`Canvas::offer`) is what a tool, a panel or another place puts on the canvas: a line like the others,
  under them, so it moves none. The next offer replaces it, until somebody writes in it or changes it at its label. Until then no save
  has it (`Stack::kept`).
- **A save** writes the lines into a record of the window's own (`RECORD`). The texts of tabs that a file has from another app
  (`Font::display_strings`) stay as they are.
- **An empty line** goes when one leaves it, without an undo step, and with Backspace (`Stack::sweep`).
- **Height lines** are all the font has for every letter, on the line in use when it shows them. They have no names there. Their
  color is Metric Lines of the settings, else `Look::level`, under their own opacity (`appearance.guideOpacity.metricLines`), which
  Guide Opacity does not change (`metric_line` in `canvas/tokens.rs`).
  A line lies outside the letters and touches them: under the baseline and the descender, over the other heights, on whole
  pixels of the screen (`Stage::height_line`).
- **A line has a label** over it (`label.rs`). Size, weight, the place on every other axis and line spacing are fields: a click,
  the list and the arrow keys change them there. A drag changes no number: one that begins on the label is that of the canvas
  under it, and draws the selection box. At its left the grip moves the line, at its right it is copied and deleted; the short
  handle in the middle of the lower edge of the line in use is dragged for its line spacing, and Add Line stands under the last
  one. Every number is that of its own line. Of more than three axes the label has those on which the line stands away from where the
  font starts from. On a view that is zoomed in, the label stands as near to
  the first row as without a zoom, over the letters, on the ground of the line. A press on a field brings its line into use; on
  another line the arrows of the choices show while the pointer is over it.
- **The zoom** stands at the lower left in percent, with Fit Glyph, Fit Line and Fit All Lines beside it and at the end of its
  list (`zoom.rs`): at 100 % a line has the size its label says. By field, list or key it goes around the held letter or the caret,
  also where that was out of view (`Canvas::zoom_by`); by wheel or pinch around the pointer.
- **The first look** (`Canvas::settle_in`). A font without texts shows a word of its own script, as large as the paper takes
  it, and a save leaves no trace of it until somebody writes (`Stack::made`). Texts somebody made keep their size. The
  first line begins at the upper left (`Canvas::home`), one read from right to left at the upper right. Another size of the window or width of the paper fits both
  again (`Canvas::fit_again`), until the person moves or zooms the view. A font one comes back to stands as it was left.
- **The rulers** and the numbers under the held letter are off until one turns them on (`view.showRulers`, `view.showInfo`).
  `Canvas::desk` is the paper beside the rulers, all of it while they are off.
- **A tool changes neither text nor view** when it is chosen.
- **What one has in hand stays where it is on the screen** when the look of a text changes: its size, line spacing, weight,
  features or language. That is the held letter; for a weight, features or a language also the caret while one types, and
  without either the middle of what shows of the text. Another size or line spacing without a held letter keeps the beginning of
  the line. Change a look with `Canvas::look`, which sees to it.
- **The view follows the text.** The caret has 80 points free on the side one types towards. A line the paper is wide enough
  for stands in view as a whole and begins at its usual place (`Canvas::keep_line`), after typing, a zoom or another size. A view
  moved by hand goes to where half the paper is empty (`Canvas::stop_at_the_end`).
- **A letter that is opened** is fitted to the paper from ascender to descender, and more where it is taller or deeper
  (`Canvas::bring_whole`). The view stays when an em is 240 points high or more and the whole letter is in view. The size of the
  line stays. `places.go` with `fit: false` leaves the zoom, unless the letter is larger than the paper; with `line: new` the
  letter gets a line of its own.
- **Ctrl 0** is Fit Glyph, and once more the view before it. Ctrl Shift 0 is Fit All Lines (`view.fitAllLines`).
- **Space** held shows only the letters: no nodes, handles, anchors, guides, signs or pictures (`Canvas::clean`).
- **Escape** ends a path that was begun or takes a measured line away (`Toolbox::open`), and only then puts the tool down.
- **The way back** (`again.rs`). The letter one let go of last comes back with Enter and with every tool that draws. Until then
  Layers shows it pale, with a button.
- **The row at the bottom** of the window has the zoom in percent and the three views to fit (`zoom.rs`), and nothing else.
- **A letter without a picture** never leaves a silent gap. One that is not drawn yet has the sign of the window's font,
  pale, on the baseline and as high as the font's own heights say; one whose masters
  don't match shows pale, as the nearest master has it, and the strip under the canvas has it in a dashed frame with a sign.
  Letters outside the canvas, in lines, lists and the cells of Glyphs, follow the same rule (`View::shown_at`, `cell::letter`).
  A style that can be calculated and comes out broken shows as it is, in the strip with the sign alone.

### One glyph alone

`edit/alone.rs`, the row at the top in `edit/row.rs`. Edit shows the held glyph of a line and nothing else of the lines, which
stay the only record of what one works on: `Canvas::alone` is a way of looking at them, never saved.

- All lines stay laid out. What is painted, what a click is on and what the view goes by asks `shows_letter`, `shows_line` and
  `Canvas::hit`. A new thing that is painted or pressed on the canvas asks them too.
- In: a double click with Select on a glyph, the sign One Glyph at the lower left, `view.oneGlyph`. Out: a double click beside its
  field, the sign Lines, the same command, Escape after the nodes and the tool, and choosing Text, Spacing or Kerning. The lines come
  back at the zoom and place they had.
- The view is fitted on the way in. After that the same glyph stays where it is on the screen whatever moves it in its line, and
  another one comes to the middle at the same zoom (`settle_alone`). So does the same one when a smaller paper leaves it out of sight.
- Alt with an arrow goes along the line, also among the lines; alone, a plain arrow does while no node is selected. An arrow goes
  where it points, over spaces, and stops at the end of the line. Home, End and Backspace leave the line as it is.
- Glyphs goes to a glyph the line has and puts another one behind the held one, between spaces where the font
  would make a ligature or a joined form of it. Edit Base Glyph puts the base there as well, also among
  the lines (`bring_behind`).

**Hide Panels** (F or `\`) leaves the canvas and the row under it, whose sign at the right end brings the rest back. The lines
do not move on the screen.

### Colors

`edit/color/` has everything about colors.

- **One draws on the black drawing or on one color layer** (`Here::shown`, the layer the window's canvas shows). The options
  row and Properties say which, with its color. Another letter or weight ends it.
- **The other colors stay around it**: in full while one draws on a color layer, pale under the black drawing. The eye in
  Layers takes a layer out of this picture only; the font keeps it.
- **A color layer stands in every weight.** Adding, removing, moving and recoloring go to the layers at the same place in
  every weight that has the same drawn ones (`Here::kin`). `gaps` finds the weights that lack some: Layers names them,
  with a press that adds them, and the row of weights writes them in the warning color.
- **A new color layer** is a copy of the drawing in a color of the palettes, a copy whose shapes have fills of their own, or
  a file: SVG or a picture (`color/files.rs`). A file layer comes with its file, fitted between the
  baseline and the ascender; closing the file window adds nothing. Properties has its place and size (`color/place.rs`).
  Files do not blend, so a weight may lack them. The `+` at the head of Layers has them all; the list stands
  right under the letter's drawings once the font has color. It shows each layer as it paints, and under it the file of
  the one that is on, with the size of a picture.
- **Color is found where one looks for it** (`color/lead.rs`): Search leads from "color" to the list, which then shows also in
  a letter without color; the right click on a shape and the section Fill of Properties open the color of the shape
  (`places.colorShape`). On the black drawing that goes to the letter's full-color layer, which a letter without color
  layers gets, else to its uppermost color layer. The shapes stay selected.
- **A change is seen while it is made**: colors in the picker, and the stops of a gradient while one is dragged. It is one
  undo step.
- **A palette color is changed where it is used**, for everything painted in it. The chain counts the layers of the held
  weight that are; a press on it makes a color of its own. The window with the colors stays until Enter, Escape or a press
  beside it.
- **One palette shows**, on the held letter and in the texts. Until one is chosen it is the first one for dark backgrounds
  in a dark theme, else the first.
- **Letters show their colors**, between two drawings as the engine blends their color layers (`Art::between`). A letter
  whose color layers do not blend is black there. A text can be black throughout (`Text::black`). Proof paints the same
  drawings (`proof/colors.rs`), in the palette for its paper.

### Ligatures

`edit/ligature.rs` joins letters, `properties/ligature.rs` is the section of Properties. The engine makes the glyph and its rule
(`docs/spec/05-font-view.md`).

- **What is joined** (`Span`): the range of letters with Text, the pair with Kerning, else the held letter and the next one, or
  the one before it. They stand side by side on one line. A space or an accent alone can't be among them, and the row in a
  menu says why it is off. Where it is on, it shows the letters it takes; a ligature among them goes by its own letters, and the
  longer one is built from it as it is drawn.
- **Four doors**: the right click, the button in Properties of a selected range, the menu Glyph and Search. All fire
  `places.makeLigature`; `places.makeLigatureWithPrevious` takes the letter before. With a tool that draws, a right click on a
  letter that is too small to draw, or between two drawings, holds it and offers it with each neighbor (`Edit::letters_menu`),
  and a letter with components has Decompose Glyph there too.
- **The ligature stands in the place of its letters** and is held, with Select. Its feature goes on in that line (`with`), because
  the line belongs to the canvas and not to the font. The line stays where the ligature begins (`Canvas::stay_before`).
- **A ligature that stands in the line by itself**, put there from a panel, is no letter to a rule. When it is joined with
  others, the letters it is made of take its place (`Made::instead`), and undo puts it back.
- **Its parts are linked**: Decompose Glyph, in the right click on any glyph with components, turns them into outlines.
- **Undo brings back** the selected letters, the tool and the features of the line, and redo the ligature
  (`Edit::follow_ligature`). A line that was written in since is left alone.
- **The section Ligature** is the first one of a ligature: its letters, its feature, and the chip of that feature in the line.
  While the chip is off, the letters show, and the section stays on each of them. The chip moves neither the line, which
  stays before the held letter (`Canvas::switch_features`), nor itself. Another feature moves the rule and goes on in the line.
- **A ligature that is put into a line** from a panel brings its feature along (`Canvas::brings`),
  where that is one of `liga`, `dlig`, `hlig` and `rlig`. `frac` of a fraction would change the figures of the whole line.

### Alternates

`edit/alternate.rs` shows what Make Alternate (`glyph.makeAlternate`) made, `properties/alternate.rs` is the section of Properties.

- **The new form stands in the place of the held letter** and is held. Its set goes on in that line. A set that applies earlier
  and changes the same letter goes off there (`Form::over`), else a second form of a letter would never show. The view stays.
- **Whether the letter became the form** shows once the font with the new glyph is built, which happens beside the window
  (`shell/line_work.rs`): `Edit::settle_alternate` looks in the first pass that has it. Where another rule has the letter first, the
  line is put back as it was, and Edit goes to the new glyph. So it does with another tool, and for glyphs of which none is held.
- **Undo and redo** change the line with the font, by the same list as for ligatures (`ligature::Made`). After redo the glyph is looked
  for elsewhere (`Canvas::out_of_sight`) only once that line is laid out with the font that has it, and not at all when the person
  has gone on by then: with another letter, line, place on the axes or view.
- **The section Alternate** has the letter it is a form of and the chip of its feature in the line. A letter that has forms shows
  itself in that row and the chips of all their features, so that the place that switched a form off switches it on again. A form that shows while its
  feature is off, as one put into the line by itself, has the name of the feature and no chip. Features a reader doesn't
  switch, as `calt`, are not among them.

### Texts are noted, not made

Words a font is shown with are nobody's (`Text::given`) until one writes in them, and a save leaves them out beside a text
somebody wrote.

Typing, a size or a weight chosen to look at something must not mark a font as changed. So the texts are a note of the font (`edit.texts`): the window puts them there before a save and before Edit,
its side of the window or the window goes (`frame/notes.rs`), and they travel with the font from its next save. That holds
for every open font one typed in, not only for the one that shows. No text goes from one font to another.

Edit on both sides of the window can show one font. What the font holds then follows one rule (`texts::joined`), by what
each side knows the font to hold (`Stack::known`): a text that is new or changed on either side is there, one that was
taken out on one side and left alone on the other is not, and one changed on both sides is there twice.

Words, new, moved, removed, broken, joined and kept texts have undo steps of the canvas, and so have size and line spacing
(`Stack::measure`, a whole drag one step); other looks have none. `Stack` counts the font's undo
steps at each of its own, so Undo takes back whatever happened last, in the texts or in the font.

## Coordinates

| | Unit | Zero | y |
|---|---|---|---|
| screen | points | corner of the window | down |
| canvas | points at zoom 1 | left end and top of the first text | down |
| line | font units | left end, baseline | up |
| letter | font units | its origin | up |

`Eye::to_canvas` and `to_screen` go between the first two. `Eye::stage(line, x)` gives a `Stage` for a line (`x` 0) or a
letter (its `x`): font units to the screen and back. Nothing else computes a place. Lines read from left to right begin at
0; those read from right to left end at 1,000 (`COLUMN`), a fixed place, so that no text moves while one types.

## Write a tool

A folder in `edit/` with a `DEF`, a line in `TOOLS` (`tool.rs`), its button in `SLOTS` (`frame/rail.rs`), and `Tool`, whose methods say what they are for. Only
`pointer` is required.

- **Hit.** `pointer.hit` has everything the point is on: line, letter and half, side, gap, height line, caret place. While
  the button is down it is what was pressed. `Line::ink_at` finds a mark or a letter by its black. Points of an outline
  come from the toolbox.
- **Pointer.** Hover; Press, then Click (or Double), or Drag … Drop. Act on Press only to hold something. Wheel, pinch,
  Space and the middle button are the view's. While a field has the keyboard, a Press comes at the end of the pass
  (`Edit::after`), once every field was drawn: what was typed is entered for the thing it was typed for.
- **Weight.** Read `line.view`, never `cx.view`, for anything on the canvas: lines differ, and `cx.view` follows the held
  letter one pass later.
- **A change** is `cx.begin`, `cx.preview`, `cx.commit`, as in every place. State it from the values before it. Another
  tool, letter, weight or place, an undo and a save commit it and call `settle`; the canvas then sends nothing more of that
  drag. A run of arrow presses is one change; end it in `pass`, 0.7 s after the last press.
- **Paint** with `under` (between the height lines and the letters), `behind` (letters behind those of the texts, over what
  `under` painted) and `over` (numbers, handles, fields; ids from `cx.slot`). Only lines of `laid.seen(&eye)`. With Space
  held none of them is called.
- **Panels.** `options`; `right`, the content of Properties while the tool is on; `left` and `kern` of Kern, the panel Kerning;
  and what the row of weights says.
- **Letters between those of the texts**, which are no part of them, come from `canvas.surround` (Space: the letters one
  compares with). Such a letter has no items (`Letter::is_around`) and no `Spot`. To find a letter of the text by its name
  or the first one of a line, ask `Line::named` and `Line::first`. Take them away in `leave`.
- **Numbers on the paper** say where they stand with `kit::text::take_room`, so that the names of the texts give way.
- **Offer** a text with `canvas.offer(Offer { by, name, text, hold }, cx)`; `canvas.like(items, cx)` makes one that looks
  like the text at hand, `edit::item` an item. `bring` is where a letter from outside the texts comes to.

## Panels

Around the canvas of the first slot stands craft's dock (`edit/frame/`): the rail with the tools at the left, panels
that dock left or right, float as windows of the system, join as tabs and collapse to icons. The options bar stands
above the canvas and the row of axes under it. An Edit beside another place has its two panes instead.

Each panel has a file in `edit/panels/` with its entry (`DEF`), what it keeps from pass to pass (`State`) and what it shows.
The head of `edit/panels/mod.rs` says how to fill one.

**To add, rename or remove a panel**, change its file, the list `PANELS` (`frame/panels.rs`) and its title in `PanelWords`
(`shell/dock.rs`). An entry says:

| | |
|---|---|
| `id` | its name in commands and in what is kept, `edit.…`; never reuse one for another panel |
| `name`, `purpose` | the title, and the one thing the panel is for |
| `icon` | what it shows as in a column of icons |
| `stands` | where it opens the first time |
| `with` | the tool that brings it in front of the panels it shares tabs with |
| `body` | a function of Edit's own, panels of the window with panels, or a button that opens a place |
| `replaces` | the panels of that window whose place it takes: a command that opens one of them opens this one |
| `reads` | the panels of that window it shows in a body of its own: it draws their view models, and their commands open and close it |
| `menu` | the rows behind the three dots at the end of the row of the tabs, over Collapse to Icons and Close Panel, and what a press on one does |
| `dot` | why its icon in a column of icons has a dot, in a few words for the tooltip and the control channel; asked in every pass, so it must be cheap |

Nothing a panel of that window could do is lost. One whose replacement lacks a part of it is also the content of an entry
of its own in Window › More, or of one that the menu of the replacement opens; the entry goes once the new panel does all
of it.

**What is selected, in Properties** (`places/properties/`). Each kind of thing has a form, which `edit/panels/properties.rs`
chooses: a node, a handle, a path, a component, an anchor, a guide, a hint, and with nothing selected the glyph or the master.
After the form of anything drawn come the curve of a node between masters (`between.rs`) and the colors (`color.rs`). The
menu of the panel has the stored selections (`edit/panels/stored.rs`).

- What a thing *is* goes to every weight that matches ("Which masters a command changes"): line or curve, the start point, the kind of a corner, the ends of a line, the
  component, the name of an anchor. *Numbers* are those of the held weight, or with Edit All Masters on of every weight with
  the same drawing. Corner or smooth goes to every weight while points move there too.
- A version, a color layer and a background stand for themselves: what Properties, Transform and a dialog opened for one
  change goes nowhere else, whatever Edit All Masters says. On an intermediate drawing numbers do the same, while what a thing
  *is* goes to the masters too, since they are calculated together.
- A corner that was cut stays a corner: selected by either of its nodes, or by a double click on its arc, it gets another
  kind or size, or becomes sharp, also after the file was closed. Its first node keeps a record of the corner
  (`corner_made.rs` of the engine), which counts while the points of the corner stand to each other as it says. A corner
  without a record, as in a font of others, is one when cutting it again gives the same outline.
- The slider of a round corner and of an ink trap ends with the largest size that changes something.
- X, Y, W and H also take a change: `+10`, `+-10`, `+5%`, `105%`. `-10` is a change in W and H and a place in X and Y; the
  tooltip of each field says what it takes.
- Cmd+D copies the line that is selected, or has the caret; with a drawing it is Transform Again.
- Things that differ show `–`.

**Which masters a command changes**

The weights between two masters are calculated from them, which works only while both are built the same way.
`shell/every_master.rs` sends what a person does; the engine (`cmd/every_master.rs`) has the list of the commands that build and
says how each goes to the other masters.

| What one does | Goes to |
|---|---|
| Changes how the glyph is built: components, anchors, nodes, the order of shapes, start and direction of a path, flips, quarter turns, booleans, corners | every master that matches |
| Draws, erases or cuts with a tool | the master in use, or with Edit All Masters every one that matches |
| Moves, scales, turns by another angle, Center in Width, Auto Space | the same; the last two measure each master by itself, matching or not |
| Chooses under Drawn From what a component is drawn from | the master in use, or with Edit All Masters every one that matches, each with its own: its own master's layer, or its own layer of the same name and kind; a value on an axis goes to the masters at the same place on that axis. An intermediate layer keeps its own place. The message names those that keep what they have |
| Cuts; pastes what was copied in this font | every master that matches; Paste gives each its own shape |
| Pastes anything else: a drawing of another app, a glyph copied in a font with other masters | the master in use, or with Edit All Masters every one that matches, each with the same shape |
| Deletes or cuts everything that is drawn | the master in use |
| Creates a composite | every master, whatever is drawn there; the message names those whose own drawing was replaced |
| Works on a background, a color layer or a version | that layer |
| Works on an intermediate layer | what builds goes to the masters too; what moves stays on it |
| Works on an alternate | what builds goes to the alternates of the same range |

- A master that is built differently is left alone, and the message names it. No command takes a part of it by its place in
  the list, which may be another shape there. A master that matches but can't take the change is left alone and named
  too; the others get it.
- Anchors are found by their name, corner, cap and segment components and brushes by the node they sit on. A master that has
  the added anchor already gets no second one. When corners alone are deleted, a master that lacks one of them is left alone and
  named; when nodes or shapes go with them it takes part.
- Copy and Cut take the same shapes, nodes and anchors from every master that matches, and Paste gives each its own. After Cut and
  Paste the shapes and anchors that were cut whole stand where they were in every master, also beside the grid. They are at the
  end of their lists, alike in every master. Some nodes of a path come back as an open path. Corner, cap and segment components
  and hints on a cut path don't come back.
- Paste gives each master its own in another glyph too, and in another font with the same masters: the same ids at the same places
  on the axes, also with another number of units per em.
- The copy may have nothing for a master, as when the copied glyph is empty or built differently there. In the same glyph that
  master is then left alone and named: "The copy has nothing for Bold." In another glyph Edit All Masters decides. When it is off,
  the master is left alone and named there too. When it is on, a master that matched the one in use before the paste gets the same
  shapes as that one, and of the copied anchors those it lacks: an anchor it has stays. The message says so: "Bold got the same drawing as
  Regular.", or "4 masters got the same drawing as Regular." for more than three. Two empty masters match, whatever anchors they have. So
  a glyph that is empty in every master gets the shape in all of them, and in one that is drawn in one master only the empty ones
  are left alone. A master that lacks nothing of what was copied, as when an anchor alone was copied and it has one, stays as it
  is and is not named.
- Another glyph is one of another name, also when the copied one was renamed since, or one in another font while the font it was
  copied from is open too. A font that was closed and opened again holds the same glyphs, also when GlyphCraft was quit in between.
  In the browser the name alone counts.
- Copy with nothing selected in the open glyph copies the whole glyph, as Copy in Glyphs does: every master, the spacing, the anchors
  and the kerning groups. It knows which drawing was shown: the layer, and whether it was the background.
  - Paste in Edit adds that drawing to the open glyph, by the rules here; the width, the kerning groups and all else of the glyph
    stay. The anchors that a master has stay where they are, and it gets those it lacks. Anchors that were copied by themselves or
    with nodes and shapes replace those of the same name. Of a glyph copied in Glyphs it is the drawing of the master in use there.
    A glyph that draws nothing where it was copied changes nothing, and the message says so: "Nothing pasted. The copied glyph has no
    drawing in Regular." Several glyphs copied in Glyphs are added to the font.
  - Paste Special replaces the whole glyph, in Edit and in Glyphs. With one copied glyph and one other to paste over, it begins with
    Selected Glyphs, otherwise with Glyphs With Same Name.
  - Paste in Glyphs adds a glyph.
- With something selected in the glyph Copy is for that alone, and with letters selected as text for the text. Cut with nothing
  selected takes all that is drawn from the master in use, and copies the drawing, not the whole glyph.
- Cut in Regular Only takes from Regular and copies from every master that matches, so a later Paste goes by the same rules.
- The master in use gets the copied parts when the copy has no entry of its own for it. When it has one with nothing in it, as
  for a master that lacked the copied anchor, the master in use gets nothing. In another glyph with Edit All Masters on, it gets the
  anchor if it lacks it, as every other master does.
- A master that can't take its shape, as when it would lie out of range there, is left alone and named, and the others get theirs.
- A paste in another master than the one it was copied in gives that one its own shape too. In that master only, it is the copied one.
- An anchor that a master lacks when it is copied with other parts is not made there by Paste.
- What is too much to copy from all masters (more than 64 others that match, or 50,000 nodes) is cut from the master in use only,
  and the message says so. A paste then has something for that master alone. A glyph copied whole has its
  drawing for up to 1,024 others.
- A copy with Alt and a drag draws by hand: it goes to the master in use, or with Edit All Masters to every one that matches, each
  with a copy of its own shape.
- Convert to Quadratic is worked out once for all masters that match, so they still match afterwards.
- Correct Path Direction takes the order of the shapes and the start nodes from the master in use, and the paths run alike in
  all of them afterwards, whether the master in use has anything wrong or not. A master that differs only by the direction of a path
  matches afterwards; one that is built differently is put right by itself. The message says so when there was nothing to do:
  "Nothing changed. All paths run the right way.", with "Not checked: …" for layers of another range, or "Nothing changed. There
  are no paths."
- The message counts the masters, and names the layer when only one has changed: "Path direction corrected in Bold only", "2
  composites created in Regular only".
- With several glyphs the message counts those that changed in every master: "Extremes added in 10 of 12 glyphs, 3 masters. Bold
  doesn’t match: a, b.", or "Not possible in Bold: a, b." It names three at most, then "and 14 more". Its button, "Show 2 Glyphs",
  opens Glyphs at that master with those glyphs selected. A message with a button stays 10 seconds, and as long as the pointer is
  over it.
- The other masters get only what the command did to the one in use. When it finds nothing to do there, nothing changes in any of
  them, also where another master has something: Add Extremes at Regular adds none to Bold alone. Set and Reset Anchors, Create
  Composite and Correct Path Direction are made in every master in any case. A glyph in which nothing changed keeps its
  last-change time.
- A path or a component that is locked in one of the masters that match counts as locked in all of them, for the commands that leave
  locked parts alone (`respects` in `cmd/every_master.rs`). What is free changes in every master, and the locks stay where they
  are. In a master that doesn't match a lock counts only there.
- The message says so: "Glyph decomposed in 3 masters. The accent ´ (acutecomb) is locked in Bold and stays as it is.", with "Show
  Bold", which shows Layers at that master with the rows of the locked parts lit (`rows` and `master` of `places.go`; the canvas
  selects nothing that is locked) until something is selected on the canvas or another drawing shows. When nothing changed because of a lock: "Nothing changed. All components are locked.", with "Show in
  Layers", or "… is locked in Bold." With several glyphs: "Locked in Bold: a, b.", and "Locked: a." for glyphs that are locked
  as a whole (`shell/every_master/locked.rs`).
- A command that works out on each drawing how many nodes there are (Remove Overlap, Roughen, Extrude) can leave Bold with as many
  nodes as Regular, but not the same ones. Then the message says after whatever else there is to say: "The nodes in Bold no longer match, so weights in between are
  distorted.", with Undo.
- When such a command leaves as many nodes but the weight halfway between the two masters would be drawn wrong, Bold stays as it was
  before the command, and the message says so: "Unchanged in Bold, because the nodes might no longer match.", with Undo; with several
  glyphs "…: a, b.", with the button that shows them. In Batch Edit the row of the glyph has "Nodes might not match". The command can
  be done in Bold by itself. Offset Curve, Remove Overlap, Subtract, Intersect, Round Corners, Erase Open Corners and Extrude are
  checked by that drawing halfway. The others go by where their nodes are, and so do these where the drawing halfway can't take the
  command, or doesn't change by it.
- The drawing halfway takes the command once more for each master, so the preview of a dialog goes by the nodes (that of Extrude has
  no check), and OK makes the full one. Its answer counts: Bold can go back to what it was before the dialog, with the message, or
  change although the preview left it as it was.
- What this does not catch: Hatch is not checked, since its lines stand elsewhere at each weight. Where the nodes alone are looked
  at, two at the ends of one long line can be taken for the same one. A small fault, such as a thin side face of Extrude, goes
  through: the outline halfway may be up to 1.6 units off on the mean. Of a path that crosses
  itself, Erase Open Corners can keep one half in one master and the other half in the next.
- In the browser a glyph of the same name in another open font counts as the same glyph when it is pasted.
- After Correct Path Direction the paths of masters that match run alike, as the drawing in use needs it: a counter that reaches
  over the edge in Bold only stays a counter there. A master that is built differently goes by its own drawing.
- Repeat Last Filter goes to all masters, but only to the one in use after a batch that ran the filter on some of the masters.
- Backspace while a path is being drawn takes back its last node where it is drawn, and nothing is said of the masters.
- The Knife with Edit All Masters cuts the same segments in every master, not along the same line. A level or upright cut stays level or upright: at one height, or one x, near the same share of each segment's length, the shorter segment counting more. A slanted one cuts each at the same share. Where a master has no such height, nothing is cut in any and the message names it.
- "In Regular Only", with the name of the master in use, is the second way: a submenu at the end of Glyph, Path, the
  context menu and, with Cut and Paste while a drawing shows, Edit, and Alt or a right click on a button. Its parameter is `matchLayers: false`, which a panel that repairs one
  master sends as well. The message then has the way back to all: "Decompose Glyph in All Masters". After a paste it has it only
  when another master would get something.
- A panel in which one chooses the masters (Batch Edit, the size of a corner) sends its batch with `everyMaster: false`: the steps
  go to the layers they name and to no other, also when that is a single one. Batch Edit for all masters sends
  `everyMaster: "listed"`: the steps stay on the layers they name, and those that match stay alike by the two rules above.
- Scripts, the CLI, MCP and the control channel are not touched by this: a command there changes the layers it names, unless
  its `command.batch` asks for `everyMaster`. None of their batches, macros and scripts may hold a step that the window runs
  itself, such as `view.selectMaster` (`docs/control-protocol.md`, `engine.execute`).

**What a panel promises**

- It has one purpose, and reads what it is about from Edit: the held letter, side or gap, the text, the tool.
- It works docked, floating and in the flyout of a collapsed column, from 168 points of width on, at any height (it
  scrolls itself), with any tool, and with nothing held.
- It takes ids from `cx.slot` and draws nothing outside its room. It can show before the canvas in a pass, and without it.
- It stays open when the tool changes. Only its content follows the tool, as Properties does (`Tool::right`).
- What a tool cannot do without stands in the options bar too, since any panel can be closed.

**Text** (`edit/words/`) offers texts: from its field (`/name` for a letter without a character), words of the word lists,
the sample strings of the settings, and the person's own, kept in the font as `edit.mine` or on this computer. A press
keeps the held letter, so the rows stay where they are while one tries several. `Lines` (`words/rows.rs`) draws a list of
texts in the font and asks only for the rows in view. Auto Kern on a list of pairs from a file and
lists of phrases are in Pairs & Phrases, under Window › More.

**Kerning** (`edit/kern/panel.rs`) has three tabs. Its content is the Kerning tool's, whatever tool is on. `window.kerning`
brings it in front, from any place, and so do the commands of the other two old panels of the kerning. The menu of the
panel opens the Kerning Table, the list of the window with panels: it alone has the pairs of text set from top to bottom.

- *Pairs* (`list.rs`): a search, which pairs and their order, and each pair with a field for its value, a sign where it
  is an exception, and a check. A press
  holds the pair with Kerning on (`Edit::hold_listed_pair`): Properties says whether it has the value of its groups or is an
  exception, and makes one of it. The check is a box one presses; Return checks the chosen pair and goes to the next one
  (`Kern::check_next`). Previous Pair and Next Pair go through the list when the pair was chosen there, else along the line (`Kern::walk`). A value typed or dragged at one of
  several chosen pairs goes to all of them. A right click also renames the group a pair has its kerning from, everywhere
  or for this pair alone. The menu of the panel has what works on the whole kerning (`tidy.rs`).
- *Groups* (`group/`): the glyphs without a group and the groups of a side of the glyphs, found by any member, and under
  them the glyphs of the chosen one. G brings it in front while Kerning is on. The large view (`group/large.rs`) lies over
  the canvas and has the same glyphs in a grid, with those of other groups whose side looks the same; the list beside it is
  the panel's. While it is open it has the keys (`Edit::large_groups`). Glyphs are dragged from both onto a row of the
  list, with their accented forms unless Alt is held; a form in another group than its letter stays there. What
  becomes of their kerning is in `groups.rs` (`moved`).
  *Overlay* draws the members over each other at the side they share, red where one differs by more than groups from
  shapes allow, and *Pairs* has what the group is kerned with, its exceptions, and a field for every value.
  Delete Group, Join Groups and Groups from Shapes are dialogs (`Kern::group_dialogs`). Each asks the engine what would
  become of the font (`apply: false`) and changes nothing before its button is pressed. Groups from Shapes and the similar
  glyphs under Members compare letters and figures of every script and the joined forms of Arabic letters. A letter made of another
  one is among them if it is no accented form of that one, as ø of o and a stroke (`reading::has_own_shape`).
- *Collisions* (`sheet.rs`) draws pairs with their gaps, the closest first and those that touch in red. It looks at every
  pair of the line in use, at the held pair with all glyphs of both groups, or at every kerned pair of the font with all
  glyphs of their groups. Two letters whose groups are kerned well can still collide when one has an accent; this is where
  one sees it. A press holds the pair with Kerning on, in a new line where no line at that weight has it, and Properties
  makes an exception of it. A brings the tab in front. Of large groups each pass measures some thousand pairs more
  (`Found::go_on`), and the count grows until all are measured. The font is measured on a thread of its own (`wide.rs`), with
  a bar and Stop in the bottom row, and again once it stood still after a change. The 50,000 closest pairs are kept
  (`gaps.rs`).

**Kerning at the caret** (`edit/kern/caret.rs`): with the Text tool Alt and an arrow kern the pair at the caret by the
rules of the Kerning tool, and so do the keys of the engine's kerning commands. Alt moves the letter after the caret, so
Alt Left is closer; the commands add to the value or take from it, so Ctrl Alt Left is wider. Search and Keyboard Shortcuts
say which of the two each does (`KernKeyWords`). The place asks it before the Text tool (`Edit::at_caret`).

**The held pair, in Properties** (`edit/kern/form.rs`, called by `properties/p20_pair.rs`): its value, for each of its
glyphs whether it is kerned with its group or as an exception, the glyphs of the group, and the exceptions of both groups.

**The workspace one begins with:** the rail and Glyphs at the left, with Kerning behind it; Properties over Layers at the
right; the axes under the canvas. Between the canvas and Properties stands a column of icons: Transform, Text, Preview,
Palettes, Checks, History and Batch Edit. An icon opens its one panel over the canvas (`Stands::Dock`). Compare, Scripts,
Bitmaps and Tables stand in the Window menu, the older panels there under More. Kern brings Kerning to the front, and the
next tool puts Glyphs back. Whoever goes back to Glyphs while Kern is on keeps them there, until they press Kerning
themselves.
Masters, styles and axes have a screen of their own (`weights/`); `places.go {place: weights, view: axes}` opens one of its
lists. Under Properties it has the glyphs whose masters are not compatible, with what repairs them (`weights/compat.rs`).
With `problems: [glyph]` in the same call that list shows only these glyphs, with Show All over them; `glyph` opens the row
of one, and `master: layer id` holds the drawing at fault. The causes and their words are those of every other place
(`shared/missing.rs`, `edit/missing.rs`).

**Transform** (`edit/panels/transform.rs`) works on what is selected, and without a selection on the whole drawing. The menu of
its first tab has Transform Each, which scales, turns and moves every selected object about its own center in a dialog
(`transform.each`). The menu of the tab Align has Align Nodes to Extremes (`path.alignNodesToExtremes`): a smooth node beside
an extreme of its curve moves onto it.

**Batch Edit** (`edit/panels/batch.rs`, the recipe and its run in `places/change/`) carries steps out on many glyphs, or on
copies of them, as one undo step. Selected glyphs are the ones selected in Glyphs while the held glyph is among them, else the
held one. The run works on a copy of the font on a thread of its own and lands whether the panel shows or not
(`Batch::tend`); a font that changed meanwhile has it run again, or, with a step that finds its glyphs, has nothing done and says so. Glyphs that come out open, closed up or no longer
compatible are counted in the message, which opens them. A recipe is kept on this computer, and Save Recipe writes it as
JSON.

Four steps find their glyphs themselves, among those chosen under Glyphs (`change/plan.rs`): Auto Space, Add Shape, Add Accent and
Replace Component, which is called Replace Shape once From is a corner shape or a cap. The fields of the last three are lists with a search
(`edit/panels/batch/lists.rs`), worked out once for each state of the font. Shape has the corner shapes and caps, Accent the
marks, From the parts in use with the number of glyphs that use each, and To what can take the place of From: a glyph of the
same sort, never From itself. Another From clears a To that does not fit it. A new step begins with what can only be one
thing, and otherwise empty. A field says so when the font has nothing for it. A name the font lacks, or of a glyph that does
not fit, has a red edge, and the button is off. Side is there only for a corner shape: both sides at first, the left one at
the x-height and the ascender. Add Accent and Replace Component work on every master, so Masters is not there with them, and
neither can be added while Auto Space is for one of several masters. That holds with New glyphs too, where the choice of masters
is kept for going back. Add Accent makes the letters themselves, so it does not go with New glyphs.

Auto Space finds its glyphs in the same way: letters and figures are on, and what else has a width stands under Other Glyphs. It
becomes one `spacing.autoSpace` (`Step::spacing`), in which the method is always named, so a recipe does the same whatever the
settings are. With Optical the panel shows the glyphs the others follow, n, o, v, H, O and V and those one adds, each with its
sidebearings in the master in use; a press on one opens it with the tool Spacing. Distance is a difference from what they have,
and they move along with it; at 0 they stay, on whole units, and the report does not count them as skipped. Where none of the
masters that change has one of them drawn, the view says Not drawn, or the panel does where the view has glyphs to show, and
Distance is the white itself, a number of its own in the step (`Step::white`), without which the button is off. A chosen master
without them beside one that has them stays as it is, with the reason. Another Distance or another glyph to follow leaves out
what was left out; another method or master asks again.

A glyph that is linked to one that changed is brought in line right after it (`change/linked.rs`, `glyph.updateMetrics`), also
when it was not chosen: it gets the values of all its keys in that master; a key of another master that reads this one is left.
A component placed by hand keeps its place in the drawing it is part of (`keepComposites`). With New glyphs every copy is
spaced, whatever group it would be in, but those of marks; one can be pressed out in the view.

A recipe that begins with this step is for the master in use, so that a finished Regular is not spaced again with the Bold. Auto
Space… in the menu Glyph opens the view with this step alone (`auto_space` in `places/commands.rs`), for the glyphs selected in
Glyphs where there are several and the held one is among them, else for all. From Glyphs every way into Batch Edit brings one of
the letters selected there along (`Places::leads_selection`), so that the panel is about them, whatever Edit held before. A row
of the menus that leads to a panel does so from Search too (`door` in `places/commands.rs`).

The engine looks for the glyphs on a thread of its own. Until it answers, the list of before stays, the bottom row says
Searching… and the button is off. A line over the sections says why the engine refused, or at which glyph the search ended
because it became too much work for one run; the glyphs after that one are not possible.

While there is a step, or new glyphs are to be made, a view over the canvas shows every glyph as the button would leave
it (`edit/panels/batch/view.rs`). It draws the font of a trial run on a copy (`change/trial.rs`), and when nothing
changed since, that run is what the button puts into the font. Grid has a cell for each glyph, and the glyphs nothing
can come of under Not Possible, with the reason in the tooltip. Text has the line in use or a sample text, small as it
is and large as it will be; the view begins with it when a step changes the spacing. With a step that finds its glyphs,
Grid has them in groups: the ones that change, followed by the letters that are made, with a plus; then Other Shape,
Other Accent and Other Glyphs, which are off at first. Each of these has a line with a check for all of its glyphs,
which shows a line while only some take part. What stays is in the color of letters, what is added blue, what is gone
pale, also a glyph of which nothing stays, unless Show Changes is off. A press on a glyph leaves it out, or takes in one
that is off, and the number in the button follows; while the engine looks for the glyphs of other steps it does nothing. A glyph that is off is pale in Text.

The view opens when the panel is opened with a recipe and when somebody changes the recipe, not for a panel that is there
when the app starts, and not for coming back to Edit from another place. Escape, its cross and Close close it with the panel;
a tool that is chosen, another place, or anything that opens on the canvas, closes it alone. Nothing is applied by that, and
every glyph takes part again. After the button both close, but the panel stays when glyphs were skipped, for Last Run, and
both stay when the recipe or the choice of glyphs was changed during the run. The icon of the panel stays in its column. Batch Edit… in Glyphs opens the view also when the panel is open already. With Edit on
both sides the view is the first one's, as the panels are. While the view is open no key, no menu row, no answer of Search
and no dropped image changes the glyph under it or what is selected there (`Place::covers`, `frame/covered.rs`); all but a
key say so. Files that were being chosen for Add Image and a paste that was being read when the view opened still arrive.
Undo is the font's.

A drawing that is selected becomes a shared part with one row (`places/make.rs`), whose name follows the selection: Make Corner
Shape for nodes at a corner, Make Stroke End for nodes across the end of a stroke, Make Component for whole paths. Where equal
drawings of the glyph become the same part, the row says how many: Make Corner Shape for 4 Corners. The count is worked out
beside the window, and a menu that is open gets it when it is known. There is no dialog: the glyph looks as before in every
master, the part is selected, and Add to Other Glyphs… is the next row. The row stands in Glyph, in the right click on the
selection, in the menu of Properties and in Search, and says why when it can't work. Component from Selection, which asks for
a name, is under "In Regular Only".

A part that is selected leads there as well (`places/doors.rs`): Add to Other Glyphs… for an accent, a corner shape or a
stroke end opens the view with the step that adds it, at the height it has in this glyph; a corner shape at the x-height and the ascender goes on the side it has here, elsewhere on both. Replace Component…,
Replace Corner Shape… and so on open the glyph picker, where This Glyph replaces the part here and All Glyphs… opens the view
with the step that replaces it everywhere; it is off for a glyph that is another kind of part by its name. The rows stand in Glyph, in the right click on the part, in the menus of
Properties and Layers and in Search, and a row that can't work now says why. They change nothing in the font.

No glyph is skipped without a word (`change/skipped.rs`). Under Result the panel counts, by their reason, the glyphs nothing
will come of. After the run, Last Run has the number that changed or were made and the number skipped, and lists the skipped
ones with the reason; a press on one holds it. A glyph of which only some masters were done is in both numbers, and its row
names the other masters. The reasons come from three places: `recipe::pairs` for what is left out before the run, the
`skipped` list of each command and `Step::leaves` for what a step passes by, and a comparison with the font before for what
the steps did not change. A composite whose base glyph is among the glyphs changes with it and is not listed. A command that
fails stops the run: the font stays as it is, and the message says why.

**Compare** (`edit/panels/compare.rs`, the comparison in `places/compare/`) sets the font against itself as it was last
saved, a version a save kept or the font of another file. Search, the Window menu, the menus of Export and Proof and the
menu row Compare and Merge Version… lead there. While the panel shows, the fonts are compared on a thread of their own, and
again when the font stands still after a change. One list has the glyphs that differ, then the pairs, then names, heights,
styles and rules; a row shows the other font's glyph and the font's own, at the master one holds, and names another master
when the glyph differs only there. Use Other Version takes the selected rows over as one undo step
(`document.takeFrom`), and a right click has the same at the held master alone. Overlay Glyphs paints the other font's
glyphs behind those of the texts that differ. The list has the keyboard after a press on it: ↑ and ↓ go on, T takes over,
Enter opens what a row is about, and Space, held, shows the other font alone on the canvas.

**Preview** (`edit/preview/`) shows the text of the held letter, or words of its own, through the same `lay` as the canvas,
in a `Stack` of its own at one size: another size only scales the page, and a new text, font or line break lays it out
again. The picture is a texture kept until what it shows changes. As pixels, the letters come from a small font of those
that show, built 0.3 s after the last change and never during a drag. Text Preview under More has what it lacks: find and
replace, written font files, one line at many sizes, vertical text.

**Workspaces** are arrangements kept under a name (`frame/arrange.rs`), in Window › Workspace. One holds the panels, the
places that show and their panes, but nothing of the work: the canvas, its texts and their undo go over into the next
arrangement as they are (`Place::stays`), and what this computer keeps of the work stands beside all arrangements
(`frame/work.rs`): own texts, marks, what stands behind, the letters beside in Space. The arrangement comes back after a restart. A kept panel this version does not
have is left out, and one the kept arrangement does not know takes its first place. An arrangement has a version; one
of another version gives way to the workspace one begins with (`frame/mod.rs`, `VERSION`).

**One mechanism.** `ViewState::workspace` is the arrangement in use, for this dock and for the window with panels;
`Dock::waits` holds the other one while Edit shows. Every command that opens a panel works in both.

**While a panel is dragged** nothing about the font is worked out for the panels: they rest until the button comes up
(`Dock::moving`). Give the dock the same arrangement until it changed, since a clone has it read every panel again.

**Masters that don't match** (`edit/missing.rs`, `shared/missing.rs`): a row over the axes says which styles of the held
letter are unavailable, the first cause, and has the button that repairs it. `glyphcraft_interp::missing` gives the
styles and the nearest master, `causes` of `interpolation.checkCompatibility` the cause and the steps of the repair;
`shared::missing::Watch` picks the master to name and looks only when the letter, a part of it, the masters or the
styles changed, never during a drag or while a path is open. `Told::distorts` says that the styles can be calculated but
come out broken, since a path begins elsewhere, runs the other way or stands in another order in a master (`breaks` of
the cause). Read what it found with `shared::missing::of(ctx, slot, glyph)`; the words are `MissingWords` (`styles`,
`why`, `style`, `repair`) and, for a part of a glyph, `shared::part_names`. The row lies over the lowest part of the
paper, so the view does not move; the numbers under a line and Add Line stand above it (`Canvas::uncovered`).

**Checks** (`edit/checks/`) sorts the results of `audit.run` by the place that repairs them (`Repair::of`, by the group of
the check). A run works on a copy of the font in a thread of its own (`Checked` in `release/work.rs`) and gives its
`AuditMemory` to the next one, which examines only the glyphs that changed. The run that the engine keeps for commands and
agents stays as it is, so Fix and Ignore name checks and letters, never result ids. While the list is closed only the held
letter is checked, for the dot at the icon of the panel (`Checks::dot`), and the panel opens at that letter while the dot is
there. Checks of the compiled files take long: they run from the menu of the list, and in Export, which shows the number of
errors.

Where the system has no windows for them (a browser, full screen), floating panels stand inside the main window. craft's
dock has no bottom edge, so the row of weights is a part of the frame, which one can only hide.

## Keys

In this order:

1. Cmd or Ctrl with Z: the texts, if it is their turn.
2. A panel of a tool that has the keyboard (`Tool::panel_key`), whatever tool is on: the rows of Kerning. A key it has no
   use for goes on, and but for the weights gives the keyboard back.
3. The tools of the rail, V P N O R T S K H Z, in every tool that does not type. No tool takes these for something else.
4. The tool (`Tool::key`). The other keys of the rail (`Button::late`: L, E, A, I and those with Shift) come after it, but
   before it while one draws.
5. Escape goes to Select, then lets go of the chosen points, then closes what is open in the letter one level at a time,
   then lets go of the letter. It leaves Edit only for the place that led here, once nothing is selected. All of it is in
   `Edit::let_go`: the canvas hears Escape before `Place::key`, and both ask there.
   `/` goes to the search of the letters.
6. The window: `\`, the keys of places. Digits alone do nothing; Ctrl 1 to 9 hold a master (`view.selectMaster`), in every place.

A tool that types gets every key without Cmd or Ctrl, and what they write in `typed`. Escape leaves it. Combinations that
have a command elsewhere, such as Cmd with an arrow, come to it when it names them in `Tool::claims`. Space names the
keys of the engine's spacing commands so; with a drawing tool Ctrl and an arrow move the selection by the font's step. Kern types a pair
with Enter or `/`, since T is Text; Q, E, G, A and X stay Kern's.

B, W and U show and hide what one draws by (`layers/peek.rs`): a similar glyph, the styles one added, the glyph as it was last
saved. The menu of the panel Layers has a row for each and Search a command (`places.showSimilarGlyph`, `places.showStyles`,
`places.showLastSaved`); all of them ask `Layers::want`, and the next pass of Edit does it. While no style is added, W opens
the list of Add Style to Background; it adds none by itself.

While the canvas shows a layer to draw on, `Layers::glyph_under` gives the drawing of the glyph as a pale shape under everything
else, and `look::on_layer` draws the layer as an outline in its own color (`layers::own_color`), which its picture in Layers has too.

## Drawing

**Buttons and tools.** Every drawing tool is a button of `outline::DEF`, and stands for a tool of today's canvas
(`Outline::behind`). Convert Node (`tools/src/convert.rs`) turns corners into smooth nodes and back, and pulls both
handles out of a node. Hint has PostScript and TrueType in its options bar: under PostScript a tool of its own sets and
moves the hints (`tools/src/hint.rs`), and the letter shows pale and without its nodes. Properties then begins with the values of the
held hint or instruction, as it does with the curve of a point under Curve interpolation; the letter's sections follow.

**The options bar** (`edit/bar.rs`) has the options of the tool at the left, which scroll sideways in a narrow window, and
at the right the same five buttons for every tool: Edit All Masters (with its name beside it where the window is wide), Show Stems, Snap to Grid, Snap to Outlines, the eye.
They are settings of the window. While Snap to Grid is off, the window adds `snapToGrid: false` to every edit by hand,
on the canvas, in a panel or in a dialog (`canvas/tools/options.rs`), and the command leaves points where they are put (`engine/src/cmd/off_grid.rs`). The grid of
the font, set in Font Info, stays as it is, and commands on a list of glyphs, filters and requests of agents keep to it.
A tool writes its part in `Tool::options` with the parts of `bar.rs`; those of the drawing tools are in `outline/bars.rs`.
What a drawing tool reads from the bar is a field of `ToolOptions` (`tools/src/options.rs`), set by the command
`tool.options` without an undo step.
Rapid Pen and Spiro Pen have the kinds of node first: a held key gives its own kind, and the bar shows it meanwhile.

**The start node** of a path is an arrowhead in path direction in place of its square or circle, on open paths too
(`canvas/paint/nodes.rs`). An open path has a stroke across each end, so that one sees where it is cut although both ends
lie at one place. Path Direction in the eye adds a small arrowhead in the middle of every segment
(`canvas/paint/directions.rs`). Where the masters don't match because of one of the two, the drawing of the named master
shows it in `warn` (`drawing/unlike.rs`): the arrowheads of a path that runs the other way, also with Path Direction off;
the edge of a start node that stands elsewhere, and a dashed ring at the node where the other masters begin.

**With little room**, the em between 120 and 240 points high on the screen, nodes and anchors are smaller (`look::small`),
only the handles of selected nodes show, and the name of an anchor only under the pointer or when it is selected.
`hidden_handles` (`tools/src/apart.rs`) decides for the painter and for the tools (`Scene::hidden_handles`): what does not
show can't be hit, and a marquee takes a hidden handle only with its node.

**Held keys** are named nowhere on the canvas. A key a tool reads gets a row in `places/held_keys.rs`, which the Keyboard
Shortcuts dialog lists under the name of the tool.
The plain keys of a screen (`Place::key`) stand in the same file, in a group with the name of the screen.

**What shows** is switched at the eye in the options bar (`shows.rs`), by the commands of the View menu. The
list stays open for several switches; a press elsewhere or Escape closes it. `IDLE_ROWS` are
the rows of that menu that do nothing here and are left out.

**Another letter** opens with a click of Select anywhere in its room, on its black or in its white, in every line and also
with points selected (`next_spot` in `outline/mod.rs`). What belongs to the open letter goes before it, for a double click
too: what the tool picks there (`sight::takes_press`). Then comes the black of another letter, then its image, then the room of the open letter,
where a click lets go of the points, then the room of another one. A drag draws the selection box of the open letter
wherever it begins. With Lasso and Hint the black counts, and a double click in the room (`spot_at`). Beside all lines a
click deselects everything.

**An accent is edited where it stands** (`part.rs`). `component.editBaseGlyph` (a double click on a component, Info,
Properties, Layers, Search) opens a mark, or a glyph that is neither exported nor encoded, over the letter that has it: é
stays in its line and the canvas edits `acutecomb`. A component that is a letter and a Spacing Combining mark open as a
letter of the text (`placed::opens` in `crates/components`). The letter lies pale around what is open (`part/around.rs`). A
bar at the top of the canvas, in the middle, names it, says "In 89 glyphs", which shows them in Glyphs, and has × to close
(`part/bar.rs`). It covers no control of a line: at its height a label shows only the fields that end before it, one
somebody types in, and the grip and buttons it doesn't reach, and over one glyph alone it has the place of the row of
glyphs. What opens at the upper edge comes down from under the bar as far as there is room for its lower end (`clear_of_bar`
in `part/around.rs`); a scroll can still bring it there. A component in what is open opens one level deeper. Escape, after
the chosen points, the × and a double click beside lead back one level, to the view one came from and with the component
selected. That view goes by where the letter stood in it (`Back`), so it finds the letter also when Undo gave the line
another line spacing meanwhile. Beside is all but what is open and the black of the other letters: one click on that black
opens the letter and leaves the view, one in its white or on a space does nothing. Text, Spacing, Kerning and Hint close all
levels; Hand and Zoom keep them. Whatever closes a level goes back to that view (`Canvas::close_to`), also Next Glyph in
Line, Undo and Delete Line, and what is held or in use then is in sight. Only the click on another letter leaves the view.

**So is a corner shape, a stroke end, a segment or a brush**, by `cornerComponent.editGlyph`, `segmentComponent.editGlyph` and
`brush.editGlyph` (a double click on its line, Edit Shape in the context menu, Info, Search, for the first two kinds also Edit
Shape in Properties), when the copy is only moved, scaled, turned or mirrored: no node lies more than a unit from where that
puts it. The pale letter keeps the copy, which follows while one draws. The place hangs
on the end node of a corner, so it stands still while a tool drags (`PartView::still`). Finding a place fits the whole layer:
`Fits` keeps the result as long as the font is the same.

**What can't be drawn on where it stands shows alone**: a shape that is fitted to a leaning stem, bent along a curve or not
fitted at all, and a component of an accent that is scaled to nothing. It is the same view with another place: the original is
only moved, so that its origin is at the node its hint names (`placed::stands_alone`). No letter shows and none takes a click
(`Canvas::shows_shape_alone`); a cross marks the origin, and two short pale lines stand for the stem of a corner or a cap
(`Foot` in `part/around.rs`). In place or alone is asked on opening and at each other weight, not while one draws
(`Part::is_alone`), so at another weight the view may change from one to the other and what is open stays open. A shape whose
hint names no node opens as a letter of the text.

**Below 120 px per em** on the screen (`AIM` in `outline/mod.rs`) the held letter is not open: it stays filled, with its
field, a click selects a letter and a drag moves nothing. A double click, a press of a tool that draws, and a part of it
chosen in Properties or Layers zoom in to it: only an open letter shows the part and moves it with the arrows.

**A drawing between the weights** (an intermediate layer, at 600 in a font with Regular and Bold) is open in place of that of
the weight it belongs to. The label then says "Bold, layer at 600", and the strip stands at 600 (`Place::drawn_at`). A drawn
weight one chooses, on the strip, at the label or by its key, shows its own drawing (`layers::show_own`), also when it is
the one held.

**A glyph that is not exported** and `.notdef` stand in a line as themselves (`lay::put_in`), unshaped: the font the lines
are shaped with lacks them, as the exported one does.

**Drawing in the background** (a layer of the group Background, or its outline) leaves the letter where it is, filled
pale under the strokes one draws, which have the color the row has behind the letter (`layers::draws_behind`).

**A chosen anchor** shows the outline of one mark, the one that stands there in the text or else a common one, and
nothing while one drags. "Mark cloud" at the eye (`view.showMarkCloud`) shows all of them at once.

**A letter asked for** opens as itself: where the font's features take it apart or give it another form, the text offered
for it shows its letters unshaped (`Text::plain`) until somebody writes in it.

**A letter, a pair or a word is opened at a place on the axes**, the one asked for or else that of the line in use. A line that
stands there and has it is taken, the row in use before others (`Canvas::away`); where none does, it comes in an offered line
at that place. No line moves. This holds for the letter one has already, for a letter in its word (`Canvas::go_in_word`) and
for a pair (`Kern::go_to`), whoever asks: a panel of Edit (`Canvas::open_letter`), Checks, Proof, Masters or a command. Undo of
a change out of sight goes to a line at the drawing that changed, else takes a line that has the letter there, else offers one. A master chosen without a letter, on the strip, in
Properties or on a screen that is linked beside Edit, moves the line in use; on a screen that is not linked, or that shows
instead of Edit, it moves none.

What is outside the canvas asks with a `Wish` (`edit/asked.rs`): `Move` names the line it is meant for, `Bring` opens a letter
at a place. The letter a linked side went over to waits in the state (`Waits::Letter`) until the texts are shaped. Two linked Edits share the letter and not the place: the
other one holds it in a line that has it, the row in use there before others, and where none has it nothing changes.

**Every weight of a letter** (Show All Masters, `Canvas::offer_weights`) is an offered text too: one line for each weight of
the row that has a drawing, with the weight's name behind it. The person's texts stay.


Today's canvas reads the app's one `ViewState`: a camera, a letter, a master, a text, a tool, a selection. Edit lends it
the held letter alone, and paints every other letter itself.

- Each pass: point the old window at the letter and the drawing of its line (`frame::point`), give it a text of that one
  letter, set `view.canvas` to `Eye::lend`, show `canvas::show` with its metrics off, then `Eye::take_back`. So there is
  one view, at any size of text, and today's tools, snapping and panels work as they are.
- The `Eye` is the only home of zoom and place. `view.canvas` is lent for the pass, and what else is written there is lost. What
  the hand and the zoom of today's canvas do arrives after the pass and goes to the eye (`Place::view_moved`); so do all
  view commands (`Place::view`), those with numbers too: `view.setZoom`, `view.zoomToRect` and `view.scrollTo` are
  `Move::To`. A command that comes while a letter that was opened is still on its way waits for it (`Canvas::turn`), since that
  letter gets a view of its own first. A press, a key and a request for another letter drop what waits; another master, another
  tool or a change of the font leaves it.
- A command that goes to another letter or master in the `ViewState` leads Edit there, as soon as the outermost message is over
  (`frame/old_window.rs`): the line in use goes to the master, and the letter is held or offered. To a letter it goes with
  every tool, to a master while one draws. A result of Font Audit opens its drawing in Edit from any place
  (`frame::open_drawing`). Edit never reads the
  `ViewState` to learn where it stands. Between two masters the letter leads and a master does not.
- `Tool::draws` says that the held letter is left out of the painted ones.
- At a weight between two drawings the letters stay filled under the drawing tools too. A press or a drag on the held
  letter offers a drawing of it there (`Outline::offer_drawing`, `Layers::draw_between`). Space and Kern work there.
  Properties shows the glyph, and Transform is off: what is selected belongs to a drawing that doesn't show (`Hand::of`).
  Nothing changes one master from there (`ViewState::between`): commands that take the drawing that shows are off in the
  menus, for keys, in the tool bar and for a paste, and say why (`targets::off_between`). A command that names its master runs.
- The hand of today's canvas (Space, Cmd+Space) sends its move after the pass; the next one takes it over before anything
  is painted (`Outline::take_view`).
- `ViewState::tool` is never `text` in Edit. When a menu sets it, Edit takes its own Text tool and puts Select back.
- **Two canvases side by side:** texts, view, held letter and tools are already one per slot. Only drawing is not: the slot
  with the keys draws, the other shows its letter filled. To draw in both, `ViewState`'s camera, letter, master, tool and
  the toolbox's selection must become one value per slot.

## What is computed when

| When | What |
|---|---|
| the texts, the font or the row of weights changed | `lay`: one ask to the engine for each weight and set of features, every line, letter and gap; 2,000 letters |
| every pass | lines in view, by a search; their letters from kept meshes; one hit test for the pointer |
| a letter is held | what a tool's pane says of it, kept by `Arc::ptr_eq` on the font |
| never in a pass | anything over the 20,000 letters of the font |

`cx.lines` never waits: until a font is built, lines stand unshaped with their kerning. Letters between two drawings come
one pass later, so such a layout is made twice. Limits: 40 texts, 10,000 letters, 1,000 on a line, 2,000 lines.

## Commands

Tools change the font only with commands that exist: Space `spacing.*` through `edit::space::links` (`shift`, `follow`,
`hold`, `hold_width`, `release`); Kern `kerning.setPair`, `setPairs`, `removePair`, `deletePairs`, `removeException` and
`autoKern` through `edit::kern::values` and `edit::kern::groups`; drawing what the toolbox sends. New shell commands, with their rows in
`spec/inventory/19-places-edit.toml`: `canvas.tool`, `canvas.newText`, `canvas.setText`, `canvas.moveText`,
`canvas.removeText`, `canvas.offer`, `canvas.keep`, `canvas.close`. `places.go` takes `edit` with `tool`, `glyph`, `side`
and `pair`.

What is typed into a side or a width goes through `edit::space::sides::take`, in Space and at the letter one draws. `=n`,
`=n+10` and `=n*1.2` become the key of the engine, so the side or the width goes on with that letter; `= o right` names the
other side. `=+18` is the difference to the base of a letter made of parts, and a plain number for any other letter. A sum that
no key holds, such as `=(n+o)/2`, is kept as a number, and so is a letter named where none can be followed; the window says so.

A step that moves an outline by its side passes `keepComposites` (`links::shift` and its like do): a letter that holds the shape
beside outlines of its own then keeps its drawing.

## Who owns what

| Part | Files |
|---|---|
| Core | `edit/*.rs`, `outline/`, `typing/`, `hand/`, the commands, the wiring in `frame/` and `app/` |
| Space | `edit/space/` |
| Kern | `edit/kern/` |
| Layers | `edit/layers/` |
| Checks | `edit/checks/` |
| The dock, its list of panels, the rail | `edit/frame/` |
| Each panel | its file in `edit/panels/` |
| Properties | `places/properties/`; what is selected in Edit, `edit/panels/properties.rs` |
| Text | `edit/words/` |

A tool that needs something of the core adds a method in a commit of its own and changes no signature.

The core still has to do: drawing and typing; a page "This text" beside each tool's page of the right pane; names over the
person's texts; the commands; lines over 1,000 letters (break a pasted one at its last space); a character the font lacked
when it was typed and has now; Undo in the menus and the top bar (`commands::fired` asks the place first, and both are on while the texts have a step).

## Test it

- What needs no window (texts, undo, view, layout, hit) is tested on the values: `edit/tests.rs`.
- A tool is tested as a person uses it (`places/testing.rs`): open Edit with `places.go`, press at
  `eye.stage(line, x).point(…)`, look at the font. For each: two texts of different size and weight, a line from right to
  left, joined letters, a mark, a weight nobody drew, a drag that something else ends, one undo.
