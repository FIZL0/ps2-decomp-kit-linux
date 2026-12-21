#!/usr/bin/env python3
"""B1's check on a real machine, with the real weston and Xwayland (tests/test_display.py uses stand-ins):

    python3 tests/check_display_real.py [--browser]   (Linux with weston and Xwayland; not a gate test)

`--browser` runs part 1 a second time with a real chromium window as the client, whose crashpad handlers
keep DISPLAY after the X server is gone (what piled up on rycs).

1. A child process opens a PrivateDisplay with a client on it, and is SIGKILLed: its weston, Xwayland and
   client must be gone within a few seconds (the parent-death signal).
2. A stale display as older kits left one (a weston on `kit-display-<a dead pid>`, detached, with a client on
   its socket): opening a new PrivateDisplay must sweep it.
Prints each finding and exits non-zero when one fails. Only processes this script started are ended by it,
apart from what the sweep itself ends (displays whose owner is dead, which is the point).
"""
import os
import shutil
import signal
import subprocess as sp
import sys
import tempfile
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
    subprocess.Popen(sys.argv[2:], env=full, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print('UP', env['DISPLAY'], flush=True)
    time.sleep(600)
'''


def browser(tmp: str) -> list[str]:
    """A real chromium window as the client (it starts crashpad handlers that keep DISPLAY): `--browser`."""
    exe = next((e for e in ('chromium', 'google-chrome-stable', 'chromium-browser') if shutil.which(e)), None)
    if not exe:
        raise SystemExit('--browser: no chromium on PATH')
    return [exe, f'--user-data-dir={tmp}', '--no-first-run', '--no-default-browser-check', '--ozone-platform=x11',
            'about:blank']


def killed_owner(root: str, client: list[str]) -> None:
    child = sp.Popen([sys.executable, '-c', CHILD, root, *client], stdout=sp.PIPE, text=True)
    line = child.stdout.readline().split()
    if line[:1] == ['UP'] and client[0] != 'sleep':
        time.sleep(8)   # let the browser bring up its window and crashpad handlers
    if not line or line[0] != 'UP':
        check(False, f'a child opens a private display ({line})')
        child.kill()
        child.wait()
        return
    name = f'{pf.DISPLAY_PREFIX}{child.pid}'
    check(len(on(name)) >= 2, f'{name} runs while its owner lives (pids {on(name)}, X {line[1]})')
    clients = [(pid, Path(argv[0]).name + (' (crashpad)' if 'crashpad' in ' '.join(argv) else ''))
               for pid, _, argv, env in pf._my_procs() if argv and env.get('DISPLAY') == line[1]]
    check(bool(clients), f'its client runs on {line[1]} ({len(clients)}: {clients[:6]})')
    os.kill(child.pid, signal.SIGKILL)
    child.wait()
    left = wait_gone(name)
    check(not left, f'SIGKILL of the owner takes weston and Xwayland with it (left: {left})')
    # the client on DISPLAY outlives its X server (nothing ties it to the owner); sweep's second half ends it
    def stray() -> list[tuple[int, str]]:
        return [(pid, Path(argv[0]).name + ('' if 'crashpad' not in ' '.join(argv) else ' (crashpad)'))
                for pid, _, argv, env in pf._my_procs() if argv and env.get('DISPLAY') == line[1]]
    if client[0] == 'sleep':   # nothing ends a bare sleep but the sweep
        check(bool(stray()), f'its client on {line[1]} outlives the owner until a sweep ({stray()})')
    else:                      # a browser may end by itself once its X server is gone: either way is fine
        print(f'info what of the browser is left on {line[1]} before a sweep: {stray() or "nothing"}', flush=True)
    pf.sweep_displays()
    deadline = time.monotonic() + 10
    while stray() and time.monotonic() < deadline:
        time.sleep(0.1)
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
    killed_owner(root, ['sleep', '600'])
    if '--browser' in sys.argv[1:]:
        with tempfile.TemporaryDirectory(prefix='kit-display-check-') as tmp:
            killed_owner(root, browser(tmp))
    legacy_stale()
    print('FAILED: ' + '; '.join(FAILED) if FAILED else 'all passed')
    return 1 if FAILED else 0


if __name__ == '__main__':
    sys.exit(main())
