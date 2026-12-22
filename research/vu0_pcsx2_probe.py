#!/usr/bin/env python3
"""VU0 macro mode in PCSX2: run the ops ps2-float models, over 10,880 inputs, and pin what PCSX2 gives.

A tiny EE program (built here with llvm-mc and ld.lld, no PS2 toolchain) loads three vectors per test
into vf1..vf3, runs one VU0 macro op (COP2), and stores the result with the MAC, status and clip flags
(`cfc2` of vi17, vi16 and vi18) and Q, read both ways. It prints its whole result table as hex lines on
the EE's serial port, which PCSX2 echoes to stdout as its EE console.

The program runs twice, in PCSX2 builds' two VU0 paths:

* `rec`: the recompilers (EE rec, microVU macro mode): what PCSX2 runs by default, so what a capture of
  a game shows;
* `interp`: the interpreters (EE and VU0): PCSX2's VUops.cpp and VUflags.cpp. (They set no O or U
  flags either: see the test's notes.)

Both runs go in `crates/game-sim/tests/fixtures/vu0_pcsx2.vu0p` (not `.bin`: the repo ignores `*.bin`
so that no disc or BIOS image is committed), beside the inputs, and
`crates/game-sim/tests/vu0_pcsx2.rs` compares ps2-float's `vu::Flags` ops against them. Rerun this only
to regenerate the fixture (another PCSX2 version, more cases):

    python3 research/vu0_pcsx2_probe.py            # writes the fixture
    python3 research/vu0_pcsx2_probe.py --keep DIR # also keeps the ELF, the logs and the PCSX2 data dir

Needs: PCSX2 (pcsx2-qt), a BIOS image in PCSX2's BIOS folder, llvm-mc and ld.lld, and sway (its headless
backend is the display PCSX2's window opens on, so nothing appears on the desktop). PCSX2 runs with a data
directory of its own (`-datapath`), so the user's PCSX2 settings are neither read nor changed.

Nothing here comes from a game: the program, its inputs and its outputs are ours and the emulator's.
"""

from __future__ import annotations

import argparse
import os
import random
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / 'crates/game-sim/tests/fixtures/vu0_pcsx2.vu0p'
PER_CASE = 640
SEED = 0x56_0F_1A_65

# ---- COP2 encodings (EE macro mode) -------------------------------------------------------------------

X, Y, Z, W = 8, 4, 2, 1
XYZ, XYZW = X | Y | Z, X | Y | Z | W


def special1(func: int, dest: int, ft: int, fs: int, fd: int) -> int:
    """`vadd`, `vmul`, `vmax`… : COP2, CO=1, dest, ft, fs, fd, function."""
    return 0x12 << 26 | 1 << 25 | dest << 21 | ft << 16 | fs << 11 | fd << 6 | func


def special2(idx: int, dest: int, ft: int, fs: int) -> int:
    """`vmula`, `vabs`, `vdiv`… : the 0x3c..0x3f functions, the op index split over bits 10:6 and 1:0."""
    return 0x12 << 26 | 1 << 25 | dest << 21 | ft << 16 | fs << 11 | (idx >> 2) << 6 | 0x3C | idx & 3


def lqc2(ft: int, off: int, base: int) -> int:
    return 0x36 << 26 | base << 21 | ft << 16 | off & 0xFFFF


def sqc2(ft: int, off: int, base: int) -> int:
    return 0x3E << 26 | base << 21 | ft << 16 | off & 0xFFFF


def cfc2(rt: int, vi: int) -> int:
    return 0x12 << 26 | 0x02 << 21 | rt << 16 | vi << 11


def ctc2(rt: int, vi: int) -> int:
    return 0x12 << 26 | 0x06 << 21 | rt << 16 | vi << 11


def vmulaw(dest, fs, ft):       # ACC = fs * ft.w
    return special2(0x1B, dest, ft, fs)


VWAITQ = special2(0x3B, 0, 0, 0)
VMULQ_W_VF5_VF0 = special1(0x1C, W, 0, 0, 5)      # vf5.w = vf0.w (1.0) * Q: Q, exactly, in a vector
ACC_IS_VF3 = vmulaw(XYZW, 3, 0)                     # ACC = vf3 * 1.0

# (name, the words before the flags are read back ("pre"), the op's words). Inputs: vf1 = a, vf2 = b,
# vf3 = c; vf4 (the destination) starts as c too, so a masked op leaves c in its other lanes.
CASES: list[tuple[str, list[int], list[int]]] = [
    ('vadd.xyzw vf4, vf1, vf2', [], [special1(0x28, XYZW, 2, 1, 4)]),
    ('vsub.xyzw vf4, vf1, vf2', [], [special1(0x2C, XYZW, 2, 1, 4)]),
    ('vmul.xyzw vf4, vf1, vf2', [], [special1(0x2A, XYZW, 2, 1, 4)]),
    ('vmadd.xyzw vf4, vf1, vf2 (ACC = vf3)', [ACC_IS_VF3], [special1(0x29, XYZW, 2, 1, 4)]),
    ('vmsub.xyzw vf4, vf1, vf2 (ACC = vf3)', [ACC_IS_VF3], [special1(0x2D, XYZW, 2, 1, 4)]),
    ('vadd.xz vf4, vf1, vf2', [], [special1(0x28, X | Z, 2, 1, 4)]),
    ('vmuly.xyw vf4, vf1, vf2y', [], [special1(0x19, X | Y | W, 2, 1, 4)]),
    ('vmsubw.xyzw vf4, vf1, vf2w (ACC = vf3)', [ACC_IS_VF3], [special1(0x0F, XYZW, 2, 1, 4)]),
    ('vopmula.xyz ACC, vf1, vf2; vopmsub.xyz vf4, vf2, vf1', [],
     [special2(0x2E, XYZ, 2, 1), special1(0x2E, XYZ, 1, 2, 4)]),
    ('vmax.xyzw vf4, vf1, vf2', [], [special1(0x2B, XYZW, 2, 1, 4)]),
    ('vmini.xyzw vf4, vf1, vf2', [], [special1(0x2F, XYZW, 2, 1, 4)]),
    ('vabs.xyzw vf4, vf1', [], [special2(0x1D, XYZW, 4, 1)]),
    ('vmr32.xyzw vf4, vf1', [], [special2(0x31, XYZW, 4, 1)]),
    # vdiv Q, fs.fsf, ft.ftf: the dest field holds ftf (bits 24:23) and fsf (22:21)
    ('vdiv Q, vf1x, vf2y', [], [special2(0x38, 1 << 2 | 0, 2, 1), VWAITQ]),
    ('vsqrt Q, vf2z', [], [special2(0x39, 2 << 2, 2, 0), VWAITQ]),
    ('vrsqrt Q, vf1w, vf2x', [], [special2(0x3A, 0 << 2 | 3, 2, 1), VWAITQ]),
    ('vclipw.xyz vf1, vf2w; vclipw.xyz vf3, vf1w', [],
     [special2(0x1F, XYZ, 2, 1), special2(0x1F, XYZ, 1, 3)]),
]

# ---- the inputs ---------------------------------------------------------------------------------------


def f32_bits(sign: int, exp: int, mant: int) -> int:
    return (sign & 1) << 31 | (exp & 0xFF) << 23 | mant & 0x7FFFFF


def one_lane(r: random.Random) -> int:
    """A lane value, weighted to the edges where the flags are decided."""
    k = r.random()
    s = r.getrandbits(1)
    if k < 0.20:
        return r.getrandbits(32)                                     # anything: Inf/NaN patterns, denormals
    if k < 0.40:
        return f32_bits(s, r.randint(100, 154), r.getrandbits(23))   # ordinary magnitudes
    if k < 0.52:
        return f32_bits(s, r.randint(240, 255), r.getrandbits(23))   # near the top, and exponent 255
    if k < 0.64:
        return f32_bits(s, r.randint(0, 14), r.getrandbits(23))      # near the bottom, denormals
    if k < 0.72:
        return s << 31                                               # +0 and -0
    if k < 0.84:
        return struct.unpack('<I', struct.pack('<f', r.choice([1, 2, 0.5, 3, 4, 0.25, 1.5])))[0] ^ s << 31
    return f32_bits(s, r.randint(1, 254), r.getrandbits(23))         # any normal


def related(r: random.Random, a: int) -> int:
    """A lane for b given a: equal, opposite, a neighbour of either, or a scale of a that over- or
    underflows when multiplied."""
    k = r.random()
    if k < 0.25:
        return a ^ 0x8000_0000                                       # a + b cancels exactly
    if k < 0.45:
        return (a ^ 0x8000_0000) + r.choice([-2, -1, 1, 2]) & 0xFFFF_FFFF   # nearly cancels: tiny result
    if k < 0.60:
        return a
    e = (a >> 23 & 0xFF)
    if k < 0.80:
        return f32_bits(r.getrandbits(1), max(1, min(254, 254 - e + r.randint(126, 132))), r.getrandbits(23))
    return f32_bits(r.getrandbits(1), max(1, min(254, 254 - e + r.randint(-4, 4) - 127 + 1)), r.getrandbits(23))


def vector(r: random.Random) -> list[int]:
    return [one_lane(r) for _ in range(4)]


def inputs(case: int, r: random.Random) -> list[tuple[list[int], list[int], list[int]]]:
    out = []
    for _ in range(PER_CASE):
        a, c = vector(r), vector(r)
        b = [related(r, x) if r.random() < 0.4 else one_lane(r) for x in a]
        if case == 6:                         # the broadcast lane sometimes relates to each of a's lanes
            b[1] = related(r, a[r.randrange(4)]) if r.random() < 0.4 else b[1]
        if case == 7:
            b[3] = related(r, a[r.randrange(4)]) if r.random() < 0.4 else b[3]
        if case in (13, 14, 15) and r.random() < 0.3:  # divisors and roots: zeros of both signs, often
            b = [x & 0x8000_0000 if r.random() < 0.5 else x for x in b]
        if case in (13, 15) and r.random() < 0.3:      # and 0/0
            a = [x & 0x8000_0000 for x in a]
        if case == 16 and r.random() < 0.3:            # w near the components
            b[3] = r.choice(a[:3]) ^ (r.getrandbits(1) << 31)
            a[3] = r.choice(c[:3]) ^ (r.getrandbits(1) << 31)
        out.append((a, b, c))
    return out


# ---- the program --------------------------------------------------------------------------------------

REC_IN, REC_OUT = 48, 48           # bytes per test in, and out
A0, A1, A2, A3, T0, T1, T2, T3, T4, T5, T6, T9, S0 = 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 25, 16


def assembly(tests: list[list[tuple[list[int], list[int], list[int]]]]) -> str:
    """The probe program: one loop per case, then the dump of the whole result table."""
    w = lambda x: f'\t.word 0x{x:08x}'
    lines = ['\t.set noreorder', '\t.text', '\t.globl _start', '_start:',
             '\tla $s0, scratch']
    for k, (name, pre, op) in enumerate(CASES):
        lines += [f'# case {k}: {name}',
                  f'\tla $a0, in{k}', f'\tla $a1, out{k}', f'\tli $t9, {len(tests[k])}', f'loop{k}:',
                  w(lqc2(1, 0, A0)), w(lqc2(2, 16, A0)), w(lqc2(3, 32, A0)), w(lqc2(4, 32, A0))]
        lines += [w(x) for x in pre]
        lines += [w(ctc2(0, 16)), w(ctc2(0, 18)),
                  w(cfc2(T0, 16)), '\tsw $t0, 16($a1)', w(cfc2(T0, 17)), '\tsw $t0, 20($a1)']
        lines += [w(x) for x in op]
        lines += [w(sqc2(4, 0, A1)),
                  w(cfc2(T0, 16)), '\tsw $t0, 24($a1)', w(cfc2(T0, 17)), '\tsw $t0, 28($a1)',
                  w(cfc2(T0, 18)), '\tsw $t0, 32($a1)', w(cfc2(T0, 22)), '\tsw $t0, 36($a1)',
                  w(VMULQ_W_VF5_VF0), w(sqc2(5, 0, S0)), '\tlw $t0, 12($s0)', '\tsw $t0, 40($a1)',
                  '\tsw $zero, 44($a1)',
                  f'\taddiu $a0, $a0, {REC_IN}', '\taddiu $t9, $t9, -1',
                  f'\tbnez $t9, loop{k}', f'\taddiu $a1, $a1, {REC_OUT}']
    lines += ['# the dump: "VU0P " and one result record in hex per line, then "VU0P END"',
              '\tla $a2, out0', '\tla $a3, out_end', '\tlui $t0, 0x1000', '\tori $t0, $t0, 0xf180',
              'rec:']
    lines += [f'\tli $t1, {ord(ch)}\n\tsb $t1, 0($t0)' for ch in 'VU0P ']
    lines += [f'\tli $t4, {REC_OUT // 4}',
              'word:', '\tlw $t2, 0($a2)', '\tli $t5, 8',
              'nib:', '\tsrl $t3, $t2, 28', '\tsll $t2, $t2, 4', '\tsltiu $t6, $t3, 10',
              '\tbnez $t6, 1f', '\taddiu $t3, $t3, 48', '\taddiu $t3, $t3, 39',
              '1:\tsb $t3, 0($t0)', '\taddiu $t5, $t5, -1', '\tbnez $t5, nib', '\tnop',
              '\taddiu $t4, $t4, -1', '\tbnez $t4, word', '\taddiu $a2, $a2, 4',
              '\tli $t1, 10', '\tsb $t1, 0($t0)', '\tbne $a2, $a3, rec', '\tnop']
    lines += [f'\tli $t1, {ord(ch)}\n\tsb $t1, 0($t0)' for ch in 'VU0P END\n']
    lines += ['hang:\tb hang', '\tnop', '', '\t.data', '\t.align 4']
    for k, ts in enumerate(tests):
        lines.append(f'in{k}:')
        for a, b, c in ts:
            lines.append('\t.word ' + ', '.join(f'0x{x:08x}' for x in a + b + c))
    lines += ['\t.bss', '\t.align 4', 'scratch:\t.space 16']
    for k, ts in enumerate(tests):
        lines += [f'out{k}:\t.space {len(ts) * REC_OUT}']
    lines += ['out_end:', '']
    return '\n'.join(lines)


LINKER_SCRIPT = """ENTRY(_start)
PHDRS { all PT_LOAD; }
SECTIONS {
  . = 0x00100000;
  .text : { *(.text) } :all
  .data : ALIGN(16) { *(.data) } :all
  .bss : ALIGN(16) { *(.bss) } :all
  /DISCARD/ : { *(.MIPS.abiflags) *(.reginfo) *(.pdr) *(.comment) *(.gnu.attributes) }
}
"""


def build(work: Path, tests) -> Path:
    """The ELF: one PT_LOAD at 0x100000 (no headers loaded below it, where the EE kernel lives)."""
    (work / 'probe.s').write_text(assembly(tests))
    (work / 'probe.ld').write_text(LINKER_SCRIPT)
    subprocess.run(['llvm-mc', '-triple=mipsel-unknown-none', '-mcpu=mips3', '-filetype=obj',
                    str(work / 'probe.s'), '-o', str(work / 'probe.o')], check=True)
    subprocess.run(['ld.lld', '-m', 'elf32ltsmip', '-T', str(work / 'probe.ld'), '--no-rosegment',
                    str(work / 'probe.o'), '-o', str(work / 'probe.elf')], check=True)
    return work / 'probe.elf'


# ---- running it ---------------------------------------------------------------------------------------

def bios() -> Path:
    sys.path.insert(0, str(ROOT))
    from ps2kit import emu
    files = emu.bios_files()
    if not files:
        sys.exit(f'no BIOS image in PCSX2\'s BIOS folder ({emu.bios_dir()})')
    return files[0]


def ini(rom: Path, rec: bool) -> str:
    on = 'true' if rec else 'false'
    return f"""[UI]
SettingsVersion = 1
ConfirmShutdown = false
StartPaused = false
PauseOnFocusLoss = false
StartFullscreen = false
SetupWizardIncomplete = false
InhibitScreensaver = false

[Folders]
Bios = {rom.parent}

[Filenames]
BIOS = {rom.name}

[EmuCore]
EnableFastBoot = true
EnablePINE = false
EnableDiscordPresence = false

[EmuCore/CPU/Recompiler]
EnableEE = {on}
EnableVU0 = {on}
EnableVU1 = true

[SPU2/Output]
Backend = Null

[Logging]
EnableSystemConsole = true
EnableFileLogging = false
EnableTimestamps = false
EnableEEConsole = true
EnableIOPConsole = false
EnableVerbose = false

[Achievements]
Enabled = false
"""


class Display:
    """A headless sway: a Wayland display of our own for PCSX2's window, ended with the run."""

    def __init__(self, work: Path):
        self.work = work
        sock = work / 'sway.socket'
        (work / 'sway.conf').write_text(f'exec sh -c \'echo "$WAYLAND_DISPLAY" > {sock}\'\n')
        env = dict(os.environ, WLR_BACKENDS='headless', WLR_RENDERER='gles2', WLR_LIBINPUT_NO_DEVICES='1')
        env.pop('WAYLAND_DISPLAY', None)
        env.pop('DISPLAY', None)
        self.log = open(work / 'sway.log', 'w')
        self.proc = subprocess.Popen(['sway', '-c', str(work / 'sway.conf')], env=env, stdout=self.log,
                                     stderr=subprocess.STDOUT, start_new_session=True)
        deadline = time.monotonic() + 15
        while not (sock.exists() and sock.read_text().strip()):
            if self.proc.poll() is not None or time.monotonic() > deadline:
                self.close()
                sys.exit(f'sway did not come up (log {work / "sway.log"})')
            time.sleep(0.1)
        self.name = sock.read_text().strip()

    def close(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        self.log.close()


def run(elf: Path, work: Path, display: Display, rom: Path, rec: bool, count: int) -> list[bytes]:
    """One PCSX2 run of the probe: its result records, in order."""
    mode = 'rec' if rec else 'interp'
    data = work / f'data-{mode}'
    (data / 'PCSX2/inis').mkdir(parents=True, exist_ok=True)
    (data / 'PCSX2/inis/PCSX2.ini').write_text(ini(rom, rec))
    env = dict(os.environ, WAYLAND_DISPLAY=display.name, QT_QPA_PLATFORM='wayland')
    env.pop('DISPLAY', None)
    log = work / f'pcsx2-{mode}.log'
    out = open(log, 'wb')
    p = subprocess.Popen(['pcsx2-qt', '-datapath', str(data), '-nogui', '-batch', '-fastboot',
                          '-earlyconsolelog', '-elf', str(elf)], env=env, stdout=out,
                         stderr=subprocess.STDOUT, start_new_session=True)
    deadline = time.monotonic() + 180
    try:
        while True:
            text = log.read_bytes()
            if b'VU0P END' in text:
                break
            if p.poll() is not None:
                sys.exit(f'PCSX2 ({mode}) ended before the probe finished: {log}')
            if time.monotonic() > deadline:
                sys.exit(f'PCSX2 ({mode}) did not finish the probe in 180 s: {log}')
            time.sleep(0.5)
    finally:
        if p.poll() is None:
            p.send_signal(signal.SIGTERM)
            try:
                p.wait(15)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
        out.close()
    recs = []
    for line in log.read_bytes().decode('latin-1').splitlines():
        i = line.find('VU0P ')
        if i < 0 or line[i:].startswith('VU0P END'):
            continue
        hexs = line[i + 5:].strip()
        words = [int(hexs[j:j + 8], 16) for j in range(0, len(hexs), 8)]
        recs.append(struct.pack(f'<{len(words)}I', *words))
    if len(recs) != count or any(len(r) != REC_OUT for r in recs):
        sys.exit(f'PCSX2 ({mode}) printed {len(recs)} records, expected {count}: {log}')
    return recs


# ---- the fixture --------------------------------------------------------------------------------------
# "VU0P", version 1, the number of records, PER_CASE; then per record: case (u32), 3 zero u32, a, b, c
# (3 x 4 u32), then the rec run's and the interp run's outputs, each 12 u32:
#   result vector (4), status before, MAC before, status, MAC, clip, Q (cfc2 vi22), Q (as vf5.w), 0.

def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    ap.add_argument('--keep', type=Path, help='keep the ELF, the logs and the data dirs here')
    ap.add_argument('--out', type=Path, default=FIXTURE)
    args = ap.parse_args()
    for tool in ('pcsx2-qt', 'llvm-mc', 'ld.lld', 'sway'):
        if not shutil.which(tool):
            sys.exit(f'{tool} is not installed')
    r = random.Random(SEED)
    tests = [inputs(k, r) for k in range(len(CASES))]
    count = sum(len(t) for t in tests)
    work = args.keep or Path(tempfile.mkdtemp(prefix='vu0-pcsx2-'))
    work.mkdir(parents=True, exist_ok=True)
    rom = bios()
    elf = build(work, tests)
    display = Display(work)
    try:
        runs = [run(elf, work, display, rom, rec, count) for rec in (True, False)]
    finally:
        display.close()
    blob = bytearray(b'VU0P' + struct.pack('<III', 1, count, PER_CASE))
    i = 0
    for k, ts in enumerate(tests):
        for a, b, c in ts:
            blob += struct.pack('<4I', k, 0, 0, 0) + struct.pack('<12I', *(a + b + c))
            blob += runs[0][i] + runs[1][i]
            i += 1
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_bytes(bytes(blob))
    print(f'{count} records from PCSX2 (rec and interp) -> {args.out}')
    if not args.keep:
        shutil.rmtree(work)


if __name__ == '__main__':
    main()
