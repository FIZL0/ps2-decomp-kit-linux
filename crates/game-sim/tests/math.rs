//! The matrix and quaternion helpers, proved against their instruction sequences.
//!
//! Each helper in `game_sim::math` says which VU0 or FPU instructions it follows. Here those sequences are
//! hand-assembled (libvu0's for the matrices and vectors, the module's own for the quaternions), run on
//! the oracle's EE interpreter, and compared bit for bit with the Rust over ten thousand generated inputs
//! each — which proves the *order of operations*, the part a port gets wrong. The arithmetic of each op is
//! ps2-float's, proved in its own tests.
//!
//! Nothing here needs a disc: the code is assembled in the test.

use game_sim::math::{self, Matrix, Quat};
use kit_oracle::Ee;
use ps2_float::{F, Field, Vf};

// --- a tiny assembler for the instructions the routines use ------------------------------------------

const A0: u32 = 4;
const A1: u32 = 5;
const A2: u32 = 6;
const T0: u32 = 8;
const T1: u32 = 9;
const JR_RA: u32 = 0x03e0_0008;
const NOP: u32 = 0;

// destination masks (x is the high bit) and broadcast lanes
const X: u32 = 8;
const W: u32 = 1;
const XYZ: u32 = 14;
const XYZW: u32 = 15;
const BX: u32 = 0;
const BY: u32 = 1;
const BZ: u32 = 2;
const BW: u32 = 3;

fn mem(op: u32, rt: u32, off: u32, base: u32) -> u32 {
    op << 26 | base << 21 | rt << 16 | (off & 0xffff)
}
fn lqc2(vt: u32, off: u32, base: u32) -> u32 {
    mem(0x36, vt, off, base)
}
fn sqc2(vt: u32, off: u32, base: u32) -> u32 {
    mem(0x3e, vt, off, base)
}
fn lw(rt: u32, off: u32, base: u32) -> u32 {
    mem(0x23, rt, off, base)
}
fn sw(rt: u32, off: u32, base: u32) -> u32 {
    mem(0x2b, rt, off, base)
}
fn lwc1(ft: u32, off: u32, base: u32) -> u32 {
    mem(0x31, ft, off, base)
}
fn swc1(ft: u32, off: u32, base: u32) -> u32 {
    mem(0x39, ft, off, base)
}
fn lui(rt: u32, imm: u32) -> u32 {
    0x0f << 26 | rt << 16 | imm
}

/// A VU0 macro op with a destination register: `op.dest fd, fs, ft`.
fn vop(dest: u32, fd: u32, fs: u32, ft: u32, funct: u32) -> u32 {
    0x12 << 26 | 1 << 25 | dest << 21 | ft << 16 | fs << 11 | fd << 6 | funct
}
/// A VU0 macro op from the "special" group (accumulator targets, moves, the divider).
fn vspecial(dest: u32, fs: u32, ft: u32, op: u32) -> u32 {
    0x12 << 26 | 1 << 25 | dest << 21 | ft << 16 | fs << 11 | (op >> 2) << 6 | 0x3c | (op & 3)
}
fn vadd_bc(dest: u32, fd: u32, fs: u32, ft: u32, bc: u32) -> u32 {
    vop(dest, fd, fs, ft, bc)
}
fn vmadd_bc(dest: u32, fd: u32, fs: u32, ft: u32, bc: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x08 | bc)
}
fn vmsub_bc(dest: u32, fd: u32, fs: u32, ft: u32, bc: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x0c | bc)
}
fn vmul_bc(dest: u32, fd: u32, fs: u32, ft: u32, bc: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x18 | bc)
}
fn vmulq(dest: u32, fd: u32, fs: u32) -> u32 {
    vop(dest, fd, fs, 0, 0x1c)
}
fn vaddq(dest: u32, fd: u32, fs: u32) -> u32 {
    vop(dest, fd, fs, 0, 0x20)
}
fn vadd(dest: u32, fd: u32, fs: u32, ft: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x28)
}
fn vmul(dest: u32, fd: u32, fs: u32, ft: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x2a)
}
fn vsub(dest: u32, fd: u32, fs: u32, ft: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x2c)
}
fn vopmsub(dest: u32, fd: u32, fs: u32, ft: u32) -> u32 {
    vop(dest, fd, fs, ft, 0x2e)
}
fn vmula_bc(dest: u32, fs: u32, ft: u32, bc: u32) -> u32 {
    vspecial(dest, fs, ft, 0x18 | bc)
}
fn vmadda_bc(dest: u32, fs: u32, ft: u32, bc: u32) -> u32 {
    vspecial(dest, fs, ft, 0x08 | bc)
}
fn vopmula(dest: u32, fs: u32, ft: u32) -> u32 {
    vspecial(dest, fs, ft, 0x2e)
}
/// `vmove.dest ft, fs`.
fn vmove(dest: u32, ft: u32, fs: u32) -> u32 {
    vspecial(dest, fs, ft, 0x30)
}
fn vdiv(fs: u32, fsf: u32, ft: u32, ftf: u32) -> u32 {
    vspecial(ftf << 2 | fsf, fs, ft, 0x38)
}
fn vsqrt(ft: u32, ftf: u32) -> u32 {
    vspecial(ftf << 2, 0, ft, 0x39)
}
fn vrsqrt(fs: u32, fsf: u32, ft: u32, ftf: u32) -> u32 {
    vspecial(ftf << 2 | fsf, fs, ft, 0x3a)
}
fn vwaitq() -> u32 {
    vspecial(0, 0, 0, 0x3b)
}
/// `add.s` / `sub.s` / `mul.s fd, fs, ft`.
fn fop(fd: u32, fs: u32, ft: u32, funct: u32) -> u32 {
    0x11 << 26 | 0x10 << 21 | ft << 16 | fs << 11 | fd << 6 | funct
}
fn fadd(fd: u32, fs: u32, ft: u32) -> u32 {
    fop(fd, fs, ft, 0)
}
fn fsub(fd: u32, fs: u32, ft: u32) -> u32 {
    fop(fd, fs, ft, 1)
}
fn fmul(fd: u32, fs: u32, ft: u32) -> u32 {
    fop(fd, fs, ft, 2)
}

// --- the routines ---------------------------------------------------------------------------------------
// Arguments: a0 = out, a1 = first input, a2 = second input, as libvu0's functions take them.

/// The four-instruction transform of vf8 by vf4..vf7 into vf9 (`sceVu0ApplyMatrix`'s core).
fn transform(dest: u32) -> [u32; 4] {
    [vmula_bc(dest, 4, 8, BX), vmadda_bc(dest, 5, 8, BY), vmadda_bc(dest, 6, 8, BZ), vmadd_bc(dest, 9, 7, 8, BW)]
}

fn load_matrix(base: u32) -> Vec<u32> {
    (0..4).map(|i| lqc2(4 + i, 16 * i, base)).collect()
}

fn apply_routine() -> Vec<u32> {
    let mut c = load_matrix(A1);
    c.push(lqc2(8, 0, A2));
    c.extend(transform(XYZW));
    c.extend([sqc2(9, 0, A0), JR_RA, NOP]);
    c
}

fn mul_routine() -> Vec<u32> {
    let mut c = load_matrix(A1);
    for i in 0..4 {
        c.push(lqc2(8, 16 * i, A2));
        c.extend(transform(XYZW));
        c.push(sqc2(9, 16 * i, A0));
    }
    c.extend([JR_RA, NOP]);
    c
}

fn translate_routine() -> Vec<u32> {
    let mut c = vec![lqc2(4, 0, A2), lqc2(5, 48, A1)];
    for i in 0..3 {
        c.extend([lqc2(6, 16 * i, A1), sqc2(6, 16 * i, A0)]);
    }
    c.extend([vadd(XYZ, 5, 5, 4), sqc2(5, 48, A0), JR_RA, NOP]);
    c
}

/// `sceVu0InversMatrix`. The original transposes with MMI pack instructions; plain word moves through a
/// scratch block do the same, since a move does not round.
fn inverse_routine() -> Vec<u32> {
    let mut c = vec![
        lui(T0, 3), // scratch at 0x30000
        lqc2(4, 48, A1),
        vmove(XYZW, 5, 4),
        vsub(XYZ, 4, 4, 4),
        vmove(XYZW, 9, 4),
        sqc2(4, 48, T0),
    ];
    for j in 0..3 {
        for i in 0..4 {
            let (base, off) = if i < 3 { (A1, 16 * i) } else { (T0, 48) };
            c.extend([lw(T1, off + 4 * j, base), sw(T1, 16 * j + 4 * i, T0)]);
        }
    }
    c.extend([lqc2(6, 0, T0), lqc2(7, 16, T0), lqc2(8, 32, T0)]);
    c.extend([vmula_bc(XYZ, 6, 5, BX), vmadda_bc(XYZ, 7, 5, BY), vmadd_bc(XYZ, 4, 8, 5, BZ), vsub(XYZ, 4, 9, 4)]);
    c.extend([sqc2(6, 0, A0), sqc2(7, 16, A0), sqc2(8, 32, A0), sqc2(4, 48, A0), JR_RA, NOP]);
    c
}

fn outer_routine() -> Vec<u32> {
    vec![
        lqc2(4, 0, A1),
        lqc2(5, 0, A2),
        vopmula(XYZ, 4, 5),
        vopmsub(XYZ, 6, 5, 4),
        vsub(W, 6, 6, 6),
        sqc2(6, 0, A0),
        JR_RA,
        NOP,
    ]
}

fn inner_routine() -> Vec<u32> {
    vec![
        lqc2(4, 0, A1),
        lqc2(5, 0, A2),
        vmul(XYZ, 5, 4, 5),
        vadd_bc(X, 5, 5, 5, BY),
        vadd_bc(X, 5, 5, 5, BZ),
        sqc2(5, 0, A0),
        JR_RA,
        NOP,
    ]
}

fn normalize_routine() -> Vec<u32> {
    vec![
        lqc2(4, 0, A1),
        vmul(XYZ, 5, 4, 4),
        vadd_bc(X, 5, 5, 5, BY),
        vadd_bc(X, 5, 5, 5, BZ),
        vsqrt(5, BX),
        vwaitq(),
        vaddq(X, 5, 0),
        vdiv(0, BW, 5, BX),
        vsub(XYZW, 6, 0, 0),
        vwaitq(),
        vmulq(XYZ, 6, 4),
        sqc2(6, 0, A0),
        JR_RA,
        NOP,
    ]
}

fn qmul_routine() -> Vec<u32> {
    vec![
        lqc2(4, 0, A1),
        lqc2(5, 0, A2),
        vopmula(XYZ, 4, 5),
        vopmsub(XYZ, 6, 5, 4),
        vmula_bc(XYZ, 4, 5, BW),
        vmadda_bc(XYZ, 5, 4, BW),
        vmadd_bc(XYZ, 7, 6, 0, BW),
        vmul(XYZ, 8, 4, 5),
        vadd_bc(X, 8, 8, 8, BY),
        vadd_bc(X, 8, 8, 8, BZ),
        vmula_bc(W, 4, 5, BW),
        vmsub_bc(W, 7, 0, 8, BX),
        sqc2(7, 0, A0),
        JR_RA,
        NOP,
    ]
}

fn qconj_routine() -> Vec<u32> {
    vec![lqc2(4, 0, A1), vsub(XYZ, 4, 0, 4), sqc2(4, 0, A0), JR_RA, NOP]
}

fn qnorm_routine() -> Vec<u32> {
    vec![
        lqc2(4, 0, A1),
        vmul(XYZW, 5, 4, 4),
        vadd_bc(X, 5, 5, 5, BY),
        vadd_bc(X, 5, 5, 5, BZ),
        vadd_bc(X, 5, 5, 5, BW),
        vrsqrt(0, BW, 5, BX),
        vwaitq(),
        vmulq(XYZW, 6, 4),
        sqc2(6, 0, A0),
        JR_RA,
        NOP,
    ]
}

/// The axis in a1, `(s, _, _, c)` in a2.
fn qaxis_routine() -> Vec<u32> {
    vec![lqc2(4, 0, A1), lqc2(5, 0, A2), vmul_bc(XYZ, 6, 4, 5, BX), vmove(W, 6, 5), sqc2(6, 0, A0), JR_RA, NOP]
}

/// The quaternion in a1, `(1.0, 0.0)` in a2; all on the FPU.
fn qmatrix_routine() -> Vec<u32> {
    let mut c = vec![lwc1(1, 0, A1), lwc1(2, 4, A1), lwc1(3, 8, A1), lwc1(4, 12, A1), lwc1(17, 0, A2), lwc1(18, 4, A2)];
    c.extend([fadd(5, 1, 1), fadd(6, 2, 2), fadd(7, 3, 3)]);
    c.extend([fmul(8, 1, 5), fmul(9, 1, 6), fmul(10, 1, 7), fmul(11, 2, 6), fmul(12, 2, 7), fmul(13, 3, 7)]);
    c.extend([fmul(14, 4, 5), fmul(15, 4, 6), fmul(16, 4, 7)]);
    // row 0
    c.extend([fadd(19, 11, 13), fsub(19, 17, 19), fadd(20, 9, 16), fsub(21, 10, 15)]);
    c.extend([swc1(19, 0, A0), swc1(20, 4, A0), swc1(21, 8, A0), swc1(18, 12, A0)]);
    // row 1
    c.extend([fsub(19, 9, 16), fadd(20, 8, 13), fsub(20, 17, 20), fadd(21, 12, 14)]);
    c.extend([swc1(19, 16, A0), swc1(20, 20, A0), swc1(21, 24, A0), swc1(18, 28, A0)]);
    // row 2
    c.extend([fadd(19, 10, 15), fsub(20, 12, 14), fadd(21, 8, 11), fsub(21, 17, 21)]);
    c.extend([swc1(19, 32, A0), swc1(20, 36, A0), swc1(21, 40, A0), swc1(18, 44, A0)]);
    // row 3
    c.extend([swc1(18, 48, A0), swc1(18, 52, A0), swc1(18, 56, A0), swc1(17, 60, A0), JR_RA, NOP]);
    c
}

// --- running them ---------------------------------------------------------------------------------------

const CODE: u32 = 0x1000;
const IN1: u32 = 0x10000;
const IN2: u32 = 0x10100;
const OUT: u32 = 0x20000;

/// One routine loaded into a machine of its own.
struct Routine(Ee);

impl Routine {
    fn new(code: &[u32]) -> Routine {
        let mut ee = Ee::bare(1 << 20);
        let bytes: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
        ee.load(CODE, &bytes);
        Routine(ee)
    }

    /// Write the inputs' bit patterns, call, and read `n` words of output.
    fn run(&mut self, in1: &[u32], in2: &[u32], n: u32) -> Vec<u32> {
        for (k, &v) in in1.iter().enumerate() {
            self.0.set_u32(IN1 + 4 * k as u32, v);
        }
        for (k, &v) in in2.iter().enumerate() {
            self.0.set_u32(IN2 + 4 * k as u32, v);
        }
        self.0.call(CODE, &[OUT as u64, IN1 as u64, IN2 as u64], &[], 10_000);
        (0..n).map(|k| self.0.u32_at(OUT + 4 * k)).collect()
    }
}

// --- inputs ---------------------------------------------------------------------------------------------

const N: usize = 10_000;

/// xorshift64*: the same inputs on every run and every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }

    /// A float's bit pattern: mostly ordinary magnitudes (2^-20 .. 2^20, either sign), some values near
    /// one (where unit vectors and rotations live), and some raw patterns (denormals, exponent 255).
    fn float(&mut self) -> u32 {
        let r = self.next();
        let sign = r & 0x8000_0000;
        match r % 16 {
            0 => self.next(),
            1 => sign | (126 + (r >> 4) % 2) << 23 | self.next() & 0x7f_ffff,
            2 => [0, 0x8000_0000, 0x3f80_0000, 0xbf80_0000][(r >> 4) as usize % 4],
            _ => sign | (107 + (r >> 4) % 41) << 23 | self.next() & 0x7f_ffff,
        }
    }

    fn vector(&mut self) -> [u32; 4] {
        core::array::from_fn(|_| self.float())
    }

    fn matrix(&mut self) -> [u32; 16] {
        core::array::from_fn(|_| self.float())
    }
}

/// A register holding exactly these patterns (no normalising: a move must carry them through unchanged).
fn vf(b: &[u32]) -> Vf {
    Vf(core::array::from_fn(|k| f32::from_bits(b[k])))
}
fn mat(b: &[u32]) -> Matrix {
    Matrix(core::array::from_fn(|i| vf(&b[4 * i..])))
}
fn bits(v: Vf) -> Vec<u32> {
    v.to_bits().to_vec()
}
fn mbits(m: &Matrix) -> Vec<u32> {
    m.0.iter().flat_map(|r| r.to_bits()).collect()
}

/// Run `check` over `N` inputs and fail on the first that disagrees, with the inputs in hex.
fn prove(name: &str, seed: u64, mut check: impl FnMut(&mut Rng) -> Option<String>) {
    let mut rng = Rng(seed);
    for k in 0..N {
        if let Some(why) = check(&mut rng) {
            panic!("{name}: input {k} differs from the instruction sequence: {why}");
        }
    }
}

fn differ(got: &[u32], want: &[u32], inputs: &[&[u32]]) -> Option<String> {
    (got != want).then(|| format!("port {got:08x?}, original {want:08x?}, inputs {inputs:08x?}"))
}

// --- the proofs -----------------------------------------------------------------------------------------

#[test]
fn apply_matches_libvu0_over_ten_thousand_inputs() {
    let mut r = Routine::new(&apply_routine());
    prove("apply", 1, |g| {
        let (m, v) = (g.matrix(), g.vector());
        differ(&bits(mat(&m).apply(vf(&v))), &r.run(&m, &v, 4), &[&m, &v])
    });
}

#[test]
fn mul_matches_libvu0_over_ten_thousand_inputs() {
    let mut r = Routine::new(&mul_routine());
    prove("mul", 2, |g| {
        let (a, b) = (g.matrix(), g.matrix());
        differ(&mbits(&mat(&a).mul(&mat(&b))), &r.run(&a, &b, 16), &[&a, &b])
    });
}

#[test]
fn translate_matches_libvu0_over_ten_thousand_inputs() {
    let mut r = Routine::new(&translate_routine());
    prove("translate", 3, |g| {
        let (m, t) = (g.matrix(), g.vector());
        differ(&mbits(&mat(&m).translate(vf(&t))), &r.run(&m, &t, 16), &[&m, &t])
    });
}

#[test]
fn inverse_rigid_matches_libvu0_over_ten_thousand_inputs() {
    let mut r = Routine::new(&inverse_routine());
    prove("inverse_rigid", 4, |g| {
        let m = g.matrix();
        differ(&mbits(&mat(&m).inverse_rigid()), &r.run(&m, &[], 16), &[&m])
    });
}

#[test]
fn transpose_moves_patterns_unchanged() {
    prove("transpose", 5, |g| {
        let m = g.matrix();
        let want: Vec<u32> = (0..16).map(|k| m[(k % 4) * 4 + k / 4]).collect();
        differ(&mbits(&mat(&m).transpose()), &want, &[&m])
    });
}

#[test]
fn outer_inner_and_normalize_match_libvu0_over_ten_thousand_inputs() {
    let (mut o, mut i, mut n) =
        (Routine::new(&outer_routine()), Routine::new(&inner_routine()), Routine::new(&normalize_routine()));
    prove("outer", 6, |g| {
        let (a, b) = (g.vector(), g.vector());
        differ(&bits(math::outer(vf(&a), vf(&b))), &o.run(&a, &b, 4), &[&a, &b])
    });
    prove("inner", 7, |g| {
        let (a, b) = (g.vector(), g.vector());
        differ(&[math::inner(vf(&a), vf(&b)).to_bits()], &i.run(&a, &b, 1), &[&a, &b])
    });
    prove("normalize", 8, |g| {
        let v = g.vector();
        differ(&bits(math::normalize(vf(&v))), &n.run(&v, &[], 4), &[&v])
    });
    // sceVu0ScaleVector: the scalar moved into vf5.x, then vmulx.xyzw
    let mut s = Routine::new(&[lqc2(4, 0, A1), lqc2(5, 0, A2), vmul_bc(XYZW, 6, 4, 5, BX), sqc2(6, 0, A0), JR_RA, NOP]);
    prove("scale", 17, |g| {
        let (v, k) = (g.vector(), g.vector());
        differ(&bits(math::scale(vf(&v), F(f32::from_bits(k[0])))), &s.run(&v, &k, 4), &[&v, &k])
    });
}

#[test]
fn rotations_are_the_libvu0_matrix_times_the_input() {
    let mut r = Routine::new(&mul_routine());
    prove("rotate", 9, |g| {
        let (m, sc) = (g.matrix(), g.vector());
        let (s, c, ns) = (sc[0], sc[1], sc[0] ^ 0x8000_0000); // `-s` is neg.s: a sign flip
        let one = 1.0f32.to_bits();
        let mut rot = [[one, 0, 0, 0, 0, one, 0, 0, 0, 0, one, 0, 0, 0, 0, one]; 3];
        [rot[0][5], rot[0][6], rot[0][9], rot[0][10]] = [c, s, ns, c];
        [rot[1][0], rot[1][2], rot[1][8], rot[1][10]] = [c, ns, s, c];
        [rot[2][0], rot[2][1], rot[2][4], rot[2][5]] = [c, s, ns, c];
        let (sf, cf, mm) = (F(f32::from_bits(s)), F(f32::from_bits(c)), mat(&m));
        let ports = [mm.rotate_x(sf, cf), mm.rotate_y(sf, cf), mm.rotate_z(sf, cf)];
        (0..3).find_map(|k| differ(&mbits(&ports[k]), &r.run(&rot[k], &m, 16), &[&m, &sc]))
    });
}

#[test]
fn camera_is_libvu0s_composition() {
    let mut outer = Routine::new(&outer_routine());
    let mut norm = Routine::new(&normalize_routine());
    let mut trans = Routine::new(&translate_routine());
    let mut inv = Routine::new(&inverse_routine());
    let one = 1.0f32.to_bits();
    prove("camera", 10, |g| {
        let (p, zd, yd) = (g.vector(), g.vector(), g.vector());
        let xd = outer.run(&yd, &zd, 4);
        let mut m = [one, 0, 0, 0, 0, one, 0, 0, 0, 0, one, 0, 0, 0, 0, one];
        m[0..4].copy_from_slice(&norm.run(&xd, &[], 4));
        m[8..12].copy_from_slice(&norm.run(&zd, &[], 4));
        let y = outer.run(&m[8..12], &m[0..4], 4);
        m[4..8].copy_from_slice(&y);
        let t = trans.run(&m, &p, 16);
        let want = inv.run(&t, &[], 16);
        differ(&mbits(&Matrix::camera(vf(&p), vf(&zd), vf(&yd))), &want, &[&p, &zd, &yd])
    });
}

#[test]
fn quaternion_ops_match_their_sequences_over_ten_thousand_inputs() {
    let mut mul = Routine::new(&qmul_routine());
    let mut conj = Routine::new(&qconj_routine());
    let mut norm = Routine::new(&qnorm_routine());
    let mut axis = Routine::new(&qaxis_routine());
    let mut matrix = Routine::new(&qmatrix_routine());
    prove("quat mul", 11, |g| {
        let (a, b) = (g.vector(), g.vector());
        differ(&bits(Quat(vf(&a)).mul(Quat(vf(&b))).0), &mul.run(&a, &b, 4), &[&a, &b])
    });
    prove("quat conjugate", 12, |g| {
        let q = g.vector();
        differ(&bits(Quat(vf(&q)).conjugate().0), &conj.run(&q, &[], 4), &[&q])
    });
    prove("quat normalize", 13, |g| {
        let q = g.vector();
        differ(&bits(Quat(vf(&q)).normalize().0), &norm.run(&q, &[], 4), &[&q])
    });
    prove("quat from_axis", 14, |g| {
        let (a, sc) = (g.vector(), g.vector());
        // raw patterns, not `F::from_bits` (which flushes): `w` is a move, and a move keeps a denormal
        let port = Quat::from_axis(vf(&a), F(f32::from_bits(sc[0])), F(f32::from_bits(sc[3])));
        differ(&bits(port.0), &axis.run(&a, &sc, 4), &[&a, &sc])
    });
    let consts = [1.0f32.to_bits(), 0];
    prove("quat to_matrix", 15, |g| {
        let q = g.vector();
        differ(&mbits(&Quat(vf(&q)).to_matrix()), &matrix.run(&q, &consts, 16), &[&q])
    });
}

// --- why the order is pinned, and that the results mean what they say ----------------------------------

/// The same transform summed in the other direction gives other last bits on some inputs: the order is
/// part of the port, not a detail.
#[test]
fn the_order_of_the_sum_changes_the_last_bits() {
    let mut g = Rng(16);
    let differing = (0..N)
        .filter(|_| {
            let (m, v) = (mat(&g.matrix()), vf(&g.vector()));
            let r = &m.0;
            let acc = r[3].mul(v.bc(Field::W));
            let acc = Vf::madd(acc, r[2], v.bc(Field::Z));
            let acc = Vf::madd(acc, r[1], v.bc(Field::Y));
            let reversed = Vf::madd(acc, r[0], v.bc(Field::X));
            reversed.to_bits() != m.apply(v).to_bits()
        })
        .count();
    assert!(differing > N / 10, "only {differing} of {N} transforms changed with the order");
}

fn close(a: &Matrix, b: &Matrix) -> bool {
    a.0.iter().zip(&b.0).all(|(x, y)| x.0.iter().zip(&y.0).all(|(p, q)| (p - q).abs() < 1e-6))
}

#[test]
fn the_helpers_do_what_their_names_say() {
    let v = Vf::new(3.0, -4.0, 12.0, 1.0);
    assert_eq!(Matrix::IDENTITY.apply(v), v);

    // a quarter turn about z sends x to y
    let z90 = Matrix::IDENTITY.rotate_z(F(1.0), F(0.0));
    assert_eq!(z90.apply(Vf::new(1.0, 0.0, 0.0, 1.0)), Vf::new(0.0, 1.0, 0.0, 1.0));

    // a rigid transform and its inverse cancel
    let m = Matrix::IDENTITY.rotate_y(F(0.6), F(0.8)).translate(Vf::new(5.0, -2.0, 7.0, 0.0));
    assert!(close(&m.inverse_rigid().mul(&m), &Matrix::IDENTITY));

    // a camera at the origin looking down +z with +y up is the identity view
    let cam = Matrix::camera(Vf::new(0.0, 0.0, 0.0, 1.0), Vf::new(0.0, 0.0, 1.0, 0.0), Vf::new(0.0, 1.0, 0.0, 0.0));
    assert_eq!(cam, Matrix::IDENTITY);
    // and a camera moved to p sees p at its origin
    let p = Vf::new(1.0, 2.0, 3.0, 1.0);
    let cam = Matrix::camera(p, Vf::new(0.0, 0.0, 1.0, 0.0), Vf::new(0.0, 1.0, 0.0, 0.0));
    assert_eq!(cam.apply(p), Vf::new(0.0, 0.0, 0.0, 1.0));

    let u = math::normalize(v);
    let want = [3.0 / 13.0, -4.0 / 13.0, 12.0 / 13.0, 0.0];
    assert!(u.0.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{u:?}");
    assert_eq!(math::inner(v, v), F(169.0));

    // the quaternion of a quarter turn about z is the same rotation as the matrix one
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let q = Quat::from_axis(Vf::new(0.0, 0.0, 1.0, 0.0), F(h), F(h));
    assert!(close(&q.to_matrix(), &z90));
    // and twice it is a half turn; with its conjugate, no turn
    assert!(close(&q.mul(q).to_matrix(), &z90.mul(&z90)));
    assert!(close(&q.mul(q.conjugate()).to_matrix(), &Matrix::IDENTITY));
    assert_eq!(Quat::IDENTITY.to_matrix(), Matrix::IDENTITY);
    let n = Quat(Vf::new(0.0, 0.0, 2.0, 2.0)).normalize();
    assert!((n.0.z() - h).abs() < 1e-6 && (n.0.w() - h).abs() < 1e-6, "{n:?}");
}
