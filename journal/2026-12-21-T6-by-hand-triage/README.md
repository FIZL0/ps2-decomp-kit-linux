# T6: Triage the Try these by hand list

Status: done. The by-hand list is down to 1 check. No code changed.

## What the list held

The list (the runner's `by-hand.json` in the main checkout's `.runner/outcome/`, not in git) held 11 checks,
more than `by_hand_max` (10).

## What each check became

- F1 (EE FPU ops) and F2 (madd/msub) against the game's own code: dropped, duplicates of O2 (oracle coverage
  for F1–F4 against the real code), which is queued.
- F3 (count VU0 ops in the game's disassembly) and F5 (matrix op order vs the game's): filed as one task, T8,
  after D1.
- D0 (read EXAMPLE.md and PROVING.md against the output): agent work, filed as T7.
- D2 (`./kit extract --list` on a real disc): stale. T4 ran it on Hot Shots Tennis (commit d04aa75).
- A2 "replay a fixture recorded from the real game": dropped, it is the work of I3 (input recording) and S8
  (the acceptance run), both queued.
- A2 "run the fixture on wasm32 and aarch64": dropped, done by A3 and T3 (qemu-aarch64-static and node WASI).
- C7 (oracle flags vs a real PCSX2 capture): this machine has PCSX2 and a BIOS, so it is agent work, filed
  as T9. T2 (F3's skipped flag check vs PCSX2) overlaps it, so T2 got a note pointing at T9.
- A3 and T3 (the hashes on real arm64 hardware): one duplicate check, kept as one. This machine and rycs are
  x86-64. This is the one check left for a person.

Result: 1 check left on the list.

## How the list was changed

The runner has no command to drop one by-hand check, so the file was rewritten by hand. It now holds only
A3, and the `"triage": "T6"` key was kept (the old file was copied to the session scratchpad first; it
is not kept in the repo). The runner removes that key itself when T6 lands.

## Not verified

- How the run page shows the list after T6 lands. The runner hides the list while the triage task is open.
