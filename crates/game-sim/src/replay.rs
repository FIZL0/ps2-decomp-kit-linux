//! The acceptance test for the whole port: same input, same state, frame by frame.
//!
//! The idea, which has caught more bugs in practice than any unit test:
//!
//! 1. Record a session on the real game: the input every frame (`./kit record`), plus whatever state you
//!    can read per frame (positions, scores, an RNG word) and the frame it was read on.
//! 2. Write it to a fixture file next to the test — *not* into git if it contains game data. The text
//!    form is [`Recording::from_text`].
//! 3. Feed the same inputs to [`Sim`] and compare at every tick, not just at the end ([`run`]). The first
//!    disagreement is the bug; everything after it is noise. It comes back as one line
//!    ([`Mismatch`]): `tick 413: ball.vel.y 1.5 vs 1.500001`, the simulation's value first, the
//!    recorded one second.
//! 4. Keep one fixture that is quick (a few seconds of play, run on every `./kit check`) and the long
//!    ones behind `#[ignore]`, with a line in the doc comment saying how to run them.
//!
//! Once it passes, it is also a regression test for every refactor afterwards, and — if the hash is in
//! it — a cross-platform test for free: run the same fixture on wasm32 and aarch64 and the hashes must
//! match exactly.
//!
//! Two things can be recorded per tick, and a recording may hold either or both:
//!
//! - a **hash**: [`Sim::hash`] after that tick. It sees every field but cannot say which one broke, so a
//!   hash mismatch names only the tick. Hashes come from another build or machine of the port.
//! - a **watch value**: one field of the state (`ball.vel.y`, a lane of a vector, or `rng`) and the
//!   value it must hold after that tick, bit for bit. This is what you can read from the real game's
//!   memory, and its mismatch names the field and both values.
//!
//! Tick numbers count as [`Sim::ticks`] does: tick `k` is the state after the `k`-th input, and tick 0 is
//! the initial state, so the initial state is checked the same way, with watch values at tick 0.
//!
//! ```
//! use game_sim::replay::{self, Recording};
//! let text = "seed 7\ninput 0 0 0 x3\nwatch 0 ball.vel.y 3.0\nwatch 2 ball.vel.y 2.0\n";
//! let rec = Recording::from_text(text).unwrap();
//! let err = replay::run(&rec).unwrap_err();
//! // 3.0 - 0.15 - 0.15 on VU0, which chops: not the 2.7 an IEEE machine gives
//! assert_eq!(err.to_string(), "tick 2: ball.vel.y 2.6999998 vs 2.0");
//! ```

#![deny(clippy::float_arithmetic)] // nothing here does float arithmetic: values are compared as bits

use std::fmt;

use crate::hash::{self, Value};
use crate::{Input, Sim};

/// One recorded session, the simple form: a seed, the inputs, and optionally every tick's hash.
#[derive(Clone, Debug, Default)]
pub struct Fixture {
    /// What the original was seeded with.
    pub seed: u32,
    /// One entry per frame.
    pub inputs: Vec<Input>,
    /// Optional: the expected [`Sim::hash`] per frame. Empty means "only the end state is checked",
    /// which is how a fixture starts life before the hashes are trustworthy.
    pub hashes: Vec<u64>,
}

/// Replay a fixture and return the first tick whose hash disagrees, if any, as
/// `(tick, simulation's hash, recorded hash)`. [`run`] does the same for a [`Recording`] and says it in
/// one line.
pub fn verify(f: &Fixture) -> Result<Sim, (u64, u64, u64)> {
    let mut sim = Sim::new(f.seed);
    for (k, &input) in f.inputs.iter().enumerate() {
        sim.tick(input);
        if let Some(&want) = f.hashes.get(k) {
            let got = sim.hash();
            if got != want {
                return Err((sim.ticks, got, want));
            }
        }
    }
    Ok(sim)
}

/// One field's recorded value at one tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    /// The tick it was read after (0: the initial state).
    pub tick: u64,
    /// The field's path in the state dump ([`hash::dump`]), with `.x` `.y` `.z` `.w` after a vector's
    /// path for one lane: `ball.vel.y`.
    pub path: String,
    /// The value: a float's bit pattern, or an integer's value.
    pub bits: u64,
}

impl Watch {
    /// A float field (or a vector's lane) that must hold exactly `v`.
    pub fn float(tick: u64, path: &str, v: f32) -> Watch {
        Watch { tick, path: path.to_string(), bits: v.to_bits() as u64 }
    }

    /// A field that must hold these bits: an integer's value, or a float's bit pattern.
    pub fn bits(tick: u64, path: &str, bits: u64) -> Watch {
        Watch { tick, path: path.to_string(), bits }
    }
}

/// A recorded session: the initial state, the inputs, and what was recorded at which tick.
#[derive(Clone, Debug)]
pub struct Recording {
    /// The state before the first input (usually [`Sim::new`] of the original's seed).
    pub start: Sim,
    /// One entry per tick.
    pub inputs: Vec<Input>,
    /// `(tick, Sim::hash after it)`, for any ticks.
    pub hashes: Vec<(u64, u64)>,
    /// Field values, for any ticks.
    pub watches: Vec<Watch>,
}

impl From<&Fixture> for Recording {
    fn from(f: &Fixture) -> Recording {
        Recording {
            start: Sim::new(f.seed),
            inputs: f.inputs.clone(),
            hashes: f.hashes.iter().enumerate().map(|(k, &h)| (k as u64 + 1, h)).collect(),
            watches: Vec::new(),
        }
    }
}

/// What a replay found wrong, at which tick. Its `Display` is the one-line report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    pub tick: u64,
    pub what: Problem,
}

/// The kinds of [`Mismatch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A watched field holds another value: the simulation's, then the recorded one.
    Value { path: String, got: Value, want: u64 },
    /// The state's hash differs: the simulation's, then the recorded one.
    Hash { got: u64, want: u64 },
    /// The recording watches a field the state does not have (renamed, removed, or a typo).
    NoField { path: String },
    /// The recording watches a whole vector; a watch holds one lane (`.x` `.y` `.z` `.w`).
    WholeVector { path: String },
    /// The recording checks a tick past the end of its inputs.
    PastTheEnd { ticks: u64 },
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tick {}: ", self.tick)?;
        match &self.what {
            Problem::Value { path, got, want } => {
                let (g, w) = (show(got, got_bits(got)), show(got, *want));
                if g == w {
                    // two values that read the same (NaNs with different payloads): show the bits
                    write!(f, "{path} {g} vs {w} ({:#x} vs {:#x})", got_bits(got), want)
                } else {
                    write!(f, "{path} {g} vs {w}")
                }
            }
            Problem::Hash { got, want } => write!(f, "hash {got:#018x} vs {want:#018x}"),
            Problem::NoField { path } => write!(f, "{path} is not a field of the state"),
            Problem::WholeVector { path } => write!(f, "{path} is a vector: watch one lane, as {path}.x"),
            Problem::PastTheEnd { ticks } => write!(f, "checked, but the inputs end at tick {ticks}"),
        }
    }
}

impl std::error::Error for Mismatch {}

/// A field's value as bits, the way a [`Watch`] holds it. A vector's lanes are taken apart before this.
fn got_bits(v: &Value) -> u64 {
    match *v {
        Value::U8(x) => x as u64,
        Value::U16(x) => x as u64,
        Value::U32(x) | Value::F(x) => x as u64,
        Value::U64(x) => x,
        Value::I32(x) => x as u32 as u64,
        Value::Vf(_) => unreachable!("a vector is compared lane by lane"),
    }
}

/// `bits` read as the kind of `like`: floats as their shortest exact reading, integers in decimal.
fn show(like: &Value, bits: u64) -> String {
    match like {
        Value::F(_) => match u32::try_from(bits) {
            Ok(b) => format!("{:?}", f32::from_bits(b)),
            Err(_) => format!("{bits:#x}"),
        },
        Value::I32(_) => match u32::try_from(bits) {
            Ok(b) => (b as i32).to_string(),
            Err(_) => format!("{bits:#x}"),
        },
        _ => bits.to_string(),
    }
}

/// The field at `path` in a dump of `sim`, with a vector's lane taken out as a float.
fn field(sim: &Sim, path: &str) -> Result<Value, Problem> {
    let d = hash::dump(sim);
    if let Some(f) = d.fields.iter().find(|f| f.path == path) {
        return match f.value {
            Value::Vf(_) => Err(Problem::WholeVector { path: path.to_string() }),
            v => Ok(v),
        };
    }
    if let Some((vector, lane)) = path.rsplit_once('.') {
        let k = ["x", "y", "z", "w"].iter().position(|&l| l == lane);
        if let (Some(k), Some(f)) = (k, d.fields.iter().find(|f| f.path == vector))
            && let Value::Vf(l) = f.value
        {
            return Ok(Value::F(l[k]));
        }
    }
    Err(Problem::NoField { path: path.to_string() })
}

/// Every check the recording holds for `tick`, against the state after it: watch values first, in the
/// recording's order (they name a field), then the hash.
fn check(rec: &Recording, sim: &Sim, tick: u64) -> Result<(), Mismatch> {
    let fail = |what| Err(Mismatch { tick, what });
    for w in rec.watches.iter().filter(|w| w.tick == tick) {
        match field(sim, &w.path) {
            Ok(v) if got_bits(&v) == w.bits => {}
            Ok(got) => return fail(Problem::Value { path: w.path.clone(), got, want: w.bits }),
            Err(p) => return fail(p),
        }
    }
    for &(_, want) in rec.hashes.iter().filter(|(t, _)| *t == tick) {
        let got = sim.hash();
        if got != want {
            return fail(Problem::Hash { got, want });
        }
    }
    Ok(())
}

/// Replay a recording from its start state, checking every recorded hash and watch value at its tick,
/// and return the first one that disagrees. Watches at tick 0 check the start state. A check past the
/// last input is a mismatch too (the recording is longer than its inputs), not a check skipped.
pub fn run(rec: &Recording) -> Result<Sim, Mismatch> {
    let mut sim = rec.start.clone();
    let first = sim.ticks;
    let last = first + rec.inputs.len() as u64;
    let past = rec.watches.iter().map(|w| w.tick).chain(rec.hashes.iter().map(|h| h.0)).filter(|&t| t > last).min();
    check(rec, &sim, first)?;
    for &input in &rec.inputs {
        sim.tick(input);
        check(rec, &sim, sim.ticks)?;
    }
    match past {
        Some(tick) => Err(Mismatch { tick, what: Problem::PastTheEnd { ticks: last } }),
        None => Ok(sim),
    }
}

/// Like [`run`], but panics with the one-line report: for a `#[test]`.
pub fn assert_replays(rec: &Recording) -> Sim {
    run(rec).unwrap_or_else(|m| panic!("{m}"))
}

impl Recording {
    /// A recording of the port itself: the hash after every tick of `inputs` from `start`. What a
    /// known-good build writes, for another machine or a later build to [`run`].
    pub fn of_port(start: Sim, inputs: Vec<Input>) -> Recording {
        let mut sim = start.clone();
        let hashes = inputs
            .iter()
            .map(|&i| {
                sim.tick(i);
                (sim.ticks, sim.hash())
            })
            .collect();
        Recording { start, inputs, hashes, watches: Vec::new() }
    }

    /// Reads a recording file. One item per line, `#` starts a comment:
    ///
    /// ```text
    /// seed 0x12345678              the start state: Sim::new(seed); must come first
    /// input 0x0010 -5 12           one tick: buttons, stick x, stick y
    /// input 0 0 0 x30              the same input for 30 ticks
    /// hash 413 0x481ba2a2d10eb072  Sim::hash after tick 413
    /// watch 413 ball.vel.y 1.5     a field after tick 413: a float as written, or
    /// watch 413 rng 0x2a           bits / an integer in hex (or decimal, without a point)
    /// ```
    ///
    /// Errors name the line.
    pub fn from_text(text: &str) -> Result<Recording, String> {
        let mut rec: Option<Recording> = None;
        for (n, line) in text.lines().enumerate() {
            let line = line.split_once('#').map_or(line, |(l, _)| l).trim();
            if line.is_empty() {
                continue;
            }
            let bad = |why: &str| format!("line {}: {why}: {line:?}", n + 1);
            let words: Vec<&str> = line.split_whitespace().collect();
            if words[0] == "seed" {
                if rec.is_some() || words.len() != 2 {
                    return Err(bad("one `seed N` line, first"));
                }
                let seed = u32::try_from(int(words[1]).ok_or_else(|| bad("not a seed"))?).map_err(|_| bad("seed is 32 bits"))?;
                rec = Some(Recording { start: Sim::new(seed), inputs: Vec::new(), hashes: Vec::new(), watches: Vec::new() });
                continue;
            }
            let rec = rec.as_mut().ok_or_else(|| bad("no `seed N` line before this"))?;
            match (words[0], words.len()) {
                ("input", 4 | 5) => {
                    let buttons = int(words[1]).and_then(|b| u16::try_from(b).ok()).ok_or_else(|| bad("buttons are 16 bits"))?;
                    let x = words[2].parse::<i8>().map_err(|_| bad("stick x is -128..127"))?;
                    let y = words[3].parse::<i8>().map_err(|_| bad("stick y is -128..127"))?;
                    let times = match words.get(4) {
                        Some(r) => r.strip_prefix('x').and_then(|r| r.parse::<usize>().ok()).ok_or_else(|| bad("repeat is xN"))?,
                        None => 1,
                    };
                    rec.inputs.extend(std::iter::repeat_n(Input { buttons, stick: (x, y) }, times));
                }
                ("hash", 3) => {
                    let tick = words[1].parse().map_err(|_| bad("not a tick"))?;
                    rec.hashes.push((tick, int(words[2]).ok_or_else(|| bad("not a hash"))?));
                }
                ("watch", 4) => {
                    let tick = words[1].parse().map_err(|_| bad("not a tick"))?;
                    let v = words[3];
                    let bits = match int(v) {
                        Some(b) => b,
                        None => v.parse::<f32>().map_err(|_| bad("not a value"))?.to_bits() as u64,
                    };
                    rec.watches.push(Watch::bits(tick, words[2], bits));
                }
                _ => return Err(bad("expected seed, input, hash or watch")),
            }
        }
        rec.ok_or_else(|| "no `seed N` line".to_string())
    }
}

/// `0x…` hex, or a plain decimal integer (no point, no exponent: those are floats). A negative one is
/// an `i32`'s bits.
fn int(s: &str) -> Option<u64> {
    match s.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None if s.starts_with('-') => s.parse::<i32>().ok().map(|v| v as u32 as u64),
        None => s.parse().ok(),
    }
}
