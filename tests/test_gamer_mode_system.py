import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location(
    'gamer_mode_system', Path(__file__).parents[1] / 'scripts/gamer-mode-system.py')
mode = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mode)


class SystemGamingModeTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        directory = Path(self.tmp.name)
        for name, value in [('DIRECTORY', directory / 'state'),
                            ('OVERRIDES', directory / 'units')]:
            patcher = patch.object(mode, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        self.units = {unit for group in mode.GROUPS.values() for unit in group}
        self.active = self.units - {'containerd.service', 'fwupd-refresh.service'}
        self.calls = []
        self.containers = ''
        self.jobs = ''
        self.firmware_status = 'u 1'
        self.fail = None

    def command(self, *args, check=True):
        self.calls.append(args)
        if args == self.fail:
            self.fail = None
            raise subprocess.CalledProcessError(1, args)
        output, code = '', 0
        if args[:2] == ('systemctl', 'is-active'):
            code = int(args[-1] not in self.active)
        elif args[:2] == ('systemctl', 'show'):
            output = 'loaded'
        elif args[:2] == ('systemctl', 'stop'):
            self.active.discard(args[2])
        elif args[:2] == ('systemctl', 'start'):
            self.active.add(args[2])
        elif args[0] == 'docker':
            output = self.containers
        elif args[0] == 'lpstat':
            output = self.jobs
        elif args[0] == 'busctl':
            output = self.firmware_status
        return subprocess.CompletedProcess(args, code, output)

    def toggle(self, action):
        with patch.object(mode, 'run', self.command), patch.object(mode.os, 'geteuid', return_value=0), \
             patch.object(sys, 'argv', ['helper', action]):
            mode.main()

    def test_restores_previous_units_and_removes_activation_guards(self):
        original = self.active.copy()
        self.toggle('on')
        self.assertFalse(self.active)
        self.assertEqual(len(list(mode.OVERRIDES.glob('*/90-gamer-mode.conf'))), len(self.units))
        stops = [call[2] for call in self.calls if call[:2] == ('systemctl', 'stop')]
        self.assertLess(stops.index('docker.socket'), stops.index('docker.service'))
        self.toggle('off')
        self.assertEqual(self.active, original)
        self.assertFalse(list(mode.OVERRIDES.glob('*/90-gamer-mode.conf')))
        self.assertFalse((mode.DIRECTORY / 'state.json').exists())

    def test_busy_services_are_preserved_and_unguarded(self):
        self.containers = 'container-id'
        self.jobs = 'printer-1 job'
        self.firmware_status = 'u 5'
        self.toggle('on')
        state = json.loads((mode.DIRECTORY / 'state.json').read_text())
        self.assertEqual(state['blocked'], list(mode.GROUPS['tailscale']))
        self.assertIn('docker.service', self.active)
        self.assertIn('cups.service', self.active)
        self.assertIn('fwupd.service', self.active)

    def test_firmware_refresh_preserves_entire_group(self):
        self.active.add('fwupd-refresh.service')
        self.toggle('on')
        self.assertIn('fwupd.service', self.active)
        self.assertFalse(mode.dropin('fwupd-refresh.timer').exists())

    def test_failure_rolls_back_and_restore_failure_can_be_retried(self):
        original = self.active.copy()
        self.fail = ('systemctl', 'stop', 'docker.service')
        with self.assertRaises(subprocess.CalledProcessError):
            self.toggle('on')
        self.assertEqual(self.active, original)
        self.toggle('on')
        self.fail = ('systemctl', 'start', 'docker.service')
        with self.assertRaises(subprocess.CalledProcessError):
            self.toggle('off')
        self.assertTrue((mode.DIRECTORY / 'state.json').exists())
        self.toggle('off')
        self.assertEqual(self.active, original)


if __name__ == '__main__':
    unittest.main()
