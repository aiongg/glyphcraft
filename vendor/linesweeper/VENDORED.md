# linesweeper 0.5.0, with a step limit and two repairs

The source of [linesweeper](https://github.com/jneem/linesweeper) 0.5.0 as published on crates.io
(commit 824b0791a750f7b27b8edcbb6c6244d0e629875e), by Joe Neeman, under MIT OR Apache-2.0
(`LICENSE-MIT`, `LICENSE-APACHE`). The workspace's `Cargo.toml` names it by its path for
`crates/pathops`. craft's own path operations use the copy of craft-libs (`[patch.crates-io]`).

## The changes

### Step limit

On rare inputs the published sweep repeats itself without end and allocates while it runs
(upstream issue 5bfec02, open on 22 December 2026, with a fix planned; the project's issues are on
Radicle, in rad:z2jbcL8tV3Fqqqk1yPyGkDTjgaTfH). Here it takes a limited number of steps:

- `Sweeper::set_step_limit` sets the limit, and `Sweeper::gave_up` says whether it was reached. A
  step is one sweep line or one intersection event. With a limit set, the sweep also stops when
  it holds more than 4,000,000 queued intersections and segments awaiting a position.
- `Topology::from_paths`, `from_paths_with_correctness`, `from_path` and `from_paths_binary` set a
  limit from the number of segments (`step_limit` in `src/topology.rs`), stop at 4,000,000 output
  segments, and return the new `Error::StepLimit` in both cases. Their error type is `Error`
  instead of `NonClosedPath`. `binary_op` and `binary_op_with_eps` pass the error on.
- `Topology::from_polylines_binary` and `sweep` have no limit.

### Two repairs

The newest upstream commit on 25 December 2026 (73b00f27984bd3d324c034729228eeb4ec7c9bfc) has
neither. Both are tested in `crates/pathops` (`exact_fill_tests.rs`).

- `AlmostHorizontalDecomposition::from_monotone_cubic` (`src/curve/mod.rs`) limited the height of
  both off-curve points to the height of the whole curve. A cubic that rises all the way can have
  its first off-curve point above its end or its second below its start, as in the diagonal of an S.
  Such a curve was compared as another one, so crossings were put in the wrong place and the curves
  beside them were bent. Each point is limited on the side of its own tangent only.
- `Topology::can_merge` (`src/topology.rs`) joins the two pieces of a curve that was split at its
  highest or lowest point. It also joined pieces of two different curves that meet at such a point,
  such as a side two contours share, and lost a curve. `Topology::is_split_point` checks that both
  pieces are the two sides of one split. `can_merge` also takes each output segment for a single
  piece, which holds for `Correctness::GoodEnough`, the mode used here, and not for the other mode.

### Files

The files changed are `src/lib.rs`, `src/topology.rs`, `src/curve/mod.rs` and
`src/sweep/sweep_line.rs`; each says so in its first line. `Cargo.toml` is the published manifest
without the parts that are not carried: examples, tests, benchmarks, their fixtures and snapshots,
and the dev-dependencies. The unit tests inside `src/` therefore do not build here; the tests of
the step limit are in `crates/pathops` (`boolean.rs`, module `hangs`). `rustfmt.toml` keeps
`cargo fmt` from changing the files.

## Taking a new release

If the release ends such a sweep by itself and has both repairs (run the `hangs` and
`exact_fill_tests` tests of `crates/pathops` against it), delete this folder and its line under
`exclude` in the workspace's `Cargo.toml`, name the release there in place of the path, and run
`cargo update -p linesweeper`.
If not, replace the files with the release's and make the changes again. Measure either with
`cargo xtask overlap`, `cargo xtask overlap --check` and the random-path test.
