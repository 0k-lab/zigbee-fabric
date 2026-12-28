"""Exercise the installer journal with real temporary releases and no system services."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import install


class SwitchTests(unittest.TestCase):
    eui = "0200000000000001"

    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.live = root / "zigbee-fabric"
        self.owner = root / "owner"
        self.units = root / "units"
        self.owner.mkdir()
        self.units.mkdir()
        self.enterContext(patch.multiple(install, LIVE=self.live, OWNER=self.owner, TEMPLATES=self.units))
        self.enterContext(patch.object(install.time, "sleep"))
        self.enterContext(patch.object(install, "check_variant"))
        self.run_command = self.enterContext(patch.object(install, "run"))
        self.enterContext(patch.object(install, "unpack", self.unpack))
        self.a = install.release_path("a" * 64)
        self.b = install.release_path("b" * 64)
        self.a.mkdir(mode=0o755)
        self.version = "1"
        self.unpack(self.a)
        install.publish(self.a, self.live)
        self.version = "2"

    def unpack(self, root, machine=None):
        (root / "bin").mkdir()
        (root / "bin/fabric-coordinator").write_text(self.version)
        for unit in install.UNITS:
            (root / unit).write_text(self.version)
        for module in ("zigbee2mqtt", "zigbee-herdsman"):
            path = root / "build/zigbee2mqtt/node_modules" / module
            path.mkdir(parents=True)
            (path / "package.json").write_text('{"version":"1.0"}')
        return "b" * 64

    def switch(self, action):
        install.change(SimpleNamespace(action=action, eui=self.eui), install.UNITS)

    def check_original(self):
        self.assertEqual(self.live.readlink(), self.a)
        for unit in install.UNITS:
            self.assertEqual((self.units / unit).read_text(), "1")
        self.assertNotIn("pending", install.releases(self.eui))

    def test_adopt_update_rollback_and_reuse(self):
        self.switch("update")
        self.assertEqual(self.live.readlink(), self.b)
        self.switch("rollback")
        self.check_original()
        self.run_command.reset_mock()
        with self.assertRaisesRegex(SystemExit, "No previous"):
            self.switch("rollback")
        self.run_command.assert_not_called()
        self.switch("update")
        self.assertEqual(self.live.readlink(), self.b)

    def test_interrupted_switch_before_and_after_publication(self):
        for command in ("disable", "daemon-reload", "enable"):
            with self.subTest(command=command):
                def interrupt(*args):
                    if args[:2] == ("systemctl", command):
                        raise KeyboardInterrupt
                self.run_command.side_effect = interrupt
                with self.assertRaises(KeyboardInterrupt):
                    self.switch("update")
                self.assertEqual(self.live.readlink(), self.a if command == "disable" else self.b)
                self.run_command.side_effect = None
                for action in ("update", "rollback"):
                    with self.assertRaisesRegex(SystemExit, "Interrupted switch"):
                        self.switch(action)
                self.switch("recover")
                self.check_original()

    def test_one_failed_service_restores_and_reports_failure(self):
        def fail_observer(*args):
            if args[1] == "is-active" and args[-1] == install.UNITS[-1] and self.live.readlink() == self.b:
                raise subprocess.CalledProcessError(3, args)
        self.run_command.side_effect = fail_observer
        with self.assertRaisesRegex(SystemExit, "Previous release restored"):
            self.switch("update")
        self.check_original()

    def test_failed_restore_remains_recoverable(self):
        def fail_start(*args):
            if args[:2] == ("systemctl", "start"):
                raise subprocess.CalledProcessError(1, args)
        self.run_command.side_effect = fail_start
        with self.assertRaises(subprocess.CalledProcessError):
            self.switch("update")
        self.assertIn("pending", install.releases(self.eui))
        self.run_command.side_effect = None
        self.switch("recover")
        self.check_original()

    def test_tampered_fallback_refused_before_stop(self):
        self.switch("update")
        self.run_command.reset_mock()
        file = self.a / install.UNITS[0]
        file.write_text("changed")
        with self.assertRaisesRegex(SystemExit, "release has changed"):
            self.switch("rollback")
        file.unlink()
        file.symlink_to(self.b / file.name)
        with self.assertRaisesRegex(SystemExit, "Unsafe release"):
            self.switch("rollback")
        self.run_command.assert_not_called()
        self.assertEqual(self.live.readlink(), self.b)

    def test_changed_client_requires_migration_before_stop(self):
        package = self.a / "build/zigbee2mqtt/node_modules/zigbee2mqtt/package.json"
        package.write_text('{"version":"0.9"}')
        with self.assertRaisesRegex(SystemExit, "Client change"):
            self.switch("update")
        self.run_command.assert_not_called()
        self.assertEqual(self.live.readlink(), self.a)

    def test_interrupted_rollback_preserves_retry(self):
        self.switch("update")
        with patch.object(install, "activate", side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                self.switch("rollback")
        self.switch("recover")
        self.assertEqual(self.live.readlink(), self.b)
        self.switch("rollback")
        self.check_original()

    def test_stale_candidate_cannot_be_reused(self):
        self.b.mkdir()
        self.unpack(self.b)
        (self.b / "bin/fabric-coordinator").write_bytes(b"modified")
        with self.assertRaisesRegex(SystemExit, "release has changed"):
            self.switch("update")
        self.run_command.assert_not_called()
        self.assertEqual(self.live.readlink(), self.a)

    def test_corrupt_record_and_unexpected_link_fail_closed(self):
        self.switch("update")
        self.run_command.reset_mock()
        install.publish(self.a, self.live)
        with self.assertRaisesRegex(SystemExit, "Unexpected live"):
            self.switch("rollback")
        (self.owner / "releases.json").write_text("{")
        with self.assertRaises(json.JSONDecodeError):
            self.switch("recover")
        self.run_command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
