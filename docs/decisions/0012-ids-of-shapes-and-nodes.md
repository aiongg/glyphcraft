# 0012: Shapes, nodes, guides, notes and hints have ids while a document is open; files keep numbers

Status: accepted 2026-12-25

## Decision

Every path, component, placed image, raw shape, guide, note and hint of an open document has a `ShapeId`, and every node a `NodeId`
that counts within its layer. No file has them, and `==` leaves them out. The end of every edit gives them out, in one place
(`crates/model/src/ids/shapes.rs`); undo states keep theirs.

What a font stores about nodes keeps the numbers of the file: PostScript hints, TrueType instructions, corner and cap components, the links
of guides and metric lines, stored selections. After each edit these numbers are rewritten by id (`crates/hinting/src/remap.rs`,
`remap_guides.rs`, `crates/engine/src/cmd/selections.rs`).

The window keeps what is selected as numbers of the present drawing and goes from one drawing to the next by ids (`glyphcraft_tools::Held`).

## Why

A number says which node something is on only as long as nobody inserts, deletes, reverses or reorders. Before, each command renumbered
hints itself or a search by places guessed afterwards. A new command could forget the first, and the second fails where a node moves and
the path changes in the same edit. With ids the answer is certain, and a command has to do nothing.

- **Ids for nodes, not only for paths.** A path id with a node number has the same trouble inside the path. `Node` has three unused
  bytes, so an id of 24 bits costs no memory.
- **Numbers in stored data.** Hints and links are read and written in the file's own form in many places, and unknown forms are kept as
  they are. With ids inside them each of these places would have to translate, and a font that goes to another program or the clipboard
  would need its numbers back.
- **Numbers in the selection.** Commands take numbers, and so do the control channel and MCP. Ids stay inside the app.

## What a command has to do

Nothing in most cases. The exceptions:

- It puts a node of another layer into a path that stays: `Node::anew()` first, since the id is that of another node there.
- It puts an earlier or other state of a layer in place, with what that state says of its nodes: it tells the end of the edit so
  (`Renumbered::put_back` and its like).
- It makes a shape that is none of those before, though it may look like one that goes: `Shape::anew()`.
- It removes overlaps: it says so in `Renumbered::overlap`, so that what was on a node that went moves to the nearest one it made.

A shape or node without an id is compared with those that are gone from its layer, by its place and then by its index. So a command
may draw an outline anew and keep what is on it. What is not found is new. What named a node that is gone goes with a message, but for two
things: a PostScript hint ends at the height where the node was, and a stored selection gets shorter without one.

## Limits

- An outline that is drawn anew somewhere else with another number of nodes is a new one.
- Numbers that come from a file are read in the drawing that file has. A program that doesn't know links may leave a number that names
  another node; where the file was read before, that is noticed for nodes that were inserted or deleted, not for every change.

## What would change it

A source format that has ids of its own for nodes. Then the ids would be read and written, and the numbers could go.
