# A3 — the hash on every platform (2026-12-21)

## What I did
- `crates/game-sim/tests/platforms.rs`, the fixture: values pinned on x86-64 that must come out the same on any target.
  - The simulation: a 600-tick recording (`Recording::of_port`) from seed `0x12345678`, with inputs from an
    integer xorshift. Every tick's `Sim::hash` is folded into one number, plus the hash after the last tick.
  - The PS2 arithmetic the sim uses: `fpu::{add,sub,mul,div,sqrt,madd}` and `vu::` the same, 4096 inputs each,
    built from any 32-bit pattern (denormals, inf/NaN bit patterns included).
  - The game's own libm: every `ps2_float::libm` function and every `libm::sce` one, 4096 inputs each. The
    inputs are built from their bits (exponent range picked per function), so no host arithmetic picks them.
    sin/cos/tan go up to ±512, so they cover both of fdlibm's range reductions.
  - A failure lists every function whose hash differs, so it names where the host is leaking in.
- The rule "transcendentals go through the game's libm" is a test too: `no_host_transcendentals_in_the_sim`
  reads every `.rs` under `src/` at run time (so new modules get checked without being listed) and fails on
  `.sin(` / `f32::atan2` / `.mul_add(` and the rest of std's libm functions, ignoring comment lines.
  `sqrt`/`abs`/`min`/`max` are left out on purpose: IEEE fixes their results, and `F` has methods with those names.
  The scan has its own self-test.
- The proof on other targets: the ignored test `the_fixtures_hash_the_same_on_aarch64_and_wasm32` builds the same
  file for `aarch64-unknown-linux-musl` (linker `rust-lld`, runs under `qemu-aarch64-static`) and `wasm32-wasip1`
  (runs under node's `node:wasi`, through a small runner script the test writes into `CARGO_TARGET_TMPDIR`). It
  uses its own target dir so it doesn't wait on the outer cargo's lock, and it checks that the three fixture
  tests actually ran there ("... ok"), not just that the exit code was 0.
  Run: `cargo test -p game-sim --test platforms -- --ignored`.
- Result: all fixtures pass on x86-64, aarch64 (5 tests) and wasm32 (4: the source scan needs files and is
  compiled out there). No source change was needed: the hash was already integer-only and little-endian, and
  the sim had no host float calls. This task adds the proof and the guard.

## Decisions
- wasm32 is included: lib.rs says the sim is meant to run in a browser. I used wasm32-wasip1 under node
  because there is no wasmtime here, and libtest needs WASI. A browser's wasm32-unknown-unknown runs the same
  wasm instructions; I didn't run that one separately.
- The cross-target test is `#[ignore]`d: it needs two extra rustup targets, qemu and node, plus two builds,
  and adding that to every `cargo test` would be a lot. The pinned fixtures themselves run in the normal suite
  on every target.

## Tried, failed
- `gen` as a parameter name: it is a reserved keyword in edition 2024. Renamed it to `input`.
- My first powf inputs (x up to 2^14, |y| < 16) overflowed, and `sce::powf` panics on that by design. I narrowed
  them to 1/8 ≤ x < 16 and |y| < 8.

## Review
- The spec review found no gaps. After it I added `<f32>::sin`-style calls to the scan and widened the expf
  inputs to |x| < 256 (past overflow and underflow), then re-pinned and re-ran all three targets: pass.
- Known holes in the scan, left as they are: a `//` inside a string literal hides the rest of that line,
  `/* */` comments are not skipped, and a call through a type alias is missed. The cross-target hashes
  still catch any host libm call that changes bits.

## Not verified
- Real aarch64 hardware: I ran it under qemu user emulation, which runs the same aarch64 binary but
  emulates its float instructions in software. I don't know of a qemu float mismatch that would hide a difference, but I didn't check this on an
  arm64 machine.
- Firefox's and Safari's wasm engines: neither browser is installed here (no firefox, and playwright only has
  chromium). I checked Chromium: `browser-page.cjs` (here) wraps the wasm32-wasip1 test binary into one
  HTML page with a small WASI shim (args, fd_write into the page, clock, random; everything else ENOSYS).
  `chromium --headless --dump-dom` on that page showed `test result: ok. 4 passed` and exit 0, with
  HeadlessChrome/159 as the user agent. The wasm32-unknown-unknown target itself wasn't built: libtest needs
  WASI, and the integer and float instructions are the same wasm either way.
- The pinned values against the real game: they are the port's own numbers. Agreement with the PS2 is the
  oracle's job (rule 5 in lib.rs), not this task's.
