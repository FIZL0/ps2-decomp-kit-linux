# 1 — f1 ee fpu (FINAL)

Tasks F2 and F1 (combined in one session; F1 is the add/sub/mul/div/sqrt part). 2026-12-21.

## What I did

- Checked the EE FPU arithmetic in ps2-float (FIZL0/ps2-float) against the PS2 rules in the brief: add, sub, mul, div, sqrt, and madd/msub with the accumulator.
- Read `src/fpu.rs` in ps2-float at tag v0.3.2 (commit d45a75d, the latest release and main HEAD). Found the behaviour already in place. No code was changed.
- Ran `cargo test --test fpu` in ps2-float at v0.3.2: 21 passed, 0 failed.
- Made no fix, so no new release and no tag bump. The kit keeps its pin on v0.3.2 (`crates/game-sim/Cargo.toml`, `crates/kit-oracle/Cargo.toml`). `Cargo.lock` resolves to d45a75d.
- Created no `src/fpu.rs` in this repo. This repo has no `src/`, and AGENT.md forbids a vendored copy. The brief's file path means ps2-float's `src/fpu.rs`.

## What the original does

- Add, sub and mul round toward zero (chopped). The exact result is taken first, then cut toward zero.
- Operands with an all-ones exponent read as ±max. Denormal operands read as ±zero.
- Results that are denormal are flushed to zero. Results that overflow are clamped to ±max. There is no NaN and no infinity.
- For add and sub, the smaller addend loses its low mantissa bits. It keeps the bits down to the exponent difference minus one guard bit. When the difference is 25 or more, only its sign is kept. This matches the masking in the PCSX2 recompiler's FPU add/sub path.
- Div and sqrt round to nearest, not toward zero. Division by zero gives ±max, with the sign set by the XOR of the operand signs. Sqrt works on the absolute value.
- madd and msub are add (or sub) of the accumulator and the product. The product is chopped first, then the add rounds. That is two roundings. The accumulator forms (madda, msuba, adda, suba, mula) use the same arithmetic. A dot product is the accumulator chain, taken in order.

## How it was proved

- Test run: `cargo test --test fpu` in ps2-float at v0.3.2, on 2026-12-21. Result: 21 passed, 0 failed. The run covered the file `tests/fpu.rs`.
- Test section "F1" in `tests/fpu.rs`:
  - an integer-only model of add, sub and mul over edge patterns and xorshift inputs;
  - `the_smaller_addend_keeps_exactly_one_guard_bit`;
  - `div_and_sqrt_round_to_nearest_over_the_whole_range`;
  - `rsqrt_chops_both_of_its_steps`.
- Test section "F2" in `tests/fpu.rs`:
  - `madd_and_msub_match_an_integer_model`;
  - `the_product_is_truncated_before_the_add`;
  - `the_accumulator_forms_are_the_same_arithmetic`;
  - `a_dot_product_is_the_accumulator_chain_in_order`;
  - `the_accumulator_drifts_one_way`.
- These tests were added in ps2-float 0.2.0 (commit 817751d, "from the decomp kit", 2026-10-15). The number of generated inputs is not in my notes, so I give no N.
- Edge case, reasoned and not tested: PCSX2's madd does not clamp the product before the add. Under round toward zero, an overflowing multiply already gives ±max, not infinity. So the library's clamp before the add gives the same result.

## Not verified / not 1:1

- Not checked against this game's own code. No disc and no `kit.toml` are set up on this machine (task D1 is not done), so there is no game code to run. Task O2 covers this: an oracle run of at least 10k inputs against the real code, after O1.
- An oracle run alone would not prove the arithmetic. ps2-oracle's interpreter does its arithmetic through ps2-float, so it cannot check ps2-float independently. Only a live recording from PCSX2 or from hardware compares it independently.
- Not checked against real PS2 hardware. No hardware is here. The model follows PCSX2's recompiler at default settings. Where hardware differs from PCSX2, for example in multiplier last-bit behaviour or in div/sqrt rounding, that is unproven.
- Div and sqrt round to nearest. The brief says round toward zero for them too. I kept the library as it is, because PCSX2 rounds division to nearest at default settings (its separate division rounding mode defaults to nearest). Changing it would change the bit-exact results of every dependent with no recording to prove the change.
- FPU status flags (the FCR31 O, U, I and D sticky bits) are not modelled. Neither task asked for them.

## Next

Nothing for these tasks. The open check is task O2 (oracle coverage of at least 10k inputs against this game's real code, after O1 and D1). Until O2 runs, do not treat this arithmetic as checked against the game.
