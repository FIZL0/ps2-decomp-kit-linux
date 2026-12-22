//! ps2-float's VU0 macro ops and flags against PCSX2: 10,880 inputs over 17 op cases, run in PCSX2 2.9's
//! recompilers (`rec`, its default) and its interpreters (`interp`).
//!
//! The fixture is the output of `research/vu0_pcsx2_probe.py`, a small EE program that runs each op in
//! PCSX2 and reads back the result, the MAC, status and clip flags and Q. Each test starts from the
//! flags PCSX2 had just before the op (recorded with it), so a difference is the op's own.
//!
//! What the runs showed, and what the tests below hold PCSX2 to:
//!
//! - Results: the interpreter gives ps2-float's result vector and clip flags bit for bit in every
//!   test, and its Q too except vrsqrt by a zero divisor (below). The recompiler does as well, except
//!   where an operand has exponent 255 (NaN/Inf bit patterns), which it does not clamp. Those tests
//!   are skipped whole in rec, for any lane of vf1..vf3, read or not, so about 10% of rec's tests.
//! - vmax, vmini, vabs, vmr32 and the clip flags match in both runs in every test.
//! - **PCSX2 never sets O or U** (MAC bits 8-15, status O, U, OS, US) in either run, where ps2-float
//!   does. The host FPU flushes underflow to 0 and clamps overflow to the largest float, and PCSX2
//!   flags only Z and S from that. So the tests compare MAC and status with O and U taken out.
//! - Then the flags match, except for these PCSX2 quirks (each pinned by [`expected`]):
//!   - rec: no flags are compared where an operand has exponent 255 (see above).
//!   - both: a lane ps2-float flags O for (the result clamped to ±max, or a ±max product cancelled to
//!     0) gets the Z and S of the result written, as no O is set.
//!   - interp, vopmula + vopmsub.xyz: the unwritten w lane gets Z in MAC (and Z, ZS in status).
//!   - rec, vopmula + vopmsub: the sticky status bits of vopmula are lost (the recompiler drops the
//!     flags of an op whose flags the next op overwrites).
//!   - interp, vsqrt of -0 (or a negative denormal, which reads as -0): no I flag (rec sets it, like
//!     ps2-float).
//!   - vrsqrt by a zero divisor: rec sets D but not I when the numerator is not zero; interp sets D,
//!     and I too only for 0/0, and its Q takes the sign of numerator xor divisor (±0 for 0/0, else
//!     ±max), where ps2-float gives I for 0/0 and ±max with the numerator's sign.

use ps2_float::vu::{self, Dest, Field, Flags, Vf};

const FIXTURE: &[u8] = include_bytes!("fixtures/vu0_pcsx2.vu0p");
const CASES: usize = 17;
const NAMES: [&str; CASES] = [
    "vadd", "vsub", "vmul", "vmadd", "vmsub", "vadd.xz", "vmuly.xyw", "vmsubw", "vopmula+vopmsub", "vmax",
    "vmini", "vabs", "vmr32", "vdiv", "vsqrt", "vrsqrt", "vclipw x2",
];
/// The FMAC cases (0..=8) and the Q cases.
const FMAC: std::ops::RangeInclusive<usize> = 0..=8;
const VDIV: usize = 13;
const VSQRT: usize = 14;
const VRSQRT: usize = 15;
const OPM: usize = 8;

/// MAC bits PCSX2 never sets: U (8-11) and O (12-15).
const MAC_OU: u32 = 0xff00;
/// Status bits PCSX2 never sets: U, O, US, OS.
const STATUS_OU: u32 = 0x00c | 0x300;
const I_IS: u32 = 0x010 | 0x400;
const D_DS: u32 = 0x020 | 0x800;
const STICKY: u32 = 0xfc0;

/// What one PCSX2 run gave for one test.
#[derive(Clone, Copy, Debug)]
struct Out {
    vf4: [u32; 4],
    status_before: u32,
    mac_before: u32,
    status: u32,
    mac: u32,
    clip: u32,
    q: u32,
    q_vec: u32,
}

struct Record {
    case: usize,
    a: [u32; 4],
    b: [u32; 4],
    c: [u32; 4],
    rec: Out,
    interp: Out,
}

fn words(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect()
}

fn out(w: &[u32]) -> Out {
    Out {
        vf4: [w[0], w[1], w[2], w[3]],
        status_before: w[4],
        mac_before: w[5],
        status: w[6],
        mac: w[7],
        clip: w[8],
        q: w[9],
        q_vec: w[10],
    }
}

fn records() -> Vec<Record> {
    assert_eq!(&FIXTURE[..4], b"VU0P", "not the probe's fixture");
    let head = words(&FIXTURE[4..16]);
    assert_eq!(head[0], 1, "fixture version");
    let n = head[1] as usize;
    let body = &FIXTURE[16..];
    assert_eq!(body.len(), n * 160);
    body.chunks_exact(160)
        .map(|r| {
            let w = words(r);
            Record {
                case: w[0] as usize,
                a: [w[4], w[5], w[6], w[7]],
                b: [w[8], w[9], w[10], w[11]],
                c: [w[12], w[13], w[14], w[15]],
                rec: out(&w[16..28]),
                interp: out(&w[28..40]),
            }
        })
        .collect()
}

fn raw(b: [u32; 4]) -> Vf {
    Vf(b.map(f32::from_bits))
}

fn e255(x: u32) -> bool {
    x & 0x7f80_0000 == 0x7f80_0000
}

/// A VU operand that reads as zero (denormals read as zero).
fn zero(x: u32) -> bool {
    x & 0x7f80_0000 == 0
}

fn any_e255(r: &Record) -> bool {
    r.a.iter().chain(&r.b).chain(&r.c).any(|&x| e255(x))
}

/// What ps2-float gives for one test, from the flags PCSX2 had before it: (vf4, MAC, status, clip, Q).
/// `None` in a place is a register the op does not touch.
#[derive(Clone, Copy, Debug)]
struct Model {
    vf4: [u32; 4],
    mac: u32,
    status: u32,
    clip: Option<u32>,
    q: Option<u32>,
}

/// ps2-float's answer. `drop_opmula_flags`: run case 8's vopmula on flags that are thrown away.
fn model(r: &Record, before: &Out, drop_opmula_flags: bool) -> Model {
    let (a, b, c) = (raw(r.a), raw(r.b), raw(r.c));
    let mut f = Flags { mac: before.mac_before as u16, status: before.status_before as u16, clip: 0 };
    // vmulaw.xyzw ACC, vf3, vf0w ran before the flags were read: its flags are in `before`
    let acc = Vf(c.0.map(|x| vu::mul(x, 1.0)));
    let (mut vf4, mut clip, mut q) = (c, None, None);
    match r.case {
        0 => vf4 = f.add(Dest::XYZW, a, b),
        1 => vf4 = f.sub(Dest::XYZW, a, b),
        2 => vf4 = f.mul(Dest::XYZW, a, b),
        3 => vf4 = f.madd(Dest::XYZW, acc, a, b),
        4 => vf4 = f.msub(Dest::XYZW, acc, a, b),
        5 => vf4 = c.merge(Dest::XZ, f.add(Dest::XZ, a, b)),
        6 => vf4 = c.merge(Dest(0b1101), f.mul(Dest(0b1101), a, b.bc(Field::Y))),
        7 => vf4 = f.msub(Dest::XYZW, acc, a, b.bc(Field::W)),
        8 => {
            let acc = if drop_opmula_flags { Flags::default().opmula(a, b) } else { f.opmula(a, b) };
            vf4 = c.merge(Dest::XYZ, f.opmsub(acc, b, a));
        }
        9 => vf4 = a.max(b),
        10 => vf4 = a.mini(b),
        11 => vf4 = a.abs(),
        12 => vf4 = a.mr32(),
        13 => q = Some(f.div(a.x(), b.y()).to_bits()),
        14 => q = Some(f.sqrt(b.z()).to_bits()),
        15 => q = Some(f.rsqrt(a.w(), b.x()).to_bits()),
        16 => {
            f.clipw(a, b.w());
            f.clipw(c, a.w());
            clip = Some(f.clip);
        }
        _ => unreachable!(),
    }
    Model { vf4: vf4.to_bits(), mac: f.mac as u32, status: f.status as u32, clip, q }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Run {
    Rec,
    Interp,
}

/// Which PCSX2 quirk's condition held for a test (counted, so a quirk whose condition never holds
/// fails the test; the count is of tests it applied to, not of tests whose expected value it changed).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Quirk {
    RecE255,
    OverflowLaneFlags,
    InterpOpmW,
    RecOpmSticky,
    InterpSqrtNeg0,
    RecRsqrtZero,
    InterpRsqrtZero,
}

/// What PCSX2 is expected to give. `None` fields are not compared.
struct Expected {
    vf4: Option<[u32; 4]>,
    mac: Option<u32>,
    status: Option<u32>,
    clip: Option<u32>,
    q: Option<u32>,
    quirk: Option<Quirk>,
}

/// ps2-float's MAC and status with O and U taken out, and each lane ps2-float flags O for given the Z
/// and S of the result it wrote (the clamped ±max, or 0 when that cancels): PCSX2's flags. Also says
/// whether any lane changed.
fn flags_from_overflowed_lanes(m: &Model) -> (u32, u32, bool) {
    let mut mac = m.mac & !MAC_OU;
    let mut changed = false;
    for lane in 0..4 {
        let bit = 1 << (3 - lane);
        if m.mac & (bit << 12) == 0 {
            continue;
        }
        let v = m.vf4[lane];
        let z = if v & 0x7fff_ffff == 0 { bit } else { 0 };
        let s = if v >> 31 == 1 { bit << 4 } else { 0 };
        let new = (mac & !(bit | bit << 4)) | z | s;
        changed |= new != mac;
        mac = new;
    }
    let mut status = m.status & !STATUS_OU;
    if changed {
        let (z, s) = (u32::from(mac & 0xf != 0), u32::from(mac & 0xf0 != 0));
        status = (status & !0x3) | z | s << 1 | z << 6 | s << 7;
    }
    (mac, status, changed)
}

fn expected(r: &Record, run: Run) -> Expected {
    let o = match run {
        Run::Rec => &r.rec,
        Run::Interp => &r.interp,
    };
    let opm_dropped = run == Run::Rec && r.case == OPM;
    let m = model(r, o, opm_dropped);
    let (mac, status, overflowed) = flags_from_overflowed_lanes(&m);
    let mut e = Expected {
        vf4: Some(m.vf4),
        mac: Some(mac),
        status: Some(status),
        clip: m.clip,
        q: m.q,
        quirk: if opm_dropped {
            Some(Quirk::RecOpmSticky)
        } else if overflowed {
            Some(Quirk::OverflowLaneFlags)
        } else {
            None
        },
    };
    let fmac_or_q = FMAC.contains(&r.case) || (VDIV..=VRSQRT).contains(&r.case);
    let (n, d) = (r.a[3], r.b[0]);
    match run {
        Run::Rec if fmac_or_q && any_e255(r) => {
            e = Expected { vf4: None, mac: None, status: None, clip: None, q: None, quirk: Some(Quirk::RecE255) };
        }
        Run::Interp if r.case == OPM => {
            e.mac = e.mac.map(|x| x | 0x1);
            e.status = e.status.map(|x| x | 0x41);
            e.quirk = Some(Quirk::InterpOpmW);
        }
        Run::Interp if r.case == VSQRT && zero(r.b[2]) && r.b[2] >> 31 == 1 => {
            e.status = e.status.map(|x| (x & !I_IS) | (o.status_before & 0x400));
            e.quirk = Some(Quirk::InterpSqrtNeg0);
        }
        Run::Rec if r.case == VRSQRT && zero(d) && !zero(n) => {
            e.status = e.status.map(|x| (x & !I_IS) | (o.status_before & 0x400));
            e.quirk = Some(Quirk::RecRsqrtZero);
        }
        Run::Interp if r.case == VRSQRT && zero(d) => {
            let flags = if zero(n) { I_IS | D_DS } else { D_DS };
            let sign = (n ^ d) & 0x8000_0000;
            e.status = e.status.map(|x| (x & !(I_IS | D_DS)) | (o.status_before & STICKY) | flags);
            e.q = Some(sign | if zero(n) { 0 } else { 0x7f7f_ffff });
            e.quirk = Some(Quirk::InterpRsqrtZero);
        }
        _ => {}
    }
    e
}

/// Checks one run against [`expected`]; returns how often each quirk applied.
fn check(run: Run) -> Vec<(Quirk, usize)> {
    let mut used: Vec<(Quirk, usize)> = Vec::new();
    let mut bad = Vec::new();
    let all = records();
    assert_eq!(all.len(), 10_880);
    for r in &all {
        let o = match run {
            Run::Rec => &r.rec,
            Run::Interp => &r.interp,
        };
        let e = expected(r, run);
        if let Some(q) = e.quirk {
            match used.iter_mut().find(|(k, _)| *k == q) {
                Some((_, n)) => *n += 1,
                None => used.push((q, 1)),
            }
        }
        let wrong = e.vf4.is_some_and(|v| v != o.vf4)
            || e.mac.is_some_and(|v| v != o.mac)
            || e.status.is_some_and(|v| v != o.status)
            || e.clip.is_some_and(|v| v != o.clip)
            || e.q.is_some_and(|v| v != o.q || v != o.q_vec);
        if wrong {
            bad.push(format!(
                "{} a={:08x?} b={:08x?} c={:08x?}: pcsx2 vf4={:08x?} mac={:04x} st={:03x}->{:03x} clip={:06x} \
                 q={:08x}/{:08x}; expected vf4={:08x?} mac={:04x?} st={:03x?} clip={:06x?} q={:08x?}",
                NAMES[r.case], r.a, r.b, r.c, o.vf4, o.mac, o.status_before, o.status, o.clip, o.q, o.q_vec,
                e.vf4, e.mac, e.status, e.clip, e.q,
            ));
        }
    }
    assert!(bad.is_empty(), "{run:?}: {} tests differ, first:\n{}", bad.len(), bad[..bad.len().min(8)].join("\n"));
    used
}

#[test]
fn rec_matches_ps2_float_but_for_its_quirks() {
    let used = check(Run::Rec);
    println!("rec quirks used: {used:?}");
    for q in [Quirk::RecE255, Quirk::RecOpmSticky, Quirk::RecRsqrtZero] {
        assert!(used.iter().any(|(k, n)| *k == q && *n > 0), "{q:?} never applied");
    }
}

#[test]
fn interp_matches_ps2_float_but_for_its_quirks() {
    let used = check(Run::Interp);
    println!("interp quirks used: {used:?}");
    for q in [Quirk::OverflowLaneFlags, Quirk::InterpOpmW, Quirk::InterpSqrtNeg0, Quirk::InterpRsqrtZero] {
        assert!(used.iter().any(|(k, n)| *k == q && *n > 0), "{q:?} never applied");
    }
}

/// The interpreter's results, Q and clip flags are ps2-float's in every test, quirks or not
/// (bar vrsqrt's Q by a zero divisor).
#[test]
fn interp_results_are_ps2_float_exactly() {
    for r in &records() {
        let m = model(r, &r.interp, false);
        assert_eq!(r.interp.vf4, m.vf4, "{} a={:08x?} b={:08x?} c={:08x?}", NAMES[r.case], r.a, r.b, r.c);
        if let Some(c) = m.clip {
            assert_eq!(r.interp.clip, c);
        }
        if let Some(q) = m.q {
            if !(r.case == VRSQRT && zero(r.b[0])) {
                assert_eq!(r.interp.q, q, "{} a={:08x?} b={:08x?}", NAMES[r.case], r.a, r.b);
            }
        }
    }
}

/// PCSX2 sets O and U in neither run, while ps2-float sets them in many of these tests.
#[test]
fn pcsx2_never_sets_overflow_or_underflow() {
    let mut model_sets = 0;
    for r in &records() {
        for o in [&r.rec, &r.interp] {
            assert_eq!(o.mac & MAC_OU, 0, "{} mac {:04x}", NAMES[r.case], o.mac);
            assert_eq!(o.status & STATUS_OU, 0, "{} status {:03x}", NAMES[r.case], o.status);
        }
        if model(r, &r.interp, false).mac & MAC_OU != 0 {
            model_sets += 1;
        }
    }
    assert!(model_sets > 100, "ps2-float set O/U in only {model_sets} tests");
}
