"""Compile the public radio glue and check its symbols without creating firmware."""
import json
import shlex
import subprocess
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[2]
db = root / "firmware/esp32-slzb/build-u/compile_commands.json"
entry, = (row for row in json.loads(db.read_text()) if row["file"].endswith("/ziggurat_glue.cpp"))
cmd = shlex.split(entry["command"])
if "-DSLZB_BOARD_U=1" not in cmd or "-c" not in cmd or cmd.count("-o") != 1:
    raise SystemExit("expected the ESP32-S3 U compilation database")
prefix = cmd[0].removesuffix("g++")
lib = Path(__file__).resolve().parent / "target/xtensa-esp32s3-none-elf/release/libesp_public.rlib"

with tempfile.TemporaryDirectory() as directory:
    cpp = Path(directory) / "glue.o"
    obj = Path(directory) / "radio.o"
    cmd[cmd.index("-o") + 1] = str(cpp)
    cmd[cmd.index(entry["file"])] = str(root / "firmware/glue/ziggurat_glue.cpp")
    subprocess.run([*cmd, "-DZIGGURAT_PUBLIC_PHY=1"], cwd=entry["directory"], check=True)
    # Check each direction before linking so a missing call cannot give a false pass.
    def imports(path):
        output = subprocess.check_output([prefix + "nm", "-u", path], text=True, stderr=subprocess.DEVNULL)
        return {line.split()[-1] for line in output.splitlines() if " U " in line}

    callbacks = {"ziggurat_public_radio_rx", "ziggurat_radio_tx_done", "ziggurat_radio_energy_scan_done"}
    operations = {"ziggurat_platform_radio_configure", "ziggurat_platform_radio_set_tx_power",
                  "ziggurat_platform_hw_eui64"}
    if not callbacks <= imports(cpp) or not operations <= imports(lib):
        raise SystemExit("missing radio calls in the public C++ or Rust build")

    # Leave SDK and MCU startup references unresolved. Check only the radio boundary.
    subprocess.run([prefix + "ld", "-r", "-o", obj, cpp, lib], check=True)
    symbols = subprocess.check_output([prefix + "nm", "-g", obj], text=True)
    names = {line.split()[-1] for line in symbols.splitlines() if " T " in line}
    required = callbacks | operations
    if required - names or "ziggurat_radio_rx" in symbols:
        raise SystemExit(f"wrong radio ABI or missing symbols {sorted(required - names)}")
    print("ESP32-S3 public radio callbacks and power control linked in relocatable object")
