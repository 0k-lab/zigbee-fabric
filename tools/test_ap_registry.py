"""Offline Path 1 inventory checks with synthetic private state."""
import fcntl
import hashlib
import hmac
import io
import os
import struct
import tarfile
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

A, B = "0200000000010001", "0200000000010002"
ADDR = "127.0.0.1:20001"
TC, LAN = "0200000000000abc", "10.1.2.3"
IMPORTER = os.environ.get("FABRIC_IMPORTER")
with_importer = unittest.skipUnless(IMPORTER, "requires the built coordinator")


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

    def cli(self, *args, fail=False, root=None):
        root = root or self.root
        before = (root / "aps.txt").read_bytes()
        cmd = [sys.executable, "-B", Path(__file__).with_name("ap-registry.py"), "--fabric", root]
        result = subprocess.run([*cmd, *args], capture_output=True, text=True, timeout=20)
        self.assertEqual(result.returncode, int(fail), result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertNotIn("ab"*16, result.stderr + result.stdout)
        if fail:
            self.assertEqual(before, (root / "aps.txt").read_bytes())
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

    def pilot(self):
        tc, epid = TC, "1234567890abcdef"
        self.write(self.root / "coordinator.conf",
                   (f"durable=1\nchannel=25\npan=4321\nepid={epid}\nkey={'ab'*16}\n"
                    f"coordinator_eui={tc}\ncoordinator_ip={LAN}\n").encode())
        data = bytearray(96)
        data[:5] = bytes([2, 0, 1, 25, 0])
        data[5:15] = bytes.fromhex(epid+"4321")[::-1]
        data[17:25] = bytes.fromhex(tc)[::-1]
        data[25:41] = bytes.fromhex("ab"*16)
        data[42:46] = (65536).to_bytes(4, "little")
        data[46:62] = b"ZigBeeAlliance09"
        data[81:85] = (131072).to_bytes(4, "little")
        self.write(self.root / "coordinator.floor", f"{tc} 65536 131072\n".encode())
        self.write(self.aps, f"v1\n{A} 10.1.2.4:19790\n{B} 10.1.2.5:19790\n".encode())
        data[93:95] = (2).to_bytes(2, "little")
        for n, eui in enumerate((A, B), 1):
            raw = bytes.fromhex(eui)[::-1]
            data[-1:-1] = raw + n.to_bytes(4, "little")
            bundle = self.root / eui
            state = (bundle / "linux.state").read_bytes()[:40] + (4096).to_bytes(8, "big") + \
                    ((1 << 63) | n).to_bytes(8, "big") + n.to_bytes(8, "big")
            self.write(bundle / "linux.state", state)
            self.write(bundle / "linux.state.floor",
                       hmac.digest(state[:32], b"ZLS2 floor v1"+raw+state[32:], "sha256"))
        self.write(self.root / "coordinator.snapshot", data)
        return data

    def transfer(self):
        snapshot = self.pilot()
        self.write(self.root / "coordinator.final", hashlib.sha256(snapshot).digest())
        subprocess.run([IMPORTER, "transfer", self.root, TC, LAN], check=True, capture_output=True)
        self.pan = self.root / "pan.state"
        self.initial = self.pan.read_bytes()
        self.limits(69632, 135168)  # One new lease past the frozen legacy floor.

    def limits(self, nwk, aps):
        # This specific fixture has no rows after the two reservation limits.
        original = struct.pack("<BIBI", 17, 65536, 18, 131072)
        body = self.initial[:-32]
        self.assertTrue(body.endswith(original))
        self.checkpoint(body[:-len(original)] + struct.pack("<BIBI", 17, nwk, 18, aps))

    def checkpoint(self, body):
        self.write(self.pan, body + hashlib.sha256(body).digest())

    def backup(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        key, cert, archive = (Path(temp.name) / n for n in ("key", "cert", "archive"))
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                        "-subj", "/CN=fixture", "-keyout", key, "-out", cert],
                       check=True, capture_output=True)
        args = ("backup", "--importer", IMPORTER, "--recipient", cert, "--output", archive)
        return args, key, cert, archive

    def decrypted(self, args, key, cert, archive):
        digest = self.cli(*args)
        self.assertIn(hashlib.sha256(archive.read_bytes()).hexdigest(), digest)
        self.cli(*args, fail=True)  # No overwrite
        clear = subprocess.check_output(["openssl", "cms", "-decrypt", "-binary", "-inform", "DER",
                                         "-recip", cert, "-inkey", key, "-in", archive])
        return tarfile.open(fileobj=io.BytesIO(clear))

    @with_importer
    def test_encrypted_pilot_candidate(self):
        data = self.pilot()
        self.assertIn("replay=2", self.cli("check", "--importer", IMPORTER))
        args, key, cert, archive = self.backup()
        with (self.root / "coordinator.conf").open("rb") as owner:
            fcntl.flock(owner, fcntl.LOCK_EX)
            self.cli(*args, fail=True)
        self.assertFalse(archive.exists())
        with self.decrypted(args, key, cert, archive) as tar:
            self.assertEqual(tar.extractfile("coordinator.snapshot").read(), data)
            self.assertTrue(tar.extractfile("pan.candidate").read().startswith(b"FABN\x02"))
            self.cli("verify-backup", "--importer", IMPORTER, "--recipient", cert, "--key", key,
                     "--archive", archive, "--sha256", hashlib.sha256(archive.read_bytes()).hexdigest(),
                     fail=True)
            for eui in (A, B):
                for name in ("linux.state", "linux.state.floor"):
                    self.assertEqual(tar.extractfile(eui+"/"+name).read(), (self.root/eui/name).read_bytes())
        self.assertFalse((self.root / "pan.candidate").exists())

    @with_importer
    def test_transferred_counters(self):
        self.transfer()
        self.cli("counters", fail=True)
        args = ("counters", "--importer", IMPORTER)
        report = self.cli(*args)
        self.assertIn("source=pan.state assumed_reservation_size=4096", report)
        self.assertIn("NWK limit_exclusive=69632", report)
        self.assertIn("APS limit_exclusive=135168", report)
        self.assertIn("full_reservations=1048558 status=normal", report)
        self.limits(0xffffffff - 4096, 0xffffffff)
        report = self.cli(*args)
        self.assertIn("full_reservations=1 status=last", report)
        self.assertIn("full_reservations=0 status=blocked", report)
        self.limits(0xffffffff, 0xfffffffe)
        self.assertEqual(self.cli(*args).count("status=blocked"), 2)
        for nwk, aps in ((65535, 131072), (65536, 131071)):
            self.limits(nwk, aps)
            self.cli(*args, fail=True)

    @with_importer
    def test_transferred_inventory(self):
        self.transfer()
        check = ("--importer", IMPORTER)
        original = self.pan.read_bytes()
        # Online inventory edits must coexist with the owner's configuration lock.
        with (self.root / "coordinator.conf").open("rb") as owner:
            fcntl.flock(owner, fcntl.LOCK_EX)
            self.assertIn("2 APs verified", self.cli("check", *check))
            rev = self.cli("list", *check).split()[1]
            self.cli("revoke", A, "--revision", rev, fail=True)
            self.cli("revoke", A, "--revision", rev, *check)
        self.cli("revoke", B, "--revision", rev, *check, fail=True)
        rev = self.cli("list", *check).split()[1]
        for addr in ("127.0.0.1:19790", "10.1.2.3:19790", "10.1.2.6:19791",
                     "10.1.2.0:19790", "10.1.2.255:19790", "10.1.2.5:19790"):
            self.cli("enroll", A, addr, "--revision", rev, *check, fail=True)
        self.cli("enroll", A, "10.1.2.6:19790", "--revision", rev, *check)
        self.assertIn(f"{A} 0001 10.1.2.6:19790", self.cli("list", *check))
        self.assertEqual(self.pan.read_bytes(), original)

    @with_importer
    def test_corrupt_or_mixed_ownership(self):
        self.transfer()
        check = ("--importer", IMPORTER)
        rev = self.cli("list", *check).split()[1]
        for name, data in (("coordinator.snapshot", (self.root / "coordinator.retired").read_bytes()),
                           ("coordinator.final", (self.root / "coordinator.transferred").read_bytes()),
                           ("coordinator.transferred", bytes(32)), ("pan.state", self.initial[:-1])):
            path = self.root / name
            previous = path.read_bytes() if path.exists() else None
            self.write(path, data)
            self.cli("check", *check, fail=True)
            self.cli("counters", *check, fail=True)
            self.cli("revoke", A, "--revision", rev, *check, fail=True)
            if previous is None:
                path.unlink()
            else:
                self.write(path, previous)
        # A valid checksum cannot excuse losing a replay floor from the sealed source.
        body = bytearray(self.initial[:-32])
        self.assertEqual(body[:9], b"FABN\x02" + (2).to_bytes(4, "little"))
        body[49:53] = bytes(4)  # First replay entry after the 32-byte key hash and 8-byte EUI.
        self.checkpoint(body)
        self.cli("check", *check, fail=True)

    @with_importer
    def test_used_ap_cannot_look_like_a_new_kit(self):
        self.transfer()
        path = self.root / A / "linux.state"
        self.write(path, path.read_bytes()[:40] + bytes(24))
        (self.root / A / "linux.state.floor").unlink()
        self.cli("check", "--importer", IMPORTER, fail=True)
        args, _, _, archive = self.backup()
        self.cli(*args, fail=True)
        self.assertFalse(archive.exists())

    @with_importer
    def test_verify_backup_rejects_stale_state_and_bad_authentication(self):
        self.transfer()
        args, key, cert, archive = self.backup()
        digest = self.cli(*args).split()[-1]
        verify = ("verify-backup", "--importer", IMPORTER, "--recipient", cert,
                  "--key", key, "--archive", archive, "--sha256")
        self.assertIn("records match", self.cli(*verify, digest))
        self.cli(*verify, "0" * 64, fail=True)
        key.chmod(0o644)
        self.cli(*verify, digest, fail=True)
        key.chmod(0o600)
        lock = os.open(self.root / A, os.O_DIRECTORY | os.O_RDONLY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.cli(*verify, digest, fail=True)
        finally:
            os.close(lock)
        original = archive.read_bytes()
        damaged = original[:-1] + bytes([original[-1] ^ 1])
        self.write(archive, damaged)
        # Exercise GCM failure even if someone replaces the external digest.
        self.cli(*verify, hashlib.sha256(damaged).hexdigest(), fail=True)
        self.write(archive, original)

        # A valid later transport checkpoint alone invalidates the old archive.
        fingerprint = ("state-digest", "--importer", IMPORTER)
        previous = self.cli(*fingerprint)
        state = self.root / A / "linux.state"
        floor = self.root / A / "linux.state.floor"
        newer = state.read_bytes()[:56] + (100).to_bytes(8, "big")
        tag = hmac.digest(newer[:32], b"ZLS2 floor v1" + bytes.fromhex(A)[::-1] + newer[32:], "sha256")
        self.write(state, newer)
        self.write(floor, tag)
        self.assertIn("2 APs verified", self.cli("check", "--importer", IMPORTER))
        self.assertNotEqual(self.cli(*fingerprint), previous)
        self.cli(*verify, digest, fail=True)
        self.assertEqual(archive.read_bytes(), original)
        self.assertEqual(state.read_bytes(), newer)

    @with_importer
    def test_verify_backup_rejects_old_pan_and_registry(self):
        self.transfer()
        check = ("--importer", IMPORTER)
        for update in ("lease", "revoke"):
            args, key, cert, archive = self.backup()
            digest = self.cli(*args).split()[-1]
            verify = ("verify-backup", *check, "--recipient", cert, "--key", key,
                      "--archive", archive, "--sha256", digest)
            self.assertIn("records match", self.cli(*verify))
            if update == "lease":
                self.limits(73728, 139264)
            else:
                self.cli("revoke", A, "--revision", self.cli("list", *check).split()[1], *check)
            self.cli("check", *check)
            self.cli(*verify, fail=True)

    @with_importer
    def test_independent_digest_rejects_matching_old_backup_and_directory(self):
        check = ("--importer", IMPORTER)
        fingerprint = ("state-digest", *check)
        self.pilot()
        self.cli(*fingerprint, fail=True)
        self.transfer()
        args, key, cert, archive = self.backup()
        old = self.cli(*fingerprint).strip()
        self.assertRegex(old, r"^[0-9a-f]{64}$")
        digest = self.cli(*args).split()[-1]
        verify = ("verify-backup", *check, "--recipient", cert, "--key", key,
                  "--archive", archive, "--sha256", digest)
        self.assertIn("records match", self.cli(*verify, "--state-sha256", old))
        self.cli(*verify, "--state-sha256", "", fail=True)

        # Later stops need no second encrypted export to invalidate the old one.
        original = self.pan.read_bytes()
        self.limits(69632, 139264)
        advanced = self.cli(*fingerprint).strip()
        self.assertNotEqual(advanced, old)
        self.write(self.pan, original)
        inventory = self.aps.read_bytes()
        self.cli("revoke", A, "--revision", self.cli("list", *check).split()[1], *check)
        revoked = self.cli(*fingerprint).strip()
        self.assertNotEqual(revoked, old)
        self.write(self.aps, inventory)
        self.assertEqual(self.cli(*fingerprint).strip(), old)
        self.assertIn("No independent state digest", self.cli(*verify))
        for latest in (advanced, revoked):
            self.cli(*verify, "--state-sha256", latest, fail=True)

    @with_importer
    def test_transferred_backup(self):
        self.transfer()
        check = ("--importer", IMPORTER)
        self.cli("revoke", A, "--revision", self.cli("list", *check).split()[1], *check)
        args, key, cert, archive = self.backup()
        self.cli("backup", "--recipient", cert, "--output", archive, fail=True)
        marker = self.root / "coordinator.transferred"
        seal = marker.read_bytes()
        marker.unlink()
        self.cli(*args, fail=True)
        self.write(marker, seal)
        for path in (self.root, self.root / "coordinator.conf", self.aps, self.root / A, self.root / B):
            fd = os.open(path, os.O_RDONLY)
            try:
                fcntl.flock(fd, fcntl.LOCK_EX)
                self.cli(*args, fail=True)
                self.cli("state-digest", *check, fail=True)
            finally:
                os.close(fd)
        for path in (self.root / "pan.state.next", self.root / A / "linux.state.next"):
            self.write(path, b"unfinished")
            self.cli(*args, fail=True)
            self.cli("state-digest", *check, fail=True)
            path.unlink()
        self.assertFalse(archive.exists())
        # Collect the required files before adding unrelated commissioning material.
        expected = {str(p.relative_to(self.root)) for p in self.root.rglob("*") if p.is_file()}
        self.write(self.root / A / "configure.bin", b"never export")
        with self.decrypted(args, key, cert, archive) as tar, tempfile.TemporaryDirectory() as tmp:
            self.assertCountEqual(tar.getnames(), expected)
            verify = ("verify-backup", *check, "--recipient", cert, "--key", key,
                      "--archive", archive, "--sha256", hashlib.sha256(archive.read_bytes()).hexdigest())
            self.assertIn("records match", self.cli(*verify))
            # Synthetic drill only. Fence the first directory before writing the second.
            marker.rename(self.root / "test.fenced")
            self.cli("check", *check, fail=True)
            restored = Path(tmp)
            for entry in tar:
                self.assertTrue(entry.isfile() and entry.mode == 0o600)
                target = restored / entry.name
                target.parent.mkdir(mode=0o700, exist_ok=True)
                data = tar.extractfile(entry).read()
                source = self.root / entry.name
                self.assertEqual(data, seal if source == marker else source.read_bytes())
                self.write(target, data)
            self.assertIn("records match", self.cli(*verify, root=restored))
            self.assertIn("1 APs verified", self.cli("check", *check, root=restored))
            self.assertIn("NWK limit_exclusive=69632", self.cli("counters", *check, root=restored))

    @with_importer
    @unittest.skipUnless(os.environ.get("FABRIC_PROVISIONER"), "requires zloe-provision")
    def test_issue_after_transfer(self):
        self.transfer()
        check = ("--importer", IMPORTER)
        third = "0200000000010003"
        original = self.pan.read_bytes()
        args = [os.environ["FABRIC_PROVISIONER"], *check, "--fabric", self.root,
                "--coordinator-eui", TC, "--coordinator-ip", LAN, "--channel", "25",
                "--router-eui", third, "--router-nwk", "1003", "--output", self.root / third]

        def refused():
            self.assertNotEqual(subprocess.run(args, capture_output=True, timeout=10).returncode, 0)
            self.assertFalse((self.root / ("issued-" + third)).exists())
            self.assertFalse((self.root / third).exists())

        lock = os.open(self.root, os.O_DIRECTORY | os.O_RDONLY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX)
            refused()
        finally:
            os.close(lock)
        marker = self.root / "coordinator.transferred"
        seal = marker.read_bytes()
        self.write(marker, bytes(32))
        refused()
        self.write(marker, seal)

        # A device appearing only in the standalone address map occupies the new NWK.
        self.checkpoint(original[:-32] + struct.pack("<BQH", 21, 0x1234, 0x1003))
        self.assertIn("2 APs verified", self.cli("check", *check))
        refused()
        self.write(self.pan, original)
        subprocess.run(args, check=True, capture_output=True)
        revision = self.cli("list", *check).split()[1]
        self.cli("enroll", third, "10.1.2.6:19790", "--revision", revision, *check)
        self.assertIn("3 APs verified", self.cli("check", *check))
        self.assertFalse((self.root / "coordinator.snapshot").exists())
        self.assertEqual(original, self.pan.read_bytes())
        with self.decrypted(*self.backup()) as tar:
            self.assertEqual([n for n in tar.getnames() if n.startswith(third + "/")],
                             [third + "/linux.state"])

    @with_importer
    @unittest.skipUnless(os.environ.get("FABRIC_PROVISIONER") and os.environ.get("FABRIC_LINUX_AP"),
                         "requires zloe-provision and the Linux AP feature")
    def test_independent_hub_after_slzb(self):
        lab = tempfile.TemporaryDirectory()
        self.addCleanup(lab.cleanup)
        root = Path(lab.name) / "standalone"
        factory = "0011223344556677"
        common = [os.environ["FABRIC_PROVISIONER"], "--importer", IMPORTER, "--fabric", root,
                  "--coordinator-eui", TC, "--coordinator-ip", LAN, "--channel", "25"]
        check = ("--importer", IMPORTER)

        def issue(ap, nwk, *flags, fail=False):
            result = subprocess.run([*common, "--output", root / ap, "--router-eui", ap,
                                     "--router-nwk", nwk, *flags], timeout=10, capture_output=True)
            if fail:
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse((root / ap).exists())
                self.assertFalse((root / ("issued-" + ap)).exists())
            else:
                self.assertEqual(result.returncode, 0, result.stderr)
                rev = self.cli("list", *check, root=root).split()[1]
                self.cli("enroll", ap, f"10.1.2.{int(nwk,16)}:19790", "--revision", rev, *check, root=root)

        issue(A, "0004", "--new-standalone")
        original = (root / "pan.state").read_bytes()
        issue(B, "0005", "--hub-radio-eui", A, "--probed-ap-eui", B, fail=True)
        issue(B, "0005", "--hub-radio-eui", factory, "--probed-ap-eui", A, fail=True)
        issue(B, "0005", "--hub-radio-eui", factory, "--probed-ap-eui", B)
        self.assertEqual((root / "pan.state").read_bytes(), original)
        self.assertIn("2 APs verified", self.cli("check", *check, root=root))
        other = "0200000000010003"
        issue(other, "0006", "--hub-radio-eui", factory, "--probed-ap-eui", other, fail=True)
        issue(factory, "0006", fail=True)
        hub = (root / B / "hub").resolve()
        radio, peer, state, snapshot = [(hub / name).read_bytes() for name in
                                        ("radio.bin", "peer.bin", "router.state", "router.snapshot")]
        self.assertEqual(peer, (root / A / "peer.bin").read_bytes())
        self.assertEqual(radio, bytes.fromhex(factory))
        pin = hashlib.sha256(radio + peer + state[:40] + snapshot[:42] + snapshot[46:81]).hexdigest()
        ap = [os.environ["FABRIC_LINUX_AP"], "ap", "--dir", hub, "--factory-eui", factory,
              "--coordinator-eui", TC, "--ap-eui", B, "--nwk", "0005", "--local-ip", "10.1.2.5",
              "--coordinator-ip", LAN, "--binding", pin]
        for flag in ("--check", "--adopt", "--check"):
            subprocess.run([*ap, flag], capture_output=True, check=True, timeout=10)

    @with_importer
    def test_hub_reservations_survive_cold_backup(self):
        self.transfer()
        legacy = self.root / ("hub-radio-" + TC)
        fresh = self.root / "hub-radio-0011223344556677"
        self.write(legacy, A.encode())
        self.write(fresh, B.encode())
        with self.decrypted(*self.backup()) as tar:
            for marker in (legacy, fresh):
                self.assertEqual(tar.extractfile(marker.name).read(), marker.read_bytes())
        for invalid in (A, TC, B + "\n"):
            self.write(fresh, invalid.encode())
            self.cli("list", "--importer", IMPORTER, fail=True)
        self.write(fresh, B.encode())
        fresh.rename(self.root / ("hub-radio-" + A))
        self.cli("list", "--importer", IMPORTER, fail=True)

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
