# 0011: Interface languages: English in the app, translated where it is drawn

Status: accepted 2026-12-24; the sections Values, Numbers and From the right were revised while it was applied

## Decision

Everything in the app below the drawing code is English: command labels, menu paths, refusals, engine
messages, undo names, titles of checks, the status line, what is kept in models and settings. A text is
translated in one step, where it is drawn, from the catalogs the build embeds: GlyphCraft's own in
[`i18n/locales`](../../i18n/README.md), then the texts that all Craft apps share, from
[craft-i18n](https://github.com/storytold/craft-i18n). The control channel, the CLI, MCP, the journal, files and fonts never see a translation.

A text without a row shows in English. Nothing fails or waits for a translation.

### Three ways to a translation

| Text | Way | Row in the catalog |
|---|---|---|
| Written in the UI (`craft::ui::words!`) | `Env::of(ui).words::<…>()`, craft's own | plain, `@plural` |
| A name from a table of the app or the engine: commands, menu titles, tools, checks, settings, parameters, panels | `Tongue::name(english)`, `Tongue::command(id, english)` | plain; `@id` only where one command needs another word |
| A finished message with values in it: refusals, errors, the status line, warnings, findings of checks | `Tongue::message(english)` | `@msg`; `@msgplural` where a count changes the sentence |

`Tongue` (`crates/ui/src/app/tongue.rs`) holds the catalogs and the language of the window. A view gets it with
`Tongue::of(ui)`, code without a `Ui` from `app.tongue`. In English it returns the text it was given.

**Names.** The key is the name the window shows in English (after `app::names`), without a final "…": the ellipsis is
taken off before the lookup and put back after it, so that one row serves the menu, the tooltip and the history.

**Messages.** craft's `I18n::message_with` compares the finished English message with the templates of the `@msg` rows
and puts the values into the translation. The engine keeps `Result<_, EngineError>` with English text and learns nothing
of languages. `app::plain_text` prepares a refusal in this order:

1. It takes the command's id off the front and takes out what only a request can use (steps, parameters to pass). The
   command and the reason stay apart until they are drawn, through the one row `{command}: {why}`.
2. The ids of layers and masters in backticks become their names. The backticks stay, so that the template still fits.
3. `Tongue::message` translates the reason.
4. The ids of commands in backticks become their names in the language of the window, and every pair of backticks
   becomes its quotation marks. Where the backticks are not whole pairs, as with a name that has one in it, they stay.
5. A message on a line of its own gets a capital, unless it is one word or begins with a file, a number, a code or
   a name that the font or the message shows to be one.

A message no template fits is tried in parts: its lines, what `; ` joins, and what stands before and after the first
`: `. So `{file}: {why}` needs no row. The report leaves out templates with no words of their own, such as `{a} and {b}`
(`tongue::own_words`), which would catch each other's messages and the names of files. A part that nobody knows to be the
app's, as in front of a colon, counts by a template that catches a name only when that has two words of its own: `Add {name}`
would change a file called `Add on.json`. Digits are no name in a template with more than one value. A placeholder for a
number, such as `{count}`, fits a number, one with its word (`2 links`) beside another value, a key in backticks, or a
sentence where it ends the template after `: `. A message that takes 400 lookups or more shows in English.

A part of a message can read like a name of the app: `Bold` is a word of the window, and a style of the font. So a
text with a plain row, the kind that names have, counts only where the code knows that it is the app's: for a whole
message, and for a value whose placeholder says so. A part found by its `: `, `; `, line or commas stays as it is when
it has a plain row, also where an `@msg` row has the same text. In front of the first `: ` of the status line these
are ours: the label of a command, the title of a dialog, which can be the words of the button that opens it, the label
of an action of a dialog (`plain_text::is_ours`; all also with "in Bold Only" after them), and what a batch calls
itself. They show translated (`plain_text::step_name`, as in the history), also in a template that has a placeholder
there, whatever its kind: `{title}: done`. The name of the open font, and those of its masters, styles, axes and
glyphs, stay even then.

What remains: a layer, a group, a class or a feature with exactly the name of a command, and a style with one in a message
about a font that is not in front. It shows under the translated name of the command where a message begins with it.
A sentence with a plain row stays English as a part of a message.

**Values.** The name of a placeholder says what its value is (`tongue::KINDS`), with exceptions per template:

| Kind | Placeholders such as | Shown |
|---|---|---|
| kept | `{name}`, `{glyph}`, `{path}`, `{tag}`, and every one the table does not list | as it is |
| name | `{command}`, `{what}` | through `Tongue::name` |
| message | `{why}`, `{error}` | translated in turn |
| number | `{n}`, `{limit}` | as the region writes numbers; in English as the code writes them |
| list | `{list}` | each part as a message |
| title | `{title}` | through `Tongue::name` when it is the title of a dialog or the label of a command, else as it is |
| word | by exception only | translated when it is one of the words the exception lists, such as undo and redo |

`{label}` is kept, since it is often the name of a style; the templates in which it names something of the app are
exceptions (`tongue::EXCEPTIONS`). A value in quotes or backticks always stays. A kept value with a `: ` or `; ` in it is a sign of the wrong template: the
message is then tried in parts. In a right-to-left language each value stands in marks that keep its direction.

**Numbers.** An English window writes `1234` on every computer; every other language writes it as the region of the
computer does (`tongue::write_numbers`). `Tongue::count` and the count words of `words!` give the same digits. Values one
works with, such as coordinates and kerning, stay as they are typed.

**Notices** made from a command's reply (`app::notices`) need no comparing: the function that writes the notice takes the
words, and writes it once in English for the status line and once in the language of the window where it is drawn.

**Counts.** A sentence with a count is an `@msgplural` row with both English sentences and the count as `{n}`. Sentences
with two counts are written as two sentences.

Results are kept per text and language, up to a limit, so that a frame compares no templates for a message it has
drawn before.

### What is not translated

`tongue::kept` names it, and the report leaves it out of the list of texts:

- glyph, group, class, axis, layer, master and style names, and every other text out of the font;
- feature, script, language and axis tags; table names; keys of custom parameters; names of file formats and extensions;
- command ids, parameter names, and what a macro or an extension calls itself;
- paths, URLs, versions, code.

In a message these are kept values.

### What goes back into the app is English

A word of `words!` is translated when a view reads it. A view must not send it back: the `label` of a `command.batch`
(the undo step), a name given to a new master, a word compared with another word, an egui `Id`
made of a label. These take the English (`SomeWords::english()`, a key, the index). `Tongue` translates the undo step
where the history draws it. It has no marks of direction either: craft's `fill` puts them around a Hebrew or Arabic value, so
English that leaves the drawing code goes through `notices::plain` or is filled with `fmt_plain`. The system's file picker gets its title and the names of its filters translated: it is drawn
outside the window, and nothing of them comes back.

A control of the kit makes its `Id` from the English behind the name it draws (`kit::key`), so it keeps the keyboard and what is
typed when the language changes. Two English names with one translation cannot be told apart that way: such a control may get
another `Id` at the change, and where both stand in one room, their rows in the catalog need different words. A name with a
count in it (`Rename 3 Glyphs`) is not read back either: its button gets another `Id` at the change, as it does when the count
changes.

What the window keeps between frames (what it says, the fault at a field, a note) is the English text or its parts, never
a translation, so that it follows a change of language. A test runs the window in the test language and looks for its
brackets in the journal, in undo steps and in parameters.

Three texts are written once and keep the language they were written in: a line a place says itself (`PlaceCx::say`), which
goes after a few seconds, the message after Match Kerning, and the question about a device in the settings.

### The control channel

`commands.list`, `ui.menu.list`, `ui.tool.list`, dialogs, status and events read English state. The menu bar is kept in
English, and a translated copy is what the window and the Mac's menu draw. `ui.elements` tells what is on the screen, so
its `label` is in the language of the window; `english` beside it has the English text, from the catalogs read backwards
and the messages drawn so far. A request names an element by either one. A label with a value of the font in it has no
`english`.

Search finds a thing by its name in the language of the window and by its English name.

### The list of texts

`cargo xtask i18n-report` makes the list from the sources (`words!`, `#[error]`, the literals of messages) and from the
tables at run time (commands, tools, settings …). It names each placeholder after the expression in the code, calls a
count `{n}`, writes a sentence whose plural is made of pieces (`error{s}`) as both sentences, and puts templates through
`plain_text` as the window does. It says which texts only the window with panels uses and which placeholders have no
kind, and lists per language what has no row. It always succeeds. It also writes a
catalog in a test language, in which every row is longer, accented and in brackets: a text that shows without brackets
is not translatable yet, and a message without them has no template. (craft's own `pseudo` language marks every message,
also one without a template.)

## Faces

A release embeds the faces that the window's languages need and craft's own face lacks, through craft-fonts-build as the sibling
apps do: Arabic, Devanagari and Hebrew whole, Chinese and Japanese cut to the characters of the catalogs. The subsetter is
C++ and runs in the build only. The system's faces draw what is left, and a language that nothing can draw is off in Settings.
Sizes and what is still missing: [`development.md`](../development.md) › Faces of other scripts.

## From the right

In Arabic and Hebrew the window mirrors: the first pane, the start of every row and the first button stand on the right.
craft's own parts do that by themselves (`Env::view().direction()`). The places lay their parts out by hand, about 800
lines that count from the left.

### Decision

**Each part turns where it is laid out.** `places/kit/way.rs` holds the direction of the window. A part counts from the left in
every language, as before, and takes a rect, a point or an anchor through `Way::of(room)` where it draws it or lets it
be pressed. In a window from the left `Way` gives back what it was given, to the bit.

- The rects a part is given, and those it gives back, are where things stand on the screen. So a part that fills its whole
  room needs no change, and most parts of the kit are called as before.
- `kit::part` turns its layout, `kit::from_start` and `kit::from_end` are the layouts for `Ui::with_layout`, and
  `lay_line` begins at the end of its room where one begins to read.
- A line is set from the right when it has words that are written so. A number, a name out of the font and code are set from
  the left, or a minus sign would come to stand after its number.
- `way::key` changes Left and Right in lists and rows of choices, where the next one stands to the left.
- `icons::TURN` names the icons that point along the way one reads or show the window: the closed fold, "becomes", the
  panes, lists. Every other icon stays as it is: undo and redo, tools, sidebearings, alignment.
- `way::as_it_is` draws a part from the left in every language.
- A part nests its areas in the same way in both directions. Otherwise its controls get other ids, and a field loses the
  keyboard when the language is changed while one types in it.

### What never mirrors

| Part | Why |
|---|---|
| The canvas of Edit with its rulers, handles, scroll bars and what is written on it | It shows coordinates; x grows to the right in every font |
| Letters, words and lines of the font everywhere: lists, chips, Proof, previews | They are the work. A text runs as its script does |
| Left and right sidebearing: their fields, icons and order. The two sides of a kerning pair and of a group | Left is the left of the letter |
| The row of weights and the tracks of the axes, the map of Masters, curves, histograms | They are axes of a drawing, as x is. Light stays left of Bold as on the map and in the preview |
| The reference point, alignment, arrows that move something, flip and rotate | They name a side of the drawing |
| Numbers, code, tags, paths, shortcuts | They are written from the left in both languages |

A slider that sets an amount (a size, an opacity) mirrors, as craft's do. The order of glyphs in the grid of Glyphs mirrors, since
it is a list; the letter in each cell does not. The arrow keys follow what one sees: on the canvas and along an axis they
stay, in lists they lead to the neighbour on that side.

### The other way: mirror the drawn window and the pointer

The window would be laid out from the left, and its shapes and the pointer turned as a whole. No place would change. Compared
in the places Release and Glyphs, this is what it needs:

| Question | Mirror the whole | Turn each part |
|---|---|---|
| Text | Every galley must be found among the shapes and moved instead of turned; its alignment in its box is not known there | The part that writes it knows the room |
| What stays (canvas, letters, icons, text fields) | A list of exceptions in the drawn shapes, and another pointer in each. egui finds what is under the pointer before the pass, with one pointer for all of a layer | Nothing to do |
| craft's parts, which mirror themselves | Turned twice, so each call needs an exception | As they are |
| Menus, popovers, tooltips | They open at the rect of their button, which is the one before turning, and craft keeps them in the window by it | Right by themselves |
| Dragging the edge of a pane | Right by the turned pointer | One line per edge |
| `ui.elements`, `ui.click`, screen readers | Every rect must be turned once more on its way out | True by themselves |
| Keys | The same work | The same work |
| Windows of their own | Each needs its own turning | Right by themselves |
| Cost per frame | A walk over all shapes of the window | One subtraction per rect |
| A mistake | A control that cannot be pressed where it is drawn | Something stands on the wrong side, and works: what is drawn and what is pressed come from one rect |

egui has no layer that mirrors (`TSTransform` moves and scales by a positive factor), so the first column would be code of our
own under every place. The second is more edits, each of them small.

### What it costs

A new part that counts from the left and forgets `Way` stands wrong in two languages. `places/from_right_tests.rs` opens every
place both ways and names each control that does not stand where a mirror would show it, or that lies on another one. What
stays as it is has a line there.

## Why

- The engine has about 6,000 places that format a message, in 30 crates. Giving each an id and typed values changes the
  type of every error, and the CLI and MCP would then need the English put together again. Comparing with templates
  needs no change below L6, and VectorCraft ships 750 such rows.
- Translating in the engine would put a language into the journal, replies and tests.
- English text as the key is the rule of craft-i18n (its ADR 0001).

## What it costs

- A changed English sentence loses its translation until the catalogs follow. The report shows it.
- A sentence put together from pieces cannot be translated. Such places are rewritten as whole templates, with the same
  English.
- Two templates can fit one message. craft takes the one with the longest text before its first placeholder.
- The catalogs stand in this repository, in the format of craft-i18n, so that they can move there unchanged. Until then
  its translators and its Weblate do not see them. Its checks refuse `@msgplural`, which craft reads: a move needs that
  context there first.

## What would change it

A message whose translation needs more than its text, such as the gender of a value. That message then gets a typed form
beside its English one, as the notices have.
