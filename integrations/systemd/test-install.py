"""Offline Linux smoke test. Synthetic PAN and loopback only."""
import hashlib
import io
import json
import os
import platform
from pathlib import Path
import runpy
import shlex
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
from types import SimpleNamespace
from unittest.mock import patch

if [p.name for p in Path("/sys/class/net").iterdir()] != ["lo"]:
    raise SystemExit("Run in a network-isolated container")
source = Path(sys.argv[1]).resolve()
app = SimpleNamespace(**runpy.run_path(str(source / "install.py")))
os.umask(0o077)
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    stage = root / "release"
    stage.mkdir()
    with tarfile.open(source / "payload.tar", "r:") as archive:
        for member in archive:
            assert member.uid == member.gid == 0 and not member.uname and not member.gname, member.name
            assert not any(k.startswith(("SCHILY.", "LIBARCHIVE.")) for k in member.pax_headers), member.name
    app.unpack(stage, platform.machine())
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
                           router_eui="0200000000000002", router_ip="10.2.3.5", router_nwk="3141",
                           hub_radio_eui=None, probed_ap_eui=None)
    app.provision(stage, pan, args)
    registry = [sys.executable, "-IB", stage / "bin/ap-registry.py", "--fabric", pan, "check"]
    standalone = app.host_name(stage) == "fabric-coordinator"
    if standalone:
        host = stage / "bin/fabric-coordinator"
        registry.extend(["--importer", host])
        # A fresh Slot 2 can be the first AP. Neither the TC nor its
        # logical router address may inherit the physical radio address.
        hub_pan = root / "hub-pan"
        factory = "0011223344556677"
        cmd = ["install.py", "init", args.eui, "--coordinator-ip", args.coordinator_ip,
               "--router-ip", args.router_ip, "--router-eui", args.router_eui,
               "--router-nwk", args.router_nwk, "--mqtt-server", "mqtt://localhost"]
        for radio, probe in [(factory, None), (None, args.router_eui), (factory, args.eui),
                             (args.eui, args.router_eui), (args.router_eui, args.router_eui),
                             (factory, args.router_eui)]:
            flags = (["--hub-radio-eui", radio] if radio else []) + (["--probed-ap-eui", probe] if probe else [])
            with patch.object(sys, "argv", cmd + flags):
                try:
                    kit = app.parse()
                except SystemExit:
                    assert (radio, probe) != (factory, args.router_eui)
                    continue
                assert (radio, probe) == (factory, args.router_eui)
        app.provision(stage, hub_pan, kit)
        hub = hub_pan / args.router_eui / "hub"
        assert (hub / "radio.bin").read_bytes() == bytes.fromhex(factory)
        assert (hub / "peer.bin").read_bytes()[:8] == bytes.fromhex(args.eui)[::-1]
        assert (hub_pan / ("hub-radio-" + factory)).read_text() == args.router_eui
        subprocess.run([hub_pan if part == pan else part for part in registry], check=True)
        print("Fresh Slot 2 first AP with independent factory, coordinator and logical EUIs OK")
    subprocess.run(registry, check=True)
    assert (pan / "aps.txt").read_text() == f"v1\n{args.router_eui} 10.2.3.5:19790\n"
    assert (pan / args.router_eui / "peer.bin").read_bytes()[31:35] == bytes([10, 2, 3, 4])
    assert "mosquitto" not in (stage / "ziggurat-z2m@.service").read_text()
    args.mqtt_server = "mqtts://broker.example:8883"
    args.mqtt_user = args.base_topic = None
    assert app.mqtt_settings(args) == {"server": args.mqtt_server, "base_topic": "ziggurat_" + args.eui}
    args.mqtt_server = "mqtt://127.0.0.1:28884"
    args.mqtt_user = "fabric-test"
    args.base_topic = "test/zigbee2mqtt"
    def read_settings(password="synthetic", **changes):
        values = SimpleNamespace(**(vars(args) | changes))
        with patch("sys.stdin", io.StringIO(password + "\n")):
            return app.mqtt_settings(values)
    for bad in ({"mqtt_server": "mqtt://user:synthetic@localhost"}, {"mqtt_server": "http://localhost"},
                {"mqtt_server": "mqtt://localhost:65536"}, {"mqtt_server": "mqtt://localhost/?user=x"},
                {"base_topic": "test/#"}, {"base_topic": "homeassistant"}, {"password": ""},
                {"password": "!secret synthetic"}):
        try:
            read_settings(**bad)
        except SystemExit as error:
            assert "synthetic" not in str(error)
        else:
            raise AssertionError("Invalid broker settings accepted")
    mqtt_settings = read_settings()
    for enabled in (False, True):
        config = app.client_config(pan, args.eui, mqtt_settings, enabled, standalone)
        assert config["mqtt"] == {"server": args.mqtt_server, "base_topic": args.base_topic,
                                  "user": args.mqtt_user, "password": "synthetic"}
        assert config["serial"]["adapter"] == ("fabric" if standalone else "ziggurat")
        assert config["advanced"]["network_key"] == [0] * 16
        assert bytes(config["advanced"]["ext_pan_id"]) == (pan / ("coordinator.retired" if standalone else "coordinator.snapshot")).read_bytes()[7:15]
        assert config["homeassistant"] == {"enabled": enabled}
        assert not config["frontend"]["enabled"]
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
    except SystemExit as error:
        assert "existing PAN" in str(error)
    else:
        raise AssertionError("Second initialization succeeded")
    other = root / "replacement"
    other.mkdir()
    app.publish(other, live)
    assert live.resolve() == other and before == durable()
    print("Payload, Node, adapter, PAN, broker settings, HA discovery flag, duplicate refusal and release switch OK")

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
    def test_client():
        data = root / "client-data"
        data.mkdir()
        settings = app.client_config(pan, args.eui, mqtt_settings, False, True)
        (data / "configuration.yaml").write_text(json.dumps(settings))
        env = dict(os.environ, ZIGBEE2MQTT_DATA=str(data), ZIGGURAT_EXPECTED_IEEE=ident["coordinator"],
                   NODE_ENV="production", PATH=f"{stage}/bin:{os.environ['PATH']}", ZIGGURAT_ZCL="1")
        def wait_for(path, *children):
            for _ in range(300):
                assert all(c.poll() is None for c in children), f"Process stopped before {path}"
                if (data / path).exists():
                    return
                time.sleep(0.1)
            raise TimeoutError(path)
        broker = [node, Path(__file__).with_name("test-broker.cjs"), "/test-client", ident["coordinator"]]
        with subprocess.Popen(broker, cwd=data) as mqtt:
            try:
                wait_for("listening", mqtt)
                with subprocess.Popen(command("ziggurat-z2m@.service"), cwd=client, env=env) as bridge:
                    try:
                        wait_for("verified", mqtt, bridge)
                        # Separate process, observer journal only. The synthetic AP
                        # has no radio. An inventory with zero devices is valid.
                        (observer / "panel.json").write_text(json.dumps(mqtt_settings))
                        with subprocess.Popen([node, client / "panel.cjs", "panel.json"], cwd=observer) as view:
                            try:
                                for _ in range(100):
                                    assert view.poll() is None
                                    time.sleep(0.1)
                                    try:
                                        with urllib.request.urlopen("http://127.0.0.1:8787/stats", timeout=2) as response:
                                            stats = json.load(response)["stats"]
                                    except urllib.error.URLError:
                                        continue
                                    if stats["inventory_ok"]:
                                        break
                                else:
                                    raise TimeoutError("Panel did not match the Zigbee2MQTT inventory")
                                assert stats["stale"] and not stats["members"]
                                assert "synthetic" not in json.dumps(stats)
                            finally:
                                view.terminate()
                        assert bridge.poll() is None
                        print("Panel matched the empty inventory, flagged absent monitoring and stopped independently")
                        bridge.terminate()
                        assert bridge.wait(20) == 0
                    finally:
                        bridge.kill()
            finally:
                mqtt.kill()
        print("Packaged Zigbee2MQTT online with correct PAN, coordinator and closed admission")

    start = command("ziggurat@.service")
    if standalone:
        assert start == [str(host), "serve-lan", str(pan), args.eui, "${FABRIC_IPV4}", "9999"]
        start[4] = args.coordinator_ip
        # A fresh setup must refuse an occupied directory even for a new AP.
        retry = subprocess.run([stage / "bin/zloe-provision", "--new-standalone", "--importer", host,
            "--fabric", pan, "--output", pan / "0200000000000003", "--router-eui", "0200000000000003",
            "--coordinator-eui", args.eui, "--coordinator-ip", args.coordinator_ip, "--channel", "25",
            "--router-nwk", "3142"], capture_output=True)
        assert retry.returncode and before == durable()
        assert not (pan / "coordinator.snapshot").exists()
        assert (pan / "coordinator.transferred").is_file()
        assert (pan / "pan.state").is_file()
        assert not (pan / args.router_eui / "linux.state.floor").exists()
        def limits():
            result = subprocess.check_output([host, "inspect-lan", pan, args.eui, args.coordinator_ip, "counters"])
            return list(map(int, result.split()[1:3]))
        previous = limits()
        assert previous == [1, 1]
        for attempt in range(2):
            with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as notify:
                notify.bind(str(root / f"notify-{attempt}"))
                notify.settimeout(30)
                env = dict(os.environ, NOTIFY_SOCKET=notify.getsockname(), ZIGGURAT_ZCL="1")
                with subprocess.Popen(start, cwd=pan, env=env) as server:
                    try:
                        assert notify.recv(128) == b"READY=1"
                        now = limits()
                        assert all(n > p for n, p in zip(now, previous, strict=True))
                        previous = now
                        subprocess.run([*registry, "--client", client], check=True,
                                       env=dict(os.environ, PATH=f"{stage}/bin:{os.environ['PATH']}"))
                        assert subprocess.run(start, cwd=pan, capture_output=True, timeout=10).returncode
                        if attempt == 0:
                            test_client()
                        server.terminate()
                        assert server.wait(15) == 0
                    finally:
                        server.kill()
        print("Standalone service, AP registry, client identity, single owner and restart OK")
        sys.exit(0)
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
