# 1 — F5 matrix and quaternion helpers (FINAL)

Task F5. 2026-12-21.

Task: "The matrix and quaternion helpers the game uses for bones and cameras, built on F1–F3 with the same op order as the original (the order changes the last bits)."

## What I did

- Added the module `game_sim::math` in `crates/game-sim/src/math.rs`. It is built on ps2-float v0.4.0: `Vf` for VU0 and `F` for the EE FPU. The float lint is on.
- Added the test `crates/game-sim/tests/math.rs`.
- Added one line, `pub mod math;`, to `crates/game-sim/src/lib.rs`.
- Matrix: four rows in the libvu0 layout. Row i is the image of basis vector i. Row 3 is the translation. Functions: `IDENTITY`, `apply`, `mul`, `transpose`, `translate`, `inverse_rigid`, `rotate_x`, `rotate_y`, `rotate_z` (they take the sine and cosine), and `camera`.
- Vector helpers: `outer` (cross), `inner` (dot), `normalize`, `scale`.
- Quaternion layout: xyz is axis times sin(θ/2), w is cos(θ/2). Functions: `IDENTITY`, `from_axis`, `mul` (Hamilton), `conjugate`, `normalize`, `to_matrix`.
- Each function's doc comment lists the instruction sequence it follows.

## What the original does

No game is configured in this kit. There is no kit.toml, no disc and no disassembly. So the original could not be read.

For matrices and vectors I followed the PS2 SDK's libvu0: sceVu0ApplyMatrix, MulMatrix, TransMatrix, InversMatrix, RotMatrixX/Y/Z, CameraMatrix, OuterProduct, InnerProduct, Normalize and ScaleVector. Most games link these. The sequences were written from memory of the SDK's libvu0 source. They were not copied from a listing on this machine.

Details that change the last bits:

- `apply` uses vmulax, vmadday, vmaddaz, vmaddw. It sums r0·x + r1·y + r2·z + r3·w in that order.
- `mul(a, b)` transforms each row of b by a.
- `InversMatrix` transposes the 3×3 part. It is only an inverse for a rigid transform. The new translation is b − ((c0·t.x + c1·t.y) + c2·t.z), where b = (t.xyz − t.xyz, t.w).
- `normalize` goes through the divider twice. It runs vsqrt, then vaddq into a register, then vdiv for 1/len, then vmulq. It does not use one vrsqrt. The two ways give different last bits.
- `camera`: x = normalize(yd × zd), z = normalize(zd), y = z × x. Then translate to p and take inverse_rigid.
- The rotations build the SDK's rotation matrix. The −s entries are neg.s, a sign flip. Then they multiply rot·m.

Quaternions are not in libvu0. Every game writes its own. I chose a common VU0 shape and wrote it in the code comments:

- `mul` uses vopmula and vopmsub for the cross product. Then ACC = a.xyz·b.w + b.xyz·a.w + cross, and w = a.w·b.w − dot.
- `normalize` uses one vrsqrt.
- `conjugate` is vsub.xyz from vf0.
- `to_matrix` is plain FPU code. It doubles the components first, then does nine products, then one add or subtract per entry.

Angles come in as a sine and cosine pair. Which sin and cos the game uses belongs to F4 (transcendentals).

## How it was proved

- The test hand-assembles each sequence. It uses VU0 macro ops, lqc2 and sqc2, and FPU ops. A small assembler inside the test does this.
- It runs each sequence on ps2-oracle's EE interpreter (`kit_oracle::Ee::bare`).
- It compares the result bit for bit with the Rust code. Each function gets 10,000 generated inputs. Most are ordinary floats from 2^-20 to 2^20. Some are near 1. Some are ±0 or ±1. Some are raw bit patterns, including denormals and exponent 255.
- Covered: apply, mul, translate, inverse_rigid, transpose, outer, inner, normalize, scale, rotate_x/y/z, camera (as the composition of the assembled routines), quaternion mul, conjugate, normalize, from_axis and to_matrix.
- All 11 tests pass. Clippy is clean. `./kit audit` is ok.
- Order matters. A test sums the transform in the reverse order. That changes the result bits on more than 10% of 10,000 inputs.
- A separate test checks that the helpers mean what they say. It covers identity, a quarter turn, an inverse that cancels, a camera at the origin giving identity, and a quaternion quarter turn equal to the matrix quarter turn.
- What this shows: the Rust follows the written sequences exactly.
- What this does not show: that those sequences are the game's. The oracle uses ps2-float's own op arithmetic. So it is not an independent check of the arithmetic. That check is the proof for F1–F3.
- A failed first try: `from_axis` differed on input 353. The test built the cosine with `F::from_bits`, which flushes a denormal. The VU move keeps it. I fixed the test to use raw bit patterns. The port was right.

## Not verified / not 1:1

- No game is configured here. The op order is not checked against this game's own matrix and quaternion functions.
- The libvu0 sequences are from memory of the SDK source. They are not checked against a libvu0 listing, because none is on this machine.
- The quaternion sequences are my choice. They are not any original's.
- No slerp and no quaternion-from-matrix. Their behaviour depends on the game: the shortest-path flip, the small-angle threshold, and which acos or sin is used. They need F4 and a game. I left them out rather than guess.
- Not checked on hardware or in PCSX2. Only checked against the oracle interpreter.
- VU pipeline timing (vwaitq) is not modelled. F3 did not model it either.

## Next

Once a game is configured, redo the op-order check. Find the game's matrix multiply, inverse, camera and quaternion functions in the disassembly. Compare their sequences with `math.rs`. Where they differ, change the code and the test's routines.

Nothing else for F5.
