"""Offline amd64 smoke test. Synthetic PAN and loopback only."""
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import shlex
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
from types import SimpleNamespace

if [p.name for p in Path("/sys/class/net").iterdir()] != ["lo"]:
    raise SystemExit("Run in a network-isolated container")
source = Path(sys.argv[1]).resolve()
app = SimpleNamespace(**runpy.run_path(str(source / "install.py")))
os.umask(0o077)
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    stage = root / "release"
    stage.mkdir()
    app.unpack(stage)
    client = stage / "build/zigbee2mqtt"
    packages = json.loads((client / "package-lock.json").read_text())["packages"]
    for path, package in packages.items():
        if package.get("dev"):
            assert not (client / path).exists(), path
    node = stage / "bin/node"
    assert subprocess.check_output([node, "--version"]).strip() == b"v24.24.0"
    subprocess.run([node, "-e", """
require("mqtt");
require("./node_modules/zigbee-herdsman/dist/adapter/ziggurat.cjs");
"""], cwd=client, check=True)
    pan = root / "pan"
    args = SimpleNamespace(eui="0200000000000001", coordinator_ip="10.2.3.4",
                           router_eui="0200000000000002", router_ip="10.2.3.5", router_nwk="3141")
    app.provision(stage, pan, args)
    registry = [sys.executable, "-IB", stage / "bin/ap-registry.py", "--fabric", pan, "check"]
    subprocess.run(registry, check=True)
    assert (pan / "aps.txt").read_text() == f"v1\n{args.router_eui} 10.2.3.5:19790\n"
    assert (pan / args.router_eui / "peer.bin").read_bytes()[31:35] == bytes([10, 2, 3, 4])
    for enabled in (False, True):
        config, acl = app.client_config(pan, args.eui, "synthetic", enabled)
        assert config["advanced"]["network_key"] == [0] * 16
        assert bytes(config["advanced"]["ext_pan_id"]) == (pan / "coordinator.snapshot").read_bytes()[7:15]
        assert config["homeassistant"]["enabled"] == enabled
        assert ("user homeassistant" in acl) == enabled
        assert not config["frontend"]["enabled"] and "bridge/request" not in acl
    live = root / "current"
    app.publish(stage, live)
    assert live.resolve() == stage
    db = root / "database.db"
    db.write_bytes(os.urandom(128))
    def durable():
        return {p: hashlib.sha256(p.read_bytes()).digest()
                for p in [db, *pan.rglob("*")] if p.is_file()}
    before = durable()
    try:
        app.provision(stage, pan, args)
    except subprocess.CalledProcessError:
        pass
    else:
        raise AssertionError("Second initialization succeeded")
    other = root / "replacement"
    other.mkdir()
    app.publish(other, live)
    assert live.resolve() == other and before == durable()
    print("Payload, Node, adapter, PAN, HA policy, duplicate refusal and release switch OK")

    observer = root / "observer"
    observer.mkdir()
    ident = app.observer_config(config, args.eui)
    assert set(ident) == {"coordinator", "network"}
    assert set(ident["network"]) == {"channelList", "panID", "extendedPanID"}
    (observer / "observer.json").write_text(json.dumps(ident))
    subprocess.run([node, "-e", """
const {journal,Aliases}=require(process.argv[1]);
const id=new Aliases().get("0x0123456789abcdef");
if (id!==new Aliases().get("0x0123456789abcdef") || !/^device_[0-9a-f]{16}$/.test(id))
    throw Error("unstable alias");
const write=journal(140);
for (let i=0;i<10;i++) write("test",{id,i});
""", client / "watch.cjs"], cwd=observer, check=True)
    records = sorted(observer.glob("observations.jsonl*"))
    assert len(records) == 4
    for i, path in enumerate(records):
        assert path.stat().st_size <= 140 and path.stat().st_mode & 0o777 == 0o600
        assert json.loads(path.read_text())["i"] == 9-i
        path.unlink()
    def command(template):
        lines = (stage / template).read_text().splitlines()
        cmd, = [line.removeprefix("ExecStart=") for line in lines if line.startswith("ExecStart=")]
        return shlex.split(cmd.replace("%i", args.eui).replace("/usr/local/bin", str(stage / "bin"))
                           .replace("/var/lib/ziggurat", str(pan)).replace("/opt/zigbee-fabric", str(stage)))
    start = command("ziggurat@.service")
    assert start[start.index("--fabric")+1] == str(pan)
    cert, key, bundle = root / "recipient.pem", root / "secret.pem", root / "backup.cms"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-noenc", "-days", "1",
                    "-subj", "/CN=synthetic", "-keyout", key, "-out", cert],
                   check=True, stderr=subprocess.DEVNULL)
    backup = [*registry[:-1], "backup", "--recipient", cert, "--output", bundle]
    (pan / "aps.txt").write_text("v1\n")
    with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as notify:
        notify.bind(str(root / "notify"))
        notify.settimeout(10)
        env = dict(os.environ, NOTIFY_SOCKET=notify.getsockname())
        with subprocess.Popen(start, cwd=pan, env=env) as server:
            try:
                assert notify.recv(128) == b"READY=1"
                refused = subprocess.run(backup, capture_output=True)
                assert refused.returncode and b"temporarily unavailable" in refused.stderr and not bundle.exists()
                subprocess.run([*registry, "--client", client], check=True,
                               env=dict(os.environ, PATH=f"{stage}/bin:{os.environ['PATH']}"))
                try:
                    app.check_unused()
                except SystemExit as refusal:
                    assert str(refusal) == "Existing coordinator process"
                else:
                    raise AssertionError("Running coordinator was not detected")
                env = dict(os.environ, ZIGGURAT_EXPECTED_IEEE=ident["coordinator"],
                           ZIGGURAT_TEST_WRITES="1", ZIGGURAT_PILOT="1", ZIGGURAT_LIGHTING="1")
                with subprocess.Popen(command("ziggurat-observer@.service"), cwd=observer, env=env) as watch:
                    try:
                        log = observer / "observations.jsonl"
                        for _ in range(100):
                            if watch.poll() is not None or (log.exists() and '"coverage"' in log.read_text()):
                                break
                            time.sleep(0.1)
                        watch.terminate()
                        assert watch.wait(8) == 0
                        data = log.read_text()
                        events = [json.loads(row)["event"] for row in data.splitlines()]
                        assert {"start", "heartbeat", "coverage", "stop"} <= set(events), events
                        assert "gap" not in events and args.eui not in data and args.router_eui not in data
                    finally:
                        watch.kill()
            finally:
                server.kill()
    print("Packaged fabric coordinator, loopback observer, summaries and bounded journal OK")
    snapshot = pan / "coordinator.snapshot"
    floor = pan / "coordinator.floor"
    latest = floor.read_bytes()
    assert list(map(int, latest.split()[1:]))[1] == 65536
    floor.write_text(f"{args.eui} 0 0\n")
    assert subprocess.run(backup, capture_output=True).returncode and not bundle.exists()
    floor.write_bytes(latest)
    pending = pan / args.router_eui / "linux.state.next"
    pending.write_bytes(b"partial")
    assert subprocess.run(backup, capture_output=True).returncode and not bundle.exists()
    pending.unlink()
    before = durable()
    digest = subprocess.check_output(backup)
    assert before == durable() and bundle.stat().st_mode & 0o777 == 0o600
    assert subprocess.run(backup, capture_output=True).returncode
    sealed = bundle.read_bytes()
    assert hashlib.sha256(sealed).hexdigest().encode() in digest
    decrypt = ["openssl", "cms", "-decrypt", "-binary", "-inform", "DER", "-inkey", key, "-recip", cert]
    plain = subprocess.check_output(decrypt, input=sealed)
    with tarfile.open(fileobj=io.BytesIO(plain), mode="r:") as archive:
        expected = {"coordinator.conf", "coordinator.floor", snapshot.name, "aps.txt",
                    "issued-" + args.router_eui, args.router_eui + "/linux.state"}
        assert set(archive.getnames()) == expected
        recovered = root / "recovered"
        recovered.mkdir()
        for name in expected:
            data = archive.extractfile(name).read()
            assert data == (pan / name).read_bytes()
            (recovered / name).parent.mkdir(exist_ok=True)
            (recovered / name).write_bytes(data)
    damaged = sealed[:-1] + bytes([sealed[-1] ^ 1])
    assert subprocess.run(decrypt, input=damaged, capture_output=True).returncode
    print("Active owner, mismatched floor and overwrite rejected. Encrypted backup and tamper check OK")
    # Only this synthetic PAN is eligible. Its sole owner is dead, the sealed
    # bytes equal its final state, and no other copy runs in this namespace.
    pan.rename(root / "retired")
    recovered.rename(pan)
    with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as notify:
        notify.bind(str(root / "recovery-notify"))
        notify.settimeout(10)
        with subprocess.Popen(start, cwd=pan, env=dict(os.environ, NOTIFY_SOCKET=notify.getsockname())) as server:
            try:
                assert notify.recv(128) == b"READY=1"
                old = list(map(int, latest.split()[1:]))
                new = list(map(int, floor.read_bytes().split()[1:]))
                assert all(n >= p + 65536 for p, n in zip(old, new, strict=True))
                print("Isolated recovery from final synthetic archive advanced both counters")
            finally:
                server.kill()
