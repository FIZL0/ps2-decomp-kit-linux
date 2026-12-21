# F5 — matrix and quaternion helpers

2026-12-21. Task: `./kit plan F5`.

F5 adds the matrix and quaternion helpers for bones and cameras to `game_sim::math`, built on F1–F3 with the same op order as the libvu0 sequences the SDK uses. Each sequence is hand-assembled in the test and run on the ps2-oracle EE interpreter. The Rust matches it bit for bit on 10,000 generated inputs per function, and all 11 tests pass. No game is configured yet, so the op order is not yet checked against a real game's functions, and the quaternion sequences are our own choice. Slerp and quaternion-from-matrix are left out until F4 and a game are available. Details are in 1-f5-matrix-FINAL.md.
