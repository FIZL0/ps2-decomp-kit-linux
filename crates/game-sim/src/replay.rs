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
//!   hash mismatch names only the tick. Hashes come from another build or machine of the port. A
//!   [`Fixture`] may carry that build's per-tick dumps too ([`Fixture::of_port`], text form
//!   [`dumps_to_text`]), and then [`verify`] names the first field that differs as well, and so does
//!   [`run`] on the [`Recording`] made from that fixture.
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

use crate::hash::{self, Difference, Dump, Value};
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
    /// Optional: the expected state per frame, every field ([`hash::per_tick_dumps`]; entry `k` is the
    /// state after input `k`). With these, a tick that differs is reported with the first field that
    /// does, as [`hash::first_divergence`] finds it. Their text form is [`dumps_to_text`].
    pub dumps: Vec<Dump>,
}

impl Fixture {
    /// A fixture with only hashes, as one started before per-tick dumps existed.
    pub fn of_hashes(seed: u32, inputs: Vec<Input>, hashes: Vec<u64>) -> Fixture {
        Fixture { seed, inputs, hashes, dumps: Vec::new() }
    }

    /// The port's own hashes and dumps for every tick: a fixture another build or machine checks against.
    pub fn of_port(seed: u32, inputs: Vec<Input>) -> Fixture {
        let hashes = hash::per_tick(seed, &inputs);
        let dumps = hash::per_tick_dumps(seed, &inputs);
        Fixture { seed, inputs, hashes, dumps }
    }
}

/// The first tick at which a [`Fixture`] and the simulation disagree. Its `Display` is one line:
/// `tick 5: ball.vel.y: 0x… | other: 0x…`, the simulation's value first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// 1-based, as [`Sim::ticks`] counts.
    pub tick: u64,
    /// The simulation's hash after that tick.
    pub got: u64,
    /// The fixture's hash for that tick (from `hashes`, else from that tick's dump).
    pub want: u64,
    /// The first field that differs, when the fixture has a dump for that tick; `None` when it has
    /// only the hash, which cannot say which field broke.
    pub field: Option<Difference>,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(d) => write!(f, "tick {}: {d}", self.tick),
            None => write!(f, "tick {}: hash {:#018x} vs {:#018x} (no dump for this tick)", self.tick, self.got, self.want),
        }
    }
}

/// Replay a fixture and return the first tick whose hash or dump disagrees, if any, with the first
/// field that differs when the fixture has that tick's dump. Ticks past the end of `hashes` and
/// `dumps` are not checked. [`run`] does the same for a [`Recording`] made from it (hashes and dumps)
/// and says it in one line.
pub fn verify(f: &Fixture) -> Result<Sim, Divergence> {
    let mut sim = Sim::new(f.seed);
    for (k, &input) in f.inputs.iter().enumerate() {
        sim.tick(input);
        let recorded = f.hashes.get(k);
        let dump = f.dumps.get(k);
        if recorded.is_none() && dump.is_none() {
            continue;
        }
        let got = sim.hash();
        let hash_differs = recorded.is_some_and(|&want| want != got);
        let field = match dump {
            Some(want) => {
                // the same report hash::first_divergence gives, from the state already at hand
                let have = hash::dump(&sim);
                (hash_differs || have != *want).then(|| {
                    have.first_difference(want).unwrap_or_else(|| Difference {
                        // every field matches but the recorded hash does not
                        path: "hash".to_string(),
                        other_path: None,
                        a: Some(Value::U64(got)),
                        b: Some(Value::U64(if hash_differs { recorded.copied().unwrap_or(want.hash) } else { want.hash })),
                    })
                })
            }
            None => None,
        };
        if hash_differs || field.is_some() {
            // the recorded hash that disagrees: `hashes`' entry, else the dump's own `hash = ` line
            let want = if hash_differs { recorded.copied() } else { dump.map(|d| d.hash) }.unwrap_or(got);
            return Err(Divergence { tick: sim.ticks, got, want, field });
        }
    }
    Ok(sim)
}

/// Per-tick dumps as one text, each [`Dump::to_text`] in tick order (each ends on its `hash = ` line).
/// [`dumps_from_text`] reads it back.
pub fn dumps_to_text(dumps: &[Dump]) -> String {
    dumps.iter().map(Dump::to_text).collect()
}

/// Reads what [`dumps_to_text`] wrote: a new dump starts after each `hash = ` line. Errors name the
/// line, counted in the whole text.
pub fn dumps_from_text(text: &str) -> Result<Vec<Dump>, String> {
    let mut dumps = Vec::new();
    let (mut chunk, mut first) = (String::new(), 1);
    for (n, line) in text.lines().enumerate() {
        chunk.push_str(line);
        chunk.push('\n');
        if line.trim_start().starts_with("hash = ") {
            let d = Dump::from_text(&chunk).map_err(|e| renumber(&e, first - 1))?;
            dumps.push(d);
            chunk.clear();
            first = n + 2;
        }
    }
    if !chunk.trim().is_empty() {
        return Err(format!("line {first}: a dump with no `hash = ` line"));
    }
    Ok(dumps)
}

/// `line N: …` from one dump's text, as a line of the whole text that starts `offset` lines later.
fn renumber(e: &str, offset: usize) -> String {
    e.strip_prefix("line ")
        .and_then(|r| r.split_once(':'))
        .and_then(|(n, rest)| Some(format!("line {}:{rest}", n.parse::<usize>().ok()? + offset)))
        .unwrap_or_else(|| e.to_string())
}

/// One field's recorded value at one tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    /// The tick it was read after (0: the initial state).
    pub tick: u64,
    /// The field's path in the state dump ([`hash::dump`]), with `.x` `.y` `.z` `.w` after a vector's
    /// path for one lane: `ball.vel.y`.
    pub path: String,
    /// The value it must hold.
    pub want: Want,
}

/// A recorded value, as it was written. What it means depends on the field it is compared with, so a
/// `3` is the float `3.0` on a float field and the integer 3 on an integer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Exact bits: a float's bit pattern or an integer's value (written in hex).
    Bits(u64),
    /// A whole number (written in decimal): on a float field, that number as a float.
    Int(i64),
    /// A float, as its bits (written with a point or exponent): only for a float field.
    Float(u32),
}

impl Watch {
    /// A float field (or a vector's lane) that must hold exactly `v`.
    pub fn float(tick: u64, path: &str, v: f32) -> Watch {
        Watch { tick, path: path.to_string(), want: Want::Float(v.to_bits()) }
    }

    /// A field that must hold these bits: an integer's value, or a float's bit pattern.
    pub fn bits(tick: u64, path: &str, bits: u64) -> Watch {
        Watch { tick, path: path.to_string(), want: Want::Bits(bits) }
    }
}

impl Want {
    /// The bits this value is on a field like `like` (as [`got_bits`] gives them), or why it cannot be.
    fn on(self, path: &str, like: &Value) -> Result<u64, Problem> {
        let float = matches!(like, Value::F(_));
        Ok(match self {
            Want::Bits(b) => b,
            Want::Float(b) if float => b as u64,
            Want::Float(_) => return Err(Problem::NotAnInteger { path: path.to_string() }),
            Want::Int(i) if float => (i as f32).to_bits() as u64,
            Want::Int(i) => match like {
                Value::U8(_) => i as u8 as u64,
                Value::U16(_) => i as u16 as u64,
                Value::U32(_) => i as u32 as u64,
                Value::I32(_) => i as i32 as u32 as u64,
                _ => i as u64,
            },
        })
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
    /// `(tick, every field after it)` ([`hash::dump`]), for any ticks: a tick whose state differs is
    /// reported with the first field that does ([`Problem::Field`]), and a dump whose fields all match
    /// but whose `hash = ` line does not, as a [`Problem::Hash`].
    pub dumps: Vec<(u64, Dump)>,
}

impl From<&Fixture> for Recording {
    /// The fixture's hashes and per-tick dumps, both at the tick they were recorded after (entry `k` is
    /// tick `k + 1`), so [`run`] names the same tick and field [`verify`] does.
    fn from(f: &Fixture) -> Recording {
        Recording {
            start: Sim::new(f.seed),
            inputs: f.inputs.clone(),
            hashes: f.hashes.iter().enumerate().map(|(k, &h)| (k as u64 + 1, h)).collect(),
            watches: Vec::new(),
            dumps: f.dumps.iter().enumerate().map(|(k, d)| (k as u64 + 1, d.clone())).collect(),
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
    /// The recording checks a tick before its start state's.
    BeforeTheStart { ticks: u64 },
    /// The recording gives a float for an integer field.
    NotAnInteger { path: String },
    /// The state differs from the recording's dump of that tick: the first field that does, the
    /// simulation's value first ([`Dump::first_difference`]).
    Field(Difference),
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tick {}: {}", self.tick, self.what)
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
            Problem::BeforeTheStart { ticks } => write!(f, "checked, but the start state is tick {ticks}"),
            Problem::NotAnInteger { path } => write!(f, "{path} is an integer, and the recording gives a float"),
            Problem::Field(d) => write!(f, "{d}"),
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
/// recording's order (they name a field), then the dump (it names a field too), then the hash.
fn check(rec: &Recording, sim: &Sim, tick: u64) -> Result<(), Mismatch> {
    let fail = |what| Err(Mismatch { tick, what });
    for w in rec.watches.iter().filter(|w| w.tick == tick) {
        let got = match field(sim, &w.path) {
            Ok(v) => v,
            Err(p) => return fail(p),
        };
        let want = match w.want.on(&w.path, &got) {
            Ok(b) => b,
            Err(p) => return fail(p),
        };
        if got_bits(&got) != want {
            return fail(Problem::Value { path: w.path.clone(), got, want });
        }
    }
    for (_, want) in rec.dumps.iter().filter(|(t, _)| *t == tick) {
        let have = hash::dump(sim);
        if let Some(d) = have.first_difference(want) {
            return fail(Problem::Field(d));
        }
        if have.hash != want.hash {
            return fail(Problem::Hash { got: have.hash, want: want.hash });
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
/// and return the first one that disagrees. Watches at the start state's tick (0 for `Sim::new`) check
/// the start state. A check before the start state or past the last input is a mismatch too, not a
/// check skipped.
pub fn run(rec: &Recording) -> Result<Sim, Mismatch> {
    let mut sim = rec.start.clone();
    let first = sim.ticks;
    let last = first + rec.inputs.len() as u64;
    let ticks = || rec.watches.iter().map(|w| w.tick).chain(rec.hashes.iter().map(|h| h.0)).chain(rec.dumps.iter().map(|d| d.0));
    if let Some(tick) = ticks().filter(|&t| t < first).min() {
        return Err(Mismatch { tick, what: Problem::BeforeTheStart { ticks: first } });
    }
    let past = ticks().filter(|&t| t > last).min();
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
        Recording { start, inputs, hashes, watches: Vec::new(), dumps: Vec::new() }
    }

    /// Reads a recording file. One item per line, `#` starts a comment:
    ///
    /// ```text
    /// seed 0x12345678              the start state: Sim::new(seed); must come first
    /// set ball.vel.y 0.0           then any of its fields as the game had them, before the inputs
    /// input 0x0010 -5 12           one tick: buttons, stick x, stick y
    /// input 0 0 0 x30              the same input for 30 ticks
    /// hash 413 0x481ba2a2d10eb072  Sim::hash after tick 413
    /// watch 413 ball.vel.y 1.5     a field after tick 413: a number as written (on a float field
    /// watch 413 rng 0x2a           `3` is 3.0), or exact bits in hex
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
                let seed = uint(words[1]).and_then(|s| u32::try_from(s).ok()).ok_or_else(|| bad("seed is 32 bits"))?;
                rec = Some(Recording { start: Sim::new(seed), inputs: Vec::new(), hashes: Vec::new(), watches: Vec::new(), dumps: Vec::new() });
                continue;
            }
            let rec = rec.as_mut().ok_or_else(|| bad("no `seed N` line before this"))?;
            match (words[0], words.len()) {
                ("set", 3) => {
                    if !rec.inputs.is_empty() {
                        return Err(bad("`set` is the start state: before the first input"));
                    }
                    let want = number(words[2]).ok_or_else(|| bad("not a value"))?;
                    set(&mut rec.start, words[1], want).map_err(|p| bad(&p.to_string()))?;
                }
                ("input", 4 | 5) => {
                    let buttons = uint(words[1]).and_then(|b| u16::try_from(b).ok()).ok_or_else(|| bad("buttons are 16 bits"))?;
                    let x = words[2].parse::<i8>().map_err(|_| bad("stick x is -128..127"))?;
                    let y = words[3].parse::<i8>().map_err(|_| bad("stick y is -128..127"))?;
                    let times = match words.get(4) {
                        Some(r) => r.strip_prefix('x').and_then(|r| r.parse::<usize>().ok()).filter(|&n| n > 0).ok_or_else(|| bad("repeat is xN, N at least 1"))?,
                        None => 1,
                    };
                    rec.inputs.extend(std::iter::repeat_n(Input { buttons, stick: (x, y) }, times));
                }
                ("hash", 3) => {
                    let tick = words[1].parse().map_err(|_| bad("not a tick"))?;
                    rec.hashes.push((tick, uint(words[2]).ok_or_else(|| bad("not a hash"))?));
                }
                ("watch", 4) => {
                    let tick = words[1].parse().map_err(|_| bad("not a tick"))?;
                    let want = number(words[3]).ok_or_else(|| bad("not a value"))?;
                    rec.watches.push(Watch { tick, path: words[2].to_string(), want });
                }
                _ => return Err(bad("expected seed, set, input, hash or watch")),
            }
        }
        rec.ok_or_else(|| "no `seed N` line".to_string())
    }

    /// [`Recording::from_text`] of a file; errors name the file.
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Recording, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Recording::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Sets one field of a start state (a vector by lane), as a `set` line does. Destructures the state, so
/// a field added to it does not compile until it is here too; and checks the result against the dump,
/// so a path this misses is an error, not a field silently left as it was.
fn set(sim: &mut Sim, path: &str, want: Want) -> Result<(), Problem> {
    let like = field(sim, path)?;
    let bits = want.on(path, &like)?;
    let b32 = bits as u32;
    {
        let Sim { ticks, rng, ball } = &mut *sim;
        let crate::physics::Ball { pos, vel, spin } = ball;
        let lane = |p: &str| ["x", "y", "z", "w"].iter().position(|&l| path.strip_prefix(p) == Some(l));
        match path {
            "ticks" => *ticks = bits,
            "rng" => *rng = b32,
            "ball.spin" => *spin = ps2_float::F(f32::from_bits(b32)),
            _ => {
                if let Some(k) = lane("ball.pos.") {
                    pos.0[k] = f32::from_bits(b32);
                } else if let Some(k) = lane("ball.vel.") {
                    vel.0[k] = f32::from_bits(b32);
                }
            }
        }
    }
    match field(sim, path) {
        Ok(v) if got_bits(&v) == bits => Ok(()),
        _ => Err(Problem::NoField { path: path.to_string() }),
    }
}

/// `0x…` hex or a plain decimal integer, unsigned.
fn uint(s: &str) -> Option<u64> {
    match s.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// A recorded value as written: hex bits, a whole number, or a float (a point, an exponent, `NaN`, `inf`).
fn number(s: &str) -> Option<Want> {
    if s.starts_with("0x") {
        return uint(s).map(Want::Bits);
    }
    if let Ok(i) = s.parse::<i64>() {
        return Some(Want::Int(i));
    }
    s.parse::<f32>().ok().map(|f| Want::Float(f.to_bits()))
}
