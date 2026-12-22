//! VU0's MAC and status flags, the oracle's against PCSX2's, on overflow and underflow inputs.
//!
//! `pcsx2_flags.txt` beside this file was captured by `research/pcsx2_flags.py`: a small PS2 program (no game
//! disc) that loads `vf1 = a`, `vf2 = b`, `vf3 = acc`, `vf4 = 1.0`, runs a VU0 micro program with `vcallms` and
//! copies out the MAC flags, the status flags and the result that program stored to VU0 data memory. It ran
//! twice, under PCSX2's VU0 interpreter (`int`) and its recompiler (`rec`). The file holds the micro program's
//! words too, so this test runs exactly the program PCSX2 ran.
//!
//! What the capture showed:
//!
//! * **Results, `Z`, `S` and their sticky bits match** the interpreter in every lane, these overflow inputs
//!   included. That is what [`compare_with_the_vu0_interpreter`] proves. One exception follows from the
//!   next point: a `vmadd`/`vmsub` lane whose product overflows but whose sum is zero is `Z` in PCSX2. The
//!   oracle sets `O` there, and an overflow clears `Z`, so that lane's `Z` is not compared.
//! * **PCSX2 never sets `O` or `U`**, in either path: it does VU maths on the host with chop rounding and
//!   flush-to-zero (`VU0.Roundmode = 3`, `VU0.DenormalsAreZero`), so `max + max` comes out as `max`, not as
//!   an overflow, and `2^-126 * 0.5` comes out as `0`, not as an underflow. The oracle sets them as the
//!   hardware is documented to. So PCSX2 cannot confirm or refute the oracle's `O`/`U`. A real console can,
//!   and this test only records the gap: it masks `O`/`U` out before comparing, and fails if a new capture
//!   shows PCSX2 setting them, which would make the mask wrong.
//! * The recompiler differs from the interpreter on inputs with exponent 255 (it does not clamp them, so
//!   `0x7f800000 + 1` stays `0x7f800000`). The oracle follows the interpreter, which treats such inputs as the
//!   VU does: as numbers. [`the_recompiler_agrees_except_on_exponent_255_inputs`] checks that the
//!   recompiler matches the oracle in every other case.

use kit_oracle::Ee;

const FIXTURE: &str = include_str!("pcsx2_flags.txt");

/// The MAC bits for `O` (12–15) and `U` (8–11) in every lane.
const MAC_OU: u32 = 0xff00;
/// The status bits for `U`, `O` and their sticky copies `US`, `OS`.
const STATUS_OU: u32 = 0x000c | 0x0300;

struct Run {
    op: String,
    case: usize,
    a: [u32; 4],
    b: [u32; 4],
    acc: [u32; 4],
    /// (mac, status, result) under PCSX2's interpreter, then its recompiler
    int: (u32, u32, [u32; 4]),
    rec: (u32, u32, [u32; 4]),
}

fn hex(s: &str) -> Vec<u32> {
    s.split_whitespace().map(|w| u32::from_str_radix(w, 16).expect("hex word")).collect()
}

fn four(s: &str) -> [u32; 4] {
    hex(s).try_into().expect("four lanes")
}

fn flags(s: &str) -> (u32, u32, [u32; 4]) {
    let v = hex(s);
    assert_eq!(v.len(), 6, "mac status x y z w: {s}");
    (v[0], v[1], [v[2], v[3], v[4], v[5]])
}

/// (op → (start pair, micro words), runs)
fn fixture() -> (Vec<(String, u32, Vec<u32>)>, Vec<Run>) {
    let (mut micro, mut runs) = (Vec::new(), Vec::new());
    for line in FIXTURE.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let parts: Vec<&str> = line.split('|').collect();
        let head: Vec<&str> = parts[0].split_whitespace().collect();
        if head[0] == "micro" {
            micro.push((head[1].to_string(), head[2].parse().unwrap(), hex(parts[1])));
            continue;
        }
        assert_eq!(parts.len(), 6, "row: {line}");
        runs.push(Run {
            op: head[0].to_string(),
            case: head[1].parse().unwrap(),
            a: four(parts[1]),
            b: four(parts[2]),
            acc: four(parts[3]),
            int: flags(parts[4]),
            rec: flags(parts[5]),
        });
    }
    assert_eq!(micro.len(), 5, "one micro routine per op");
    assert_eq!(runs.len(), 30, "rows in the capture");
    (micro, runs)
}

/// The oracle's (mac, status, result) for one run: the same micro program, the same registers.
fn oracle(micro: &[(String, u32, Vec<u32>)], r: &Run) -> (u32, u32, [u32; 4]) {
    let (_, start, words) = micro.iter().find(|m| m.0 == r.op).expect("routine for the op");
    let mut ee = Ee::bare(2 << 20);
    let at = *start as usize * 8;
    for (k, w) in words.iter().enumerate() {
        ee.vu0_micro[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
    }
    for (reg, v) in [(1, r.a), (2, r.b), (3, r.acc), (4, [0x3f80_0000; 4])] {
        ee.vf[reg] = v.map(f32::from_bits);
    }
    ee.vu0_run(*start, 1000);
    let word = |off: usize| u32::from_le_bytes(ee.vu0_data[off..off + 4].try_into().unwrap());
    (word(0x80), word(0x90), [word(0xa0), word(0xa4), word(0xa8), word(0xac)])
}

/// The lanes whose `Z` PCSX2 cannot speak for: in `vmadd`/`vmsub`, the lanes the oracle overflowed *and*
/// whose result is zero. A product can overflow while the sum is zero; an overflow clears `Z`, and PCSX2, with
/// no overflow, calls that lane zero. (Everywhere else an overflowed result is `±max`, not zero, so `Z` is 0
/// in both and is compared.) The mask is in MAC order: `x` is bit 3, `w` bit 0.
fn z_unknown(op: &str, o: (u32, u32, [u32; 4])) -> u32 {
    if !matches!(op, "madd" | "msub") {
        return 0;
    }
    (0..4).filter(|&k| o.0 >> (15 - k) & 1 != 0 && o.2[k] & 0x7fff_ffff == 0).map(|k| 8 >> k).sum()
}

/// The (mac, status) bits PCSX2 can speak for: everything but `O` and `U`, and the [`z_unknown`] lanes' `Z`.
/// When some lane's `Z` is unknown, the status `Z` and its sticky `ZS` are left out too.
fn comparable(op: &str, o: (u32, u32, [u32; 4])) -> (u32, u32) {
    let z = z_unknown(op, o);
    let status_z = if z != 0 { 0x0001 | 0x0040 } else { 0 };
    (!(MAC_OU | z), !(STATUS_OU | status_z))
}

/// `o` and `p` agree on the result and on every flag PCSX2 can speak for.
fn agree(op: &str, o: (u32, u32, [u32; 4]), p: (u32, u32, [u32; 4])) -> bool {
    let (mac, status) = comparable(op, o);
    o.2 == p.2 && o.0 & mac == p.0 & mac && o.1 & status == p.1 & status
}

fn show(f: (u32, u32, [u32; 4])) -> String {
    format!("mac {:04x} status {:04x} result {:08x?}", f.0, f.1, f.2)
}

#[test]
fn compare_with_the_vu0_interpreter() {
    let (micro, runs) = fixture();
    let mut bad = Vec::new();
    let (mut ou, mut full) = (0, 0);
    for r in &runs {
        let o = oracle(&micro, r);
        if o.0 & MAC_OU != 0 {
            ou += 1;
        }
        full += 4 - z_unknown(&r.op, o).count_ones();
        if !agree(&r.op, o, r.int) {
            bad.push(format!("{} case {} a {:08x?} b {:08x?} acc {:08x?}\n  oracle {}\n  pcsx2  {}",
                             r.op, r.case, r.a, r.b, r.acc, show(o), show(r.int)));
        }
    }
    assert!(bad.is_empty(), "{} of {} runs differ from PCSX2's VU0 interpreter:\n{}", bad.len(), runs.len(),
            bad.join("\n"));
    // The inputs are meant to overflow and underflow: if the oracle set no O or U, they do not test the mask.
    assert!(ou >= 10, "only {ou} runs set O or U in the oracle: the cases no longer reach the edges");
    // ...and most lanes still compare Z, so the overflow exception is not hiding the Z flag.
    assert!(full >= 80, "only {full} of {} lanes compare Z", 4 * runs.len());
}

#[test]
fn pcsx2_sets_no_overflow_or_underflow_flags() {
    // The mask in compare_with_the_vu0_interpreter is only honest while this holds: if a new capture
    // shows PCSX2 setting O or U, compare them instead of masking them.
    for r in fixture().1 {
        for (path, f) in [("interpreter", r.int), ("recompiler", r.rec)] {
            assert_eq!((f.0 & MAC_OU, f.1 & STATUS_OU), (0, 0),
                       "PCSX2's {path} set O/U on {} case {}: {}", r.op, r.case, show(f));
        }
    }
}

#[test]
fn the_recompiler_agrees_except_on_exponent_255_inputs() {
    let (micro, runs) = fixture();
    let huge = |v: [u32; 4]| v.iter().any(|x| x >> 23 & 0xff == 0xff);
    let mut checked = 0;
    for r in runs.iter().filter(|r| !huge(r.a) && !huge(r.b) && !(huge(r.acc) && matches!(r.op.as_str(), "madd" | "msub"))) {
        let o = oracle(&micro, r);
        assert!(agree(&r.op, o, r.rec), "{} case {} against PCSX2's recompiler\n  oracle {}\n  pcsx2  {}", r.op, r.case,
                show(o), show(r.rec));
        checked += 1;
    }
    assert!(checked >= 10, "only {checked} runs without exponent-255 inputs");
}
