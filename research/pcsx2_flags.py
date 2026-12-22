#!/usr/bin/env python3
"""Capture VU0's MAC and status flags from PCSX2 on overflow (and underflow) inputs.

Writes the table `crates/kit-oracle/tests/pcsx2_flags.txt`, which `tests/pcsx2_flags.rs` replays through
the oracle and compares. No game disc: the program is a tiny PS2 ELF this script assembles itself, run with
`pcsx2-qt -elf`, and the results are read back over PINE.

What the ELF does, once per (case, op):
  * loads vf1 = a, vf2 = b, vf3 = acc, vf4 = 1.0 with `lqc2`, and clears the sticky status bits (`ctc2`);
  * `vcallms` a micro program (same words the Rust test runs):
        [mula.xyzw ACC, vf3, vf4]   (madd/msub only; nop otherwise)
        4 nops
        OP.xyzw vf5, vf1, vf2       (add, sub, mul, madd, msub)
        4 nops                      (flags land 4 cycles later)
        fmor vi1, vi0               (vi1 = MAC)
        fsor vi2, 0                 (vi2 = status)
        isw.x vi1, 8(vi0) ; isw.x vi2, 9(vi0) ; sq.xyzw vf5, 10(vi0)
  * waits for VU0 to stop (VPU-STAT bit 0) and copies MAC, status and vf5 out of VU0 data memory to RAM.

Run twice, once with PCSX2's VU0 interpreter and once with its recompiler (microVU). ps2-float's vu::flags
docs expected them to differ on O and U; in the capture neither sets O or U (chop rounding and flush-to-zero),
and they differ only on inputs with exponent 255, which the recompiler does not clamp. Usage:

    python3 -I research/pcsx2_flags.py <work dir>      # writes the fixture beside the Rust test

The work dir gets the ELF and a private PCSX2 config (copied from ~/.config/PCSX2/inis/PCSX2.ini, PINE on a
slot of its own), so neither the user's emulator nor the kit's copies are touched.
"""

import os
import socket
import struct
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
FIXTURE = REPO / 'crates' / 'kit-oracle' / 'tests' / 'pcsx2_flags.txt'
PINE_SLOT = 28190

# --- the cases: four lanes each, as raw bits (a, b, acc) ---------------------------------------------

MAX, NMAX = 0x7f7fffff, 0xff7fffff
ONE, TWO, HALF = 0x3f800000, 0x40000000, 0x3f000000
P127 = 0x7f000000              # 2^127
INF, NAN, NINF = 0x7f800000, 0x7fffffff, 0xff800000   # on the VU: ordinary numbers, 2^128 and up
TINY, NTINY = 0x00800000, 0x80800000                   # +-2^-126, the smallest normal
P64 = 0x5f800000               # 2^64

CASES = [
    # (a lanes, b lanes, acc lanes)
    ([MAX, NMAX, MAX, ONE], [MAX, NMAX, NMAX, TWO], [MAX, NMAX, ONE, 0]),
    ([P127, MAX, INF, NAN], [P127, 0x73000000, ONE, NAN], [NMAX, MAX, NMAX, ONE]),
    ([TINY, TINY, 0x00c00000, 0x00000001], [HALF, TINY, NTINY, ONE], [0, NTINY, TINY, 0x80000000]),
    ([TWO, NMAX, INF, P64], [MAX, TWO, INF, P64], [ONE, MAX, NINF, NMAX]),
    ([P64, 0x7effffff, NINF, 0x3fc00000], [0x5f000000, 0x7effffff, TWO, MAX], [MAX, 0, ONE, NMAX]),
    ([ONE, 0x80000000, HALF, TWO], [ONE, 0, NTINY, 0xc0000000], [0x7f000000, 0xff000000, 0, ONE]),
]
OPS = ['add', 'sub', 'mul', 'madd', 'msub']

# --- VU0 micro code (keep in step with pcsx2_flags.rs) ------------------------------------------------

EBIT = 1 << 30
XYZW, XD = 15, 8
UP_FUN = {'add': 0x28, 'sub': 0x2c, 'mul': 0x2a, 'madd': 0x29, 'msub': 0x2d}


def up(fun, dest, fd, fs, ft):
    return dest << 21 | ft << 16 | fs << 11 | fd << 6 | fun


def ups(op, dest, ft, fs):
    return dest << 21 | ft << 16 | fs << 11 | (op >> 2) << 6 | 0x3c | op & 3


UNOP = ups(0x2f, 0, 0, 0)
LNOP = 0x40 << 25 | (0x30 >> 2) << 6 | 0x3c                     # move.0 vf0, vf0
MULA = ups(0x2a, XYZW, 4, 3)                                       # mula.xyzw ACC, vf3, vf4
FMOR_VI1 = 0x1b << 25 | 1 << 16 | 0 << 11                          # fmor vi1, vi0
FSOR_VI2 = 0x17 << 25 | 2 << 16                                    # fsor vi2, 0
ISW_VI1 = 0x05 << 25 | XD << 21 | 1 << 16 | 0 << 11 | 8            # isw.x vi1, 8(vi0)
ISW_VI2 = 0x05 << 25 | XD << 21 | 2 << 16 | 0 << 11 | 9            # isw.x vi2, 9(vi0)
SQ_VF5 = 0x01 << 25 | XYZW << 21 | 0 << 16 | 5 << 11 | 10          # sq.xyzw vf5, 10(vi0)
ROUTINE = 16                     # pairs per op's routine; op k starts at pair 16*k


def routine(op):
    acc = op in ('madd', 'msub')
    pairs = [(MULA if acc else UNOP, LNOP)] + [(UNOP, LNOP)] * 4
    pairs += [(up(UP_FUN[op], XYZW, 5, 1, 2), LNOP)] + [(UNOP, LNOP)] * 4
    pairs += [(UNOP, FMOR_VI1), (UNOP, FSOR_VI2), (UNOP, ISW_VI1), (UNOP, ISW_VI2), (UNOP | EBIT, SQ_VF5),
              (UNOP, LNOP)]
    assert len(pairs) == ROUTINE
    return pairs


def micro_words():
    words = []
    for op in OPS:
        for u, l in routine(op):
            words += [l, u]          # lower word first in memory
    return words


# --- an EE assembler, just enough ---------------------------------------------------------------------

T0, T1, T2, T3, S0, S1 = 8, 9, 10, 11, 16, 17
CODE, MICRO_SRC, CASES_AT, OUT = 0x00100000, 0x00104000, 0x00106000, 0x00200000
MARK = OUT - 16
VU0_MICRO, VU0_DATA = 0x11000000, 0x11004000
MAGIC = 0x464c4147


def i(op, rs, rt, imm):
    return op << 26 | rs << 21 | rt << 16 | imm & 0xffff


def lui(rt, imm): return i(0x0f, 0, rt, imm)
def ori(rt, rs, imm): return i(0x0d, rs, rt, imm)
def addiu(rt, rs, imm): return i(0x09, rs, rt, imm)
def andi(rt, rs, imm): return i(0x0c, rs, rt, imm)
def lw(rt, off, base): return i(0x23, base, rt, off)
def sw(rt, off, base): return i(0x2b, base, rt, off)
def lqc2(vf, off, base): return i(0x36, base, vf, off)
def bne(rs, rt, off): return i(0x05, rs, rt, off)
def ctc2(rt, rd): return 0x12 << 26 | 0x06 << 21 | rt << 16 | rd << 11
def cfc2(rt, rd): return 0x12 << 26 | 0x02 << 21 | rt << 16 | rd << 11
def vcallms(pair): return 0x12 << 26 | 1 << 25 | (pair & 0x7fff) << 6 | 0x38
def j(addr): return 0x02 << 26 | (addr >> 2) & 0x3ffffff


NOP = 0
SYNC = 0x0000000f


def li(r, v):
    return [lui(r, v >> 16), ori(r, r, v & 0xffff)]


def program():
    c = []
    c += li(T0, MARK) + [sw(0, 0, T0), sw(0, 4, T0)]
    # copy the micro program into VU0 micro memory
    words = micro_words()
    c += li(T0, MICRO_SRC) + li(T1, VU0_MICRO) + li(T2, len(words))
    loop = len(c)
    c += [lw(T3, 0, T0), sw(T3, 0, T1), addiu(T0, T0, 4), addiu(T1, T1, 4), addiu(T2, T2, -1)]
    c += [bne(T2, 0, loop - (len(c) + 1)), NOP, SYNC]
    c += li(S1, VU0_DATA)
    n = 0
    for k, _ in enumerate(CASES):
        c += li(S0, CASES_AT + 64 * k)
        c += [lqc2(1, 0, S0), lqc2(2, 16, S0), lqc2(3, 32, S0), lqc2(4, 48, S0)]
        for o, _ in enumerate(OPS):
            c += li(T3, 0xdeadbeef) + [sw(T3, 0x80 + 4 * w, S1) for w in range(12) if w % 4 == 0 or w >= 8]
            c += [ctc2(0, 16), vcallms(ROUTINE * o), NOP]
            wait = len(c)
            c += [cfc2(T0, 29), andi(T0, T0, 1)]
            c += [bne(T0, 0, wait - (len(c) + 1)), NOP]
            c += li(T1, OUT + 32 * n)
            for src, dst in [(0x80, 0), (0x90, 4), (0xa0, 16), (0xa4, 20), (0xa8, 24), (0xac, 28)]:
                c += [lw(T2, src, S1), sw(T2, dst, T1)]
            n += 1
    c += li(T0, MARK) + li(T1, n) + [sw(T1, 4, T0)] + li(T1, MAGIC) + [SYNC, sw(T1, 0, T0)]
    end = CODE + 4 * len(c)
    c += [j(end), NOP]
    assert CODE + 4 * len(c) <= MICRO_SRC
    return c


def elf():
    image = bytearray(CASES_AT + 64 * len(CASES) - CODE)
    for k, w in enumerate(program()):
        struct.pack_into('<I', image, 4 * k, w)
    for k, w in enumerate(micro_words()):
        struct.pack_into('<I', image, MICRO_SRC - CODE + 4 * k, w)
    for k, (a, b, acc) in enumerate(CASES):
        struct.pack_into('<16I', image, CASES_AT - CODE + 64 * k, *a, *b, *acc, *[ONE] * 4)
    off = 0x1000
    eh = struct.pack('<4sBBBB8xHHIIIIIHHHHHH', b'\x7fELF', 1, 1, 1, 0, 2, 8, 1, CODE, 52, 0, 0x20924001,
                     52, 32, 1, 40, 0, 0)
    ph = struct.pack('<8I', 1, off, CODE, CODE, len(image), len(image), 7, 0x10)
    return eh + ph + bytes(off - len(eh) - len(ph)) + bytes(image)


# --- PCSX2 and PINE -------------------------------------------------------------------------------------

def set_ini(text, section, key, value):
    lines, out, cur, done = text.splitlines(), [], None, False
    for ln in lines:
        s = ln.strip()
        if s.startswith('[') and s.endswith(']'):
            if cur == section and not done:
                out.append(f'{key} = {value}')
                done = True
            cur = s[1:-1]
        elif cur == section and s.split('=')[0].strip() == key:
            out.append(f'{key} = {value}')
            done = True
            continue
        out.append(ln)
    if not done:
        if cur != section:
            out.append(f'[{section}]')
        out.append(f'{key} = {value}')
    return '\n'.join(out) + '\n'


def config(work, vu0_rec):
    home = work / ('cfg-rec' if vu0_rec else 'cfg-int')
    ini = home / 'PCSX2' / 'inis' / 'PCSX2.ini'
    ini.parent.mkdir(parents=True, exist_ok=True)
    src = Path.home() / '.config' / 'PCSX2' / 'inis' / 'PCSX2.ini'
    text = src.read_text()
    bios = src.parent.parent / 'bios'
    for ln in text.splitlines():
        if ln.strip().startswith('Bios ='):
            # relative folders are relative to PCSX2's data root (the dir holding inis/)
            bios = (src.parent.parent / ln.split('=', 1)[1].strip()).resolve()
            break
    for section, key, value in [
        ('Folders', 'Bios', str(bios)),
        ('EmuCore', 'EnablePINE', 'true'),
        ('EmuCore', 'PINESlot', str(PINE_SLOT)),
        ('EmuCore/CPU/Recompiler', 'EnableVU0', 'true' if vu0_rec else 'false'),
        ('EmuCore', 'EnableFastBoot', 'true'),
        ('UI', 'ConfirmShutdown', 'false'),
        ('UI', 'StartPaused', 'false'),
        ('UI', 'SetupWizardIncomplete', 'false'),
        ('SPU2/Output', 'OutputMuted', 'true'),
        ('InputSources', 'Keyboard', 'false'),
        ('InputSources', 'SDL', 'false'),
    ]:
        text = set_ini(text, section, key, value)
    ini.write_text(text)
    return home, bios


def pine_read32(sock, addr):
    sock.sendall(struct.pack('<IBI', 9, 0x02, addr))
    head = b''
    while len(head) < 5:
        head += sock.recv(5 - len(head))
    size, res = struct.unpack('<IB', head)
    body = b''
    while len(body) < size - 5:
        body += sock.recv(size - 5 - len(body))
    if res != 0:
        raise RuntimeError(f'PINE read of {addr:#x} refused')
    return struct.unpack('<I', body)[0]


def capture(work, elf_path, vu0_rec):
    home, bios = config(work, vu0_rec)
    sock_path = Path(os.environ.get('XDG_RUNTIME_DIR', '/tmp')) / f'pcsx2.sock.{PINE_SLOT}'
    env = dict(os.environ, XDG_CONFIG_HOME=str(home))
    log = open(work / ('pcsx2-rec.log' if vu0_rec else 'pcsx2-int.log'), 'w')
    proc = subprocess.Popen(['pcsx2-qt', '-batch', '-nogui', '-fastboot', '-elf', str(elf_path)],
                            env=env, stdout=log, stderr=subprocess.STDOUT)
    try:
        deadline = time.time() + 90
        sock = None
        while time.time() < deadline:
            if proc.poll() is not None:
                raise SystemExit(f'pcsx2-qt exited ({proc.returncode}); see {log.name}')
            try:
                if sock is None:
                    sock = socket.socket(socket.AF_UNIX)
                    sock.settimeout(5)
                    sock.connect(str(sock_path))
                if pine_read32(sock, MARK) == MAGIC:
                    break
            except (OSError, RuntimeError):
                if sock is not None:
                    sock.close()
                sock = None
            time.sleep(0.5)
        else:
            raise SystemExit(f'no results within 90 s (BIOS {bios}); see {log.name}')
        n = pine_read32(sock, MARK + 4)
        rows = []
        for k in range(n):
            w = [pine_read32(sock, OUT + 32 * k + 4 * x) for x in range(8)]
            rows.append((w[0], w[1], w[4:8]))
        sock.close()
        return rows
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        log.close()


def version():
    out = subprocess.run(['pacman', '-Q', 'pcsx2'], capture_output=True, text=True)
    return out.stdout.strip() or 'pcsx2-qt (version unknown)'


def main():
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    elf_path = work / 'vu0flags.elf'
    elf_path.write_bytes(elf())
    interp = capture(work, elf_path, vu0_rec=False)
    rec = capture(work, elf_path, vu0_rec=True)
    assert len(interp) == len(rec) == len(CASES) * len(OPS), (len(interp), len(rec))
    lines = [
        '# VU0 MAC and status flags captured from PCSX2 by research/pcsx2_flags.py (do not edit by hand).',
        f'# {version()}, BIOS from the PCSX2 config; `int` = VU0 interpreter, `rec` = microVU recompiler.',
        '# micro <op> <start pair> | <the routine: lower, upper word per pair, as in micro memory>',
        '# op case | a(x y z w) | b | acc | int: mac status result(x y z w) | rec: mac status result',
    ]
    for o, op in enumerate(OPS):
        words = [w for u, l in routine(op) for w in (l, u)]
        lines.append(f'micro {op} {ROUTINE * o} | ' + ' '.join(f'{w:08x}' for w in words))
    n = 0
    for k, (a, b, acc) in enumerate(CASES):
        for op in OPS:
            (im, ist, ir), (rm, rst, rr) = interp[n], rec[n]
            hx = lambda v: ' '.join(f'{x:08x}' for x in v)
            lines.append(f'{op} {k} | {hx(a)} | {hx(b)} | {hx(acc)} | {im:04x} {ist:04x} {hx(ir)} | '
                         f'{rm:04x} {rst:04x} {hx(rr)}')
            n += 1
    FIXTURE.write_text('\n'.join(lines) + '\n')
    print(f'wrote {FIXTURE} ({n} rows)')


if __name__ == '__main__':
    main()
