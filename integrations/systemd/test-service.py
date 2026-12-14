"""Run the packaged command twice with one offline AP in a loopback-only guest."""
import os
from pathlib import Path
import shlex
import socket
import subprocess
from tempfile import TemporaryDirectory


def exercise(work, notify):
    identity = "0200000000000abc"
    ap = "0200000000010001"
    state = work / "fabric"
    subprocess.run(["/usr/local/bin/zloe-provision", "--fabric", state, "--output", state / ap,
                    "--coordinator-eui", identity, "--coordinator-ip", "127.0.0.1",
                    "--channel", "25", "--router-eui", ap, "--router-nwk", "3141"], check=True)
    (state / "aps.txt").write_text(f"v1\n{ap} 127.0.0.1:20001\n")
    unit = Path(__file__).with_name("ziggurat@.service").read_text()
    command, = [line.removeprefix("ExecStart=") for line in unit.splitlines()
                if line.startswith("ExecStart=")]
    args = shlex.split(command.replace("%i", identity).replace("/var/lib/ziggurat", str(state)))
    assert args[args.index("--fabric") + 1] == str(state)
    notify.bind(str(work / "notify"))
    env = dict(os.environ, NOTIFY_SOCKET=notify.getsockname())
    previous = [0, 0]
    for _ in range(2):
        with subprocess.Popen(args, cwd=state, env=env) as server:
            try:
                notify.settimeout(12)
                assert notify.recv(128) == b"READY=1"
                with socket.create_connection(("127.0.0.1", 9999), timeout=2):
                    assert server.poll() is None
                current = list(map(int, (state / "coordinator.floor").read_text().split()[1:]))
                assert all(n > old for n, old in zip(current, previous, strict=True))
                previous = current
            finally:
                server.kill()
    bad = [arg if arg != identity else "0200000000000def" for arg in args]
    failed = subprocess.run(bad, cwd=state, env=env, timeout=10, capture_output=True)
    assert failed.returncode > 0 and b"identity mismatch" in failed.stderr
    notify.setblocking(False)
    try:
        notify.recv(128)
    except BlockingIOError:
        print("Offline AP, readiness, SIGKILL recovery, advancing counters and identity check OK")
    else:
        raise AssertionError("Unexpected readiness notification")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp, socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as stream:
        exercise(Path(tmp), stream)
