# T3: Run the check F8 skipped (hashes equal across x86-64, aarch64, wasm32)

F8 was "replay Recording carries per-tick dumps; run names the field". Its check,
that the hashes are equal across x86-64, aarch64 and wasm32 value for value, was
skipped. This task ran it.

## What I did

- Ran `cargo test -p game-sim --test platforms -- --ignored`. That runs the A3
  cross-target test `the_fixtures_hash_the_same_on_aarch64_and_wasm32`. It builds
  `crates/game-sim/tests/platforms.rs` for `aarch64-unknown-linux-musl` (run under
  `qemu-aarch64-static`) and for `wasm32-wasip1` (run under node's WASI).
- The fixture `the_simulation_hashes_the_same_everywhere` uses `Recording::of_port`
  and `replay::assert_replays`, the code F8 touched. It checks all 600 per-tick
  hashes, folded to `0x36f1_7fe4_8b47_70a0`, and the end hash `0xe7ad_4305_b226_3a3f`,
  value for value.
- Went further: ran F8's own tests, `crates/game-sim/tests/replay.rs` (23 tests,
  including the per-tick dump tests), on both other targets.
  - aarch64: `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER=qemu-aarch64-static cargo test
    -p game-sim --test replay --target aarch64-unknown-linux-musl`.

## What failed on the way

- The first wasm32 run of `replay.rs` aborted in
  `a_recording_loads_from_a_file_and_names_it` (RuntimeError: unreachable). The
  node WASI runner in `platforms.rs` has no preopened folder and no TMPDIR, so the
  test cannot write its file. This was not a hash difference.
- Second try used a runner script that preopens a scratch folder as `/tmp`
  (node:wasi `preopens: {'/tmp': <dir>}`) and sets `TMPDIR=/tmp`. That run passed.

## Result

- `platforms` ignored test: aarch64 5/5 passed, wasm32 4/4 passed (the source check
  that reads files is cfg'd off on wasm32), x86-64 matched the pinned values.
- `replay.rs`: 23/23 passed on aarch64 (qemu) and 23/23 passed on wasm32 (node WASI,
  with the preopened folder).
- No code change in this task.
- Follow-up filed: have the ignored cross-target test also run `tests/replay` on
  aarch64 and wasm32 (with a preopened folder for WASI).

## Not verified

- Real aarch64 hardware. The aarch64 runs were qemu user-mode only.
- A browser's wasm engine. The wasm runs used node's V8 WASI only.
- This machine has neither an aarch64 host nor a headless-browser wasm harness for
  these tests.
