#!/usr/bin/env python3
"""Self-test for the private headless display (ps2kit/platform_.py `PrivateDisplay`): it never outlives its owner.

    python3 tests/test_display.py          (Linux; no real weston or Xwayland needed, about five seconds)

B1 (2026-12-21): a `weston --socket=kit-display-<pid>`, its Xwayland and the chromium crashpad handlers on that
DISPLAY kept running after process <pid> was killed; twelve of them had piled up on one machine over days of runs.
What this holds the display to:

* a display started from a child process goes away when that child is killed (SIGKILL: no `__exit__` runs);
* a display left behind by a dead owner (as the old code left them), with a client still on its DISPLAY, is swept
  away when the next display starts, and a display whose owner is alive is left alone.

weston and Xwayland are stand-ins on PATH that make the socket and lock files the real ones make and then wait, so
the test runs on machines without weston; XDG_RUNTIME_DIR is a temp dir. Only processes this test started are
ever signalled by the test itself.
"""
from __future__ import annotations

import os
import signal
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

ok = fail = 0


def check(cond, what: str) -> None:
    global ok, fail
    print(('  ok   ' if cond else '  FAIL ') + what)
    ok, fail = ok + bool(cond), fail + (not cond)


FAKE_WESTON = '''#!/usr/bin/env python3
import os, signal, sys, time
name = next(a.split('=', 1)[1] for a in sys.argv if a.startswith('--socket='))
sock = os.path.join(os.environ['XDG_RUNTIME_DIR'], name)
open(sock, 'w').close()
def bye(*_):
    try: os.unlink(sock)
    except OSError: pass
    os._exit(0)
signal.signal(signal.SIGTERM, bye)
while True: time.sleep(1)
'''

FAKE_XWAYLAND = '''#!/usr/bin/env python3
import os, signal, sys, time
n = next(a[1:] for a in sys.argv if a.startswith(':'))
lock, sock = f'/tmp/.X{n}-lock', f'/tmp/.X11-unix/X{n}'
os.makedirs('/tmp/.X11-unix', exist_ok=True)
fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
os.write(fd, f'{os.getpid():10d}\\n'.encode()); os.close(fd)
open(sock, 'w').close()
def bye(*_):
    for p in (lock, sock):
        try: os.unlink(p)
        except OSError: pass
    os._exit(0)
signal.signal(signal.SIGTERM, bye)
while True: time.sleep(1)
'''

# The owner: starts a display, starts a client on it the way chromium starts its crashpad handler (a session of
# its own, so it is no child the display's servers could take down with them), says both, and waits to be killed.
OWNER = '''
import os, subprocess, sys, time
from ps2kit import platform_ as plat
d = plat.PrivateDisplay('640x480')
with d as env:
    if not env:
        print('no display:', d.why, flush=True)
        sys.exit(1)
    c = subprocess.Popen(['sleep', '300'], env=plat.with_env(dict(os.environ), env), start_new_session=True)
    print(env['DISPLAY'], c.pid, flush=True)
    time.sleep(300)
'''


def procs() -> list[tuple[int, list[str], dict[str, str]]]:
    """(pid, argv, environ) of this user's processes."""
    out = []
    for d in Path('/proc').iterdir():
        if not d.name.isdigit():
            continue
        try:
            if d.stat().st_uid != os.getuid():
                continue
            argv = [a.decode(errors='replace') for a in (d / 'cmdline').read_bytes().split(b'\0') if a]
            env = dict(e.decode(errors='replace').split('=', 1)
                       for e in (d / 'environ').read_bytes().split(b'\0') if b'=' in e)
        except OSError:
            continue
        out.append((int(d.name), argv, env))
    return out


def on_display(name: str, disp: str) -> list[int]:
    """Pids still serving or using display `name` (weston socket) / `disp` (X display), zombies left out."""
    found = []
    for pid, argv, env in procs():
        if f'--socket={name}' in argv or (disp and disp in argv[1:2] + argv[2:3]) or \
                env.get('WAYLAND_DISPLAY') == name or (disp and env.get('DISPLAY') == disp):
            try:
                if Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()[0] != 'Z':
                    found.append(pid)
            except OSError:
                pass
    return found


def gone_within(name: str, disp: str, secs: float) -> list[int]:
    deadline = time.monotonic() + secs
    while (left := on_display(name, disp)) and time.monotonic() < deadline:
        time.sleep(0.1)
    return left


def test_display(tmp: Path) -> None:
    bin_ = tmp / 'bin'
    bin_.mkdir()
    for name, body in (('weston', FAKE_WESTON), ('Xwayland', FAKE_XWAYLAND)):
        (bin_ / name).write_text(body)
        (bin_ / name).chmod(0o755)
    rtd = tmp / 'rt'
    rtd.mkdir(mode=0o700)
    os.environ['PATH'] = f'{bin_}{os.pathsep}{os.environ["PATH"]}'
    os.environ['XDG_RUNTIME_DIR'] = str(rtd)
    repo = Path(__file__).resolve().parents[1]
    mine: list[int] = []   # every pid this test learns it started, so the finally can clean up after a failure

    try:
        # 1. the owner is killed outright: its display must not outlive it
        owner = sp.Popen([sys.executable, '-c', OWNER], cwd=repo, stdout=sp.PIPE, text=True)
        mine.append(owner.pid)
        line = owner.stdout.readline().split()
        check(len(line) == 2, f'a child process starts a private display ({line})')
        if len(line) != 2:
            return
        disp, client = line[0], int(line[1])
        mine.append(client)
        name = f'kit-display-{owner.pid}'
        check(bool(on_display(name, disp)), f'its weston and Xwayland run while the owner lives ({disp})')
        owner.send_signal(signal.SIGKILL)
        owner.wait()
        left = gone_within(name, disp, 5)
        servers = [p for p in left if p != client]
        check(not servers, f'killing the owner takes its weston and Xwayland with it (left: {servers})')

        # 2. a display as the old code left them: servers still up, their owner long dead, a client on it
        dead = sp.Popen(['true'])
        dead.wait()
        old = f'kit-display-{dead.pid}'
        legacy = [sp.Popen([str(bin_ / 'weston'), f'--socket={old}'], start_new_session=True)]
        while not (rtd / old).exists():
            time.sleep(0.05)
        stale_x(399)
        legacy.append(sp.Popen([str(bin_ / 'Xwayland'), ':399'], env={**os.environ, 'WAYLAND_DISPLAY': old},
                               start_new_session=True))
        while not Path('/tmp/.X11-unix/X399').exists():
            time.sleep(0.05)
        legacy.append(sp.Popen(['sleep', '300'], env={**os.environ, 'DISPLAY': ':399'}, start_new_session=True))
        mine += [p.pid for p in legacy]
        check(len(on_display(old, ':399')) == 3, 'a display of a dead owner is up as the old code left them')

        # 3. whatever is left on either is swept when the next display starts
        from ps2kit import platform_ as plat
        nxt = plat.PrivateDisplay('640x480')
        with nxt as env:
            check(bool(env), f'the next display starts ({env or nxt.why})')
            time.sleep(0.5)
            check(client not in [pid for pid, _, _ in procs()],
                  'starting the next display ends the client left on the killed owner\'s one')
            left = [p.pid for p in legacy if p.poll() is None]
            check(not left, f'and ends the old display, its Xwayland and its client (left: {left})')
            check(bool(on_display(f'kit-display-{os.getpid()}', env.get('DISPLAY', ''))),
                  'the sweep leaves a display whose owner is alive running')
        check(not gone_within(f'kit-display-{os.getpid()}', env.get('DISPLAY', ''), 5),
              'leaving the block ends that display')
    finally:
        # What this test started, and only that: the pids it was told, and the processes that carry this run's
        # own temp XDG_RUNTIME_DIR (the stand-in servers and the client inherit it; nothing else on the machine can)
        mine += [pid for pid, _, env in procs() if env.get('XDG_RUNTIME_DIR') == str(rtd) and pid != os.getpid()]
        for sig in (signal.SIGTERM, signal.SIGKILL):   # TERM first: the stand-ins remove their lock files on it
            for pid in mine:
                try:
                    os.kill(pid, sig)
                except ProcessLookupError:
                    pass
            time.sleep(0.3)
        for n in (200, 201, 399):
            stale_x(n)


def stale_x(n: int) -> None:
    """Remove X display :n's lock and socket files when the pid in the lock is dead (a stand-in that was killed)."""
    lock = Path(f'/tmp/.X{n}-lock')
    try:
        os.kill(int(lock.read_text().strip()), 0)
    except ProcessLookupError:
        lock.unlink(missing_ok=True)
        Path(f'/tmp/.X11-unix/X{n}').unlink(missing_ok=True)
    except (OSError, ValueError):
        pass


if __name__ == '__main__':
    if not sys.platform.startswith('linux'):
        print('skipped: Linux only')
        sys.exit(0)
    with tempfile.TemporaryDirectory(prefix='kit-display-test-') as t:
        test_display(Path(t))
    print(f'\n{ok} passed, {fail} failed')
    sys.exit(1 if fail else 0)
