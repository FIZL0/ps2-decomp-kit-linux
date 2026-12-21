# F6: replay names the field

## What I did

- `replay::verify` used to report only the tick whose hash differed from the fixture. Now it names the
  field too. `replay::Fixture` has a `dumps: Vec<hash::Dump>` field (one dump per tick, from
  `hash::per_tick_dumps`), and `verify` returns `Result<Sim, Divergence>` instead of the old tuple.
- `Divergence { tick, got, want, field: Option<hash::Difference> }`. Its `Display` is
  `tick 12: ball.vel: <sim value> | other: <fixture value>` when the tick has a dump, and
  `tick 5: hash … vs … (no dump for this tick)` when only hashes are there.
- The field is the same one `hash::first_divergence` gives. `tests/replay.rs` checks that the two agree.
  The field is found in the same loop that compares hashes, so the replay runs once, not twice.
- A hash that differs while every field matches its dump is reported with field path `hash`, so a tick
  with a dump is never reported without a name.
- New constructors: `Fixture::of_hashes(seed, inputs, hashes)` (hashes only) and `Fixture::of_port(seed,
  inputs)` (hashes and dumps, recorded from the port).
- New text form for dumps: `replay::dumps_to_text` joins the dumps in tick order, and `replay::dumps_from_text`
  splits the text after each `hash = ` line. A bad line is reported by its line number in the whole text,
  not in the piece that failed.
- `tests/replay.rs` has 3 new tests: `a_fixture_with_dumps_names_the_field_that_broke` (one bit flipped at
  tick 12 gives tick 12, field `ball.vel`), `a_changed_hash_with_a_dump_still_names_a_field`, and
  `dump_text_with_a_bad_line_names_its_line_in_the_whole_text`.
- Edited outside the task's file list, because they stopped compiling: `crates/game-sim/src/lib.rs` and
  `crates/game-sim/tests/hash.rs` built `Fixture` with struct literals and destructured the old tuple from
  `verify`. Both now call `Fixture::of_hashes` and read `.tick` from the result.

## What failed on the way

- The first new test edited the line `ball.vel.y` in the dump text. The dump has `ball.vel` as one vector
  field with four lanes, not one line per lane, so the edit matched nothing. The test now flips the low bit
  of lane y in the `Dump` itself and sends it through the text form, so it does not depend on the layout
  of the text.

## Checks

- `cargo test -p game-sim`: all pass, including the 20 tests in `tests/replay.rs`.
- `cargo clippy`: clean.
- The A2 journal left the cross-platform run undone. It is run now:
  - aarch64 musl, under `qemu-aarch64-static` (`rust-lld` as linker): `tests/hash.rs` 11 pass, `tests/replay.rs` 20 pass.
  - wasm32-wasip1, under node's built-in `node:wasi` through a small runner script kept outside the repo:
    `tests/hash.rs` 11 pass, `tests/replay.rs` 19 pass. The file-loading test
    (`a_recording_loads_from_a_file_and_names_it`) is skipped there, because the runner gives no
    filesystem preopen, and it aborts when it tries to read the file.

## Decisions

- Field lookup reuses the hash comparison's loop, so a mismatch costs no extra replay.
- Dumps are optional in `Fixture`: a fixture with only hashes still verifies, and its divergence says
  `(no dump for this tick)` rather than guessing a field.

## Not verified

- The runs on aarch64 and wasm32 compare hashes within one run on that target. They do not show that the
  hashes equal the x86-64 values, bit for bit. That cross-machine comparison is task A3
  (`crates/game-sim/tests/platforms.rs`).
- The file-loading test has not run on wasm32 with a preopened directory.
- `cargo doc` warns about unresolved intra-doc links in game-sim (for example the module doc's
  `Recording::from_text`). These were there before this task and are not fixed here.
