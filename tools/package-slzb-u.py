"""Package only a blank-state public U image and an offline MG24 build recipe."""
import argparse
from pathlib import Path
import os
import re
import shutil
import subprocess
import sys
import tempfile


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--signed", nargs=2, metavar=("PUBLIC_PIN", "SIGNATURE_DIR"),
                    help="Verify offline project signatures and package beside the signatures")
args = parser.parse_args()
pin = ""
if args.signed:
    pin, directory = args.signed
    if not re.fullmatch("04[0-9a-f]{128}", pin):
        parser.error("Expected trusted P-256 pin")
build = Path("firmware/esp32-slzb/build-u-public")
idf = Path(os.environ["IDF_PATH"])
rust = Path(os.environ["ESP_RUST"])
tools = Path(os.environ["IDF_TOOLS_PATH"])
name = "zigbee-fabric-slzb-06mg24u"
release = Path(directory) if pin else Path("build/release")
cache = (build / "CMakeCache.txt").read_text().splitlines()
for option, value in (("FABRIC_PUBLIC_AP", "ON"), ("FABRIC_OWNER_KEY", ""),
                      ("FABRIC_MG24_OTA", "OFF"), ("FABRIC_RELEASE_KEY", pin)):
    if not any(re.fullmatch(rf"{option}:\w+={value}", line) for line in cache):
        sys.exit(f"Unsafe or missing {option}")

# Review both link maps again if a new runtime library appears.
reviewed = set("""
app_update bootloader_support c cxx efuse esp_app_format esp_bootloader_format
esp_common esp_driver_gpio esp_driver_spi esp_driver_uart esp_driver_usb_serial_jtag
esp_eth esp_event esp_http_server esp_hw_support esp_mm esp_netif esp_partition
esp_phy esp_psram esp_public esp_ringbuf esp_rom esp_security esp_system esp_timer
esp_vfs_console freertos gcc hal heap http_parser log lwip main mbedcrypto newlib
nvs_flash nvs_sec_provider openthread pthread soc spi_flash stdc++ vfs xt_hal xtensa
""".split())
linked = set()
for path in (build / "ziggurat_slzb_esp32s3_u.map", build / "bootloader/bootloader.map"):
    objects = re.findall(r"lib([\w+.-]+)\.a\(([^)]+)\)", path.read_text())
    if not objects or any(lib == "esp_phy" and obj != "phy_override.c.obj" for lib, obj in objects):
        sys.exit(f"Review link map {path}")
    linked.update(lib for lib, obj in objects)
if linked - reviewed or not {"esp_public", "openthread", "main"} <= linked:
    sys.exit(f"Unexpected U libraries: {sorted(linked - reviewed)}")

subprocess.run([sys.executable, "firmware/esp32-slzb/fresh-image.py"], check=True)
image = build / "fresh-u-public.bin"
data = image.read_bytes()
for marker in (b"ZBF-RELEASE-U-v1:", b"/v1/update", b"/v1/challenge"):
    if (marker in data) != bool(pin):
        sys.exit("Unexpected release maintenance configuration")
if b"/v1/backbone-key" not in data or any(marker in data for marker in (
        b"ZBF-U-v1:", b"/v1/radio", b"/v1/rebind",
        b"/Users/", b"/home/", os.fsencode(Path.cwd()) + b"/")):
    sys.exit("Unexpected maintenance feature, missing provisioning or local build path")

release.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(dir=release) as tmp:
    kit = Path(tmp) / name
    notices = kit / "licenses"
    notices.mkdir(parents=True)
    for src in (image, Path("LICENSE"), Path("NOTICE")):
        shutil.copyfile(src, kit / src.name)
    if pin:
        ota, sig = "slzb-u.ota", image.name + ".sig"
        for filename in (ota, sig):
            shutil.copyfile(Path(directory) / filename, kit / filename)
        subprocess.run(["node", "firmware/esp32-slzb/release.cjs", "verify",
                        pin, kit / ota, kit / image.name, kit / sig], check=True)
        for script in ("sign.cjs", "release.cjs", "check-update.cjs"):
            shutil.copyfile(Path("firmware/esp32-slzb") / script, kit / script)
    recipe = kit / "mg24"
    recipe.mkdir()
    for src in ("build-im48-u.sh", "stage-slzb-mg24-rcp.py", "verify-slzb-mg24-rcp.py",
                "smhub-nvm-wrapper.c", "smhub-volatile-nvm.c"):
        shutil.copyfile(Path("firmware/silabs-rcp") / src, recipe / src)
    guide = Path("docs/radios.md").read_text().split("### Identify the radio")[0]
    base = "https://github.com/0k-lab/zigbee-fabric/blob/main/"
    guide = guide.replace("](../", "](" + base).replace("](hardware.md)", "](" + base + "docs/hardware.md)")
    guide = guide.replace("](quick-start.md)", "](" + base + "docs/quick-start.md)")
    (kit / "README.md").write_text(guide + f"\n[Continue with radio identification]({base}docs/radios.md#identify-the-radio)\n")
    for src, dst in (
        ("LICENSE", "esp-idf.txt"), ("docs/en/COPYRIGHT.rst", "esp-idf-copyright.rst"),
        ("components/newlib/COPYING.NEWLIB", "newlib.txt"),
        ("components/freertos/FreeRTOS-Kernel/LICENSE.md", "freertos.md"),
        ("components/lwip/lwip/COPYING", "lwip.txt"),
        ("components/http_parser/LICENSE.txt", "http-parser.txt"),
        ("components/openthread/openthread/LICENSE", "openthread.txt"),
        ("components/openthread/openthread/NOTICE", "openthread-notice.txt"),
        ("components/mbedtls/mbedtls/LICENSE", "mbedtls.txt"),
    ):
        shutil.copyfile(idf / src, notices / dst)
    hal = (idf / "components/xtensa/include/xtensa/hal.h").read_text().split("*/", 1)[0]
    (notices / "xtensa.txt").write_text(hal[hal.index("Copyright (c)"):].strip() + "\n")
    shutil.copyfile("third_party/licenses/esp32/tlsf.txt", notices / "tlsf.txt")
    shutil.copyfile("third_party/radium-0.7.0/LICENSE.txt", notices / "radium.txt")
    gcc, = tools.glob("tools/xtensa-esp-elf/*/xtensa-esp-elf/share/licenses/gcc")
    for src in ("COPYING3", "COPYING.RUNTIME"):
        shutil.copyfile(gcc / src, notices / ("gcc-" + src))
    docs = rust / "share/doc/rust"
    shutil.copytree(docs / "licenses", notices / "rust-runtime/licenses")
    shutil.copyfile(docs / "COPYRIGHT-library.html", notices / "rust-runtime/COPYRIGHT-library.html")
    env = dict(os.environ, PATH=str(rust / "bin") + os.pathsep + os.environ["PATH"],
               RUSTC=str(rust / "bin/rustc"))
    with (notices / "rust.txt").open("w") as out:
        subprocess.run([sys.executable, "tools/rust-notices.py", "xtensa-esp32s3-none-elf"],
                       check=True, stdout=out, env=env)
    archive = Path(tmp) / (name + ".tar.gz")
    subprocess.run(["sh", "tools/release-tar.sh", "-czf", archive, "-C", tmp, name], check=True)
    archive.replace(release / archive.name)
