"""Verify SLZB-06Mg24 board-profile OpenThread RCP application-only GBLs."""

import argparse
import re
from hashlib import sha256
from pathlib import Path
from struct import unpack_from
from zlib import crc32


HEADER, APP_INFO, PROGRAM, METADATA, END = (
    0x03A617EB,
    0xF40A0AF4,
    0xFD0303FD,
    0xF60808F6,
    0xFC0404FC,
)


def srec(path):
    memory = {}
    for line in path.read_text().splitlines():
        kind, data = line[:2], bytes.fromhex(line[2:])
        assert data[0] == len(data) - 1 and sum(data) & 0xFF == 0xFF
        if kind in ("S2", "S3"):
            width = 3 if kind == "S2" else 4
            start = int.from_bytes(data[1 : width + 1], "big")
            for address, value in enumerate(data[width + 1 : -1], start):
                assert address not in memory
                memory[address] = value
    return memory


def gbl(path):
    encoded = path.read_bytes()
    assert unpack_from("<IIII", encoded) == (HEADER, 8, 0x03000000, 0)
    cursor, tags, images = 0, [], []
    while cursor + 8 <= len(encoded):
        tag, count = unpack_from("<II", encoded, cursor)
        cursor += 8
        assert cursor + count <= len(encoded)
        tags.append(tag)
        if tag == PROGRAM:
            start, = unpack_from("<I", encoded, cursor)
            images.append((start, encoded[cursor + 4 : cursor + count]))
        cursor += count
        if tag == END:
            break
    assert tags[0] == HEADER and tags[-1] == END
    assert set(tags) <= {HEADER, APP_INFO, PROGRAM, METADATA, END}
    assert images and crc32(encoded[:cursor]) == 0x2144DF1C
    assert encoded[cursor:] in (b"", b"\xFF", b"\xFF\xFF", b"\xFF\xFF\xFF")
    return encoded, tags, images


profiles = (
    ("im40", "slzb-mg24-rcp-im40", "native-slzb-im40", "slzb-mg24-rcp"),
    ("im48", "slzb-mg24-rcp-im48", "native-slzb-im48", "slzb-mg24-rcp"),
    ("im48-u", "slzb-mg24u-rcp-im48", "native-slzb-mg24u-im48", "slzb-mg24u-rcp"),
)

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--profile", choices=[p[0] for p in profiles], help="Check one build instead of all three")
parser.add_argument("--ota-header", type=Path, help="Embed a reviewed IM48-U build for signed S3 maintenance")
parser.add_argument("--sha256", help="Independently reviewed GBL digest for --ota-header")
args = parser.parse_args()
if bool(args.ota_header) != bool(args.sha256) or (args.ota_header and args.profile != "im48-u"):
    parser.error("--ota-header and --sha256 require --profile im48-u")
if not __debug__:
    parser.error("Verification requires Python assertions")
for profile, stem, native_dir, package_dir in profiles:
    if args.profile and profile != args.profile:
        continue
    release = Path(f"build/silabs-rcp/{native_dir}/build/release/{stem}")
    package_path = Path(f"build/{package_dir}/{stem}.gbl")
    roundtrip = package_path.with_name(f"{stem}-roundtrip.s37")
    encoded, tags, images = gbl(package_path)
    memory = {}
    for start, program in images:
        for address, value in enumerate(program, start):
            assert address not in memory
            memory[address] = value
    assert memory == srec(release.with_suffix(".s37")) == srec(roundtrip)
    start, end = min(memory), max(memory) + 1
    assert start == 0x08006000 and end < 0x080F4000
    erased_end = (end + 0x1FFF) & ~0x1FFF
    assert erased_end <= 0x080F4000
    if profile == "im48-u":
        project = release.parents[2]
        settings = (project / (stem + ".project.mak")).read_text()
        for flag in ("EFR32MG24A020F1024IM48=1", "SL_IOSTREAM_EUSART_VCOM_PERIPHERAL=EUSART0",
                     "SL_IOSTREAM_EUSART_VCOM_TX_PIN=5", "SL_IOSTREAM_EUSART_VCOM_RX_PIN=6",
                     "SL_IOSTREAM_EUSART_VCOM_CTS_PIN=1", "SL_IOSTREAM_EUSART_VCOM_RTS_PIN=0",
                     "SL_IOSTREAM_EUSART_VCOM_TX_PORT=SL_GPIO_PORT_A", "SL_IOSTREAM_EUSART_VCOM_RX_PORT=SL_GPIO_PORT_A",
                     "SL_IOSTREAM_EUSART_VCOM_CTS_PORT=SL_GPIO_PORT_B", "SL_IOSTREAM_EUSART_VCOM_RTS_PORT=SL_GPIO_PORT_B"):
            assert f"'-D{flag}'" in settings, flag
        config = (project / "config/sl_iostream_eusart_vcom_config.h").read_text()
        assert re.search(r"^#define SL_IOSTREAM_EUSART_VCOM_BAUDRATE\s+460800\s*$", config, re.M)
        assert re.search(r"^#define SL_IOSTREAM_EUSART_VCOM_FLOW_CONTROL_TYPE\s+SL_IOSTREAM_EUSART_UART_FLOW_CTRL_CTS_RTS\s*$", config, re.M)

    print(
        profile,
        f"GBL={len(encoded)}",
        f"program={len(memory)}",
        f"range=[{start:#010x},{end:#010x})",
        f"erased_end={erased_end:#010x}",
        f"tags={[hex(tag) for tag in tags]}",
        f"sha256={sha256(encoded).hexdigest()}",
    )

    if args.ota_header:
        # Restrict OTA to the uncompressed application-only Commander format.
        # The files are build inputs, not a runtime parser for network data.
        assert sha256(encoded).hexdigest() == args.sha256
        assert len(encoded) <= 256 * 1024
        assert tags == [HEADER, APP_INFO] + [PROGRAM] * len(images) + [END]
        assert unpack_from("<III", encoded, 16) == (APP_INFO, 28, 2)
        assert unpack_from("<II", encoded, len(encoded) - 12) == (END, 4)
        previous = start
        for address, data in images:
            assert address >= previous and not address % 4 and data and not len(data) % 4
            previous = address + len(data)
        assert len(images[0][1]) >= 8
        stack, reset = unpack_from("<II", images[0][1])
        assert 0x20000000 < stack <= 0x20040000 and reset & 1 and reset - 1 in memory
        versions = re.findall(rb"SL-OPENTHREAD/[a-zA-Z0-9._-]+; EFR32; [A-Za-z0-9 :]+\x00", encoded)
        assert len(versions) == 1 and len(versions[0]) <= 128
        version = versions[0][:-1].decode("ascii")
        with args.ota_header.open("w") as out:
            print(f'const char mg24_version[] = "{version}";', file=out)
            print("const uint8_t mg24_digest[32] = {" + ",".join(map(str, sha256(encoded).digest())) + "};", file=out)
            print("const uint8_t mg24_image[] = {", file=out)
            for i in range(0, len(encoded), 32):
                print(",".join(map(str, encoded[i:i+32])) + ",", file=out)
            print("};\nconst size_t mg24_size = sizeof(mg24_image);", file=out)
