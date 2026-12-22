# T7: Read EXAMPLE.md and PROVING.md against the demo

Status: done. Two doc files were fixed where they differed from the output. No code changed.

## What was checked

- `./kit demo --check` on a fresh worktree (it generated context/demo first): 12/12 steps passed. Its step
  list matches the "All of it at once" block in EXAMPLE.md word for word.
- Every command whose output EXAMPLE.md quotes, run with KIT_ROOT=context/demo:
  - `extract --list`
  - `extract --list --iso other-game.iso`
  - `extract`
  - `elf --scan`
  - `elf`
  - `dis @blend_weights --len 0x40 -p boot`
  - `data @weights 0x20 --as f32 -p boot`
  - `data --strings demo -p boot`
  - `oracle blend_weights --floats 2.5`
  - `oracle step_for_gear --ints 5`
  - `cargo test -p game-sim --test demo -- --nocapture --test-threads=1`
- The Rust excerpts and the line numbers the doc cites (src/demo.rs:12 and :79 for the broken version,
  tests/demo.rs:184) were checked against the source.

## What was fixed

EXAMPLE.md:

- `extract --list` now prints a `kind` column, a "(1 elf, 1 code, 1 data)" count and a two-line legend (from
  T4). The block was updated, and one sentence was added explaining the column.
- `madd.s` is now decoded by the kit, not llvm-mc, so it is spaced with spaces like `adda.s`. The block and
  the prose about it were updated.
- "in about half a second" for `--check` was wrong: measured 1.4 s warm. It now says "a second or two once
  the Rust crates are built".

PROVING.md:

- It quotes no console output, and its commands match the CLI.
- "catch it two bits in" is now "two ulps out": 0x4481edff vs 0x4481ee01 differ by 2 ulps but in 9 bits.

## Not a doc bug

`./kit extract`'s first line starts with \r plus spaces (clearing the progress line). A terminal shows it as
quoted.

- Section 7 (after the spec review asked): pasted the host-`f32` port into src/demo.rs, ran `cargo clippy
  -p game-sim` and `cargo test -p game-sim --test demo`, then restored the file. Both outputs match the
  doc, apart from the trims it already declares (the second error, the unused-import warning, the test
  lines around the panic).

## Not verified

- `./kit demo` (section 0): the quoted output matches its first lines. The rest is described, not quoted.
