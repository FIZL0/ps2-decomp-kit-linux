# T1: the display check on rycs

Status: done. Added one check file; no kit code changed.

## What I did

- Ran B1's check ("displays outlive their owner") on the machine rycs. The check asked for a gate run with
  `[display] private`: no `kit-display` weston should survive a killed run, and the old 12 should be gone.
  I ran the killed-run part directly with this repo's PrivateDisplay instead (see Not verified for why).
- The old 12 are gone. On rycs (up 10 days) `pgrep -a weston` showed 6 `weston --socket=kit-display-<pid>`.
  Every owner pid was alive: `python3 ./kit display cargo test` in openmx gates, 3 to 43 minutes old.
  Each weston was as old as its owner. None of the old 12 remain.
- Added `tests/check_display_real.py`: B1's check with the real weston and Xwayland (`tests/test_display.py`
  uses stand-ins). Two parts:
  - Part 1: a child opens a PrivateDisplay with a client on it and is SIGKILLed. Its weston and Xwayland
    must go, and a sweep leaves no client on its X display.
  - Part 2: a stale weston on `kit-display-<dead pid>`, detached, with a client on its socket, as older kits
    left them. Opening a new PrivateDisplay must sweep both.
- Ran it on rycs from a throwaway copy in `/tmp/kit-t1-check` (ps2kit and tests copied with scp, deleted
  afterwards). All 6 checks passed:
  - ok kit-display-420338 runs while its owner lives
  - ok SIGKILL of the owner takes weston and Xwayland with it (left: [])
  - ok no client is left on :204 after a sweep
  - ok a stale kit-display-420608 (owner gone) and its client run
  - ok a new private display opens
  - ok opening it swept the stale kit-display-420608 and its client (left: [])
  - The 6 live openmx displays were left running.
- Fixed a failure on the first try: the child script passed the PrivateDisplay env straight to Popen, but
  that env holds `WAYLAND_DISPLAY: None` (meaning drop it), and Popen raised TypeError. The fix drops None values.
- `tests/test_display.py` also passes on this desktop (9 passed).

## Finding (not filed)

- openmx's gates on rycs (`/home/rycs/runs/openmx/gates/gate2`) run openmx's own copy of ps2kit. It has
  `PR_SET_PDEATHSIG` but no `sweep_displays`. So a killed openmx gate's display is ended by the parent-death
  signal only. The sweep reaches openmx only when openmx takes a newer kit.
- Not filed as a change: openmx is another project, and nobody asked for a change there.

## Not verified

- A whole openmx gate run killed midway on rycs was not done. It would disturb openmx's running gates, and
  openmx uses its own older kit copy anyway, so it would test that copy rather than this fix. The direct
  check above covers the same behaviour with this repo's code and the real weston.
