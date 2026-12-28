"""Collect license texts from the locked target dependency trees, offline."""
import json
from pathlib import Path
import subprocess
import sys

target = sys.argv[1]
packages = {}
trees = [("Cargo.toml", "ziggurat-server"), ("coordinator/Cargo.toml", "fabric-coordinator")]
if target == "xtensa-esp32s3-none-elf":
    trees = [("experiments/esp-public/Cargo.toml", "esp-public")]
for manifest, root in trees:
    args = ["--locked", "--offline", "--manifest-path", manifest]
    tree = subprocess.check_output(["cargo", "tree", *args, "-p", root, "--target", target,
                                    "-e", "normal", "--prefix", "none", "--format", "{p}"], text=True)
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    data = subprocess.check_output(["cargo", "metadata", *args, "--format-version=1", "--filter-platform", target])
    for pkg in json.loads(data)["packages"]:
        key = pkg["name"], "v" + pkg["version"]
        if pkg["source"] and key in used:
            packages[pkg["id"]] = pkg

print(f"Rust dependencies for {target}, including normal dependencies unused by individual binaries.")
print("Local sources and adaptations are covered by LICENSE, NOTICE and licenses/radium.txt.")
for _, pkg in sorted(packages.items()):
    name, version, source = pkg["name"], pkg["version"], pkg["source"]
    if "MPL" in (pkg["license"] or ""):
        if (name, version, pkg["license"]) != ("serialport", "4.10.1", "MPL-2.0"):
            sys.exit(f"Review source distribution for {name} {version}")
        print("Unmodified MPL source included in licenses/serialport-4.10.1.crate (tar.gz).")
    if source.startswith("registry+"):
        source = f"https://crates.io/api/v1/crates/{name}/{version}/download"
    print(f"\n--- {name} {version} | {pkg['license']} | {source} ---")
    root = Path(pkg["manifest_path"]).parent
    files = [p for p in sorted(root.iterdir()) if p.is_file()
             and p.name.lower().startswith(("license", "licence", "copying", "notice", "unlicense"))]
    # The 1.0.2 crate declares MIT and credits Jonathan Reem in README.md
    # but omits the text. Supply the standard MIT terms with that attribution.
    if (name, version) == ("void", "1.0.2") and pkg["license"] == "MIT":
        files = [Path("third_party/licenses/esp32/void.txt")]
    if not files:
        if "Apache-2.0" not in (pkg["license"] or "").split():
            sys.exit(f"Review missing license text for {name} {version}")
        print("Apache-2.0. See LICENSE in this distribution.")
    for path in files:
        print(path.name)
        print(path.read_text(encoding="utf-8"))
