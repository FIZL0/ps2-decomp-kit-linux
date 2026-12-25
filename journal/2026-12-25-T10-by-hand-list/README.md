# T10: Work through the Try these by hand list

Status: done. The list went from 4 checks to 1. The one left needs a real PS2 console. No code changed.

## What the list held

The list is the runner's `by-hand.json` in the main checkout's `.runner/outcome/`. It is not in git. It held 4 checks:

1. A3: the fixtures hash the same on real arm64 hardware.
2. T2: compare VU0 flags against real PS2 hardware.
3. T2: compare against ps2-oracle's VU0.
4. T9: the oracle's VU0 O/U flags, and Z on a madd lane whose product overflows to a zero sum, against a real PS2 console.

## What each check became

1. **arm64: done, it passes.** `ssh mba` reaches an Apple M3 MacBook Air (macOS 15.8.3, host
   `aarch64-apple-darwin`, rustc 1.99.1), which earlier sessions missed. Remote GitHub main is behind the local
   main, so I packed this worktree's HEAD (900d7eb) with `git archive`, copied it to `/tmp` there, and ran
   `cargo test -p game-sim --test platforms --test hash --test vu0_pcsx2` and
   `cargo test -p kit-oracle --test pcsx2_flags`. The results: platforms 5/5 ok (simulation hash, PS2
   arithmetic bits, game libm bits, plus the two source-scan tests), hash 11/11 ok, vu0_pcsx2 4/4 ok,
   pcsx2_flags 3/3 ok. The values pinned on x86-64 come out the same on real arm64 hardware. Afterwards I
   deleted the copy on the Mac.
2. **PS2 hardware (T2): merged into check 4.** It is the same check. No machine here reaches a PS2: none is
   listed in ACCESS.md, the ssh config or `agent-runner hosts`.
3. **ps2-oracle's VU0: done, nothing to compare.** ps2-oracle v0.1.8 (the tag the kit pins) gets its VU0 MAC
   and status flags from `ps2_float::vu::Flags` (`src/vu0.rs`, `src/ee.rs` in the cargo checkout 72cff8e). That is
   the same code F3's flags come from, so this check would compare the code with itself. Both paths were
   already checked against PCSX2: game-sim's `tests/vu0_pcsx2.rs` covers ps2-float and kit-oracle's
   `tests/pcsx2_flags.rs` (T9) covers the oracle. Both pass here and on arm64.
4. **Real PS2 console: kept, the one check left.** PCSX2 never sets O or U (it rounds by chopping and flushes
   to zero), so only a console can settle them. I reworded it as one step a person can take: run the
   `research/pcsx2_flags.py` test program on a PS2 and compare it with the oracle.

## How the list was changed

The runner has no command to drop a single by-hand check, so I rewrote `by-hand.json` by hand, as T6 did. A copy of
the old file is in the session scratchpad. It is not kept in the repo.

## Not verified

- The real-PS2 check: no PS2 can be reached from this machine or from any host it can reach. It stays on the list for a person.
- arm64 Linux on real hardware: the arm64 run was on macOS. The A3 check asked for real arm64 hardware, and
  the CPU's float instructions are the same on macOS and Linux.
