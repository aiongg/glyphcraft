# Execution plan

How the work is done: the loop every task follows, how a milestone is planned, how parallel agents
stay out of each other's way, and which decisions belong to the owner.

## 1. The task loop

**Orient → write → try it in the app → record → commit.** Take one entry of the feature list, or a
few that belong together. Do not stop to ask unless § 7 lists the decision as the owner's.

1. **Orient.** Read `docs/status.md`. Read the feature's entry in `spec/features/*.toml`, its
   line in `spec/status.toml`, the parts of the window it names and its section in `docs/spec/`. Read
   the module you will change. The design is decided there; where it is silent, do as the reference
   app does and note it in the entry.
2. **Write.** Model first, then the pure function that does the work, then the command that calls
   it, then the UI that calls the command. Write the whole piece, then check it once. Write a
   test only where [`testing.md`](testing.md) › What to test asks for one.
3. **Try it.** Start the app, do what the entry's `how` says, and look at the result on a
   screenshot. For compiler work, run the oracle comparison on a source that has the feature.
4. **Record.** Change the line of the feature in `spec/status.toml`, correct its entry where it turned
   out wrong, and run `cargo features`. Update `docs/status.md` when you stop.
5. **Commit.** `cargo fmt --all`, one piece of work per commit, named by its number: `5.1.3: position
   accents`. Merge the newest trunk once, push as soon as it compiles. At least once a day; no branch lives for
   several days.

A change to files, saving, export or Undo is read by one fresh reviewer before it is merged. Work on
the window is judged in the running app and has no review.

## 2. Adding a command: the checklist

- [ ] It belongs to a feature of `spec/features/*.toml`. A choice of ours where no source says what the
      reference does is recorded in that entry's `details` or `open`.
- [ ] The work is a function in the right lower-layer crate.
- [ ] `cmd!(…)` in `crates/engine/src/cmd/<area>.rs`: the id, label, menu
      path, shortcut, a params doc that starts with `{…}` and says what is returned after `→`.
- [ ] Parameters read through `Params`; every count and size capped; targets explicit.
- [ ] Fonts change only inside `Session::edit`.
- [ ] A test through the command if it falls under [`testing.md`](testing.md) › What to test. The command
      sweep calls every command with bad parameters, so they need no test of their own. The Undo
      test needs a line for the new command in `crates/engine/tests/engine/undo_calls.jsonl`: a call that succeeds.
- [ ] If the junk-parameter generator has no value that could break your parameter kind, add one
      to `glyphcraft_testkit::junk_values`.
- [ ] The feature's line in `spec/status.toml` is right, and `cargo features` passes.

## 3. Planning a milestone

Before a milestone's first task, one planning pass turns its notes into a task list. This is where
depth is added, just in time: the entries of the feature list are made exact when they are about to
be built.

1. List its features (`spec/features/*.toml`) and what is missing of each (`spec/status.toml`).
2. Go through the open questions of its notes. For each: answer it by observation if the owner
   has the reference app or a tutorial video shows it, by an oracle if it is about output, or by a
   decision of ours recorded in the note and in the entry's `open`. A question that cannot be answered and blocks nothing
   stays open.
3. Group features into packages that touch disjoint crates and files (§ 5), ordered by dependency.
4. Write the plan to `docs/plans/M<n>.md` with measurable done-criteria per package, and review it against
   the notes for missing depth before coding. (The sibling apps found that this review is where
   most of the missing work is discovered.)

## 4. Milestone order and what unlocks what

```
M0 skeleton ─► M1 model + source formats ─► M2 compile core + oracle harness ─┬─► M8 features ──► M9 variable
                    │                                                         ├─► M10 hinting
                    │                                                         ├─► M11 colour
                    │                                                         └─► M12 CLI suite + checks
                    └─► M3 drawing ─► M4 font view ─► M5 spacing ─► M6 components ─► M7 font info
                                                                         M13 plug-ins · M14 polish
```

Two tracks run side by side from M1: the **engine track** (formats, compiler, CLI: checkable
against oracles without the reference app) and the **editor track** (drawing, views, panels:
needs the reference app's behaviour). If the owner cannot observe the reference (open decision
O1), put the agents on the engine track first; it is where correctness can be proved.

## 5. Parallel agents

The layering makes crates independent; the shared files are few. Rules, as in the sibling apps:

- Own `CARGO_TARGET_DIR` per agent, kept from task to task and deleted when the agent has no more work.
- An agent owns named crates and edits nothing else. Two agents never work in one crate at a time.
- A change to a crate that many others use is a commit of its own, pushed at once.
- New commands go in a **new module** (`cmd/<area>.rs` with `specs()`), not into a shared file.
  The shared files get one-line edits, re-read before editing: `cmd/mod.rs` (the `v.extend` list),
  `xtask/features/src/layers.rs` (the table), `crates/ui/src/shell/commands.rs` (`MODULES`), root `Cargo.toml`.
- In `spec/status.toml` an agent changes only the lines of its own features.
- Create or rewrite a `Cargo.toml` atomically (write elsewhere, then move): one broken manifest
  breaks every build in the workspace.
- If someone else's change breaks the build, wait and retry; do not fix their files.
- Every agent merges its own work into trunk, small and often. Nobody waits for a joint build. One agent
  runs `cargo xtask ci` once before a version.

Packages that split well: one table builder each (M2), one importer each (M1), one tool each (M3),
one filter each (M3), one check group each (M12), one CLI subcommand each (M12).

## 6. No time estimates

Do not estimate agent hours, for packages, milestones or the whole project: such estimates have
been far off every time. A plan states scope, order, dependencies and how "done" is measured
(a test, an oracle comparison, a round-trip count). Progress is reported by those measures and by
`spec/status.toml`.

## 7. Decisions that are the owner's

Stop and ask for these; decide everything else and record it.

- Anything in `docs/charter.md` › "Decisions that are the owner's": the name, the repository's
  home, joining another organisation, a non-permissive dependency, relaxing a non-negotiable,
  anything needing a licence to or the files of a reference app.
- Publishing anything outside this repository: a release, a package, a post, an issue or message
  on someone else's project.
- Deleting or rewriting history, or discarding another agent's or the owner's uncommitted work.

## 8. When things go wrong

- **A panic.** Fix the code and note the cause in the commit. If the input came from a file, pasted data
  or a message from outside, add it as a test. If a dependency panicked, guard the input and add the limit to
  `docs/architecture.md` › Never crash.
- **An oracle disagrees.** Find out which is right against the format specification. If we are
  wrong, fix it. If the oracle is wrong or the difference is a legitimate choice, record it in
  `docs/spec/40-compile.md` § 4 and in the comparison's allow-list with the reason.
- **The documentation contradicts itself or is silent.** Record it under the note's open
  questions, choose the conservative behaviour, mark the row `inferred`.
- **You saw something you should not have** (copyleft source, a proprietary app's internals).
  Say so in `docs/status.md`, do not work on that feature, and tell the owner.
