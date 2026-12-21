# A1 — state hash

2026-12-21. Task: `./kit plan A1`.

A1 adds a way to walk the simulation state field by field. The same walk is used for two things: hashing the state, and dumping every field with its name so two states can be compared.

The new module is `crates/game-sim/src/hash.rs`. Each state type implements a `Walk` trait and reports its fields to a `Walker`. The walker takes u8, u16, u32, u64, i32, f and vf leaves. A nested struct goes in with `part`. A slice goes in with `list`, and its length is walked first as `name.len`. In hash mode (`hash::hash`, `hash_seeded`) the walk feeds the existing FNV-1a `state_hash`; field names are not hashed. In dump mode (`hash::dump`) every field is kept with its dotted path, such as `ball.vel`, and the result is a `Dump` that also holds the hash.

To find a difference, `Dump::first_difference` (or `hash::first_difference`) names the first field, in walk order, whose value differs. It shows both values as hex bits and as a float. It also reports a field that is missing, or a different field at the same place, which happens when the dump came from another build.

Dumps can be saved as text with `Dump::to_text` and read back with `Dump::from_text`. The text has one `path kind = hex` line per field and a `hash =` line at the end. The round trip is exact, so a dump can be written on one machine or build and compared on another.

For replays there are three more functions. `hash::per_tick` gives the hash after each tick, for a replay fixture. `hash::per_tick_dumps` gives a dump after each tick. `hash::first_divergence(seed, inputs, expected_dumps)` replays the inputs and returns the first tick (counted from 1) and the field that differs from the recorded dumps.

Each `Walk` impl destructures its struct, for example `let Sim { ticks, rng, ball } = self;`. So if someone adds a state field and does not walk it, the code does not compile.

`Sim::hash` and `physics::Ball::hash` in `crates/game-sim/src/lib.rs` now call the walk, so there is one place that defines the hash. The walk feeds the same bytes in the same order as the old hand-written code. The pinned value after 100 ticks from seed 1, 0x481b_a2a2_d10e_b072, did not change, and the existing lib.rs test still passes.

The new tests are in `crates/game-sim/tests/hash.rs`, 11 in all. They cover the pinned hash, dump paths, equal states showing no difference, one flipped bit in `ball.spin` being named, -0.0 and 0.0 counting as different, per-tick hashes checking out as a replay fixture, and `first_divergence` naming tick 17 and `ball.vel` after a one-bit change. They also cover the text round trip, comparing text dumps, a dump with an extra or missing field, and bad text naming its line. `cargo test -p game-sim` passes (2 unit, 5 demo, 11 hash, 2 doctests). `cargo clippy -p game-sim --all-targets` is clean.

One idea was dropped. The first version of `first_divergence` ran two `Sim` values side by side on the same inputs. In one deterministic binary the two states either differ at tick 0 or never differ, so that check could not find anything. It was replaced by comparing against dumps recorded elsewhere.

## Not verified

- The hashes matching on aarch64 and wasm32. These targets are installed here, but nothing can run their binaries (no qemu-aarch64, no wasmtime or wasmer). What was checked instead: `cargo test -p game-sim --target i686-unknown-linux-musl --lib --test hash` passes (2 + 11), so the pinned hash and every test hold on 32-bit x86 too. The code uses only integers (FNV, `to_le_bytes`, float bits), as the old hash did, so it adds no new platform dependence.
- Comparing against the real game's state. There is no disc or capture yet. That needs the frame counter and capture tasks. The dump format is ready for it, but nothing reads the real game's RAM into a `Dump` yet.
