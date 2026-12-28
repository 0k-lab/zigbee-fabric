#!/usr/bin/env python3
"""Manage a private Path 1 registry and verify cold coordinator backups."""
import argparse
from contextlib import ExitStack
import fcntl
import hashlib
import hmac
import io
import ipaddress
import json
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile

NETWORKS = tuple(map(ipaddress.IPv4Network, ("10.0.0.0/8",
    "172.16.0.0/12", "192.168.0.0/16", "127.0.0.0/8")))

# Match crates/ziggurat-protocol/src/bridge.rs. A checkpoint has no build ID.
# Pinned public Ziggurat uses an exclusive limit for both security counters.
STANDALONE_RESERVATION = 4096
COORDINATOR_RESERVATION = 1 << 16
ROUTER_RESERVATION = 1024
COUNTER_MAX = (1 << 32) - 1


def require(ok, message):
    if not ok:
        raise ValueError(message)


def private(path, directory=False):
    m = path.lstat()
    valid = stat.S_ISDIR(m.st_mode) if directory else stat.S_ISREG(m.st_mode) and m.st_nlink == 1
    require(valid and not m.st_mode & 0o077 and m.st_uid == os.geteuid(),
            f"expected private owner-only {path.name}")
    return path


def endpoint(value):
    ip, _, port = value.partition(":")
    try:
        ip = ipaddress.IPv4Address(ip)
    except ValueError:
        raise ValueError("invalid AP IPv4 address") from None
    require(any(ip in net for net in NETWORKS) and re.fullmatch("[1-9][0-9]{0,4}", port)
            and int(port) <= 65535, "expected private IPv4:port or loopback")


def session(bundle, sender):
    state = private(private(bundle, True) / "linux.state").read_bytes()
    require(len(state) == 64, "invalid ZLS2 state length")
    local, lease, remote, high = struct.unpack(">4Q", state[32:])
    require(local == sender and local != remote and lease % 4096 == 0 and
            bool(remote) == bool(high) and any(state[:32]), "invalid ZLS2 state or issuance mismatch")
    floor = bundle / "linux.state.floor"
    try:
        tag = private(floor).read_bytes()
    except FileNotFoundError:
        require(not any(state[40:]), "missing ZLS2 floor")
    else:
        data = b"ZLS2 floor v1" + bytes.fromhex(bundle.name)[::-1] + state[32:]
        require(hmac.compare_digest(tag, hmac.digest(state[:32], data, "sha256")),
                "stale or changing ZLS2 checkpoint, retry after the server settles")
    return hashlib.sha256(state[:32]).digest()


def issued(root, coordinator):
    records, addresses, senders = {}, set(), set()
    for marker in sorted(root.glob("issued-*")):
        eui = marker.name[7:]
        require(re.fullmatch("[0-9a-f]{16}", eui) and
                eui not in (coordinator, "0"*16, "f"*16), "invalid issued EUI")
        match = re.fullmatch(rb"([0-9a-f]{4}) ([0-9a-f]{16})\n", private(marker).read_bytes())
        require(match, "invalid issuance record")
        nwk, sender = (int(v, 16) for v in match.groups())
        require(1 <= nwk <= 0xfff7 and sender and nwk not in addresses and sender not in senders,
                "invalid or duplicate issued NWK or sender")
        addresses.add(nwk)
        senders.add(sender)
        records[eui] = nwk, sender
    hubs = set()
    for marker in root.glob("hub-radio-*"):
        factory = marker.name.removeprefix("hub-radio-")
        ap = private(marker).read_bytes()
        require(re.fullmatch("[0-9a-f]{16}", factory) and factory not in ("0"*16, "f"*16)
                and factory not in records and re.fullmatch(rb"[0-9a-f]{16}", ap)
                and ap.decode() in records and ap not in hubs, "bad radio reservation")
        hubs.add(ap)
    return records


def inventory(raw, records):
    lines = raw.decode("ascii").split("\n")
    require(lines[0] == "v1" and lines[-1] == "", "invalid inventory format")
    rows, endpoints = {}, set()
    for line in lines[1:-1]:
        eui, _, addr = line.partition(" ")
        require(eui in records and eui not in rows and addr not in endpoints,
                "unknown or duplicate inventory entry")
        endpoint(addr)
        rows[eui] = addr
        endpoints.add(addr)
    return rows


def inventory_bytes(rows):
    return b"v1\n" + b"".join(f"{eui} {addr}\n".encode("ascii") for eui, addr in rows.items())


def publish(path, original, rows):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        try:
            tmp.write(inventory_bytes(rows))
            tmp.flush()
            os.fsync(tmp.fileno())
            require(os.path.samestat(path.lstat(), os.fstat(original.fileno())),
                    "stale inventory, list again")
            os.replace(tmp.name, path)
            fd = os.open(path.parent, os.O_DIRECTORY | os.O_RDONLY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
        finally:
            Path(tmp.name).unlink(missing_ok=True)


def live(client, port, conf, expected):
    # Delegate protocol, network identity checks and 0x7d parsing to the staged adapter.
    script = """
const Adapter = require('./node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs');
const [pan,epid,port] = process.argv.slice(1);
const a = new Adapter({networkKey:Array(16).fill(0), channelList:[25],
    panID:parseInt(pan,16), extendedPanID:[...Buffer.from(epid,'hex').reverse()]},
    {path:'ws://127.0.0.1:'+port, adapter:'ziggurat'}, null, {});
(async () => {
    try {
        await a.start();
        if (a.legacyPilot) throw Error('legacy inventory');
        console.log(JSON.stringify([...(await a.refreshAccessPoints())]));
    } finally { await a.stop(); }
})().catch(() => {process.exitCode=1});
"""
    result = subprocess.run(["node", "-e", script, conf["pan"], conf["epid"], str(port)],
        cwd=client, env={"PATH": os.environ["PATH"], "ZIGGURAT_EXPECTED_IEEE": "0x"+conf["coordinator_eui"]},
        stdout=subprocess.PIPE, timeout=20)
    require(result.returncode == 0, "could not verify live AP inventory")
    require(dict(json.loads(result.stdout)) == expected, "stale live AP inventory")


def configuration(root):
    lines = private(root / "coordinator.conf").read_text().splitlines()
    return dict(line.split("=", 1) for line in lines)


def snapshot_limits(snapshot):
    # The v1 and v2 NetworkState prefixes share both little-endian u32 offsets.
    return tuple(int.from_bytes(snapshot[i:i+4], "little") for i in (42, 81))


def counter_limits(root, conf, snapshot=None):
    coordinator = conf["coordinator_eui"]
    if snapshot is None:
        snapshot = private(root / "coordinator.snapshot").read_bytes()
    # RouterSnapshot v1/v2 share the fixed NetworkState prefix. This checks
    # identity and floors only. The server owns full table decoding.
    require(snapshot and snapshot[0] in (1, 2) and len(snapshot) >= 94 + snapshot[0] and
            snapshot[1] == 0 and snapshot[3] == 25 and conf["channel"] == "25" and
            snapshot[5:7][::-1].hex() == conf["pan"] and snapshot[7:15][::-1].hex() == conf["epid"] and
            snapshot[15:17] == bytes(2) and snapshot[17:25][::-1].hex() == coordinator and
            snapshot[25:41].hex() == conf["key"], "unexpected coordinator snapshot")
    nwk, aps = snapshot_limits(snapshot)
    require(private(root / "coordinator.floor").read_bytes() == f"{coordinator} {nwk} {aps}\n".encode(),
            "incomplete coordinator checkpoint, retry after the server settles")
    return nwk, aps


def ap_counter_limits(root, eui):
    # Read a Linux AP's own checkpoint, never an issuance record on its coordinator.
    snapshot = private(root / "router.snapshot").read_bytes()
    # RouterSnapshot v1, router role, depth 1 with source routing off, channel 25.
    require(95 <= len(snapshot) <= 16384 and snapshot[:4] == bytes((1, 1, 2, 25)) and
            1 <= int.from_bytes(snapshot[15:17], "little") <= 0xfff7 and
            snapshot[17:25][::-1].hex() == eui and eui not in ("0"*16, "f"*16),
            "unexpected Linux AP snapshot or identity")
    limits = snapshot_limits(snapshot)
    require(all(limits), "unstarted Linux AP or incomplete counter checkpoint")
    require(private(root / "router.seal").read_bytes() == hashlib.sha256(snapshot).digest() and
            private(root / "router.state.floor").stat().st_size == 32 and
            not any(os.path.lexists(root / name) for name in ("router.snapshot.pending", "router.seal.pending")),
            "incomplete Linux AP checkpoint, retry after the AP settles")
    return limits


def transferred(root):
    # A partially published transfer must never fall back to pilot operations.
    markers = ("coordinator.retired", "coordinator.transferred", "pan.state")
    if not any(os.path.lexists(root / n) for n in (*markers, "pan.state.next")):
        return False
    require(all(os.path.lexists(root / n) for n in markers) and
            not any(os.path.lexists(root / n) for n in ("coordinator.snapshot", "coordinator.final")),
            "incomplete transfer or ambiguous PAN ownership")
    return True


def inspect_lan(root, conf, importer, mode, rows=None):
    """Use the owner's Rust decoder. Only counters and a file digest cross stdout."""
    require(importer, "transferred PAN requires --importer /trusted/path/to/fabric-coordinator")
    result = subprocess.run([importer.resolve(strict=True), "inspect-lan", root,
                             conf["coordinator_eui"], conf["coordinator_ip"], mode],
                            input=inventory_bytes(rows) if rows is not None else b"",
                            stdout=subprocess.PIPE, check=True, timeout=10)
    match = re.fullmatch(rb"FABN2 ([0-9]{1,10}) ([0-9]{1,10}) ([0-9a-f]{64})\n", result.stdout)
    require(match, "invalid standalone inspection response")
    nwk, aps, digest = match.groups()
    limits = int(nwk), int(aps)
    require(all(0 < n <= COUNTER_MAX for n in limits), "invalid counter limits")
    return limits, digest.decode("ascii")


def counters(root, args):
    label = "reserved_through"
    if args.linux_ap is not None:
        require(not args.importer, "--importer is for coordinator state only")
        source, default = "linux-ap-checkpoint", ROUTER_RESERVATION
        limits = ap_counter_limits(root, args.linux_ap)
    elif transferred(root):
        source, default = "pan.state", STANDALONE_RESERVATION
        label = "limit_exclusive"
        limits, _ = inspect_lan(root, configuration(root), args.importer, "counters")
    else:
        require(not args.importer, "--importer counters requires a transferred PAN")
        source, default = "coordinator-checkpoint", COORDINATOR_RESERVATION
        limits = counter_limits(root, configuration(root))
    size = default if args.reservation_size is None else args.reservation_size
    require(1 <= size <= COUNTER_MAX, "expected a positive 32-bit reservation size")
    print(f"source={source} assumed_reservation_size={size}")
    for name, limit in zip(("NWK", "APS"), limits):
        remaining = COUNTER_MAX - limit
        full = remaining // size
        if full == 0:
            status = "blocked"
        elif full == 1:
            status = "last"
        elif limit >= 1 << 31:
            status = "plan"
        else:
            status = "normal"
        print(f"{name} {label}={limit} remaining_to_max={remaining} "
              f"full_reservations={full} status={status}")


def convert(root, records, rows, conf, importer, *, archive=False):
    snapshot = private(root / "coordinator.snapshot").read_bytes()
    nwk, aps = counter_limits(root, conf, snapshot)
    pins = [v for eui in rows for v in (eui, f"{records[eui][0]:04x}")]
    mode = "archive-pilot" if archive else "check-pilot"
    result = subprocess.run([importer.resolve(strict=True), mode, conf["coordinator_eui"],
                             str(nwk), str(aps), *pins], input=snapshot, check=True,
                            stdout=subprocess.PIPE if archive else None, timeout=10)
    if archive:
        require(result.stdout.startswith(b"FABN\x02") and len(result.stdout) > 41 and
                hmac.compare_digest(hashlib.sha256(result.stdout[:-32]).digest(), result.stdout[-32:]),
                "invalid converted coordinator state")
        return result.stdout


def cold_archive(root, records, conf, *, candidate=None, state_hash=None):
    """Canonical bytes under all owner locks, with no AP first-boot kits."""
    files = ["coordinator.conf", "coordinator.floor", "aps.txt"]
    if state_hash:
        files.extend(["coordinator.retired", "coordinator.transferred", "pan.state"])
    else:
        counter_limits(root, conf)
        files.append("coordinator.snapshot")
    # issued() validated the complete mapping under the same owner locks.
    files.extend(sorted(marker.name for marker in root.glob("hub-radio-*")))
    for eui, (_, sender) in records.items():
        files.append("issued-" + eui)
        bundle = root / eui
        if not os.path.lexists(bundle):
            continue  # retired AP, still permanently reserved
        session(bundle, sender)
        require(not any(bundle.glob("linux.state*.next")), "pending AP checkpoint")
        files.append(eui + "/linux.state")
        if (bundle / "linux.state.floor").exists():
            files.append(eui + "/linux.state.floor")

    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w") as archive:
        if candidate is not None:
            files.append("pan.candidate")
        for name in files:
            data = candidate if name == "pan.candidate" else private(root / name).read_bytes()
            if name == "pan.state":
                require(hashlib.sha256(data).hexdigest() == state_hash, "PAN changed during backup")
            entry = tarfile.TarInfo(name)
            entry.size, entry.mode = len(data), 0o600
            archive.addfile(entry, io.BytesIO(data))
    return len(files), raw.getvalue()


def backup(output, recipient, count, raw):
    # Only ciphertext reaches the filesystem. Publish without overwriting an
    # existing archive, even if another writer races the destination check.
    with tempfile.NamedTemporaryFile(dir=output.parent) as tmp:
        subprocess.run(["openssl", "cms", "-encrypt", "-binary", "-aes-256-gcm",
                        "-outform", "DER", "-recip", recipient, "-keyopt", "rsa_padding_mode:oaep",
                        "-keyopt", "rsa_oaep_md:sha256"], input=raw, stdout=tmp, check=True)
        os.fsync(tmp.fileno())
        tmp.seek(0)
        digest = hashlib.file_digest(tmp, "sha256").hexdigest()
        os.link(tmp.name, output)
    directory = os.open(output.parent, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)
    print(count, "coordinator records encrypted, SHA-256", digest)


def verify_backup(args, count, expected):
    """Compare the whole archive with a stopped reference. Never extract tar paths."""
    if args.state_sha256 is not None:
        require(re.fullmatch("[0-9a-f]{64}", args.state_sha256) and
                hmac.compare_digest(hashlib.sha256(expected).hexdigest(), args.state_sha256),
                "stopped state differs from independent record")
    require(re.fullmatch("[0-9a-f]{64}", args.sha256), "expected a lowercase archive SHA-256")
    # Hash and decrypt the same bytes. Bound input to the current tar plus
    # ample room for the single-recipient CMS envelope.
    with private(args.archive).open("rb") as source:
        limit = len(expected) + (1 << 20)
        encrypted = source.read(limit + 1)
    require(len(encrypted) <= limit and hashlib.sha256(encrypted).hexdigest() == args.sha256,
            "archive digest or size mismatch")
    result = subprocess.run(["openssl", "cms", "-decrypt", "-binary", "-inform", "DER",
                             "-recip", args.recipient, "-inkey", private(args.key)],
                            input=encrypted, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            timeout=60)
    # OpenSSL can emit plaintext before failing authentication.
    require(result.returncode == 0, "archive decryption or authentication failed")
    require(hmac.compare_digest(result.stdout, expected), "archive differs from stopped coordinator")
    print(count, "coordinator records match stopped state. No ownership transferred.")
    if args.state_sha256 is None:
        print("No independent state digest checked.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fabric", type=Path, required=True)
    actions = parser.add_subparsers(dest="action", required=True)
    listing = actions.add_parser("list")
    report = actions.add_parser("counters", help="read saved NWK and APS reservation limits")
    report.add_argument("--linux-ap", metavar="EUI",
                        help="read --fabric as a Linux AP state directory, checking the logical AP EUI")
    report.add_argument("--reservation-size", type=int,
                        help="assume this build-specific reservation size instead of the source default")
    export = actions.add_parser("backup", help="requires a stopped coordinator and OpenSSL 3")
    fingerprint = actions.add_parser("state-digest", help="hash all cold records of a stopped transferred PAN")
    verify = actions.add_parser("verify-backup", help="compare a cold backup with a stopped transferred PAN")
    for action in (export, verify):
        action.add_argument("--recipient", type=Path, required=True, help="trusted RSA public certificate")
    verify.add_argument("--archive", type=Path, required=True)
    verify.add_argument("--sha256", required=True, help="independently recorded ciphertext digest")
    verify.add_argument("--state-sha256", help="latest independently retained state-digest")
    verify.add_argument("--key", type=Path, required=True, help="private RSA key on the recovery host")
    export.add_argument("--output", type=Path, required=True)
    export.add_argument("--importer", type=Path, help="validate transferred state or include a converted legacy PAN")
    check = actions.add_parser("check")
    inspector = dict(type=Path, help="trusted fabric-coordinator executable, required for transferred PANs")
    for action in (verify, fingerprint):
        action.add_argument("--importer", required=True, **inspector)
    for action in (listing, report, check):
        action.add_argument("--importer", **inspector)
    check.add_argument("--client", type=Path, help="also compare with staged loopback adapter")
    check.add_argument("--port", type=int, default=9999)
    for name in ("enroll", "revoke"):
        action = actions.add_parser(name)
        action.add_argument("--importer", **inspector)
        action.add_argument("eui")
        if name == "enroll":
            action.add_argument("endpoint")
        action.add_argument("--revision", required=True, help="revision from list")
    args = parser.parse_args()
    root = private(args.fabric, True)
    if args.action == "counters":
        return counters(root, args)
    cold = args.action in ("backup", "verify-backup", "state-digest")
    if args.action == "backup":
        require(not args.output.resolve().is_relative_to(root.resolve()), "keep backups outside the fabric")
        require(not os.path.lexists(args.output), "destination exists")
    path = private(root / "aps.txt")
    with ExitStack() as locks, path.open("rb") as current:
        fcntl.flock(current, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if cold:
            # Match provisioner's directory lock and the server's lifetime lock.
            directory = os.open(root, os.O_DIRECTORY | os.O_RDONLY)
            locks.callback(os.close, directory)
            fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
            config = locks.enter_context(private(root / "coordinator.conf").open("rb"))
            fcntl.flock(config, fcntl.LOCK_EX | fcntl.LOCK_NB)
        require(os.path.samestat(path.lstat(), os.fstat(current.fileno())), "inventory changed")
        standalone = transferred(root)
        if not standalone and args.importer and args.action not in ("check", "backup"):
            raise ValueError("--importer requires a transferred PAN for this action")
        raw = current.read()
        revision = hashlib.sha256(raw).hexdigest()
        require(getattr(args, "revision", revision) == revision, "stale inventory, list again")
        conf = configuration(root)
        records = issued(root, conf["coordinator_eui"])
        rows = inventory(raw, records)
        if args.action == "enroll":
            require(args.eui in records and args.eui not in rows, "unknown or already enrolled AP")
            endpoint(args.endpoint)
            require(args.endpoint not in rows.values(), "duplicate endpoint")
            rows[args.eui] = args.endpoint
        if args.action == "revoke":
            require(args.eui in rows, "AP is not enrolled")
            del rows[args.eui]
        if cold:
            for eui in records:
                bundle = root / eui
                if os.path.lexists(bundle):
                    directory = os.open(private(bundle, True), os.O_DIRECTORY | os.O_RDONLY)
                    locks.callback(os.close, directory)
                    fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
        candidate = state_hash = None
        if standalone:
            if cold:
                _, state_hash = inspect_lan(root, conf, args.importer, "backup")
            else:
                inspect_lan(root, conf, args.importer, "registry", rows)
        else:
            keys = set()
            for eui in rows:
                key = session(root / eui, records[eui][1])
                require(key not in keys, "duplicate session key")
                keys.add(key)
            if args.importer:
                candidate = convert(root, records, rows, conf, args.importer, archive=args.action == "backup")
        if cold:
            count, raw = cold_archive(root, records, conf, candidate=candidate, state_hash=state_hash)
            if args.action == "state-digest":
                print(hashlib.sha256(raw).hexdigest())
            elif args.action == "verify-backup":
                verify_backup(args, count, raw)
            else:
                backup(args.output, args.recipient, count, raw)
        elif args.action == "list":
            print("revision", revision)
            for eui, (nwk, _) in records.items():
                print(eui, f"{nwk:04x}", rows.get(eui, "reserved"))
        elif args.action == "check":
            if args.client:
                live(args.client, args.port, conf, {records[e][0]: "0x"+e for e in rows})
            print(len(rows), "APs verified", "(live)" if args.client else "(disk)")
        else:
            publish(path, current, rows)
            print(len(rows), "APs requested, check the server after reload")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, KeyError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
