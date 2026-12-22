# 1 — F3 VU0 macro mode (FINAL)

Task F3. 2026-12-21.

## What I did

- Task: add VU0 macro-mode ops, with VU0 rounding and flag behaviour, to our ps2-float library (FIZL0/ps2-float), where it was missing. Release it, and bump the tag here.
- ps2-float 0.3.2 already had: vadd, vsub, vmul, vmadd, vmsub, vmula (all forms, via field masks and broadcasts), vopmula, vopmsub, vdiv, vsqrt and vrsqrt into Q (chopped; x/0 gives ±max), vftoi and vitof.
- Missing in 0.3.2: vmax, vmini, vabs, vmr32, vclipw, the clip register, the MAC and status flags, and the R register.
- ps2-float 0.4.0 (commit 2133b4f, tag v0.4.0) adds:
  - `vu::max`, `vu::mini`, `vu::abs`, and `Vf::max/mini/abs/mr32/clip`. These compare or move raw bit patterns, so inputs come back unchanged: denormals are not flushed, Inf patterns are not clamped, +0 is greater than -0.
  - `vu::clip`: six judgement bits (+x -x +y -y +z -z). A denormal w counts as the largest denormal.
  - New file src/vu/flags.rs: `LaneFlags`, the add, sub, mul, madd and msub flag helpers, and `Flags { mac, status, clip }`. It has flag-setting forms of add, sub, mul, madd, msub, opmula and opmsub, div, sqrt and rsqrt (I/D, with sticky IS/DS), and clipw (24-bit, last four judgements).
  - New file src/vu/random.rs: `Random` for vrinit, vrnext, vrget and vrxor (23-bit LFSR under exponent 0x3f8, feedback is bit 4 xor bit 22).
  - No existing function changed its results.
- Tests: 15 tests in ps2-float tests/vu.rs, all passing. clippy with -D warnings is clean. The wasm32 build is ok.
- ps2-oracle 0.1.6 (commit 59914f3, tag v0.1.6) only bumps its ps2-float pin to v0.4.0, so this kit uses a single ps2-float. Its tests pass.
- Here: crates/kit-oracle/Cargo.toml pins ps2-oracle v0.1.6 and ps2-float v0.4.0. crates/game-sim/Cargo.toml pins ps2-float v0.4.0. Cargo.lock is updated. `cargo test --workspace` passes.
- Op list: this kit has no game configured (no kit.toml, no disc, no disassembly), so the ops the game actually uses could not be counted. As a stand-in I counted COP2 macro instructions in another PS2 game's executables on this machine (the opentennis port's ELFs, scanned with a throwaway script). The common ones are vmula, vmadda and vmadd (matrix transforms) by far, then vsub and vadd and their broadcasts, vmul, vopmula and vopmsub, vdiv, vsqrt, vmulq and vaddq, vmove, vmr32, vmini and vmax broadcasts, vabs, vftoi and vitof, vrnext and vrxor, and cfc2 reads. That sample had no vclipw and no vrsqrt. They were added anyway because the brief names them.

## What the original does

The rules come from PCSX2's source (pcsx2/VUops.cpp and VUflags.cpp for the interpreter; x86/microVU_Lower.inl, microVU_Upper.inl and microVU_Flags.inl for the recompiler). They were fetched from GitHub master on 2026-12-21.

- MAC: 4 bits per lane, in groups Z (0-3), S (4-7), U (8-11), O (12-15). In each group, x is the high bit and w the low one. Lanes not written are 0.
- Status: Z, S, U, O, I, D, plus sticky copies at bits 6-11.
- FMAC ops leave I and D alone. Divides leave Z, S, U and O alone.
- DIV: 0/0 sets I. x/0 sets D. The result is ±max, with the xor of the signs.
- SQRT: sets I when the sign bit is set (even for -0).
- RSQRT: a negative input sets I. A zero divisor sets D. 0/0 sets I only. The result sign is sign(dividend) with max magnitude.
- MAX and MINI compare as sign-magnitude integers.
- CLIP compares bit patterns against |w|.

## How it was proved

Unit tests against values worked by hand from PCSX2's rules, in ps2-float tests/vu.rs: max_and_mini..., abs_and_mr32..., clipw_judges..., the_flagged_ops_return_what_the_plain_ones_do, mac_and_status_flags..., the_divider_sets_invalid..., and the_r_register....

the_flagged_ops_return_what_the_plain_ones_do runs 200,000 pseudo-random bit patterns and checks that the flag-setting ops give bit-identical values to the plain ops.

Not proved against a real game or a capture.

## Not verified / not 1:1

- No game here. The op list is not this game's. It is a sample from another game, plus the brief's list. Once a game is set up (kit.toml and disc), redo the op counts on its disassembly.
- Not checked against hardware or a PCSX2 run, only against PCSX2's source. No capture of flag values exists. The oracle (O2) is the place to check them.
- O and U flags follow the hardware rule from the docs: O when the exact result reaches 2^128, U when a nonzero exact result is below 2^-126 and flushes. **Correction (R7, from T2's PCSX2 2.9 runs): PCSX2 never sets O or U, in the recompiler or in the interpreter.** The earlier text here said the interpreter sets them; that was wrong. A PCSX2 capture shows 0 for them. ps2-float's module docs (src/vu/flags.rs) were corrected the same way in v0.4.1 (F9).
- At the edges, a model that decided O and U from a round-to-nearest host result would differ from this one (exact result under chop) within half an ulp of 2^128 or 2^-126. Moot for PCSX2, which never sets them (R7).
- vmadd and vmsub flags: the final add's flags, plus O if the product overflowed (the interpreter's behaviour, since an infinite product stays infinite). Hardware behaviour of an overflowed product feeding the add is unverified.
- ps2-oracle's own VU0 interpreter (src/vu0.rs) does vmax and vmini through fpu::max on clamped and flushed operands. That differs from PCSX2 for denormal and exponent-255 patterns, and it keeps its own flag logic. It was not switched to the new ps2-float ops. It is in another repo and is filed as a follow-up (C6).
- Pipeline timing (when flags and Q become visible) is not modelled in ps2-float, as before.
- The other dependents of ps2-float (opentennis, ps2-decomp-kit-windows) were not bumped to 0.4.0. That is outside this task. They keep 0.3.2, which gives the same results for every existing function.

## Next

Follow-up C6 (low): switch ps2-oracle's VU0 interpreter to ps2-float 0.4's vu::max and vu::mini, check its flags against vu::Flags, release ps2-oracle, and bump the tag here. Nothing else for F3.
