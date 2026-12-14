"""Offline Path 1 inventory checks with synthetic private state."""
import fcntl
import hashlib
import hmac
import io
import os
import tarfile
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
        self.assertNotIn("ab"*16, result.stderr + result.stdout)
        if fail:
            self.assertEqual(before, self.aps.read_bytes())
        return result.stdout

    def test_counters_require_matching_private_checkpoint(self):
        eui, epid, key = "0200000000000abc", "1234567890abcdef", "ab"*16
        self.write(self.root / "coordinator.conf",
                   f"coordinator_eui={eui}\nchannel=25\npan=4321\nepid={epid}\nkey={key}\n".encode())
        snapshot = self.root / "coordinator.snapshot"
        floor = self.root / "coordinator.floor"
        self.write(self.aps, b"invalid\n")  # Independent of AP registry and transport state.
        data = bytearray(95)
        data[0], data[3] = 1, 25
        data[5:15] = bytes.fromhex(epid + "4321")[::-1]
        data[17:25] = bytes.fromhex(eui)[::-1]
        data[25:41] = bytes.fromhex(key)
        data[42:46] = (65536).to_bytes(4, "little")
        data[81:85] = (0xffffffff).to_bytes(4, "little")
        self.write(floor, f"{eui} 65536 4294967295\n".encode())
        for version in (1, 2):
            data[0] = version
            self.write(snapshot, data + bytes(version - 1))
            self.assertEqual(self.cli("counters"),
                             "source=coordinator-checkpoint assumed_reservation_size=65536\n"
                             "NWK reserved_through=65536 remaining_to_max=4294901759 "
                             "full_reservations=65534 status=normal\n"
                             "APS reserved_through=4294967295 remaining_to_max=0 "
                             "full_reservations=0 status=blocked\n")
        legacy = self.cli("counters", "--reservation-size", "16777216")
        self.assertIn("assumed_reservation_size=16777216", legacy)
        self.assertIn("full_reservations=255 status=normal", legacy)
        for size in ("0", "-1", "4294967296"):
            self.assertEqual(self.cli("counters", "--reservation-size", size, fail=True), "")
        snapshot.chmod(0o644)
        self.assertEqual(self.cli("counters", fail=True), "")
        self.write(snapshot, data)
        self.assertEqual(self.cli("counters", fail=True), "")
        self.write(snapshot, data + bytes(1))
        for value in (f"{eui} 65537 4294967295\n", f"{eui} 65536 1\n", f"{A} 65536 4294967295\n"):
            self.write(floor, value.encode())
            self.assertEqual(self.cli("counters", fail=True), "")

    @unittest.skipUnless(os.environ.get("FABRIC_IMPORTER"), "requires the built coordinator and OpenSSL 3+")
    def test_encrypted_pilot_candidate(self):
        importer = os.environ["FABRIC_IMPORTER"]
        tc, epid = "0200000000000abc", "1234567890abcdef"
        config = self.root / "coordinator.conf"
        self.write(config, f"coordinator_eui={tc}\nchannel=25\npan=4321\nepid={epid}\nkey={'ab'*16}\n".encode())
        data = bytearray(96)
        data[:5] = bytes([2, 0, 1, 25, 0])
        data[5:15] = bytes.fromhex(epid+"4321")[::-1]
        data[17:25] = bytes.fromhex(tc)[::-1]
        data[25:41] = bytes.fromhex("ab"*16)
        data[42:46] = (65536).to_bytes(4, "little")
        data[46:62] = b"ZigBeeAlliance09"
        data[81:85] = (131072).to_bytes(4, "little")
        self.write(self.root / "coordinator.floor", f"{tc} 65536 131072\n".encode())
        self.write(self.aps, f"v1\n{A} {ADDR}\n{B} 127.0.0.1:20002\n".encode())
        data[93:95] = (2).to_bytes(2, "little")
        for n, eui in enumerate([A,B], 1):
            raw = bytes.fromhex(eui)[::-1]
            data[-1:-1] = raw + n.to_bytes(4, "little")
            bundle = self.root / eui
            state = (bundle / "linux.state").read_bytes()[:40] + (4096).to_bytes(8, "big") + \
                    ((1 << 63) | n).to_bytes(8, "big") + n.to_bytes(8, "big")
            self.write(bundle / "linux.state", state)
            self.write(bundle / "linux.state.floor",
                       hmac.digest(state[:32], b"ZLS2 floor v1"+raw+state[32:], "sha256"))
        self.write(self.root / "coordinator.snapshot", data)
        self.assertIn("replay=2", self.cli("check", "--importer", importer))
        with tempfile.TemporaryDirectory() as temp:
            key, cert, archive = (Path(temp) / n for n in ("key", "cert", "archive"))
            subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                            "-subj", "/CN=fixture", "-keyout", key, "-out", cert],
                           check=True, capture_output=True)
            args = ("backup", "--importer", importer, "--recipient", cert, "--output", archive)
            with config.open("rb") as owner:
                fcntl.flock(owner, fcntl.LOCK_EX)
                self.cli(*args, fail=True)
            self.assertFalse(archive.exists())
            self.cli(*args)
            self.cli(*args, fail=True)
            clear = subprocess.check_output(["openssl", "cms", "-decrypt", "-binary", "-inform", "DER",
                                             "-recip", cert, "-inkey", key, "-in", archive])
            with tarfile.open(fileobj=io.BytesIO(clear)) as tar:
                self.assertEqual(tar.extractfile("coordinator.snapshot").read(), data)
                self.assertTrue(tar.extractfile("pan.candidate").read().startswith(b"FABN\x02"))
                for eui in (A,B):
                    for name in ("linux.state", "linux.state.floor"):
                        self.assertEqual(tar.extractfile(eui+"/"+name).read(), (self.root/eui/name).read_bytes())
            self.assertFalse((self.root / "pan.candidate").exists())

    def test_linux_ap_reservations(self):
        args = ("counters", "--linux-ap", A)
        snapshot = self.root / "router.snapshot"
        seal = self.root / "router.seal"
        data = bytearray(95)
        data[:4] = bytes((1, 1, 2, 25))
        data[15:17] = (0x3141).to_bytes(2, "little")
        data[17:25] = bytes.fromhex(A)[::-1]
        data[25:41] = bytes.fromhex("ab"*16)

        def checkpoint(nwk, aps):
            data[42:46] = nwk.to_bytes(4, "little")
            data[81:85] = aps.to_bytes(4, "little")
            self.write(snapshot, data)
            self.write(seal, hashlib.sha256(data).digest())

        checkpoint(0xffffffff - 1024, 0x80000000)
        self.assertEqual(self.cli(*args, fail=True), "")  # missing transport floor
        self.write(self.root / "router.state.floor", bytes(32))
        self.assertEqual(self.cli(*args),
                         "source=linux-ap-checkpoint assumed_reservation_size=1024\n"
                         "NWK reserved_through=4294966271 remaining_to_max=1024 "
                         "full_reservations=1 status=last\n"
                         "APS reserved_through=2147483648 remaining_to_max=2147483647 "
                         "full_reservations=2097151 status=plan\n")
        checkpoint(0x7fffffff, 0xffffffff - 1023)
        report = self.cli(*args)
        self.assertIn("full_reservations=2097152 status=normal", report)
        self.assertIn("full_reservations=0 status=blocked", report)
        self.assertEqual(self.cli("counters", "--linux-ap", B, fail=True), "")
        self.write(seal, bytes(32))
        self.assertEqual(self.cli(*args, fail=True), "")
        checkpoint(0, 0)  # unused provisioning kit, even if a floor is present
        self.assertEqual(self.cli(*args, fail=True), "")
        checkpoint(1024, 1024)
        for name in ("router.snapshot.pending", "router.seal.pending"):
            self.write(self.root / name, b"")
            self.assertEqual(self.cli(*args, fail=True), "")
            (self.root / name).unlink()
        data[1] = 0
        checkpoint(1024, 1024)
        self.assertEqual(self.cli(*args, fail=True), "")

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
