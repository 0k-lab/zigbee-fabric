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
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import urlsplit

SOURCE = Path(__file__).resolve().parent
LIVE = Path("/opt/zigbee-fabric")
PAN = Path("/var/lib/ziggurat")
DATA = Path("/var/lib/zigbee2mqtt")
OBS = Path("/var/lib/ziggurat-observer")
USERS = ("ziggurat", "zigbee2mqtt", "ziggurat-observer")
OWNER = Path("/etc/zigbee-fabric")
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
    run(release / "bin/zloe-provision", *extra, "--fabric", pan, "--output", pan / args.router_eui,
        "--coordinator-eui", args.eui, "--coordinator-ip", args.coordinator_ip,
        "--router-eui", args.router_eui, "--router-nwk", args.router_nwk, "--channel", "25")
    # Publish through the same validation, lock and atomic rename as a later
    # enrollment. Only the initial, empty registry is acceptable here.
    run("python3", "-IB", release / "bin/ap-registry.py", "--fabric", pan, "enroll",
        args.router_eui, f"{args.router_ip}:19790", "--revision", hashlib.sha256(b"v1\n").hexdigest(),
        *(["--importer", host] if standalone else []))


def mqtt_settings(args):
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
        password = getpass.getpass("MQTT password: ") if sys.stdin.isatty() else sys.stdin.readline().rstrip("\r\n")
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
    next_link = live.with_name(live.name + ".next")
    next_link.symlink_to(release)
    next_link.replace(live)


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
    templates = Path("/etc/systemd/system")
    binaries = [Path("/usr/local/bin") / name for name in ("ziggurat", "fabric-coordinator")]
    marker = OWNER / "coordinator"
    fresh = args.action == "init"
    if fresh:
        check_unused()
        require(args.router_eui != args.eui and args.coordinator_ip != args.router_ip,
                "Use distinct router and coordinator identities and addresses")
        require(not any(shutil.which(b.name) for b in binaries) and not any(os.path.lexists(p) for p in
                (PAN, DATA, OBS, LIVE, OWNER, *binaries,
                 "/opt/pilot", *(templates / u for u in UNITS))), "Guest already in use")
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
    else:
        require(marker.is_file() and marker.read_text() == args.eui and LIVE.is_symlink()
                and (PAN / "coordinator.floor").read_text().startswith(args.eui + " ")
                and (OBS / "observer.json").is_file() and (DATA / "configuration.yaml").is_file(), "Unknown installation or coordinator")
    units = [u.replace("@", "@" + args.eui) for u in UNITS]
    opt = LIVE.parent
    with tempfile.TemporaryDirectory(dir=opt) as tmp:
        stage = Path(tmp)
        digest = unpack(stage, platform.machine())
        host = host_name(stage)
        standalone = host == "fabric-coordinator"
        binary = Path("/usr/local/bin") / host
        if not fresh:
            require(host_name(LIVE) == host and binary.is_symlink() and binary.readlink() == LIVE / "bin" / host
                    and (OWNER / "lan").is_file() == standalone,
                    "Coordinator change requires an explicit migration")
            if standalone:
                require((PAN / "coordinator.transferred").is_file() and (PAN / "pan.state").is_file()
                        and not os.path.lexists(PAN / "coordinator.snapshot"), "Ambiguous standalone state")
            else:
                require((PAN / "coordinator.snapshot").is_file() and not os.path.lexists(PAN / "pan.state"),
                        "Ambiguous legacy state")
        release = opt / ("zigbee-fabric-" + digest)
        require(not os.path.lexists(release), "Release already staged. Check deployment state")
        if fresh:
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
        else:
            run("systemctl", "stop", *reversed(units))
        stage.chmod(0o755)
        stage.rename(release)
    publish(release, LIVE)
    for unit in UNITS:
        run("install", "-m", "0644", release / unit, templates / unit)
    if fresh:
        marker.write_text(args.eui)
    run("systemctl", "daemon-reload")
    run("systemctl", "enable", "--now", *units)
    run("systemctl", "is-active", *units)


def parse():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("verify")
    update = actions.add_parser("update")
    init = actions.add_parser("init")
    for action in (init, update):
        action.add_argument("eui")
    init.add_argument("--coordinator-ip", type=address, required=True)
    init.add_argument("--router-ip", type=address, required=True)
    init.add_argument("--router-nwk", required=True)
    init.add_argument("--router-eui", required=True)
    init.add_argument("--mqtt-server", required=True, help="Existing broker URL without credentials")
    init.add_argument("--mqtt-user", help="Read password from the terminal or one line of stdin")
    init.add_argument("--base-topic", help="Unused MQTT topic prefix (default: ziggurat_<eui>)")
    init.add_argument("--ha", action="store_true")
    args = parser.parse_args()
    for name in ("eui", "router_eui"):
        if hasattr(args, name):
            value = getattr(args, name)
            require(re.fullmatch("[0-9a-f]{16}", value) and value not in ("0"*16, "f"*16), "Invalid EUI")
    if args.action == "init":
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
            install(args)
