#!/usr/bin/env python3
"""B1's check on a real machine, with the real weston and Xwayland (tests/test_display.py uses stand-ins):

    python3 tests/check_display_real.py     (Linux with weston and Xwayland installed; not a gate test)

1. A child process opens a PrivateDisplay with a client on it, and is SIGKILLed: its weston, Xwayland and
   client must be gone within a few seconds (the parent-death signal).
2. A stale display as older kits left one (a weston on `kit-display-<a dead pid>`, detached, with a client on
   its socket): opening a new PrivateDisplay must sweep it.
Prints each finding and exits non-zero when one fails. Only processes this script started are ended by it,
apart from what the sweep itself ends (displays whose owner is dead, which is the point).
"""
import os
import signal
import subprocess as sp
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from ps2kit import platform_ as pf  # noqa: E402

FAILED = []


def check(ok: bool, what: str) -> None:
    print(('ok   ' if ok else 'FAIL ') + what, flush=True)
    if not ok:
        FAILED.append(what)


def on(name: str) -> list[int]:
    """Live pids serving or using display `name`, found by exact argv element or environment value."""
    return [pid for pid, _, argv, env in pf._my_procs()
            if f'--socket={name}' in argv or env.get('WAYLAND_DISPLAY') == name]


def wait_gone(name: str, secs: float = 10) -> list[int]:
    deadline = time.monotonic() + secs
    while (left := on(name)) and time.monotonic() < deadline:
        time.sleep(0.1)
    return left


CHILD = r'''
import os, subprocess, sys, time
sys.path.insert(0, sys.argv[1])
from ps2kit.platform_ import PrivateDisplay
with PrivateDisplay() as env:
    if not env:
        print('NODISPLAY', flush=True); sys.exit(1)
    full = {k: v for k, v in {**os.environ, **env}.items() if v is not None}   # None: drop that variable
    subprocess.Popen(['sleep', '600'], env=full)
    print('UP', env['DISPLAY'], flush=True)
    time.sleep(600)
'''


def killed_owner(root: str) -> None:
    child = sp.Popen([sys.executable, '-c', CHILD, root], stdout=sp.PIPE, text=True)
    line = child.stdout.readline().split()
    if not line or line[0] != 'UP':
        check(False, f'a child opens a private display ({line})')
        child.kill()
        child.wait()
        return
    name = f'{pf.DISPLAY_PREFIX}{child.pid}'
    check(len(on(name)) >= 2, f'{name} runs while its owner lives (pids {on(name)}, X {line[1]})')
    os.kill(child.pid, signal.SIGKILL)
    child.wait()
    left = wait_gone(name)
    check(not left, f'SIGKILL of the owner takes weston and Xwayland with it (left: {left})')
    # the client on DISPLAY outlives its X server (nothing ties it to the owner); sweep's second half ends it
    def stray() -> list[int]:
        return [pid for pid, _, argv, env in pf._my_procs()
                if env.get('DISPLAY') == line[1] and argv[:1] == ['sleep']]
    check(bool(stray()), f'its client on {line[1]} outlives the owner until a sweep (pids {stray()})')
    pf.sweep_displays()
    check(not stray(), f'no client is left on {line[1]} after a sweep (left: {stray()})')


def legacy_stale() -> None:
    dead = sp.Popen(['true'])
    dead.wait()                         # a pid that is surely gone
    name = f'{pf.DISPLAY_PREFIX}{dead.pid}'
    env = {k: v for k, v in os.environ.items() if k not in ('DISPLAY', 'WAYLAND_DISPLAY', 'WAYLAND_SOCKET')}
    weston = sp.Popen(['weston', '--backend=headless', '--renderer=pixman', '--shell=kiosk', f'--socket={name}',
                       '--idle-time=0'], env=env, stdout=sp.DEVNULL, stderr=sp.DEVNULL, start_new_session=True)
    sock = pf.runtime_dir() / name
    deadline = time.monotonic() + 15
    while not sock.exists() and time.monotonic() < deadline:
        time.sleep(0.05)
    client = sp.Popen(['sleep', '600'], env={**env, 'WAYLAND_DISPLAY': name}, start_new_session=True)
    check(sock.exists() and len(on(name)) == 2, f'a stale {name} (owner gone) and its client run (pids {on(name)})')
    with pf.PrivateDisplay() as d:
        check(bool(d), f'a new private display opens ({d or "none"})')
    for p in (weston, client):       # reap them: a zombie child of ours is not alive
        try:
            p.wait(timeout=5)
        except sp.TimeoutExpired:
            pass
    left = on(name)
    check(not left, f'opening it swept the stale {name} and its client (left: {left})')
    for p in (weston, client):
        if p.poll() is None:
            p.kill()
            p.wait()


def main() -> int:
    if not pf.LINUX:
        print('skipped: Linux only')
        return 0
    root = str(Path(__file__).resolve().parent.parent)
    killed_owner(root)
    legacy_stale()
    print('FAILED: ' + '; '.join(FAILED) if FAILED else 'all passed')
    return 1 if FAILED else 0


if __name__ == '__main__':
    sys.exit(main())
