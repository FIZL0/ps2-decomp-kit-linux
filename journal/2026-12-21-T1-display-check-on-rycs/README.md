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

## The gate run (after the spec review asked for it)

- On rycs, in a throwaway `/tmp/kit-t1-gate` (this branch's `kit`, `ps2kit`, `tests` by `git archive HEAD`,
  a git repo, `kit.toml` `[build] test = "sh -c 'sleep 300'"`, `gate.toml` `[display] private = true`):
  - `./kit check --no-gate` (pid 517393) started `kit-display-517393` and Xwayland `:205`; the test command
    ran on `:205`.
  - `kill -9` of the gate: 5 s later no weston on `kit-display-517393` and no Xwayland `:205`. The test
    command (sleep, nothing ties it to the gate) still ran, as expected.
  - A second `./kit check --no-gate`: its sweep ended that test command within 5 s. Killed too: its weston
    was gone 5 s later; a last sweep ended its test command.
  - The live openmx displays kept running; every remaining `kit-display` owner was alive afterwards.
    The folder was deleted.
- The script then got a check that the client really outlives the owner before the sweep (the review saw
  that a client already gone would pass), and ran again on rycs from `git archive HEAD`: 7 of 7 passed.

## Not verified

- An openmx gate killed midway was not done: it would disturb openmx's running gates, and openmx runs its
  own older kit copy, so it would test that copy, not this fix. The gate run above uses this kit's gate.

## A real browser (`--browser`)

- `done` refused to skip the browser check, so the script got `--browser`: part 1 again with rycs's
  `/usr/bin/chromium` (own user-data-dir in a temp folder, `--ozone-platform=x11`) as the client.
- Before the kill, `:201` had two `chrome_crashpad_handler` processes and the `linux-entra-sso` native host;
  the chromium main process had already gone by then. After the owner's SIGKILL, weston and Xwayland
  were gone and so were the crashpad handlers, by themselves, before any sweep; the sweep then found nothing.
  The script reports that as an info line, not a check (a browser may end by itself; a bare `sleep` cannot).
  First try had it as a check, which failed for that reason.
- Final run on rycs, `python3 tests/check_display_real.py --browser`: all passed. Folder deleted.
