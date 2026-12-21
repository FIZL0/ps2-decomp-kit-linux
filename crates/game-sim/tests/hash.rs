//! The state hash and its dump mode (`game_sim::hash`).

use game_sim::hash::{self, Dump, Value};
use game_sim::{Input, Sim};
use ps2_float::F;

fn run(seed: u32, ticks: usize) -> Sim {
    let mut sim = Sim::new(seed);
    for _ in 0..ticks {
        sim.tick(Input::default());
    }
    sim
}

/// The walk feeds the same bytes, in the same order, as the hand-written hash it replaced, so the
/// pinned cross-platform value in lib.rs's tests still holds.
#[test]
fn the_walk_keeps_the_pinned_hash() {
    assert_eq!(run(1, 100).hash(), 0x481b_a2a2_d10e_b072);
    assert_eq!(hash::hash(&run(1, 100)), run(1, 100).hash());
}

#[test]
fn the_dump_walks_every_field_and_hashes_like_the_hash() {
    let sim = run(3, 10);
    let d = hash::dump(&sim);
    let paths: Vec<&str> = d.fields.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["ticks", "rng", "ball.pos", "ball.vel", "ball.spin"]);
    assert_eq!(d.hash, sim.hash());
    assert_eq!(d.fields[0].value, Value::U64(10));
    assert_eq!(d.fields[1].value, Value::U32(3));
}

#[test]
fn equal_states_have_no_difference() {
    assert_eq!(hash::first_difference(&run(5, 20), &run(5, 20)), None);
}

#[test]
fn the_first_differing_field_is_named_with_both_values() {
    let a = run(5, 20);
    let mut b = a.clone();
    b.ball.spin = F(f32::from_bits(a.ball.spin.to_bits() ^ 1)); // one bit, deep in the state
    assert_ne!(a.hash(), b.hash());
    let d = hash::first_difference(&a, &b).unwrap();
    assert_eq!(d.path, "ball.spin");
    assert_eq!(d.a, Some(Value::F(a.ball.spin.to_bits())));
    assert_eq!(d.b, Some(Value::F(b.ball.spin.to_bits())));
    assert!(d.to_string().starts_with("ball.spin: 0x"), "{d}");

    // two fields differ: the first in walk order is the one reported
    b.rng ^= 1;
    assert_eq!(hash::first_difference(&a, &b).unwrap().path, "rng");
}

#[test]
fn negative_zero_is_a_difference() {
    let mut a = Sim::new(1);
    a.ball.spin = F(0.0);
    let mut b = a.clone();
    b.ball.spin = F(-0.0);
    assert_ne!(a.hash(), b.hash());
    assert_eq!(hash::first_difference(&a, &b).unwrap().path, "ball.spin");
}

#[test]
fn per_tick_hashes_feed_a_replay_fixture() {
    let inputs = vec![Input::default(); 30];
    let hashes = hash::per_tick(9, &inputs);
    assert_eq!(hashes.len(), 30);
    assert_eq!(hashes[29], run(9, 30).hash());
    let f = game_sim::replay::Fixture::of_hashes(9, inputs, hashes);
    assert!(game_sim::replay::verify(&f).is_ok());
}

#[test]
fn first_divergence_names_the_tick_and_the_field() {
    let inputs = vec![Input::default(); 50];
    // recorded "elsewhere", and written out and read back as text the way they would travel
    let mut recorded: Vec<Dump> = hash::per_tick_dumps(2, &inputs)
        .iter()
        .map(|d| Dump::from_text(&d.to_text()).unwrap())
        .collect();
    assert_eq!(hash::first_divergence(2, &inputs, &recorded), None);

    // the other side's ball flew differently from tick 17 on, by one bit of vel's y lane
    for d in &mut recorded[16..] {
        let vel = d.fields.iter_mut().find(|f| f.path == "ball.vel").unwrap();
        if let Value::Vf(l) = &mut vel.value {
            l[1] ^= 1;
        }
        d.hash ^= 1; // stands in for its own hash, which would differ too
    }
    let (tick, d) = hash::first_divergence(2, &inputs, &recorded).unwrap();
    assert_eq!((tick, d.path.as_str()), (17, "ball.vel"));

    // a field that differs is found even when the recorded hash line was left matching
    let mut stale = hash::per_tick_dumps(2, &inputs);
    stale[4].fields[1].value = Value::U32(99);
    let (tick, d) = hash::first_divergence(2, &inputs, &stale).unwrap();
    assert_eq!((tick, d.path.as_str()), (5, "rng"));

    // a different seed differs at the first tick, in `rng`
    let (tick, d) = hash::first_divergence(4, &inputs, &recorded).unwrap();
    assert_eq!((tick, d.path.as_str()), (1, "rng"));
}

#[test]
fn a_dump_survives_text_exactly() {
    let mut sim = run(11, 7);
    sim.ball.spin = F(-0.0);
    let d = hash::dump(&sim);
    let text = d.to_text();
    assert!(text.contains("ball.spin f = 0x80000000"), "{text}");
    assert_eq!(Dump::from_text(&text).unwrap(), d);
}

#[test]
fn dumps_compared_as_text_name_the_field() {
    let a = hash::dump(&run(11, 7));
    let b = hash::dump(&run(11, 8));
    let a2 = Dump::from_text(&a.to_text()).unwrap();
    let b2 = Dump::from_text(&b.to_text()).unwrap();
    assert_eq!(a2.first_difference(&b2).unwrap().path, "ticks");
}

#[test]
fn a_dump_from_another_build_with_another_field_is_a_difference() {
    let a = hash::dump(&run(1, 3));
    let mut b = a.clone();
    b.fields.insert(2, hash::Field { path: "score".into(), value: Value::U32(0) });
    let d = a.first_difference(&b).unwrap();
    assert_eq!(d.path, "ball.pos");
    assert_eq!(d.other_path.as_deref(), Some("score"));

    let mut short = a.clone();
    short.fields.pop();
    let d = a.first_difference(&short).unwrap();
    assert_eq!((d.path.as_str(), d.b), ("ball.spin", None));
}

#[test]
fn bad_dump_text_names_the_line() {
    let err = Dump::from_text("ticks u64 = 0x1\nrng u32 = zz\nhash = 0x0\n").unwrap_err();
    assert!(err.starts_with("line 2"), "{err}");
}
