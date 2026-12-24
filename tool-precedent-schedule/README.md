# tool-precedent-schedule

The scheduling member of the `tool-precedent-*` family. Critical-path method (CPM) on a list of tasks: for each task it gives the early and late start and finish, the float, and whether the task is critical. Pure compute: no files, no network, no clock. Units are day offsets the caller chooses, never real dates. Links are finish-to-start only; there are no calendars or resources.

Moved from `service-schedule`'s `cpm` module, so the Workbench Schedule pane, the schedule daemon and the planner share one implementation. Compute is the same as before for every valid input.

## What it does

- `compute(&[Task]) -> Result<Vec<ComputedTask>, CpmError>`. Tasks come out in dependency order; tasks that are ready together come out in id order, whatever order they were given in.
- It refuses, with a named error, what would give a wrong schedule: a task id used twice, a duration that is not a finite number of days of at least zero (NaN, infinite, negative), an unknown dependency, a cycle (a task that depends on itself is one), and durations that add past the largest number a float holds.
- `no_std` with `alloc`: build with `--no-default-features` for a bare-metal protection domain. The `serde` feature adds JSON support for the daemon. Zero third-party dependencies by default.

## Rules it follows

- `#![forbid(unsafe_code)]`. The library has no `unwrap`, `expect`, `panic` or slice indexing; the lint table in `Cargo.toml` denies them, with clippy pedantic, and tests may use them.
- Pinned toolchain 1.96.1 (Foundry Rust Profile rule 11).
- Dependencies are resolved to positions once, before any date is computed, so no later step looks a name up.

## Changed in this version

`CpmError` is now `#[non_exhaustive]` and has three new kinds (`DuplicateTask`, `BadDuration`, `Overflow`). Code that matched the two old kinds with no catch-all arm needs one. Valid input gives the same output as the earlier build (checked against it on 3,000 random task graphs).

Apache-2.0. Owner: project-precedent.
