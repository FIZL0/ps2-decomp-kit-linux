//! Matrices and quaternions for bones and cameras, in the order of operations the PS2 code uses.
//!
//! Chopped arithmetic is not associative, so `((r0·x + r1·y) + r2·z) + r3·w` and the same sum in any other
//! order differ in the last bits — and a bone chain multiplies those differences down every joint. Every
//! function here therefore spells out the instruction sequence it follows, one line per instruction, and
//! `tests/math.rs` runs that sequence, hand-assembled, on the oracle's EE interpreter over ten thousand
//! inputs and compares bit for bit.
//!
//! Where the order comes from:
//!
//! * **Matrices and vectors** follow the PS2 SDK's VU0 library (libvu0: `sceVu0MulMatrix`,
//!   `sceVu0ApplyMatrix`, `sceVu0InversMatrix`, `sceVu0CameraMatrix`, …), which most games link for these
//!   jobs. Its matrices are four rows; row `i` is where basis vector `i` goes and row 3 is the translation,
//!   so a point is transformed as `r0·x + r1·y + r2·z + r3·w`.
//! * **Quaternions** are not in libvu0; every game writes its own. The sequences here are the usual VU0
//!   shape (cross product through `vopmula`/`vopmsub`, sums through `vadd` broadcasts). When the game's
//!   own listing does it in another order, port *that* and change the test's routine to match.
//!
//! Angles come in as a sine and cosine pair: which `sin`/`cos` the game computes them with is the
//! transcendentals' business (`ps2_float::libm`), not this module's.
#![deny(clippy::float_arithmetic)] // the lint that keeps a bit-exact port bit-exact

use ps2_float::vu;
use ps2_float::{Dest, F, Field, Vf};

/// A 4×4 matrix in libvu0's layout: four rows of four floats, row `i` the image of basis vector `i`,
/// row 3 the translation (`w` = 1 for a point).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [Vf; 4]);

impl Default for Matrix {
    fn default() -> Matrix {
        Matrix::IDENTITY
    }
}

impl Matrix {
    /// `sceVu0UnitMatrix`.
    pub const IDENTITY: Matrix = Matrix([
        Vf::new(1.0, 0.0, 0.0, 0.0),
        Vf::new(0.0, 1.0, 0.0, 0.0),
        Vf::new(0.0, 0.0, 1.0, 0.0),
        Vf::new(0.0, 0.0, 0.0, 1.0),
    ]);

    /// Transform a vector, `sceVu0ApplyMatrix`: `((r0·v.x + r1·v.y) + r2·v.z) + r3·v.w`, all four lanes.
    pub fn apply(&self, v: Vf) -> Vf {
        let m = &self.0;
        let acc = m[0].mul(v.bc(Field::X)); //            vmulax.xyzw  ACC, r0, v
        let acc = Vf::madd(acc, m[1], v.bc(Field::Y)); // vmadday.xyzw ACC, r1, v
        let acc = Vf::madd(acc, m[2], v.bc(Field::Z)); // vmaddaz.xyzw ACC, r2, v
        Vf::madd(acc, m[3], v.bc(Field::W)) //             vmaddw.xyzw  out, r3, v
    }

    /// `sceVu0MulMatrix(out, self, rhs)`: every row of `rhs` transformed by `self`, so
    /// `a.mul(&b).apply(v)` is `a.apply(b.apply(v))` (up to rounding — which is why the order is fixed).
    pub fn mul(&self, rhs: &Matrix) -> Matrix {
        Matrix(rhs.0.map(|row| self.apply(row)))
    }

    /// `sceVu0TransposeMatrix`: moves only, so the patterns come back unchanged.
    pub fn transpose(&self) -> Matrix {
        let m = &self.0;
        Matrix(core::array::from_fn(|j| Vf(core::array::from_fn(|i| m[i].0[j]))))
    }

    /// `sceVu0TransMatrix(out, self, t)`: rows 0–2 copied, `r3.xyz += t.xyz` (`vadd.xyz`), `r3.w` kept.
    pub fn translate(&self, t: Vf) -> Matrix {
        let mut out = *self;
        out.0[3] = self.0[3].merge(Dest::XYZ, self.0[3].add(t));
        out
    }

    /// `sceVu0InversMatrix`: the inverse of a rotation plus a translation (it transposes the 3×3 rather
    /// than inverting it, so it is only an inverse for an orthonormal one).
    ///
    /// The original builds `b = (r3.xyz − r3.xyz, r3.w)` (`vsub.xyz`, which is zero for anything a
    /// register can hold), transposes rows 0–2 with `b` as a fourth row (so the new rows' `w` lanes are
    /// `b.xyz`), then `r3' = b − ((c0·t.x + c1·t.y) + c2·t.z)` in `xyz`, `w` from `b`.
    pub fn inverse_rigid(&self) -> Matrix {
        let m = &self.0;
        let t = m[3]; //                                     vmove.xyzw vf5, r3
        let base = t.merge(Dest::XYZ, t.sub(t)); //          vsub.xyz   vf4, vf4, vf4
        let col = |j: usize| Vf([m[0].0[j], m[1].0[j], m[2].0[j], base.0[j]]); // the MMI transpose
        let (c0, c1, c2) = (col(0), col(1), col(2));
        let acc = c0.mul(t.bc(Field::X)); //                 vmulax.xyz  ACC, c0, t
        let acc = Vf::madd(acc, c1, t.bc(Field::Y)); //      vmadday.xyz ACC, c1, t
        let p = Vf::madd(acc, c2, t.bc(Field::Z)); //        vmaddz.xyz  vf4, c2, t
        let r3 = base.merge(Dest::XYZ, base.sub(p)); //      vsub.xyz    vf4, b, vf4
        Matrix([c0, c1, c2, r3])
    }

    /// `sceVu0RotMatrixX(out, self, rx)` with `s = sin rx`, `c = cos rx`: the rotation
    /// `[1 0 0 0; 0 c s 0; 0 −s c 0; 0 0 0 1]`, then `rot.mul(self)`.
    pub fn rotate_x(&self, s: F, c: F) -> Matrix {
        let mut r = Matrix::IDENTITY;
        r.0[1].0[1] = c.0;
        r.0[1].0[2] = s.0;
        r.0[2].0[1] = (-s).0;
        r.0[2].0[2] = c.0;
        r.mul(self)
    }

    /// `sceVu0RotMatrixY`: `[c 0 −s 0; 0 1 0 0; s 0 c 0; 0 0 0 1]`, then `rot.mul(self)`.
    pub fn rotate_y(&self, s: F, c: F) -> Matrix {
        let mut r = Matrix::IDENTITY;
        r.0[0].0[0] = c.0;
        r.0[0].0[2] = (-s).0;
        r.0[2].0[0] = s.0;
        r.0[2].0[2] = c.0;
        r.mul(self)
    }

    /// `sceVu0RotMatrixZ`: `[c s 0 0; −s c 0 0; 0 0 1 0; 0 0 0 1]`, then `rot.mul(self)`.
    pub fn rotate_z(&self, s: F, c: F) -> Matrix {
        let mut r = Matrix::IDENTITY;
        r.0[0].0[0] = c.0;
        r.0[0].0[1] = s.0;
        r.0[1].0[0] = (-s).0;
        r.0[1].0[1] = c.0;
        r.mul(self)
    }

    /// `sceVu0CameraMatrix(out, p, zd, yd)`: the world-to-view matrix of a camera at `p` looking along
    /// `zd` with `yd` roughly up. In the original's order: `x = normalize(yd × zd)`, `z = normalize(zd)`,
    /// `y = z × x`, translated to `p`, then [`Matrix::inverse_rigid`].
    pub fn camera(p: Vf, zd: Vf, yd: Vf) -> Matrix {
        let mut m = Matrix::IDENTITY;
        let xd = outer(yd, zd);
        m.0[0] = normalize(xd);
        m.0[2] = normalize(zd);
        m.0[1] = outer(m.0[2], m.0[0]);
        m.translate(p).inverse_rigid()
    }
}

/// `sceVu0OuterProduct`: `a × b` in `xyz`, `w = 0`.
pub fn outer(a: Vf, b: Vf) -> Vf {
    let acc = Vf::opmula(a, b); //          vopmula.xyz ACC, a, b
    let r = Vf::opmsub(acc, b, a); //        vopmsub.xyz out, b, a
    Vf([r.0[0], r.0[1], r.0[2], 0.0]) //     vsub.w      out, out, out
}

/// `sceVu0InnerProduct`: `(a.x·b.x + a.y·b.y) + a.z·b.z`, on VU0's adder.
pub fn inner(a: Vf, b: Vf) -> F {
    let d = a.mul(b); //                     vmul.xyz d, a, b
    let x = vu::add(d.0[0], d.0[1]); //      vaddy.x  d, d, d
    F(vu::add(x, d.0[2])) //                 vaddz.x  d, d, d
}

/// `sceVu0Normalize`: `xyz / |xyz|` through `Q`, `w = 0`.
///
/// The original goes `Q = sqrt(len²)`, moves `Q` into a register by adding it to zero, then
/// `Q = 1 / that` and `xyz·Q` — two trips through the divider, not one `vrsqrt`, and the two give
/// different last bits.
pub fn normalize(v: Vf) -> Vf {
    let len2 = inner(v, v).0; //             vmul.xyz, vaddy.x, vaddz.x
    let q = vu::sqrt(len2); //               vsqrt   Q, d.x
    let len = vu::add(0.0, q); //            vaddq.x d, vf0, Q
    let q = vu::div(1.0, len); //            vdiv    Q, vf0.w, d.x
    Vf::ZERO.merge(Dest::XYZ, v.mul_q(q)) // vsub.xyzw out, vf0, vf0; vmulq.xyz out, v, Q
}

/// `sceVu0ScaleVector`: every lane times `s` (`vmulx.xyzw`).
pub fn scale(v: Vf, s: F) -> Vf {
    v.mul(Vf::splat(s.0))
}

/// A rotation as a quaternion: `xyz` the axis times `sin(θ/2)`, `w` = `cos(θ/2)`, in one VU0 register.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat(pub Vf);

impl Default for Quat {
    fn default() -> Quat {
        Quat::IDENTITY
    }
}

impl Quat {
    /// No rotation: `(0, 0, 0, 1)`, which is `vf0`.
    pub const IDENTITY: Quat = Quat(Vf::VF0);

    /// The rotation about a unit `axis` by the angle whose half has sine `s` and cosine `c`:
    /// `xyz = axis·s` (`vmulx.xyz`), `w = c`.
    pub fn from_axis(axis: Vf, s: F, c: F) -> Quat {
        let v = axis.mul(Vf::splat(s.0));
        Quat(Vf([v.0[0], v.0[1], v.0[2], c.0]))
    }

    /// The Hamilton product `self · o` (rotate by `o`, then by `self`):
    ///
    /// ```text
    ///     vopmula.xyz ACC, a, b         ; the cross product a × b …
    ///     vopmsub.xyz t, b, a           ; … into t
    ///     vmulaw.xyz  ACC, a, b         ; ACC = a.xyz·b.w
    ///     vmaddaw.xyz ACC, b, a         ; ACC += b.xyz·a.w
    ///     vmaddw.xyz  r, t, vf0         ; r.xyz = ACC + t·1
    ///     vmul.xyz    d, a, b           ; the dot product of the vector parts …
    ///     vaddy.x     d, d, d
    ///     vaddz.x     d, d, d           ; … in d.x
    ///     vmulaw.w    ACC, a, b         ; ACC.w = a.w·b.w
    ///     vmsubx.w    r, vf0, d         ; r.w = ACC.w − 1·d.x
    /// ```
    #[allow(clippy::should_implement_trait)] // a method, like `Matrix::mul`, so the order stays visible
    pub fn mul(self, o: Quat) -> Quat {
        let (a, b) = (self.0, o.0);
        let t = Vf::opmsub(Vf::opmula(a, b), b, a);
        let acc = a.mul(b.bc(Field::W));
        let acc = Vf::madd(acc, b, a.bc(Field::W));
        let r = Vf::madd(acc, t, Vf::VF0.bc(Field::W));
        let d = inner(a, b).0;
        let w = vu::msub(vu::mul(a.0[3], b.0[3]), 1.0, d);
        Quat(Vf([r.0[0], r.0[1], r.0[2], w]))
    }

    /// The inverse of a unit quaternion: `xyz = 0 − xyz` (`vsub.xyz r, vf0, q`), `w` kept.
    pub fn conjugate(self) -> Quat {
        Quat(self.0.merge(Dest::XYZ, Vf::VF0.sub(self.0)))
    }

    /// Scale to unit length: `len² = ((x² + y²) + z²) + w²` (`vmul`, then `vaddy.x`, `vaddz.x`,
    /// `vaddw.x`), `Q = 1/√len²` in one `vrsqrt Q, vf0.w, d.x`, then `q·Q` (`vmulq.xyzw`).
    pub fn normalize(self) -> Quat {
        let d = self.0.mul(self.0);
        let s = vu::add(vu::add(vu::add(d.0[0], d.0[1]), d.0[2]), d.0[3]);
        Quat(self.0.mul_q(vu::rsqrt(1.0, s)))
    }

    /// The rotation matrix of a unit quaternion, on the EE FPU as compiled C does it: the doubled
    /// components first (`x2 = x + x`, …), then the nine products (`xx = x·x2`, `xy = x·y2`, `xz = x·z2`,
    /// `yy = y·y2`, `yz = y·z2`, `zz = z·z2`, `wx = w·x2`, `wy = w·y2`, `wz = w·z2`), then each entry with
    /// one add or subtract:
    ///
    /// ```text
    ///     r0 = (1 − (yy + zz),  xy + wz,          xz − wy,          0)
    ///     r1 = (xy − wz,        1 − (xx + zz),    yz + wx,          0)
    ///     r2 = (xz + wy,        yz − wx,          1 − (xx + yy),    0)
    ///     r3 = (0, 0, 0, 1)
    /// ```
    pub fn to_matrix(self) -> Matrix {
        let [x, y, z, w] = self.0.0.map(F);
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let (xx, xy, xz) = (x * x2, x * y2, x * z2);
        let (yy, yz, zz) = (y * y2, y * z2, z * z2);
        let (wx, wy, wz) = (w * x2, w * y2, w * z2);
        let one = F(1.0);
        let row = |a: F, b: F, c: F| Vf([a.0, b.0, c.0, 0.0]);
        Matrix([
            row(one - (yy + zz), xy + wz, xz - wy),
            row(xy - wz, one - (xx + zz), yz + wx),
            row(xz + wy, yz - wx, one - (xx + yy)),
            Vf::VF0,
        ])
    }
}
