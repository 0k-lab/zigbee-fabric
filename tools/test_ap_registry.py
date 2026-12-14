"""Offline Path 1 inventory checks with synthetic private state."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

A, B = "0200000000010001", "0200000000010002"
ADDR = "127.0.0.1:20001"


class Registry(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.aps = self.root / "aps.txt"
        self.write(self.aps, b"v1\n")
        self.write(self.root / "coordinator.conf", b"coordinator_eui=0200000000000abc\n")
        for n, eui in enumerate((A, B), 1):
            (self.root / eui).mkdir(mode=0o700)
            self.write(self.root / ("issued-" + eui), f"{n:04x} {n:016x}\n".encode())
            self.write(self.root / eui / "linux.state", bytes([n])*32 + n.to_bytes(8, "big") + bytes(24))
        self.rev = self.cli("list").split()[1]

    def write(self, path, data):
        path.write_bytes(data)
        path.chmod(0o600)

    def cli(self, *args, fail=False):
        before = self.aps.read_bytes()
        cmd = [sys.executable, "-B", Path(__file__).with_name("ap-registry.py"), "--fabric", self.root]
        result = subprocess.run([*cmd, *args], capture_output=True, text=True)
        self.assertEqual(result.returncode, int(fail), result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        if fail:
            self.assertEqual(before, self.aps.read_bytes())
        return result.stdout

    def test_atomic_and_stale(self):
        old = self.aps.stat()
        self.cli("enroll", A, ADDR, "--revision", self.rev)
        self.assertNotEqual(self.aps.stat().st_ino, old.st_ino)
        self.assertEqual(self.aps.stat().st_mode & 0o777, 0o600)
        self.cli("revoke", A, "--revision", self.rev, fail=True)
        rev = self.cli("list").split()[1]
        self.cli("enroll", B, ADDR, "--revision", rev, fail=True)
        self.cli("revoke", A, "--revision", rev)
        self.assertEqual(self.aps.read_bytes(), b"v1\n")
        self.assertTrue((self.root / ("issued-" + A)).exists())

    def test_invalid_enrollment(self):
        for eui, addr in [("unknown", ADDR), (A, "1.1.1.1:9"), (B, "127.0.0.1:0")]:
            self.cli("enroll", eui, addr, "--revision", self.rev, fail=True)
        self.write(self.root / A / "linux.state.floor", bytes(32))
        self.cli("enroll", A, ADDR, "--revision", self.rev, fail=True)
        state = self.root / B / "linux.state"
        state.unlink()
        state.symlink_to(self.root / A / "linux.state")
        self.cli("enroll", B, ADDR, "--revision", self.rev, fail=True)

    def test_duplicate_and_malformed(self):
        row = f"{A} {ADDR}\n".encode()
        for text in [b"v1", b"v1\n" + row*2, b"v2\n"]:
            self.write(self.aps, text)
            self.cli("check", fail=True)
        self.write(self.aps, b"v1\n")
        self.write(self.root / ("issued-" + B), b"0001 0000000000000002\n")
        self.cli("list", fail=True)


if __name__ == "__main__":
    unittest.main()
