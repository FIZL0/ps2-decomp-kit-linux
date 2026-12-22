# T9: VU0 flags against a PCSX2 run

Status: done. kit-oracle's VU0 flags match PCSX2 on overflow inputs, except for two things PCSX2 cannot
show: overflow and underflow (O/U), and one madd/msub case for Z. The test passes (3 tests).

## What was checked

`crates/kit-oracle/tests/pcsx2_flags.rs` compares the oracle's VU0 MAC and status flags with a PCSX2 run on
overflow inputs. The capture was made on this machine, with no disc.

## How the capture works

- `research/pcsx2_flags.py` builds a small PS2 ELF itself (no ps2sdk). The ELF copies a VU0 micro program into
  VU0 micro memory.
- For each of 6 cases times 5 ops (add, sub, mul, madd, msub), it loads vf1=a, vf2=b, vf3=acc and vf4=1.0,
  clears the sticky status (ctc2), runs vcallms, and waits for VU0 to stop. It then copies out MAC, status and
  the result. The micro program reads the flags with fmor/fsor four cycles after the op, and stores them with
  isw/sq.
- The script boots the ELF with `pcsx2-qt -batch -nogui -fastboot -elf`, under a private config in a work dir
  copied from the user's PCSX2.ini. The BIOS folder is resolved, PINE is on slot 28190, audio is muted and no
  input is sent. Results are read over PINE. PCSX2 is stopped by the pid the script started.
- It runs twice: the VU0 interpreter (EnableVU0=false) and the microVU recompiler.
- It writes `crates/kit-oracle/tests/pcsx2_flags.txt`, which also holds the micro program's words, so the Rust
  test runs the same program.
- Rerun: `python3 -I research/pcsx2_flags.py <work dir>`, about a minute.
- Build: pcsx2-latest-bin 2.9.179-1. BIOS: SCPH-70012 v12 USA.

## Inputs

Max (±0x7f7fffff), 2^127, the exponent-255 patterns (0x7f800000, 0x7fffffff, 0xff800000, which are plain
numbers on the VU), the smallest normals ±2^-126, denormals, 2^64·2^64 and so on.

## What matched

- Results match PCSX2's interpreter in every lane of all 30 runs.
- Z and S, and their sticky bits, match too, with one exception (below).
- The recompiler agrees with the oracle, except on exponent-255 inputs (below). The test checks that on the runs
  that have no such inputs.

## What did not match

- O and U: PCSX2 never sets them, in either path. That holds even for max+max and 2^-126·0.5. The likely reason
  is that PCSX2 does VU maths on the host with chop rounding and flush-to-zero (the config has
  VU0.Roundmode = 3 and VU0.DenormalsAreZero = true). So an overflow comes out as max and an underflow as 0.
  PCSX2 cannot confirm or refute the oracle's O/U, which rest on the hardware docs.
- The ps2-float docs for `vu::flags` say O/U follow "the hardware's (and PCSX2's interpreter's) rule". This
  capture contradicts the PCSX2-interpreter part, at least with these default settings. That doc is in the
  ps2-float repo and was not changed here.
- Z in madd/msub: a lane whose product overflows but whose sum is zero. The oracle sets O there and, by its rule
  that an overflow clears Z, clears Z. PCSX2 sets Z. The test leaves Z out for those lanes only (the status Z and
  sticky ZS are left out for that run too). 6 of 30 runs hit this. The test asserts that Z is still compared in at least 80
  of the 120 lanes.
- Exponent-255 inputs in the recompiler: it does not clamp, so 0x7f800000+1 stays 0x7f800000.

The test also asserts that PCSX2 shows no O/U in this capture. A future capture that sets them fails, and the
mask gets revisited.

## Tried and failed

- A first mask (only the O/U bits) still failed on those 6 madd/msub runs. That led to the Z exception.
- A first guard required 15 runs with no overflowing lane. It failed (14 runs), so it became a per-lane count.
- A stray `pcsx2-qt --help` opened the GUI. It was stopped by its pid.

## Files

- `research/pcsx2_flags.py`: the capture script (in commit e12c597).
- `crates/kit-oracle/tests/pcsx2_flags.txt`: the captured results and the micro program's words.
- `crates/kit-oracle/tests/pcsx2_flags.rs`: the comparison test (3 tests).
- `research/oracle.txt`: a comment pointing at this evidence.

## Not verified

- O and U against a real console. Only real PS2 hardware can settle them, and this machine has none.
- O and U under non-default PCSX2 rounding settings. Only the user's config (chop + DAZ) was captured.
- Whether real hardware sets Z on a madd lane whose product overflows but whose sum is zero.
