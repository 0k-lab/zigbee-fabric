"""Merge a full, blank-state SLZB U host image. Never opens a serial port."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

build = Path(__file__).resolve().parent / "build-u-public"
layout = {
    "0x0": "bootloader/bootloader.bin",
    "0x8000": "partition_table/partition-table.bin",
    "0x20000": "ziggurat_slzb_esp32s3_u.bin",
    "0x820000": "ota_data_initial.bin",
}
args = json.loads((build / "flasher_args.json").read_text())
if (args["extra_esptool_args"]["chip"] != "esp32s3"
        or args["flash_settings"] != {"flash_mode": "dio", "flash_freq": "80m", "flash_size": "16MB"}
        or args["flash_files"] != layout):
    sys.exit("Unexpected U flash layout")

expected = bytearray(b"\xff") * (16 * 1024 * 1024)
inputs = []
for (offset, name), limit in zip(layout.items(), (0x8000, 0x9000, 0x420000, 0x822000)):
    data = (build / name).read_bytes()
    start = int(offset, 16)
    if not data or start + len(data) > limit:
        sys.exit(f"Invalid input size for {name}")
    expected[start:start + len(data)] = data
    inputs.extend([offset, name])

output = build / "fresh-u-public.bin"
with tempfile.TemporaryDirectory(dir=build) as tmp:
    image = Path(tmp) / output.name
    subprocess.run([sys.executable, "-m", "esptool", "--chip", "esp32s3", "merge_bin",
                    "-o", image, "--fill-flash-size", "16MB", *args["write_flash_args"],
                    *inputs], cwd=build, check=True)
    if image.read_bytes() != expected:
        sys.exit("Image differs from the four flash inputs or erased space")
    image.replace(output)
print(hashlib.sha256(expected).hexdigest(), output)
