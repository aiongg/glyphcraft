# 0010: A second UI drives the engine in-process; shared edit state and dialogs live in the engine

**Status:** accepted 2026-12-22.

## Context

The window is to be replaced by a UI on another framework. The window held state and logic that an
agent, the CLI or a new UI would each have had to repeat: open tabs and their text, the master and
layer on screen, view switches, dialog previews, number fields, and the wording of messages.

## Decision

- **A UI calls the engine in-process**, through the engine session (`docs/engine-api.md`). The control
  channel and MCP stay for agents and scripts, with the same commands and events. Drawing does not pay
  for serialisation, and there is one command set.
- **State that changes what a query returns, or that a second host must see the same way, is session
  state**: the current master and shown layer, each tab's text and features, the TrueType Instructor's
  pixel size and intent, the tabs, and display switches.
- **State of the drawing surface is the UI's**: camera, scroll, dock, palette placement and hover.
- **A dialog can be kept by the engine** (`dialog.open`). `dialog.describe`, `check` and `params` keep
  no state, so a UI may keep the dialog itself.
- **Number fields are read by the engine**, with its own small expression reader, so headless crates
  do not depend on the UI framework's libraries.
- **Where the window and the engine hold the same logic, the engine's copy is canonical.** The window
  keeps its copies until it is replaced.
- **Messages and labels in replies carry a stable key, its arguments and English text.** The UI
  translates from its catalogue; a missing string shows in English.
- **Text offsets are Unicode scalar indexes**, with UTF-16 offsets beside them where a reply gives
  ranges.

## Alternatives

- A UI in another process over the control protocol: it works and stays possible, at the cost of
  serialising in the drawing loop.
- View state in each UI: agents would not see what the user sees, and every UI would repeat it.

## What would change it

A UI that cannot link Rust, or state that two hosts of one session need to hold differently.
