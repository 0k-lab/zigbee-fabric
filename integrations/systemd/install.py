"""Fresh Debian 13 amd64 or arm64 guest only. Always stage outside service directories."""
import argparse
import fcntl
import getpass
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import platform
import pwd
import re
import shutil
import socket
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
from urllib.parse import urlsplit

SOURCE = Path(__file__).resolve().parent
LIVE = Path("/opt/zigbee-fabric")
PAN = Path("/var/lib/ziggurat")
DATA = Path("/var/lib/zigbee2mqtt")
OBS = Path("/var/lib/ziggurat-observer")
USERS = ("ziggurat", "zigbee2mqtt", "ziggurat-observer")
OWNER = Path("/etc/zigbee-fabric")
TEMPLATES = Path("/etc/systemd/system")
UNITS = ("ziggurat@.service", "ziggurat-z2m@.service", "ziggurat-observer@.service")
# Node 24.24.0 from the official Linux archives, indexed by ELF e_machine.
NODE = {
    62: ("x86_64", "33a44002e9325102d5c6b62ded489d780fa5de598991538bc3c83187718ce48f"),
    183: ("aarch64", "b8f5804352b9aa4f85b08680b5f0f9d98b3fa1f8962ba6666b81bc9d4e1bc04d"),
}


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def run(*cmd):
    subprocess.run(cmd, check=True)


def host_name(release):
    names = [name for name in ("ziggurat", "fabric-coordinator") if (release / "bin" / name).is_file()]
    require(len(names) == 1, "Expected exactly one coordinator binary")
    return names[0]


def unpack(dest, machine=None):
    payload = SOURCE / "payload.tar"
    with payload.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    require((SOURCE / "SHA256SUMS").read_text() == f"{digest}  payload.tar\n", "Transfer checksum mismatch")
    with tarfile.open(payload, "r:") as archive:
        for item in archive:
            name = Path(item.name)
            require((item.isdir() or item.isfile()) and not name.is_absolute()
                    and ".." not in name.parts, "Unexpected payload entry")
            archive.extract(item, dest, filter="data")
    for path in dest.rglob("*"):
        path.chmod(0o755 if path.is_dir() or path.parent == dest / "bin" else 0o644)
    host = host_name(dest)
    for binary in ("node", host, "zloe-provision"):
        with (dest / "bin" / binary).open("rb") as f:
            header = f.read(20)
            arch = int.from_bytes(header[18:20], "little")
            require(header[:6] == b"\x7fELF\x02\x01" and arch in NODE, "Unsupported Linux ELF")
            name, digest_node = NODE[arch]
            if machine is None:
                machine = name
            require(name == machine, "Wrong binary architecture for guest or mixed package")
            if binary == "node":
                f.seek(0)
                require(hashlib.file_digest(f, "sha256").hexdigest() == digest_node, "Wrong Node binary")
    modules = dest / "build/zigbee2mqtt/node_modules"
    for path in ("zigbee2mqtt/index.js", "zigbee-herdsman/dist/adapter/ziggurat.cjs"):
        require((modules / path).is_file(), "Missing staged managed client")
    for unit in UNITS:
        require((dest / unit).is_file(), "Missing service template")
    for script in ("watch.cjs", "observe.cjs"):
        require((modules.parent / script).is_file(), "Missing observer")
    for script in ("ap-registry.py", "latency.py"):
        require((dest / "bin" / script).is_file(), "Missing management tool")
    command, = [line for line in (dest / UNITS[0]).read_text().splitlines() if line.startswith("ExecStart=")]
    if host == "fabric-coordinator":
        require(command == "ExecStart=/usr/local/bin/fabric-coordinator serve-lan /var/lib/ziggurat %i ${FABRIC_IPV4} 9999"
                and all("ZIGGURAT_ZCL=1" in (dest / unit).read_text() for unit in UNITS[:2])
                and "ZIGGURAT_LIGHTING=1" not in (dest / UNITS[1]).read_text(), "Inconsistent standalone services")
    else:
        require(command.startswith("ExecStart=/usr/local/bin/ziggurat --fabric /var/lib/ziggurat "),
                "Coordinator requires explicit durable fabric")
    return digest


def address(value):
    ip = ipaddress.IPv4Address(value)
    require(ip.packed[-1] not in (0, 255) and any(ip in ipaddress.IPv4Network(n)
            for n in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")), "Expected private IPv4 host")
    return str(ip)


def provision(release, pan, args):
    require(not os.path.lexists(pan), "Refusing to provision over an existing PAN")
    standalone = host_name(release) == "fabric-coordinator"
    host = release / "bin/fabric-coordinator"
    extra = ["--new-standalone", "--importer", host] if standalone else []
    if args.hub_radio_eui:
        require(standalone, "Fresh Slot 2 setup requires the standalone host")
        extra.extend(["--hub-radio-eui", args.hub_radio_eui, "--probed-ap-eui", args.probed_ap_eui])
    run(release / "bin/zloe-provision", *extra, "--fabric", pan, "--output", pan / args.router_eui,
        "--coordinator-eui", args.eui, "--coordinator-ip", args.coordinator_ip,
        "--router-eui", args.router_eui, "--router-nwk", args.router_nwk, "--channel", "25")
    # Publish through the same validation, lock and atomic rename as a later
    # enrollment. Only the initial, empty registry is acceptable here.
    run("python3", "-IB", release / "bin/ap-registry.py", "--fabric", pan, "enroll",
        args.router_eui, f"{args.router_ip}:19790", "--revision", hashlib.sha256(b"v1\n").hexdigest(),
        *(["--importer", host] if standalone else []))


def mqtt_settings(args, prompt="MQTT password: "):
    server = args.mqtt_server
    try:
        url = urlsplit(server)
        valid = (url.scheme in ("mqtt", "mqtts") and url.hostname and url.username is None
                 and url.port != 0 and not url.netloc.endswith(":") and url.path in ("", "/")
                 and not re.search(r"[\s\x00-\x1f\x7f?#\\]", server))
    except ValueError:
        valid = False
    require(valid, "Expected mqtt://host[:port] or mqtts://host[:port] without credentials")
    topic = args.base_topic if args.base_topic is not None else "ziggurat_" + args.eui
    require(re.fullmatch(r"[\w-]+(?:/[\w-]+)*", topic) and topic.split("/")[0] != "homeassistant",
            "Use a dedicated MQTT base topic with letters, digits, underscores, hyphens or slashes")
    mqtt = dict(server=server, base_topic=topic)
    if args.mqtt_user is not None:
        require(args.mqtt_user, "Empty MQTT user")
        password = getpass.getpass(prompt) if sys.stdin.isatty() else sys.stdin.readline().rstrip("\r\n")
        # Zigbee2MQTT interprets embedded '!file key' expressions as YAML references.
        require(password and not any(re.search(r"!.* |[\x00\r\n]", value) for value in (args.mqtt_user, password)),
                "Expected literal MQTT credentials and a nonempty password")
        mqtt.update(user=args.mqtt_user, password=password)
    return mqtt


def client_config(pan, eui, mqtt, ha, standalone):
    cfg = dict(line.split("=", 1) for line in (pan / "coordinator.conf").read_text().splitlines())
    require(cfg["coordinator_eui"] == eui and cfg["channel"] == "25", "Wrong PAN")
    return dict(version=5, frontend=dict(enabled=False),
        homeassistant=dict(enabled=ha), mqtt=mqtt,
        serial=dict(adapter="fabric" if standalone else "ziggurat", port="ws://127.0.0.1:9999"),
        advanced=dict(channel=25, pan_id=int(cfg["pan"], 16),
                      ext_pan_id=list(bytes.fromhex(cfg["epid"])[::-1]), network_key=[0]*16,
                      log_output=["console"], log_level="info", cache_state=False))


def observer_config(settings, eui):
    cfg = settings["advanced"]
    return dict(coordinator="0x" + eui, network=dict(channelList=[cfg["channel"]],
                panID=cfg["pan_id"], extendedPanID=cfg["ext_pan_id"]))


def configure_clients(args, standalone, mqtt):
    settings = client_config(PAN, args.eui, mqtt, args.ha, standalone)
    if standalone:
        (OWNER / "lan").write_text(f"FABRIC_IPV4={args.coordinator_ip}\n")
    OBS.mkdir(mode=0o700)
    identity = OBS / "observer.json"
    identity.write_text(json.dumps(observer_config(settings, args.eui)))
    for path in (identity, OBS):
        shutil.chown(path, "ziggurat-observer", "ziggurat-observer")
    DATA.mkdir(mode=0o700)
    config = DATA / "configuration.yaml"
    config.write_text(json.dumps(settings))
    for path in (config, DATA):
        shutil.chown(path, "zigbee2mqtt", "zigbee2mqtt")


def publish(release, live):
    # A killed installer must not leave a fixed .next name blocking recovery.
    with tempfile.TemporaryDirectory(dir=live.parent) as tmp:
        link = Path(tmp) / "link"
        link.symlink_to(release)
        link.replace(live)


def release_path(digest):
    require(isinstance(digest, str) and re.fullmatch("[0-9a-f]{64}", digest), "Invalid release ID")
    return LIVE.with_name("zigbee-fabric-" + digest)


def fingerprint(root):
    """Bind a payload ID to the actual installed files, including modes and names."""
    digest = hashlib.sha256()
    require(root.is_dir() and not root.is_symlink(), "Missing or unsafe release directory")
    for path in [root, *sorted(root.rglob("*"))]:
        meta = path.lstat()
        directory = stat.S_ISDIR(meta.st_mode)
        require(meta.st_uid == os.geteuid() and not meta.st_mode & 0o7022
                and (directory or stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1),
                "Unsafe release entry: " + str(path))
        digest.update(os.fsencode(path.relative_to(root)) + b"\0" + meta.st_mode.to_bytes(4))
        if not directory:
            with path.open("rb") as stream:
                digest.update(hashlib.file_digest(stream, "sha256").digest())
    return digest.hexdigest()


def verified(entry):
    path = release_path(entry["payload"])
    require(fingerprint(path) == entry["tree"], "Installed release has changed: " + str(path))
    return path


def save(state):
    # A single durable record selects both the committed and fallback versions.
    with tempfile.NamedTemporaryFile(dir=OWNER, mode="w", delete=False) as f:
        try:
            json.dump(state, f)
            f.flush()
            os.fsync(f.fileno())
            os.replace(f.name, OWNER / "releases.json")
        finally:
            Path(f.name).unlink(missing_ok=True)
    fd = os.open(OWNER, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def releases(eui):
    path = OWNER / "releases.json"
    live = LIVE.readlink()
    if not os.path.lexists(path):
        # One-time adoption of the original installer's root-owned deployment.
        digest = live.name.removeprefix("zigbee-fabric-")
        require(live == release_path(digest), "Unknown installed release")
        current = dict(payload=digest, tree=fingerprint(live))
        return dict(eui=eui, current=current, previous=None)
    require(path.is_file() and not path.is_symlink() and path.stat().st_uid == os.geteuid()
            and not path.stat().st_mode & 0o077, "Unsafe release record")
    state = json.loads(path.read_bytes())
    allowed = [release_path(state["current"]["payload"])]
    if "pending" in state:
        allowed.append(release_path(state["pending"]))
    require(state["eui"] == eui and live in allowed, "Unexpected live release")
    return state


def check_variant(release):
    host = host_name(release)
    binary = Path("/usr/local/bin") / host
    standalone = host == "fabric-coordinator"
    require(binary.is_symlink() and binary.readlink() == LIVE / "bin" / host
            and (OWNER / "lan").is_file() == standalone, "Coordinator change requires an explicit migration")
    if standalone:
        require((PAN / "coordinator.transferred").is_file() and (PAN / "pan.state").is_file()
                and not os.path.lexists(PAN / "coordinator.snapshot"), "Ambiguous standalone state")
    else:
        require((PAN / "coordinator.snapshot").is_file() and not os.path.lexists(PAN / "pan.state"),
                "Ambiguous legacy state")


def client_versions(release):
    modules = release / "build/zigbee2mqtt/node_modules"
    return [json.loads((modules / name / "package.json").read_bytes())["version"]
            for name in ("zigbee2mqtt", "zigbee-herdsman")]


def deploy(release):
    publish(release, LIVE)
    with tempfile.TemporaryDirectory(dir=TEMPLATES) as tmp:
        for unit in UNITS:
            path = Path(tmp) / unit
            shutil.copyfile(release / unit, path)
            path.chmod(0o644)
            path.replace(TEMPLATES / unit)
    run("sync", "-f", LIVE.parent)
    run("sync", "-f", TEMPLATES)


def activate(release, units):
    # Prevent a boot halfway through replacing the three unit files.
    run("systemctl", "disable", "--now", *reversed(units))
    run("sync", "-f", TEMPLATES)
    host = release / "bin/fabric-coordinator"
    run("runuser", "-u", "ziggurat", "--", "python3", "-IB", release / "bin/ap-registry.py",
        "--fabric", PAN, "check", *(["--importer", host] if host.is_file() else []))
    deploy(release)
    run("systemctl", "daemon-reload")
    run("systemctl", "start", *units)
    # Type=simple can briefly look active before Node exits. Stay inside RestartSec.
    time.sleep(3)
    for unit in units:
        run("systemctl", "is-active", "--quiet", unit)
    run("systemctl", "enable", *units)
    for unit in units:
        run("systemctl", "is-enabled", "--quiet", unit)
    run("sync", "-f", TEMPLATES)


def restore(state, units):
    release = verified(state["current"])
    check_variant(release)
    activate(release, units)
    state.pop("pending", None)
    save(state)
    print("Recovered", release.name)


def change(args, units):
    state = releases(args.eui)
    if args.action == "recover":
        require("pending" in state, "No interrupted switch")
        restore(state, units)
        return
    require("pending" not in state, "Interrupted switch. Run install.sh recover " + args.eui)
    current = verified(state["current"])
    check_variant(current)
    if args.action == "rollback":
        target = state["previous"]
        require(target, "No previous release recorded")
        release = verified(target)
    else:
        with tempfile.TemporaryDirectory(dir=LIVE.parent) as tmp:
            stage = Path(tmp)
            digest = unpack(stage, platform.machine())
            release = release_path(digest)
            require(release != current, "Release already active")
            stage.chmod(0o755)
            target = dict(payload=digest, tree=fingerprint(stage))
            if os.path.lexists(release):
                verified(target)
            else:
                stage.rename(release)
    require(host_name(current) == host_name(release), "Coordinator change requires an explicit migration")
    require(client_versions(current) == client_versions(release), "Client change requires an explicit migration")
    run("sync", "-f", LIVE.parent)
    save(dict(state, pending=target["payload"]))
    print(f"If interrupted, run sh install.sh recover {args.eui}", flush=True)
    try:
        activate(release, units)
    except (OSError, subprocess.CalledProcessError, SystemExit) as failure:
        print("Activation failed. Restoring the last committed release.", file=sys.stderr)
        restore(state, units)
        raise SystemExit(f"{args.action} failed. Previous release restored: {failure}") from failure
    previous = state["current"] if args.action == "update" else None
    save(dict(eui=args.eui, current=target, previous=previous))
    print("Activated", release.name)


def check_unused():
    for comm in Path("/proc").glob("[0-9]*/comm"):
        try:
            require(comm.read_text(errors="replace").strip() not in ("ziggurat", "fabric-coordinator"[:15]), "Existing coordinator process")
        except (ProcessLookupError, FileNotFoundError):
            continue


def install(args):
    require(os.geteuid() == 0 and platform.machine() in ("x86_64", "aarch64") and
            Path("/etc/debian_version").read_text().startswith("13.") and Path("/run/systemd/system").is_dir(),
            "Requires root on a dedicated Debian 13 amd64 or arm64 systemd guest")
    binaries = [Path("/usr/local/bin") / name for name in ("ziggurat", "fabric-coordinator")]
    marker = OWNER / "coordinator"
    units = [u.replace("@", "@" + args.eui) for u in UNITS]
    if args.action != "init":
        require(marker.is_file() and marker.read_text() == args.eui and LIVE.is_symlink()
                and (PAN / "coordinator.floor").read_text().startswith(args.eui + " ")
                and (OBS / "observer.json").is_file() and (DATA / "configuration.yaml").is_file(), "Unknown installation or coordinator")
        change(args, units)
        return
    check_unused()
    require(args.router_eui != args.eui and args.coordinator_ip != args.router_ip,
            "Use distinct router and coordinator identities and addresses")
    require(not any(shutil.which(b.name) for b in binaries) and not any(os.path.lexists(p) for p in
            (PAN, DATA, OBS, LIVE, OWNER, *binaries,
             "/opt/pilot", *(TEMPLATES / u for u in UNITS))), "Guest already in use")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        probe.bind((args.coordinator_ip, 19790))
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 9999))
    for user in USERS:
        try:
            pwd.getpwnam(user)
        except KeyError:
            continue
        raise SystemExit("Existing service account")
    mqtt = mqtt_settings(args)
    opt = LIVE.parent
    with tempfile.TemporaryDirectory(dir=opt) as tmp:
        stage = Path(tmp)
        digest = unpack(stage, platform.machine())
        host = host_name(stage)
        standalone = host == "fabric-coordinator"
        binary = Path("/usr/local/bin") / host
        release = release_path(digest)
        require(not os.path.lexists(release), "Release already staged. Check deployment state")
        subprocess.run(["apt-get", "update"], check=True, umask=0o022)
        subprocess.run(["apt-get", "install", "-y", "--no-install-recommends",
                        "libstdc++6"], check=True, umask=0o022)
        for user in USERS:
            run("useradd", "--system", "--user-group", "--no-create-home", "--shell", "/usr/sbin/nologin", user)
        OWNER.mkdir(mode=0o700)
        provision(stage, PAN, args)
        run("chown", "-R", "ziggurat:ziggurat", PAN)
        configure_clients(args, standalone, mqtt)
        binary.symlink_to(LIVE / "bin" / host)
        stage.chmod(0o755)
        stage.rename(release)
    deploy(release)
    marker.write_text(args.eui)
    save(dict(eui=args.eui, current=dict(payload=digest, tree=fingerprint(release)), previous=None))
    run("systemctl", "daemon-reload")
    run("systemctl", "enable", "--now", *units)
    for unit in units:
        run("systemctl", "is-active", unit)


def parse(*, docker=False):
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("verify")
    init = actions.add_parser("init")
    for action in (init, actions.add_parser("update"), actions.add_parser("rollback"), actions.add_parser("recover")):
        action.add_argument("eui")
    init.add_argument("--coordinator-ip", type=address, required=True)
    init.add_argument("--router-ip", type=address, required=True)
    init.add_argument("--router-nwk", required=True)
    init.add_argument("--router-eui", required=True)
    init.add_argument("--hub-radio-eui", help="SMHUB Slot 2 factory EUI (requires --probed-ap-eui)")
    init.add_argument("--probed-ap-eui", help="Logical EUI verified by the Slot 2 radio probe")
    init.add_argument("--mqtt-server", required=True, help="Existing broker URL without credentials")
    init.add_argument("--mqtt-user", help="Read password from the terminal or one line of stdin")
    if docker:
        init.add_argument("--panel-user", help="Separate read-only broker account for the lab panel")
    init.add_argument("--base-topic", help="Unused MQTT topic prefix (default: ziggurat_<eui>)")
    init.add_argument("--ha", action="store_true")
    args = parser.parse_args()
    for name in ("eui", "router_eui", "hub_radio_eui", "probed_ap_eui"):
        if getattr(args, name, None) is not None:
            value = getattr(args, name)
            require(re.fullmatch("[0-9a-f]{16}", value) and value not in ("0"*16, "f"*16), "Invalid EUI")
    if args.action == "init":
        if args.hub_radio_eui or args.probed_ap_eui:
            require(args.hub_radio_eui and args.probed_ap_eui == args.router_eui
                    and args.hub_radio_eui not in (args.eui, args.router_eui)
                    and int(args.router_eui[:2], 16) & 3 == 2,
                    "Fresh Slot 2 needs distinct factory, coordinator and verified local AP EUIs")
        require(re.fullmatch("[0-9a-f]{4}", args.router_nwk) and 0 < int(args.router_nwk,16) < 0xfff8,
                "Invalid router address")
    return args


if __name__ == "__main__":
    os.umask(0o077)
    args = parse()
    if args.action == "verify":
        with tempfile.TemporaryDirectory() as tmp:
            print("Verified payload", unpack(Path(tmp)))
    else:
        with open("/run/ziggurat-install.lock", "a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            try:
                install(args)
            except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as exc:
                raise SystemExit(f"{args.action} failed: {exc}") from exc
