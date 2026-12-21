# D5 — archives (2026-12-21)

## What I did
Nothing in code. The task is to write up the archive format from a hexdump of real entries, then list/extract members. D2 only ran on a synthetic disc (no game chosen: D1 is blocked on which game), so there is no container to dump. A format invented without a real archive would be a guess.

## Next
After D1 lands: `./kit extract --list`, pick the archive-kind files, hexdump three entries side by side, write the layout here and in docs/CONTEXT.md, then code in crates/game-sim/src and the extract-all-members test.

## Not verified
Everything: no disc, no archive, no hexdump. Needs D1 (the game named).
