"""Fresh Debian 13 amd64 guest only. Always stage outside service directories."""
import argparse
import fcntl
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import platform
import pwd
import re
import secrets
import shutil
import socket
import subprocess
import tarfile
import tempfile

SOURCE = Path(__file__).resolve().parent
LIVE = Path("/opt/zigbee-fabric")
PAN = Path("/var/lib/ziggurat")
DATA = Path("/var/lib/zigbee2mqtt")
OBS = Path("/var/lib/ziggurat-observer")
USERS = ("ziggurat", "zigbee2mqtt", "ziggurat-observer")
OWNER = Path("/etc/zigbee-fabric")
UNITS = ("ziggurat@.service", "ziggurat-z2m@.service", "ziggurat-observer@.service")
NODE = "33a44002e9325102d5c6b62ded489d780fa5de598991538bc3c83187718ce48f"


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def run(*cmd):
    subprocess.run(cmd, check=True)


def unpack(dest):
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
    for binary in ("node", "ziggurat", "zloe-provision"):
        with (dest / "bin" / binary).open("rb") as f:
            header = f.read(20)
            require(header[:6] == b"\x7fELF\x02\x01" and header[18:20] == b">\0", "Expected Linux amd64 ELF")
            if binary == "node":
                f.seek(0)
                require(hashlib.file_digest(f, "sha256").hexdigest() == NODE, "Wrong Node binary")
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
    require(command.startswith("ExecStart=/usr/local/bin/ziggurat --fabric /var/lib/ziggurat "),
            "Coordinator requires explicit durable fabric")
    return digest


def address(value):
    ip = ipaddress.IPv4Address(value)
    require(ip.packed[-1] not in (0, 255) and any(ip in ipaddress.IPv4Network(n)
            for n in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")), "Expected private IPv4 host")
    return str(ip)


def provision(release, pan, args):
    run(release / "bin/zloe-provision", "--fabric", pan, "--output", pan / args.router_eui,
        "--coordinator-eui", args.eui, "--coordinator-ip", args.coordinator_ip,
        "--router-eui", args.router_eui, "--router-nwk", args.router_nwk, "--channel", "25")
    with (pan / "aps.txt").open("w") as registry:
        registry.write(f"v1\n{args.router_eui} {args.router_ip}:19790\n")
        registry.flush()
        os.fsync(registry)


def client_config(pan, eui, password, ha):
    cfg = dict(line.split("=", 1) for line in (pan / "coordinator.conf").read_text().splitlines())
    require(cfg["coordinator_eui"] == eui and cfg["channel"] == "25", "Wrong PAN")
    topic = "ziggurat_" + eui
    discovery = topic + "_ha"
    settings = dict(version=5, frontend=dict(enabled=False),
        homeassistant=dict(enabled=ha, discovery_topic=discovery, status_topic=discovery + "/status"),
        mqtt=dict(server="mqtt://127.0.0.1:1883", base_topic=topic, user="zigbee2mqtt", password=password),
        serial=dict(adapter="ziggurat", port="ws://127.0.0.1:9999"),
        advanced=dict(channel=25, pan_id=int(cfg["pan"], 16),
                      ext_pan_id=list(bytes.fromhex(cfg["epid"])[::-1]), network_key=[0]*16,
                      log_output=["console"], log_level="info", cache_state=False))
    acl = f"user zigbee2mqtt\ntopic readwrite {topic}/#\n"
    if ha:
        acl += (f"topic readwrite {discovery}/#\nuser homeassistant\n"
                f"topic read {discovery}/#\ntopic write {discovery}/status\n"
                f"topic read {topic}/#\ntopic write {topic}/+/set\ntopic write {topic}/+/get\n")
    return settings, acl


def observer_config(settings, eui):
    cfg = settings["advanced"]
    return dict(coordinator="0x" + eui, network=dict(channelList=[cfg["channel"]],
                panID=cfg["pan_id"], extendedPanID=cfg["ext_pan_id"]))


def configure_mqtt(args):
    password = secrets.token_hex(32)
    settings, acl = client_config(PAN, args.eui, password, args.ha)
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
    accounts = "zigbee2mqtt:" + password + "\n"
    if args.ha:
        account = "homeassistant:" + secrets.token_hex(32) + "\n"
        (OWNER / "ha-login").write_text(account)
        accounts += account
    broker = Path("/etc/mosquitto")
    users = broker / "fabric.passwords"
    users.write_text(accounts)
    run("mosquitto_passwd", "-U", users)
    permissions = broker / "fabric.acl"
    permissions.write_text(acl)
    for path in (users, permissions):
        shutil.chown(path, "root", "mosquitto")
        path.chmod(0o640)
    listener = broker / "conf.d/ziggurat.conf"
    listener.write_text(f"listener 1883 127.0.0.1\nallow_anonymous false\npassword_file {users}\nacl_file {permissions}\n")
    listener.chmod(0o644)
    run("systemctl", "restart", "mosquitto")


def publish(release, live):
    next_link = live.with_name(live.name + ".next")
    next_link.symlink_to(release)
    next_link.replace(live)


def check_unused():
    for comm in Path("/proc").glob("[0-9]*/comm"):
        try:
            require(comm.read_text(errors="replace").strip() != "ziggurat", "Existing coordinator process")
        except (ProcessLookupError, FileNotFoundError):
            continue


def install(args):
    require(os.geteuid() == 0 and platform.machine() == "x86_64" and
            Path("/etc/debian_version").read_text().startswith("13.") and Path("/run/systemd/system").is_dir(),
            "Requires root on a dedicated Debian 13 amd64 systemd guest")
    templates = Path("/etc/systemd/system")
    binary = Path("/usr/local/bin/ziggurat")
    marker = OWNER / "coordinator"
    fresh = args.action == "init"
    if fresh:
        check_unused()
        require(args.router_eui != args.eui and args.coordinator_ip != args.router_ip,
                "Use distinct router and coordinator identities and addresses")
        require(not shutil.which("ziggurat") and not shutil.which("mosquitto") and not any(os.path.lexists(p) for p in
                (PAN, DATA, OBS, LIVE, OWNER, binary, "/etc/mosquitto", "/var/lib/mosquitto",
                 "/opt/pilot", *(templates / u for u in UNITS))), "Guest already in use")
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
            probe.bind((args.coordinator_ip, 19790))
        for port in (1883, 9999):
            with socket.socket() as probe:
                probe.bind(("127.0.0.1", port))
        for user in USERS:
            try:
                pwd.getpwnam(user)
            except KeyError:
                continue
            raise SystemExit("Existing service account")
    else:
        require(marker.is_file() and marker.read_text() == args.eui and LIVE.is_symlink()
                and binary.is_symlink() and binary.readlink() == LIVE / "bin/ziggurat"
                and (PAN / "coordinator.floor").read_text().startswith(args.eui + " ")
                and (OBS / "observer.json").is_file() and (DATA / "configuration.yaml").is_file(), "Unknown installation or coordinator")
    units = [u.replace("@", "@" + args.eui) for u in UNITS]
    opt = LIVE.parent
    with tempfile.TemporaryDirectory(dir=opt) as tmp:
        stage = Path(tmp)
        digest = unpack(stage)
        release = opt / ("zigbee-fabric-" + digest)
        require(not os.path.lexists(release), "Release already staged. Check deployment state")
        if fresh:
            subprocess.run(["apt-get", "update"], check=True, umask=0o022)
            subprocess.run(["apt-get", "install", "-y", "--no-install-recommends",
                            "mosquitto", "libstdc++6"], check=True, umask=0o022)
            for user in USERS:
                run("useradd", "--system", "--user-group", "--no-create-home", "--shell", "/usr/sbin/nologin", user)
            OWNER.mkdir(mode=0o700)
            provision(stage, PAN, args)
            run("chown", "-R", "ziggurat:ziggurat", PAN)
            configure_mqtt(args)
            binary.symlink_to(LIVE / "bin/ziggurat")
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
    run("systemctl", "enable", "--now", "mosquitto", *units)
    run("systemctl", "is-active", "mosquitto", *units)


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
