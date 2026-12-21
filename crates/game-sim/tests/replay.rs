//! The replay harness (`game_sim::replay`): a recording run through the simulation and checked tick by
//! tick, with the first mismatch said in one line.

use game_sim::replay::{self, Fixture, Mismatch, Problem, Recording, Watch};
use game_sim::{Input, Sim};
use ps2_float::{F, Vf};

/// A recording as a file would hold it. Its values are the port's own (the example has no game behind
/// it), read off a known-good build: the serve from `Sim::new`, falling under gravity.
const SERVE: &str = "\
# a serve: seed 7, ten ticks of no input, then five with a button held
seed 7
input 0 0 0 x10
input 0x0010 -5 12 x5
watch 0 ball.vel.y 3.0        # the initial state is checked as tick 0
watch 0 ball.spin 1.0
watch 0 rng 7
watch 1 ball.vel.y 2.85
watch 2 ball.vel.x 0.5
watch 15 ticks 15
";

fn serve() -> Recording {
    Recording::from_text(SERVE).expect("the fixture reads")
}

/// A recording whose hash after each tick, and whose `ball.vel.y` at the end, are the port's own.
fn recorded() -> Recording {
    let mut rec = serve();
    let full = Recording::of_port(rec.start.clone(), rec.inputs.clone());
    rec.hashes = full.hashes;
    let end = replay::run(&serve()).unwrap();
    rec.watches.push(Watch::float(15, "ball.vel.y", f32::from_bits(end.ball.vel.0[1].to_bits())));
    rec
}

fn err(rec: &Recording) -> Mismatch {
    replay::run(rec).expect_err("the replay must find the change")
}

#[test]
fn the_fixture_reads_with_its_inputs_and_checks() {
    let rec = serve();
    assert_eq!(rec.start.rng, 7);
    assert_eq!(rec.inputs.len(), 15);
    assert_eq!(rec.inputs[9], Input::default());
    assert_eq!(rec.inputs[10], Input { buttons: 0x10, stick: (-5, 12) });
    assert_eq!(rec.watches.len(), 6);
    assert_eq!(rec.watches[3], Watch::float(1, "ball.vel.y", 2.85));
}

#[test]
fn a_matching_recording_replays_to_its_end() {
    let sim = replay::assert_replays(&recorded());
    assert_eq!(sim.ticks, 15);
}

#[test]
fn a_changed_value_is_one_line_with_the_tick_field_and_both_values() {
    let mut rec = recorded();
    // the recorded value one bit off, at tick 1: the shape of a real port's last-bit divergence
    let w = rec.watches.iter_mut().find(|w| w.tick == 1).unwrap();
    w.bits += 1;
    let m = err(&rec);
    assert_eq!(m.tick, 1);
    assert_eq!(m.to_string(), "tick 1: ball.vel.y 2.85 vs 2.8500001");
    assert!(!m.to_string().contains('\n'));
}

#[test]
fn the_first_tick_that_differs_is_the_one_reported() {
    let mut rec = recorded();
    rec.watches.push(Watch::float(9, "ball.spin", 9.0));
    rec.watches.push(Watch::float(4, "ball.pos.y", 9.0));
    let m = err(&rec);
    assert_eq!(m.tick, 4, "{m}");
    assert!(m.to_string().starts_with("tick 4: ball.pos.y "), "{m}");
    assert!(m.to_string().ends_with(" vs 9.0"), "{m}");
}

#[test]
fn a_watch_names_the_field_where_the_hash_could_not() {
    let mut rec = recorded();
    let k = rec.hashes.iter().position(|h| h.0 == 6).unwrap();
    rec.hashes[k].1 ^= 1;
    let m = err(&rec);
    assert_eq!(m.tick, 6);
    assert!(matches!(m.what, Problem::Hash { .. }));
    assert!(m.to_string().starts_with("tick 6: hash 0x"), "{m}");

    // the same tick with a watch on the field too: the watch is checked first, and names it
    rec.watches.push(Watch::float(6, "ball.vel.y", 1.0));
    assert!(err(&rec).to_string().starts_with("tick 6: ball.vel.y "));
}

#[test]
fn the_initial_state_is_checked_at_tick_zero() {
    let mut rec = recorded();
    rec.start.ball.spin = F(0.5);
    assert_eq!(err(&rec).to_string(), "tick 0: ball.spin 0.5 vs 1.0");
}

#[test]
fn a_recording_can_start_from_any_state() {
    let mut start = Sim::new(1);
    start.ball.vel = Vf([0.0, 0.0, 0.0, 0.0]);
    start.ticks = 100;
    let mut rec = Recording::of_port(start, vec![Input::default(); 3]);
    assert_eq!(rec.hashes[0].0, 101, "ticks count on from the start state's");
    rec.watches.push(Watch::float(101, "ball.vel.y", -0.15));
    rec.watches.push(Watch::bits(103, "ticks", 103));
    assert_eq!(replay::assert_replays(&rec).ticks, 103);
}

#[test]
fn integers_read_in_decimal_and_negative_zero_is_not_zero() {
    let mut rec = serve();
    rec.watches = vec![Watch::bits(0, "rng", 8)];
    assert_eq!(err(&rec).to_string(), "tick 0: rng 7 vs 8");

    let mut rec = serve();
    rec.start.ball.spin = F(0.0);
    rec.watches = vec![Watch::float(0, "ball.spin", -0.0)];
    assert_eq!(err(&rec).to_string(), "tick 0: ball.spin 0.0 vs -0.0");
}

#[test]
fn two_values_that_read_the_same_show_their_bits() {
    let mut rec = serve();
    rec.start.ball.spin = F(f32::from_bits(0x7fc0_0000));
    rec.watches = vec![Watch::bits(0, "ball.spin", 0x7fc0_0001)];
    assert_eq!(err(&rec).to_string(), "tick 0: ball.spin NaN vs NaN (0x7fc00000 vs 0x7fc00001)");
}

#[test]
fn a_watch_the_state_cannot_answer_is_a_mismatch_not_a_pass() {
    let mut rec = serve();
    rec.watches.push(Watch::float(3, "player.vel.x", 1.5));
    assert_eq!(err(&rec).to_string(), "tick 3: player.vel.x is not a field of the state");

    let mut rec = serve();
    rec.watches.push(Watch::bits(3, "ball.vel", 0));
    assert_eq!(err(&rec).to_string(), "tick 3: ball.vel is a vector: watch one lane, as ball.vel.x");

    let mut rec = serve();
    rec.hashes.push((16, 0));
    assert_eq!(err(&rec).to_string(), "tick 16: checked, but the inputs end at tick 15");
}

#[test]
fn a_bad_line_is_named() {
    let e = Recording::from_text("seed 1\ninput 0 0\n").unwrap_err();
    assert!(e.starts_with("line 2: "), "{e}");
    assert!(Recording::from_text("input 0 0 0\n").unwrap_err().starts_with("line 1: no `seed N`"));
    assert!(Recording::from_text("seed 1\nwatch 1 rng one\n").unwrap_err().starts_with("line 2: not a value"));
    assert!(Recording::from_text("seed 1\ninput 0 200 0\n").unwrap_err().starts_with("line 2: stick x"));
    assert!(Recording::from_text("# nothing\n").is_err());
}

#[test]
fn values_read_as_floats_hex_bits_or_integers() {
    let rec = Recording::from_text("seed 1\nwatch 0 a 1.5\nwatch 0 b 0x3fc00000\nwatch 0 c 42\nwatch 0 d -1\nwatch 0 e 1e3\n").unwrap();
    let bits: Vec<u64> = rec.watches.iter().map(|w| w.bits).collect();
    assert_eq!(bits, [0x3fc0_0000, 0x3fc0_0000, 42, 0xffff_ffff, 1000f32.to_bits() as u64]);
}

#[test]
fn a_fixture_is_a_recording_of_its_hashes() {
    let inputs = vec![Input::default(); 12];
    let mut f = Fixture { seed: 3, hashes: game_sim::hash::per_tick(3, &inputs), inputs };
    assert!(replay::run(&Recording::from(&f)).is_ok());
    f.hashes[4] ^= 1;
    let (tick, _, _) = replay::verify(&f).unwrap_err();
    assert_eq!(tick, 5);
    assert_eq!(err(&Recording::from(&f)).tick, 5, "both count ticks alike");
}
