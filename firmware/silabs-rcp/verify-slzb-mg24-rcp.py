"""Verify SLZB-06Mg24 board-profile OpenThread RCP application-only GBLs."""

import argparse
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
args = parser.parse_args()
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
    print(
        profile,
        f"GBL={len(encoded)}",
        f"program={len(memory)}",
        f"range=[{start:#010x},{end:#010x})",
        f"erased_end={erased_end:#010x}",
        f"tags={[hex(tag) for tag in tags]}",
        f"sha256={sha256(encoded).hexdigest()}",
    )
