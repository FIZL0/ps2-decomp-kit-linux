# F2 — f1 ee fpu

2026-12-21. Task: `./kit plan F2`.

F1 and F2 were checked together, since they share this journal. F1 covers add, sub, mul, div and sqrt in the EE FPU. F2 covers madd and msub and the accumulator. Both were already in ps2-float at tag v0.3.2, the kit's pinned version and the latest release. The existing tests (21 passed, 0 failed) cover both. Nothing needed fixing, so there is no new release and no tag bump. The check against this game's own code waits on a disc and on task O2. Details are in `1-f1-ee-fpu-PART.md`.
