"""Stop optional system services temporarily, retaining their previous state."""

import fcntl
import json
import os
from pathlib import Path
import subprocess
import sys


DIRECTORY = Path('/run/gamer-mode-system')
OVERRIDES = Path('/run/systemd/system')
GROUPS = {
    'tailscale': ('tailscaled-set.service', 'tailscaled-autoconnect.service',
                  'tailscale-wait-online.service', 'tailscaled.service'),
    'docker': ('docker.socket', 'docker.service', 'containerd.service'),
    'printing': ('cups.socket', 'cups.path', 'cups-browsed.service', 'cups.service'),
    'firmware': ('fwupd-refresh.timer', 'fwupd-refresh.service', 'fwupd.service'),
}


def run(*args, check=True):
    return subprocess.run(args, capture_output=True, text=True, check=check, timeout=60)


def active(unit):
    return run('systemctl', 'is-active', '--quiet', unit, check=False).returncode == 0


def save(path, state):
    temporary = path.with_suffix('.tmp')
    temporary.write_text(json.dumps(state))
    temporary.replace(path)


def candidates():
    groups = dict(GROUPS)
    if active('docker.service'):
        result = run('docker', 'ps', '-q', check=False)
        if result.returncode or result.stdout.strip():
            print('Keeping Docker: running containers or unavailable container information.')
            groups.pop('docker')
    if active('cups.service'):
        result = run('lpstat', '-o', check=False)
        if result.returncode or result.stdout.strip():
            print('Keeping printing: queued jobs or unavailable queue information.')
            groups.pop('printing')
    if active('fwupd-refresh.service'):
        groups.pop('firmware')
        print('Keeping firmware services: refresh is running.')
    elif active('fwupd.service'):
        result = run('busctl', 'get-property', 'org.freedesktop.fwupd', '/',
                     'org.freedesktop.fwupd', 'Status', check=False)
        # FWUPD_STATUS_IDLE = 1. Preserve the daemon for all other/unknown states.
        if result.returncode or result.stdout.strip() != 'u 1':
            groups.pop('firmware')
            print('Keeping firmware services: daemon is busy or status is unavailable.')
    return [unit for units in groups.values() for unit in units
            if run('systemctl', 'show', unit, '-p', 'LoadState', '--value',
                   check=False).stdout.strip() == 'loaded']


def dropin(unit):
    return OVERRIDES / (unit + '.d') / '90-gamer-mode.conf'


def restore(path, state):
    # Remove activation guards first; preserve unrelated runtime configuration.
    for unit in state['blocked']:
        dropin(unit).unlink(missing_ok=True)
    run('systemctl', 'daemon-reload')
    for unit in list(reversed(state['restore'])):
        run('systemctl', 'start', unit)
        state['restore'].remove(unit)
        save(path, state)
    path.unlink()


def main():
    if os.geteuid() != 0 or sys.argv[1:] not in (['on'], ['off'], ['status']):
        raise SystemExit('Usage (as root): gamer-mode-system on|off|status')
    DIRECTORY.mkdir(mode=0o700, exist_ok=True)
    path = DIRECTORY / 'state.json'
    with (DIRECTORY / 'lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        state = json.loads(path.read_text()) if path.exists() else None
        action = sys.argv[1]
        if action == 'status':
            print('Stopped system units: ' + ', '.join(state['restore']) if state else
                  'System gaming mode: off')
        elif action == 'off':
            if state:
                restore(path, state)
        elif not state:
            units = candidates()
            state = {'blocked': units, 'restore': [unit for unit in units if active(unit)]}
            # Persist intent before changing services, including inactive units guarded
            # against D-Bus, socket and timer activation for the duration of gaming.
            save(path, state)
            try:
                for unit in units:
                    override = dropin(unit)
                    override.parent.mkdir(parents=True, exist_ok=True)
                    override.write_text('[Unit]\nConditionPathExists=!/run/gamer-mode-system/state.json\n')
                run('systemctl', 'daemon-reload')
                for unit in state['restore']:
                    run('systemctl', 'stop', unit)
            except (OSError, subprocess.SubprocessError, KeyboardInterrupt):
                restore(path, state)
                raise


if __name__ == '__main__':
    try:
        main()
    except (OSError, subprocess.SubprocessError, ValueError) as error:
        print(f'gamer-mode-system: {error}', file=sys.stderr)
        sys.exit(1)
