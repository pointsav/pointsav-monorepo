# tool-precedent-drawings

The drawing-capture member of the `tool-precedent-*` family. It scans a data root that the caller names at run time, groups the drawing files it finds, and writes one catalog row per group. For `.ifc` files it also counts the entity types (for example walls and doors) from the file itself, so a row says what a drawing contains without guessing from its name.

Phase 0. What exists: the catalog scan and an IFC (ISO 10303-21) entity counter. Not yet built: moving files in from FreeCAD, and the Draw Register's version history for drawings.

## What it does

- Scans `inputs/` and `outputs/` under the data root. It reads `.ifc` and `.fcstd` files, groups them by their name without the version suffix (`_JW`, `_MW`, `_V`, `_rev`), and guesses a category from the name (KeyPlan, Tile, FloorPlate, SitePlan, Elevation, Section, Detail).
- Each row holds the drawing, its category, how many files are in the group, one sample file (the first path in byte order, so the same files give the same catalog every run), the IFC entity counts of that sample, and a note saying why the counts are empty when the sample could not be opened, read or parsed. The IFC file is read a block at a time with a small, fixed memory, and a `;` or `/*` inside a string does not split a statement or start a comment. Native `.fcstd` files are counted but not opened. The CSV is written whole or not at all, and a folder that cannot be created is an error.
- Zero dependencies beyond `tool-precedent-core`, which supplies the CSV code.

## Command

`tool-precedent-drawings catalog [--root DIR] [--out FILE]`. `--root` is never defaulted to a business-admin path: the caller supplies the real data root. `--out` is refused when it resolves inside a git repository that has a remote, so real drawing names and counts cannot reach GitHub by accident. It resolves symbolic links first, follows a worktree or submodule `.git` file to its config, and refuses when it cannot tell (an unreadable config, a `.git` file that points nowhere, a config that includes another file). A repository with no remote is allowed.

## Rules it follows

- Code in engineering, data in place: no path to a data folder is built into the program.
- Read-only on the data root. It never writes there.
- Counts and names only; it does not copy a drawing.

Apache-2.0. Owner: project-precedent.

The crate forbids unsafe code (`#![forbid(unsafe_code)]` in `lib.rs` and `main.rs`); it had none.
