# linesweeper 0.5.0, with a step limit

The source of [linesweeper](https://github.com/jneem/linesweeper) 0.5.0 as published on crates.io
(commit 824b0791a750f7b27b8edcbb6c6244d0e629875e), by Joe Neeman, under MIT OR Apache-2.0
(`LICENSE-MIT`, `LICENSE-APACHE`). `[patch.crates-io]` in the workspace's `Cargo.toml` puts it in
place of the published crate.

## The change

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

The files changed are `src/lib.rs`, `src/topology.rs` and `src/sweep/sweep_line.rs`; each says so
in its first line. `Cargo.toml` is the published manifest without the parts that are not carried:
examples, tests, benchmarks, their fixtures and snapshots, and the dev-dependencies. The unit
tests inside `src/` therefore do not build here; the tests of the change are in `crates/pathops`
(`boolean.rs`, module `hangs`).

## Taking a new release

If the release ends such a sweep by itself (run the `hangs` tests of `crates/pathops` against it),
delete this folder and its lines in the workspace's `Cargo.toml` (`exclude` and
`[patch.crates-io]`), and run `cargo update -p linesweeper`. If not, replace the files with the
release's and make the change again. Measure either with `cargo xtask overlap` and the random-path
test.
