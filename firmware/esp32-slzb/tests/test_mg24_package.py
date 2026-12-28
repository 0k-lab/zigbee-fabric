"""Negative OTA checks on private copies of an existing IM48-U build."""
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile

verifier = Path(__file__).resolve().parents[2] / "silabs-rcp/verify-slzb-mg24-rcp.py"
stem = "slzb-mg24u-rcp-im48"
project = Path("build/silabs-rcp/native-slzb-mg24u-im48")
output = Path("build/slzb-mg24u-rcp")
gbl = output / (stem + ".gbl")
config = project / "config/sl_iostream_eusart_vcom_config.h"
make = project / (stem + ".project.mak")
roundtrip = output / (stem + "-roundtrip.s37")


def verify(name, digest, valid=False):
    header = tmp / (name + ".h")
    result = subprocess.run([sys.executable, "-B", verifier, "--profile", "im48-u",
                             "--ota-header", header, "--sha256", digest],
                            cwd=tmp, capture_output=True)
    if (result.returncode == 0) != valid or header.exists() != valid:
        raise RuntimeError(f"Unexpected result for {name}: {result.stderr.decode()}")
    if not valid and "AssertionError" not in result.stderr.decode():
        raise RuntimeError(f"Unexpected failure for {name}: {result.stderr.decode()}")


with tempfile.TemporaryDirectory() as folder:
    tmp = Path(folder)
    for path in [gbl, roundtrip, project / "build/release" / (stem + ".s37"), config, make]:
        (tmp / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp / path).write_bytes(path.read_bytes())
    digest = hashlib.sha256(gbl.read_bytes()).hexdigest()
    verify("control", digest, True)
    verify("wrong-pin", "0" * 64)
    for label, path, original, replacement in [
        ("baud", config, b"460800", b"115200"),
        ("flow", config, b"UART_FLOW_CTRL_CTS_RTS", b"UART_FLOW_CTRL_NONE"),
        ("part", make, b"F1024IM48", b"F1024IM40"),
        ("uart", make, b"VCOM_TX_PIN=5", b"VCOM_TX_PIN=6"),
    ]:
        data = path.read_bytes()
        (tmp / path).write_bytes(data.replace(original, replacement))
        verify(label, digest)
        (tmp / path).write_bytes(data)
    raw = gbl.read_bytes()
    (tmp / gbl).write_bytes(raw[:-1] + bytes([raw[-1] ^ 1]))
    verify("crc", hashlib.sha256((tmp / gbl).read_bytes()).hexdigest())
    (tmp / gbl).write_bytes(raw)
    (tmp / roundtrip).write_bytes(re.sub(rb"^S[23].+\n", b"", roundtrip.read_bytes(), count=1, flags=re.M))
    verify("incomplete", digest)
    print("IM48-U package accepted and seven incompatible inputs rejected")
