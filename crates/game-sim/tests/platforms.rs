//! The hash is a constant of the code, not of the machine: the same fixtures hash to the same numbers on
//! x86-64, aarch64 and wasm32 (a browser build).
//!
//! The pinned numbers below were taken on x86-64. The non-ignored tests are the fixture: they run on any
//! target, and pass only where that target gives exactly those bits. The ignored test
//! [`the_fixtures_hash_the_same_on_aarch64_and_wasm32`] builds this same file for
//! `aarch64-unknown-linux-musl` (run under `qemu-aarch64-static`) and `wasm32-wasip1` (run under node's
//! WASI) and runs it there:
//!
//! ```text
//! cargo test -p game-sim --test platforms -- --ignored
//! ```
//!
//! What can make a target differ is host float arithmetic: a `+` on `f32` (IEEE rounding instead of the
//! PS2's chopping, the same everywhere but wrong) or a `std` transcendental (`f32::sin`, which calls the
//! host's libm and differs between targets). So the fixtures cover the three places bits come from: the
//! simulation's own state ([`Sim::hash`]), the PS2 arithmetic it uses (`ps2_float::fpu`, `ps2_float::vu`)
//! and the game's own libm (`ps2_float::libm`, both flavours). And [`no_host_transcendentals_in_the_sim`]
//! keeps `std`'s transcendentals out of the simulation's source.

use game_sim::replay::{self, Recording};
use game_sim::{state_hash, Input, Sim};
use ps2_float::{fpu, libm, vu};

// ---- the inputs: integers only, so they are the same on every target ----

/// xorshift32: the fixtures' inputs, the same sequence everywhere.
struct Bits(u32);

impl Bits {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// Any 32-bit pattern as a float: denormals, infinities and NaN patterns included.
    fn any(&mut self) -> f32 {
        f32::from_bits(self.next())
    }

    /// A float of magnitude `2^(lo-127)` up to below `2^(hi-127+1)`, built from its bits (exponent field
    /// in `lo..=hi`), so no host arithmetic decides the input. `signed`: either sign, else positive.
    fn float(&mut self, lo: u32, hi: u32, signed: bool) -> f32 {
        let r = self.next();
        let exp = lo + (r >> 23) % (hi - lo + 1);
        let sign = if signed { self.next() & 0x8000_0000 } else { 0 };
        f32::from_bits(sign | exp << 23 | (r & 0x007f_ffff))
    }
}

/// Fold result bits into a running FNV-1a hash, little-endian: the same fold as [`Sim::hash`].
fn fold(h: u64, bits: u32) -> u64 {
    state_hash(&bits.to_le_bytes(), h)
}

const N: usize = 4096;

/// `f` over `N` inputs from `input`, its results' bits folded into one hash.
fn sweep1(seed: u32, input: impl Fn(&mut Bits) -> f32, f: impl Fn(f32) -> f32) -> u64 {
    let mut b = Bits(seed);
    (0..N).fold(0, |h, _| fold(h, f(input(&mut b)).to_bits()))
}

fn sweep2(seed: u32, input: impl Fn(&mut Bits) -> (f32, f32), f: impl Fn(f32, f32) -> f32) -> u64 {
    let mut b = Bits(seed);
    (0..N).fold(0, |h, _| {
        let (x, y) = input(&mut b);
        fold(h, f(x, y).to_bits())
    })
}

/// Checks each `(name, got, pinned)` and names every one that differs, with both values, in one message.
fn check(results: &[(&str, u64, u64)]) {
    let bad: Vec<String> = results
        .iter()
        .filter(|(_, got, want)| got != want)
        .map(|(name, got, want)| format!("{name}: {got:#018x}, pinned {want:#018x}"))
        .collect();
    assert!(
        bad.is_empty(),
        "on {}: {} of {} hashes differ from the ones pinned on x86-64 (host arithmetic somewhere?):\n  {}",
        std::env::consts::ARCH,
        bad.len(),
        results.len(),
        bad.join("\n  ")
    );
}

// ---- the simulation ----

/// The fixture: a recording with every tick's hash, over inputs that change every tick.
fn recording() -> Recording {
    let mut b = Bits(0x5eed_0001);
    let inputs: Vec<Input> = (0..600)
        .map(|_| {
            let r = b.next();
            Input { buttons: r as u16, stick: ((r >> 16) as i8, (r >> 24) as i8) }
        })
        .collect();
    Recording::of_port(Sim::new(0x1234_5678), inputs)
}

/// All 600 per-tick hashes folded into one.
const SIM_TICKS: u64 = 0x36f1_7fe4_8b47_70a0;
/// [`Sim::hash`] after the last tick.
const SIM_END: u64 = 0xe7ad_4305_b226_3a3f;

#[test]
fn the_simulation_hashes_the_same_everywhere() {
    let rec = recording();
    let all = rec.hashes.iter().fold(0, |h, &(t, x)| state_hash(&x.to_le_bytes(), state_hash(&t.to_le_bytes(), h)));
    let end = replay::assert_replays(&rec).hash();
    check(&[("every tick's Sim::hash", all, SIM_TICKS), ("Sim::hash after 600 ticks", end, SIM_END)]);
}

// ---- the PS2 arithmetic ----

#[test]
fn the_ps2_arithmetic_gives_the_same_bits_everywhere() {
    let any2 = |b: &mut Bits| (b.any(), b.any());
    // acc + a * b, all three any bits
    let madd = |seed: u32, m: fn(f32, f32, f32) -> f32| {
        let mut b = Bits(seed);
        (0..N).fold(0, |h, _| fold(h, m(b.any(), b.any(), b.any()).to_bits()))
    };
    check(&[
        ("fpu::add", sweep2(1, any2, fpu::add), 0x8877_429f_7045_4844),
        ("fpu::sub", sweep2(2, any2, fpu::sub), 0x24f5_0902_2d0a_a995),
        ("fpu::mul", sweep2(3, any2, fpu::mul), 0x474f_a098_c00d_1036),
        ("fpu::div", sweep2(4, any2, fpu::div), 0x1bd6_250f_7e18_f62e),
        ("fpu::sqrt", sweep1(5, Bits::any, fpu::sqrt), 0xc115_d990_6355_1aca),
        ("fpu::madd", madd(29, fpu::madd), 0x5132_4363_4024_150f),
        ("vu::add", sweep2(6, any2, vu::add), 0x68cc_8456_ef7e_9ca2),
        ("vu::sub", sweep2(7, any2, vu::sub), 0x3f07_419c_0e13_7f95),
        ("vu::mul", sweep2(8, any2, vu::mul), 0x3b41_b1df_d8ec_5991),
        ("vu::div", sweep2(9, any2, vu::div), 0x811c_84c8_b971_2bda),
        ("vu::sqrt", sweep1(10, Bits::any, vu::sqrt), 0x718b_b5c7_8dc8_45d9),
        ("vu::madd", madd(30, vu::madd), 0x33eb_1ba6_1762_a78e),
    ]);
}

// ---- the game's own libm ----

/// Exponent fields: `100` is about `2^-27`, `126` is `[0.5, 1)`, `127` is `[1, 2)`, `135` is `[256, 512)`.
fn trig(b: &mut Bits) -> f32 {
    b.float(100, 135, true) // up to ±512: both of fdlibm's range reductions (the second above ~201)
}
fn unit(b: &mut Bits) -> f32 {
    b.float(100, 126, true) // |x| < 1
}
fn wide(b: &mut Bits) -> f32 {
    b.float(60, 190, true)
}
fn positive(b: &mut Bits) -> f32 {
    b.float(1, 254, false)
}
fn exp_arg(b: &mut Bits) -> f32 {
    b.float(100, 134, true) // |x| < 256: past expf's overflow (~88.7) and underflow (~-103.9)
}
fn pow_args(b: &mut Bits) -> (f32, f32) {
    // 1/8 <= x < 16 and |y| < 8: no overflow, which sce::powf refuses rather than guess
    (b.float(124, 130, false), b.float(100, 129, true))
}
fn atan2_args(b: &mut Bits) -> (f32, f32) {
    (wide(b), wide(b))
}

#[test]
fn the_games_libm_gives_the_same_bits_everywhere() {
    check(&[
        ("libm::sinf", sweep1(11, trig, libm::sinf), 0x8a67_65b4_7dd6_4c05),
        ("libm::cosf", sweep1(12, trig, libm::cosf), 0x99ff_86fa_1549_d8d9),
        ("libm::tanf", sweep1(13, trig, libm::tanf), 0xe265_0338_1033_b8d7),
        ("libm::asinf", sweep1(14, unit, libm::asinf), 0x44d9_49ca_5e33_0c21),
        ("libm::acosf", sweep1(15, unit, libm::acosf), 0xccc3_0d36_835c_c400),
        ("libm::atanf", sweep1(16, wide, libm::atanf), 0x823a_8461_3098_9c72),
        ("libm::atan2f", sweep2(17, atan2_args, libm::atan2f), 0x484f_ea50_d001_a471),
        ("libm::expf", sweep1(18, exp_arg, libm::expf), 0x4675_d3a2_3461_b46f),
        ("libm::logf", sweep1(19, positive, libm::logf), 0x973b_6556_4b6e_0eac),
        ("libm::powf", sweep2(20, pow_args, libm::powf), 0xcdfb_340b_78ca_6959),
        ("libm::sqrtf", sweep1(21, positive, libm::sqrtf), 0x4c26_4b40_4982_af8a),
        ("libm::sce::sinf", sweep1(22, trig, libm::sce::sinf), 0x5977_8311_65b9_2e9e),
        ("libm::sce::cosf", sweep1(23, trig, libm::sce::cosf), 0xa4e4_182d_f35c_97c0),
        ("libm::sce::tanf", sweep1(24, trig, libm::sce::tanf), 0x299b_c2c5_edaa_2c29),
        ("libm::sce::asinf", sweep1(25, unit, libm::sce::asinf), 0x25b9_a68b_cb98_b3cc),
        ("libm::sce::acosf", sweep1(26, unit, libm::sce::acosf), 0x1a4c_e3ef_a87c_941e),
        ("libm::sce::atan2f", sweep2(27, atan2_args, libm::sce::atan2f), 0x48df_3895_67d0_32bc),
        ("libm::sce::powf", sweep2(28, pow_args, libm::sce::powf), 0x6f43_68a7_58f5_eb28),
    ]);
}

// ---- the source: no host transcendentals ----

/// `std` float functions that call the host's libm (or, for `mul_add`, fuse what the PS2 does not), as
/// a method (`x.sin()`) or a path (`f32::sin(x)`). `sqrt`, `abs`, `min` and `max` are not here: IEEE
/// fixes their result on every target, and `F` has methods of those names.
const HOST_LIBM: &[&str] = &[
    "sin", "cos", "tan", "sin_cos", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "asinh", "acosh",
    "atanh", "exp", "exp2", "exp_m1", "ln", "log", "log2", "log10", "ln_1p", "powf", "powi", "cbrt", "hypot",
    "mul_add",
];

/// Every use of a [`HOST_LIBM`] function in `text`, as `line: code`. Comment lines (`//`, `///`, `//!`)
/// are skipped: the docs name `f32::sin` to say not to use it.
fn host_libm_calls(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let code = line.split_once("//").map_or(line, |(c, _)| c);
        for name in HOST_LIBM {
            let method = format!(".{name}(");
            let path32 = format!("f32::{name}");
            let path64 = format!("f64::{name}");
            let hit = |pat: &str| {
                code.match_indices(pat).any(|(k, _)| {
                    let next = code[k + pat.len()..].chars().next();
                    // `f32::sin` but not `f32::sinh`; `.sin(` is already exact
                    pat.ends_with('(') || !next.is_some_and(|c| c.is_alphanumeric() || c == '_')
                })
            };
            let qualified = format!(">::{name}"); // `<f32>::sin`
            if hit(&method) || hit(&path32) || hit(&path64) || hit(&qualified) {
                found.push(format!("{}: {}", n + 1, line.trim()));
            }
        }
    }
    found
}

#[test]
fn the_source_check_finds_host_transcendentals() {
    assert_eq!(host_libm_calls("let y = x.sin();").len(), 1);
    assert_eq!(host_libm_calls("let y = f32::atan2(a, b);").len(), 1);
    assert_eq!(host_libm_calls("let y = a.mul_add(b, c);").len(), 1);
    assert_eq!(host_libm_calls("let y = <f32>::exp(x);").len(), 1);
    assert!(host_libm_calls("let y = ps2_float::libm::sinf(x);").is_empty());
    assert!(host_libm_calls("let y = libm::atan2f(a, b); let r = v.sqrt();").is_empty());
    assert!(host_libm_calls("/// never `f32::sin(x)`").is_empty());
    assert!(host_libm_calls("let z = x.sinh2(); // f32::sin").is_empty());
}

/// The simulation's source calls no `std` transcendental: they go through `ps2_float::libm`, the game's
/// own. Reads `src/` at run time, so a new module is checked without being listed here (and so this one
/// test does not run on wasm32, which has no files; the check is the same text on every target).
#[cfg(not(target_family = "wasm"))]
#[test]
fn no_host_transcendentals_in_the_sim() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src];
    let mut bad = Vec::new();
    let mut checked = 0;
    while let Some(p) = files.pop() {
        if p.is_dir() {
            files.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        } else if p.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            checked += 1;
            bad.extend(host_libm_calls(&text).into_iter().map(|l| format!("{}:{l}", p.display())));
        }
    }
    assert!(checked > 0, "no source files under src/");
    assert!(bad.is_empty(), "host transcendentals in the sim (use ps2_float::libm):\n  {}", bad.join("\n  "));
}

// ---- the other targets ----

/// Builds and runs this file's tests and `tests/replay`'s (the per-tick dump checks) for aarch64 and
/// wasm32 (see the module docs). Needs the rustup
/// targets `aarch64-unknown-linux-musl` and `wasm32-wasip1`, `qemu-aarch64-static` and `node` on `PATH`;
/// fails, naming what is missing, without them. Its own target directory, so the cargo running this test
/// keeps its lock.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
#[ignore = "builds for two more targets (a few minutes): run with --ignored"]
fn the_fixtures_hash_the_same_on_aarch64_and_wasm32() {
    use std::process::Command;

    let tmp = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("platforms");
    std::fs::create_dir_all(&tmp).unwrap();
    // the wasm tests' /tmp: tests/replay writes a file there, and WASI sees only preopened folders
    let wasi_tmp = tmp.join("wasi-tmp");
    std::fs::create_dir_all(&wasi_tmp).unwrap();
    // cargo's runner for wasm32-wasip1: `node <this> <test.wasm> <args>`
    let wasi = tmp.join("wasi-runner.cjs");
    std::fs::write(
        &wasi,
        format!(
            "const {{ WASI }} = require('node:wasi');\n\
             const fs = require('node:fs');\n\
             const wasi = new WASI({{ version: 'preview1', args: process.argv.slice(2),\n\
               env: {{ ...process.env, TMPDIR: '/tmp' }}, preopens: {{ '/tmp': {:?} }}, returnOnExit: true }});\n\
             const mod = new WebAssembly.Module(fs.readFileSync(process.argv[2]));\n\
             process.exitCode = wasi.start(new WebAssembly.Instance(mod, wasi.getImportObject()));\n",
            wasi_tmp.display().to_string()
        ),
    )
    .unwrap();

    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let targets = [
        (
            "aarch64-unknown-linux-musl",
            vec![
                ("CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER", "rust-lld".to_string()),
                ("CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER", "qemu-aarch64-static".to_string()),
            ],
        ),
        ("wasm32-wasip1", vec![("CARGO_TARGET_WASM32_WASIP1_RUNNER", format!("node --no-warnings {}", wasi.display()))]),
    ];
    let mut failed = Vec::new();
    for (target, env) in targets {
        let out = Command::new(&cargo)
            .args(["test", "-p", "game-sim", "--test", "platforms", "--test", "replay", "--target", target])
            .env("CARGO_TARGET_DIR", tmp.join("target"))
            .envs(env)
            .output()
            .unwrap_or_else(|e| panic!("cannot run {cargo}: {e}"));
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        // the fixtures must have run there, not been filtered or cfg'd away
        let ran = text.contains("the_simulation_hashes_the_same_everywhere ... ok")
            && text.contains("the_games_libm_gives_the_same_bits_everywhere ... ok")
            && text.contains("the_ps2_arithmetic_gives_the_same_bits_everywhere ... ok")
            // and tests/replay's per-tick dump checks, with the one that needs a file
            && text.contains("a_fixture_with_dumps_names_the_field_that_broke ... ok")
            && text.contains("run_on_a_converted_fixture_with_dumps_names_the_field ... ok")
            && text.contains("a_recording_loads_from_a_file_and_names_it ... ok");
        eprintln!("---- {target} ----\n{text}");
        if !out.status.success() || !ran {
            failed.push(target);
        }
    }
    assert!(failed.is_empty(), "the fixtures did not pass on {failed:?} (output above)");
}
