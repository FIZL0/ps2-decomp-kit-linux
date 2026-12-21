# F8: replay::run on a converted fixture names the field

## What I did

- `Recording` (`crates/game-sim/src/replay.rs`) has a new field `dumps: Vec<(u64, Dump)>`.
  `From<&Fixture> for Recording` copies the fixture's per-tick dumps, as it already copied the hashes.
  Entry k is tick k+1.
- New `Problem::Field(Difference)`. Its line is the same as `verify`'s, for example
  `tick 12: ball.vel: … | other: …`.
- In `check`, a tick's dump is compared after the watch values and before the hashes. A dump whose
  fields all match, but whose `hash = ` line does not, is reported as `Problem::Hash` with the dump's hash.
- Dump ticks before the start or past the last input are mismatches, as hashes and watches already are.
- Tests in `crates/game-sim/tests/replay.rs`:
  - `run_on_a_converted_fixture_with_dumps_names_the_field`: one bit of `ball.vel` lane y at tick 12.
    The line from `run` equals the one from `verify`, and the field is still named with hashes cleared.
  - `a_dump_past_the_last_input_is_a_mismatch`.
  - An extra `run()` check in `a_changed_hash_line_in_a_dump_is_named_as_first_divergence_names_it`.
- `a_recording_loads_from_a_file_and_names_it` (wasm32): F6 skipped it, blaming the lack of a filesystem
  preopen. The real cause was the test itself. `std::env::temp_dir()` panics on wasm32-wasip1 ("not supported
  by WASI yet"), and then `std::process::id()` panics ("no pids on this platform"). The test now reads
  `TMPDIR` first and uses pid 0 on WASI.

## Checks

- `cargo test -p game-sim`: all pass.
- `cargo clippy`: clean.
- wasm32-wasip1, under node's `node:wasi` with a runner script kept in the session scratchpad (preopens
  `/tmp` to a scratch directory, `TMPDIR=/tmp`): all 23 replay tests pass.

## Not verified

- That the hashes are equal across x86-64, aarch64 and wasm32, value for value. That was task A3, which
  has its own cross-target test. It was not re-run here, and this change adds no hashing.
- The wasm32 run used an ad-hoc node runner outside the repo. It is not part of the gate.
