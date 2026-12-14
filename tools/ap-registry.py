#!/usr/bin/env python3
"""Inspect and atomically edit a private Path 1 aps.txt as the fabric owner."""
import argparse
import fcntl
import hashlib
import hmac
import ipaddress
import json
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import sys
import tempfile

NETWORKS = tuple(map(ipaddress.IPv4Network, ("10.0.0.0/8",
    "172.16.0.0/12", "192.168.0.0/16", "127.0.0.0/8")))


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


def publish(path, original, rows):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        try:
            tmp.write(b"v1\n")
            for eui, addr in rows.items():
                tmp.write(f"{eui} {addr}\n".encode("ascii"))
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fabric", type=Path, required=True)
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("list")
    check = actions.add_parser("check")
    check.add_argument("--client", type=Path, help="also compare with staged loopback adapter")
    check.add_argument("--port", type=int, default=9999)
    for name in ("enroll", "revoke"):
        action = actions.add_parser(name)
        action.add_argument("eui")
        if name == "enroll":
            action.add_argument("endpoint")
        action.add_argument("--revision", required=True, help="revision from list")
    args = parser.parse_args()
    root = private(args.fabric, True)
    path = private(root / "aps.txt")
    with path.open("rb") as current:
        fcntl.flock(current, fcntl.LOCK_EX | fcntl.LOCK_NB)
        raw = current.read()
        revision = hashlib.sha256(raw).hexdigest()
        require(getattr(args, "revision", revision) == revision, "stale inventory, list again")
        conf = dict(line.split("=", 1) for line in private(root / "coordinator.conf").read_text().splitlines())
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
        keys = set()
        for eui in rows:
            key = session(root / eui, records[eui][1])
            require(key not in keys, "duplicate session key")
            keys.add(key)
        if args.action == "list":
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
    except (ValueError, OSError, KeyError, subprocess.TimeoutExpired) as error:
        sys.exit(str(error))
