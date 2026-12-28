"""Collect license texts from the locked Linux dependency trees, offline."""
import json
from pathlib import Path
import subprocess
import sys

target = sys.argv[1]
packages = {}
for manifest, root in (("Cargo.toml", "ziggurat-server"), ("coordinator/Cargo.toml", "fabric-coordinator")):
    args = ["--locked", "--offline", "--manifest-path", manifest]
    tree = subprocess.check_output(["cargo", "tree", *args, "-p", root, "--target", target,
                                    "-e", "normal", "--prefix", "none", "--format", "{p}"], text=True)
    used = {tuple(line.split()[:2]) for line in tree.splitlines()}
    data = subprocess.check_output(["cargo", "metadata", *args, "--format-version=1", "--filter-platform", target])
    for pkg in json.loads(data)["packages"]:
        key = pkg["name"], "v" + pkg["version"]
        if pkg["source"] and key in used:
            packages[pkg["id"]] = pkg

print("Rust dependencies of the Linux packages, including normal dependencies unused by individual binaries.")
print("Local sources and adaptations are covered by LICENSE, NOTICE and licenses/radium.txt.")
for _, pkg in sorted(packages.items()):
    name, version, source = pkg["name"], pkg["version"], pkg["source"]
    if source.startswith("registry+"):
        source = f"https://crates.io/api/v1/crates/{name}/{version}/download"
    print(f"\n--- {name} {version} | {pkg['license']} | {source} ---")
    root = Path(pkg["manifest_path"]).parent
    files = [p for p in sorted(root.iterdir()) if p.is_file()
             and p.name.lower().startswith(("license", "licence", "copying", "notice", "unlicense"))]
    if not files:
        if "Apache-2.0" not in (pkg["license"] or "").split():
            sys.exit(f"Review missing license text for {name} {version}")
        print("Apache-2.0. See LICENSE in this distribution.")
    for path in files:
        print(path.name)
        print(path.read_text(encoding="utf-8"))
