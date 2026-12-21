//! The replay harness (`game_sim::replay`): a recording run through the simulation and checked tick by
//! tick, with the first mismatch said in one line.

use game_sim::replay::{self, Fixture, Mismatch, Problem, Recording, Want, Watch};
use game_sim::hash::Value;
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
    w.want = Want::Bits(2.85f32.to_bits() as u64 + 1);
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
    let wants: Vec<Want> = rec.watches.iter().map(|w| w.want).collect();
    assert_eq!(wants, [Want::Float(0x3fc0_0000), Want::Bits(0x3fc0_0000), Want::Int(42), Want::Int(-1), Want::Float(1000f32.to_bits())]);
}

#[test]
fn a_number_means_what_its_field_is() {
    // a whole number on a float field is that float, not its bits
    assert!(replay::run(&Recording::from_text("seed 7\nwatch 0 ball.vel.y 3\nwatch 0 rng 7\n").unwrap()).is_ok());
    // negative on a 64-bit field is 64 bits wide
    let mut rec = serve();
    rec.start.ticks = u64::MAX;
    rec.inputs.clear();
    rec.watches = vec![Watch { tick: u64::MAX, path: "ticks".into(), want: Want::Int(-1) }];
    assert!(replay::run(&rec).is_ok());
    // a float on an integer field is an error, not a comparison of bits
    let rec = Recording::from_text("seed 7\nwatch 0 rng 7.0\n").unwrap();
    assert_eq!(err(&rec).to_string(), "tick 0: rng is an integer, and the recording gives a float");
}

#[test]
fn a_check_before_the_start_state_is_a_mismatch() {
    let mut start = Sim::new(1);
    start.ticks = 50;
    let mut rec = Recording::of_port(start, vec![Input::default(); 3]);
    rec.watches.push(Watch::bits(10, "rng", 1));
    assert_eq!(err(&rec).to_string(), "tick 10: checked, but the start state is tick 50");
}

#[test]
fn the_text_sets_the_start_state() {
    let text = "seed 7\nset ticks 200\nset ball.vel.y 0.0\nset ball.pos.x -1.5\nset ball.spin 0x3f000000\nset rng 9\n\
                input 0 0 0 x2\nwatch 200 ball.vel.y 0.0\nwatch 201 ball.vel.y -0.15\nwatch 202 rng 9\n";
    let rec = Recording::from_text(text).unwrap();
    assert_eq!(rec.start.ball.spin, F(0.5));
    assert_eq!(rec.start.ball.pos.0[0], -1.5);
    assert_eq!(replay::assert_replays(&rec).ticks, 202);

    let e = Recording::from_text("seed 7\nset ball.foo 1\n").unwrap_err();
    assert!(e.starts_with("line 2: ball.foo is not a field of the state"), "{e}");
    let e = Recording::from_text("seed 7\ninput 0 0 0\nset rng 1\n").unwrap_err();
    assert!(e.starts_with("line 3: `set` is the start state"), "{e}");
    assert!(Recording::from_text("seed 7\nset ball.vel 1\n").is_err());
    assert!(Recording::from_text("seed 7\ninput 0 0 0 x0\n").unwrap_err().contains("at least 1"));
}

#[test]
fn a_recording_loads_from_a_file_and_names_it() {
    // TMPDIR first: std::env::temp_dir panics on wasm32-wasi ("not supported by WASI yet"), and on Linux
    // it reads TMPDIR anyway
    let tmp = std::env::var_os("TMPDIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    // and process::id panics there too ("no pids on this platform"): one wasm run has the folder alone
    let pid = if cfg!(target_os = "wasi") { 0 } else { std::process::id() };
    let dir = tmp.join(format!("game-sim-replay-{pid}"));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("serve.rec");
    std::fs::write(&file, SERVE).unwrap();
    assert_eq!(Recording::load(&file).unwrap().inputs.len(), 15);
    std::fs::write(&file, "seed 7\nbogus\n").unwrap();
    let e = Recording::load(&file).unwrap_err();
    assert!(e.contains("serve.rec: line 2:"), "{e}");
    std::fs::remove_file(&file).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    assert!(Recording::load(dir.join("missing.rec")).unwrap_err().contains("missing.rec"));
}

#[test]
fn a_fixture_is_a_recording_of_its_hashes() {
    let inputs = vec![Input::default(); 12];
    let mut f = Fixture::of_hashes(3, inputs.clone(), game_sim::hash::per_tick(3, &inputs));
    assert!(replay::run(&Recording::from(&f)).is_ok());
    f.hashes[4] ^= 1;
    let e = replay::verify(&f).unwrap_err();
    assert_eq!(e.tick, 5);
    assert_eq!(e.field, None, "a hash alone cannot name the field");
    assert!(e.to_string().starts_with("tick 5: hash "), "{e}");
    assert_eq!(err(&Recording::from(&f)).tick, 5, "both count ticks alike");
}

/// Ten ticks of no input, then a button held: the ball moves, so its fields change every tick.
fn rally() -> Vec<Input> {
    let mut inputs = vec![Input::default(); 10];
    inputs.extend(serve().inputs.into_iter().skip(10));
    inputs.extend(vec![Input::default(); 15]);
    inputs
}

#[test]
fn a_fixture_with_dumps_names_the_field_that_broke() {
    let f = Fixture::of_port(7, rally());
    assert_eq!(f.dumps.len(), f.inputs.len());
    assert!(replay::verify(&f).is_ok(), "the port's own dumps match");

    // one bit of one field (lane y of ball.vel) at tick 12 (entry 11), then the dumps travel as text
    let mut edited = f.dumps.clone();
    let field = edited[11].fields.iter_mut().find(|x| x.path == "ball.vel").expect("the dump has ball.vel");
    let Value::Vf(mut lanes) = field.value else { panic!("ball.vel is a vector") };
    lanes[1] ^= 1;
    field.value = Value::Vf(lanes);
    let text = replay::dumps_to_text(&edited);

    let mut bad = f.clone();
    bad.dumps = replay::dumps_from_text(&text).expect("the edited text reads");
    assert_eq!(bad.dumps, edited, "the text form reads back exactly");
    let e = replay::verify(&bad).unwrap_err();
    assert_eq!(e.tick, 12);
    let d = e.field.as_ref().expect("a dump names the field");
    assert_eq!(d.path, "ball.vel");
    assert_eq!(d.b, Some(Value::Vf(lanes)), "the fixture's value is the second");
    assert!(e.to_string().starts_with("tick 12: ball.vel: "), "{e}");

    // the same answer as hash::first_divergence over the same dumps
    let (tick, diff) = game_sim::hash::first_divergence(bad.seed, &bad.inputs, &bad.dumps).unwrap();
    assert_eq!((tick, &diff), (e.tick, d));

    // with the hashes gone, the dumps alone still catch it
    bad.hashes.clear();
    assert_eq!(replay::verify(&bad).unwrap_err().tick, 12);
}

#[test]
fn a_changed_hash_with_a_dump_still_names_a_field() {
    let mut f = Fixture::of_port(7, rally());
    f.hashes[6] ^= 1 << 40;
    let e = replay::verify(&f).unwrap_err();
    assert_eq!(e.tick, 7);
    // every field matches the dump: the report says the hash line is what differs
    assert_eq!(e.field.as_ref().unwrap().path, "hash");
    assert_eq!(e.want, f.hashes[6]);
}

#[test]
fn a_changed_hash_line_in_a_dump_is_named_as_first_divergence_names_it() {
    let mut f = Fixture::of_port(7, rally());
    f.dumps[8].hash ^= 1; // tick 9's `hash = ` line; every field and `hashes` still match
    let e = replay::verify(&f).unwrap_err();
    assert_eq!(e.tick, 9);
    assert_eq!(e.want, f.dumps[8].hash);
    assert_ne!(e.got, e.want);
    let (tick, diff) = game_sim::hash::first_divergence(f.seed, &f.inputs, &f.dumps).unwrap();
    assert_eq!((tick, &diff), (e.tick, e.field.as_ref().unwrap()));
    assert_eq!(diff.path, "hash");

    // run() on the converted fixture: the same tick, and the dump's hash as the recorded one
    let m = err(&Recording::from(&f));
    assert_eq!(m.tick, 9);
    assert_eq!(m.what, Problem::Hash { got: e.got, want: f.dumps[8].hash });
}

#[test]
fn run_on_a_converted_fixture_with_dumps_names_the_field() {
    let f = Fixture::of_port(7, rally());
    let rec = Recording::from(&f);
    assert_eq!(rec.dumps.len(), f.dumps.len(), "the dumps come along");
    assert!(replay::run(&rec).is_ok(), "the port's own dumps replay");

    // one bit of ball.vel's lane y at tick 12 (entry 11)
    let mut bad = f.clone();
    let field = bad.dumps[11].fields.iter_mut().find(|x| x.path == "ball.vel").expect("the dump has ball.vel");
    let Value::Vf(mut lanes) = field.value else { panic!("ball.vel is a vector") };
    lanes[1] ^= 1;
    field.value = Value::Vf(lanes);

    let m = err(&Recording::from(&bad));
    assert_eq!(m.tick, 12);
    let Problem::Field(d) = &m.what else { panic!("a dump names the field, not just the hash: {m}") };
    assert_eq!(d.path, "ball.vel");
    assert_eq!(d.b, Some(Value::Vf(lanes)), "the fixture's value is the second");
    // the same tick, field and line as verify gives
    let v = replay::verify(&bad).unwrap_err();
    assert_eq!(Some(d), v.field.as_ref());
    assert_eq!(m.to_string(), v.to_string());
    assert!(m.to_string().starts_with("tick 12: ball.vel: "), "{m}");

    // with the hashes gone, the dumps alone still name it
    bad.hashes.clear();
    assert_eq!(err(&Recording::from(&bad)), m);
}

#[test]
fn a_dump_past_the_last_input_is_a_mismatch() {
    let f = Fixture::of_port(7, vec![Input::default(); 4]);
    let mut rec = Recording::from(&f);
    rec.inputs.pop();
    rec.hashes.clear(); // the dump of tick 4 alone is past the end
    let m = err(&rec);
    assert_eq!(m.what, Problem::PastTheEnd { ticks: 3 });
}

#[test]
fn dump_text_with_a_bad_line_names_its_line_in_the_whole_text() {
    let f = Fixture::of_port(7, vec![Input::default(); 3]);
    let text = replay::dumps_to_text(&f.dumps);
    let per = f.dumps[0].to_text().lines().count();
    // break the second dump's ball.spin line: its number counts the first dump's lines too
    let n = f.dumps[0].to_text().lines().position(|l| l.starts_with("ball.spin ")).unwrap() + 1;
    let broken: String = text
        .lines()
        .enumerate()
        .map(|(k, l)| if k + 1 == per + n { "ball.spin f = zz\n".to_string() } else { format!("{l}\n") })
        .collect();
    let e = replay::dumps_from_text(&broken).unwrap_err();
    assert!(e.starts_with(&format!("line {}:", per + n)), "{e}");
    let cut: String = text.lines().take(per + 1).map(|l| format!("{l}\n")).collect();
    assert!(replay::dumps_from_text(&cut).unwrap_err().contains("no `hash = ` line"));
}
