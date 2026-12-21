//! The state hash: one walk over the whole simulation state, used two ways.
//!
//! - **Hash mode** ([`hash`]): every field's bytes, in a fixed order, through [`state_hash`] (FNV-1a,
//!   integer-only). This is [`Sim::hash`], the number a replay fixture records per tick.
//! - **Dump mode** ([`dump`], [`Dump`]): the same walk, but every field is kept with its path
//!   (`ball.vel`, `ticks`). Two dumps compared with [`Dump::first_difference`] name the first field
//!   that differs and both values, which turns "the hash broke at tick 412" into "at tick 412,
//!   `ball.vel` lane y is `0x3fc00000` here and `0x3fbfffff` there".
//!
//! Because both modes run the *same* [`Walk`] impl, a field is either in the hash and the dump, or in
//! neither. And every impl here destructures its struct (`let Sim { ticks, rng, ball } = self;`), so
//! adding a field to the state without walking it is a compile error, not a replay test that passes
//! over a divergence it cannot see.
//!
//! A dump is also text ([`Dump::to_text`], [`Dump::from_text`]): one `path = hex` line per field. Write
//! one per tick on two machines, or from two builds, and compare them anywhere.
//!
//! ```
//! use game_sim::{hash, Input, Sim};
//! let a = Sim::new(1);
//! let mut b = a.clone();
//! b.tick(Input::default());
//! let d = hash::first_difference(&a, &b).expect("a tick changes the state");
//! assert_eq!(d.path, "ticks");
//! ```

#![deny(clippy::float_arithmetic)] // a hash is integers only; nothing here does float arithmetic

use std::fmt;

use ps2_float::{F, Vf};

use crate::{physics::Ball, state_hash, Input, Sim};

/// Anything that is part of the simulation state. Walk every field, in a fixed order, through the
/// [`Walker`]'s methods; destructure `self` so a new field cannot be forgotten.
pub trait Walk {
    fn walk(&self, w: &mut Walker);
}

/// One field's value as the walk saw it. Floats are kept as bit patterns: `-0.0` is not `0.0` here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    I32(i32),
    /// An EE FPU scalar, as its bits.
    F(u32),
    /// A VU0 vector, as the bits of x, y, z, w.
    Vf([u32; 4]),
}

impl Value {
    /// The bytes the hash eats: little-endian, floats as their bits.
    fn hash_into(&self, h: u64) -> u64 {
        match *self {
            Value::U8(v) => state_hash(&[v], h),
            Value::U16(v) => state_hash(&v.to_le_bytes(), h),
            Value::U32(v) | Value::F(v) => state_hash(&v.to_le_bytes(), h),
            Value::U64(v) => state_hash(&v.to_le_bytes(), h),
            Value::I32(v) => state_hash(&v.to_le_bytes(), h),
            Value::Vf(l) => l.iter().fold(h, |h, b| state_hash(&b.to_le_bytes(), h)),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Value::U8(_) => "u8",
            Value::U16(_) => "u16",
            Value::U32(_) => "u32",
            Value::U64(_) => "u64",
            Value::I32(_) => "i32",
            Value::F(_) => "f",
            Value::Vf(_) => "vf",
        }
    }

    fn parse(kind: &str, text: &str) -> Option<Value> {
        let hex = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok();
        let words: Vec<&str> = text.split_whitespace().collect();
        let one = || if words.len() == 1 { hex(words[0]) } else { None };
        Some(match kind {
            "u8" => Value::U8(u8::try_from(one()?).ok()?),
            "u16" => Value::U16(u16::try_from(one()?).ok()?),
            "u32" => Value::U32(u32::try_from(one()?).ok()?),
            "u64" => Value::U64(one()?),
            "i32" => Value::I32(u32::try_from(one()?).ok()? as i32),
            "f" => Value::F(u32::try_from(one()?).ok()?),
            "vf" => {
                if words.len() != 4 {
                    return None;
                }
                let mut l = [0u32; 4];
                for (d, s) in l.iter_mut().zip(&words) {
                    *d = u32::try_from(hex(s)?).ok()?;
                }
                Value::Vf(l)
            }
            _ => return None,
        })
    }
}

/// Exact hex first (that is what is compared), then the float reading for a person.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Value::U8(v) => write!(f, "{v:#04x}"),
            Value::U16(v) => write!(f, "{v:#06x}"),
            Value::U32(v) => write!(f, "{v:#010x}"),
            Value::U64(v) => write!(f, "{v:#018x}"),
            Value::I32(v) => write!(f, "{:#010x} ({v})", v as u32),
            Value::F(b) => write!(f, "{b:#010x} ({:?})", f32::from_bits(b)),
            Value::Vf(l) => {
                let fl = l.map(f32::from_bits);
                write!(f, "{:#010x} {:#010x} {:#010x} {:#010x} ({:?})", l[0], l[1], l[2], l[3], fl)
            }
        }
    }
}

/// One field of a dump: where it lives in the state, and what it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Dotted path from the state's root, e.g. `ball.vel`.
    pub path: String,
    pub value: Value,
}

/// The walker a [`Walk`] impl feeds. In hash mode it only folds the hash; in dump mode it also keeps
/// every field with its path.
pub struct Walker {
    hash: u64,
    prefix: String,
    fields: Option<Vec<Field>>,
}

impl Walker {
    fn new(seed: u64, keep: bool) -> Walker {
        Walker { hash: seed, prefix: String::new(), fields: keep.then(Vec::new) }
    }

    /// The hash so far.
    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// One leaf field. The name is not hashed (renaming a field keeps the hashes), only the value.
    pub fn value(&mut self, name: &str, value: Value) {
        self.hash = value.hash_into(self.hash);
        if let Some(fields) = &mut self.fields {
            fields.push(Field { path: format!("{}{name}", self.prefix), value });
        }
    }

    /// A nested part of the state, walked under `name.`.
    pub fn part(&mut self, name: &str, part: &impl Walk) {
        let len = self.prefix.len();
        self.prefix.push_str(name);
        self.prefix.push('.');
        part.walk(self);
        self.prefix.truncate(len);
    }

    /// A list of parts, walked as `name[0].`, `name[1].`… The length is walked first, as `name.len`,
    /// so a list that grew is a difference at its length, not a shifted comparison of what follows.
    pub fn list<T: Walk>(&mut self, name: &str, items: &[T]) {
        self.value(&format!("{name}.len"), Value::U64(items.len() as u64));
        for (k, item) in items.iter().enumerate() {
            self.part(&format!("{name}[{k}]"), item);
        }
    }

    pub fn u8(&mut self, name: &str, v: u8) {
        self.value(name, Value::U8(v));
    }
    pub fn u16(&mut self, name: &str, v: u16) {
        self.value(name, Value::U16(v));
    }
    pub fn u32(&mut self, name: &str, v: u32) {
        self.value(name, Value::U32(v));
    }
    pub fn u64(&mut self, name: &str, v: u64) {
        self.value(name, Value::U64(v));
    }
    pub fn i32(&mut self, name: &str, v: i32) {
        self.value(name, Value::I32(v));
    }
    pub fn f(&mut self, name: &str, v: F) {
        self.value(name, Value::F(v.to_bits()));
    }
    pub fn vf(&mut self, name: &str, v: Vf) {
        self.value(name, Value::Vf(v.to_bits()));
    }
}

/// The state's hash: the walk in hash mode. `Sim::hash` is this.
pub fn hash(state: &impl Walk) -> u64 {
    hash_seeded(state, 0)
}

/// The walk in hash mode, continuing from a running hash (`0` starts a fresh one).
pub fn hash_seeded(state: &impl Walk, seed: u64) -> u64 {
    let mut w = Walker::new(seed, false);
    state.walk(&mut w);
    w.hash
}

/// The walk in dump mode: every field with its path, in walk order.
pub fn dump(state: &impl Walk) -> Dump {
    let mut w = Walker::new(0, true);
    state.walk(&mut w);
    Dump { fields: w.fields.unwrap_or_default(), hash: w.hash }
}

/// The first field that differs between two states, or `None` when every field matches.
pub fn first_difference(a: &impl Walk, b: &impl Walk) -> Option<Difference> {
    dump(a).first_difference(&dump(b))
}

/// Every field of one state, and its hash (the same number [`hash`] gives).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    pub fields: Vec<Field>,
    pub hash: u64,
}

/// Where two dumps first disagree. `None` on a side means that dump has no field there (it ended, or
/// it walks a different field at that place: see `path` and `other_path`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The field's path in the first dump (or the second's, when the first has ended).
    pub path: String,
    /// When the two dumps walk different fields at this place, the second dump's path.
    pub other_path: Option<String>,
    pub a: Option<Value>,
    pub b: Option<Value>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |v: &Option<Value>| v.map_or("(missing)".to_string(), |v| v.to_string());
        match &self.other_path {
            Some(other) => write!(f, "{}: {} | other has {}: {}", self.path, show(&self.a), other, show(&self.b)),
            None => write!(f, "{}: {} | other: {}", self.path, show(&self.a), show(&self.b)),
        }
    }
}

impl Dump {
    /// The first field, in walk order, whose path or value differs.
    pub fn first_difference(&self, other: &Dump) -> Option<Difference> {
        let n = self.fields.len().max(other.fields.len());
        for k in 0..n {
            match (self.fields.get(k), other.fields.get(k)) {
                (Some(a), Some(b)) if a == b => continue,
                (Some(a), Some(b)) => {
                    let other_path = (a.path != b.path).then(|| b.path.clone());
                    return Some(Difference { path: a.path.clone(), other_path, a: Some(a.value), b: Some(b.value) });
                }
                (Some(a), None) => {
                    return Some(Difference { path: a.path.clone(), other_path: None, a: Some(a.value), b: None })
                }
                (None, Some(b)) => {
                    return Some(Difference { path: b.path.clone(), other_path: None, a: None, b: Some(b.value) })
                }
                (None, None) => unreachable!(),
            }
        }
        None
    }

    /// One line per field, `path kind = hex`, then `hash = hex`. Exact: [`Dump::from_text`] reads it
    /// back to the same dump. The float readings in brackets are for a person and are not read back.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for f in &self.fields {
            s.push_str(&format!("{} {} = {}\n", f.path, f.value.kind(), f.value));
        }
        s.push_str(&format!("hash = {:#018x}\n", self.hash));
        s
    }

    /// Reads what [`Dump::to_text`] wrote. Errors name the line that could not be read.
    pub fn from_text(text: &str) -> Result<Dump, String> {
        let mut fields = Vec::new();
        let mut hash = None;
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let bad = || format!("line {}: cannot read {line:?}", n + 1);
            let (head, rest) = line.split_once(" = ").ok_or_else(bad)?;
            let rest = rest.split_once(" (").map_or(rest, |(v, _)| v);
            if head == "hash" {
                hash = Some(u64::from_str_radix(rest.trim_start_matches("0x"), 16).map_err(|_| bad())?);
                continue;
            }
            let (path, kind) = head.rsplit_once(' ').ok_or_else(bad)?;
            let value = Value::parse(kind, rest).ok_or_else(bad)?;
            fields.push(Field { path: path.to_string(), value });
        }
        Ok(Dump { fields, hash: hash.ok_or("no `hash = ` line")? })
    }
}

/// The hash after every tick: entry `k` is [`Sim::hash`] after input `k`. This is what a replay
/// fixture's `hashes` holds.
pub fn per_tick(seed: u32, inputs: &[Input]) -> Vec<u64> {
    let mut sim = Sim::new(seed);
    inputs
        .iter()
        .map(|&i| {
            sim.tick(i);
            sim.hash()
        })
        .collect()
}

/// The dump after every tick: entry `k` is the state after input `k`. Write these as text on one
/// machine or build, and [`first_divergence`] on another names the first tick and field that differ.
pub fn per_tick_dumps(seed: u32, inputs: &[Input]) -> Vec<Dump> {
    let mut sim = Sim::new(seed);
    inputs
        .iter()
        .map(|&i| {
            sim.tick(i);
            dump(&sim)
        })
        .collect()
}

/// Replay `inputs` from `seed` against per-tick dumps recorded elsewhere (another machine, another
/// build, a state read from the real game) and return the first tick (1-based, as [`Sim::ticks`]
/// counts) whose state differs, with the first field that does. Every field is compared each tick,
/// and the recorded hash too. Only ticks that both `inputs` and `expected` cover are compared: ticks
/// past the end of either are not. `None`: every compared tick matched.
pub fn first_divergence(seed: u32, inputs: &[Input], expected: &[Dump]) -> Option<(u64, Difference)> {
    let mut sim = Sim::new(seed);
    for (k, (&i, want)) in inputs.iter().zip(expected).enumerate() {
        sim.tick(i);
        let got = dump(&sim);
        if got != *want {
            let d = got.first_difference(want).unwrap_or_else(|| Difference {
                // every field matches but the recorded hash does not: the dump's hash line was edited
                path: "hash".to_string(),
                other_path: None,
                a: Some(Value::U64(got.hash)),
                b: Some(Value::U64(want.hash)),
            });
            return Some((k as u64 + 1, d));
        }
    }
    None
}

// ---- the state's walk: one impl per state type, each destructuring its struct ----

impl Walk for Sim {
    fn walk(&self, w: &mut Walker) {
        let Sim { ticks, rng, ball } = self;
        w.u64("ticks", *ticks);
        w.u32("rng", *rng);
        w.part("ball", ball);
    }
}

impl Walk for Ball {
    fn walk(&self, w: &mut Walker) {
        let Ball { pos, vel, spin } = self;
        w.vf("pos", *pos);
        w.vf("vel", *vel);
        w.f("spin", *spin);
    }
}
