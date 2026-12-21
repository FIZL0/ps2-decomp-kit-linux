# DONE — the archive

Finished tasks, newest at the top. `./kit plan tick <ID>` moves a line here from `plan/TODO.md`, with its
text intact, so a question like "when did the FPU model land, and what did it not cover?" is one `git log`
away. Nothing is ever edited by hand here either; `./kit plan <ID>` finds a task whichever file it is in.

### Next (in this order)
- [x] **B2** (follow-up, critical) ./kit hands every command it does not own to agent-runner (since, control, status, needs, pause, slots, attach, upgrade…) after runner.use(), the way run and stop already go, instead of 'unknown command' exit 2. openmx's runner feed and control sessions on rycs kept trying './kit since' and './kit control' and failing (agent-runner B71 worked around it by calling the runner itself). ./kit --help names them under keep going; the Windows edition too if it shares cli.py. | files: ps2kit/cli.py, ps2kit/runner.py | test: tests/test_cli.py

- [x] **B1** Headless displays outlive their owner: a weston --socket=kit-display-<pid> (and its Xwayland, plus chromium crashpad handlers on that DISPLAY) keeps running after process <pid> exits; on rycs 12 such displays had piled up over 4-12 days of openmx runs. Tie the display to its owner (kill it on exit, or a parent-death signal) and sweep displays whose owner is dead before starting a new one. | files: ps2kit/platform_.py | test: a check that starts a display from a child process, kills the child, and finds no kit-display weston left
### Phase 4 — the arithmetic, before any ported math
- [x] **F2** `madd.s`/`msub.s` and the accumulator: the product is truncated before the add, so a multiply-add is *not* a multiply then an add. Most of a PS2 game's vector math goes through these, so a wrong one shows up as a tiny drift that takes days to find (ps2-float has them; check, and fix there if this game disagrees) | files: src/fpu.rs | test: ps2-float tests/fpu.rs | journal: f1-ee-fpu
- [x] **F1** The EE FPU (our `ps2-float` library, FIZL0/ps2-float — already ported; check it against this game, fix it there with a test and a tagged release, bump the tag here): add, sub, mul, div, sqrt with the PS2's rules — round toward zero, no denormals (flushed), no NaN or infinity (clamped to the largest magnitude), and the smaller addend masked to the exponent difference minus one guard bit. Port physics before this and you will not know which of the two is wrong | files: src/fpu.rs | test: ps2-float tests/fpu.rs | journal: f1-ee-fpu
