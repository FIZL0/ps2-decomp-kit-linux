# F3 — VU0 macro mode

2026-12-21. Task: `./kit plan F3`.

VU0 macro mode in our ps2-float library: it already had the arithmetic (add, mul, madd, the divider into
Q); this task added what it lacked — `vmax`/`vmini`/`vabs`/`vmr32`, `vclipw` and the clip register, the
MAC and status flags with the flag-setting forms of the ops, and the `R` register's random ops — from
PCSX2's rules, with tests, released as ps2-float v0.4.0 (and ps2-oracle v0.1.6 to match), and pinned here.
No game is configured in this kit, so the op list came from the brief plus another PS2 game's code; it
is not proved against a real game yet. Details in `1-f3-vu0-FINAL.md`.
