"""Collect notices for the Linux GUI's locked runtime dependency graph."""
import json
import re
import subprocess
import sys
from pathlib import Path

def cargo(*args):
    return subprocess.check_output(["cargo", *args], text=True)

target = "x86_64-unknown-linux-gnu"
metadata = json.loads(cargo("metadata", "--locked", "--filter-platform", target,
                            "--features", "dm-tool/gui", "--format-version", "1"))
tree = cargo("tree", "--locked", "--target", target, "-p", "dm-tool", "--features", "gui",
             "-e", "normal", "--prefix", "none", "--format", "{p}")
needed = {tuple(line.split()[:2]) for line in tree.splitlines()}
destination = Path(sys.argv[1])
with destination.open("w") as out:
    for pkg in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        name, version = pkg["name"], pkg["version"]
        if not pkg["source"] or (name, "v"+version) not in needed:
            continue
        root = Path(pkg["manifest_path"]).parent
        files = sorted(p for p in root.rglob("*") if p.is_file()
                       and re.match(r"^(licen[sc]e|copying|notice|copyright|unlicense)([._-]|$)", p.name, re.I))
        if not files:
            # These workspaces ship the crate under the Apache-2.0 option,
            # but place the applicable license file at the workspace root.
            if "Apache-2.0" not in (pkg["license"] or ""):
                raise ValueError(f"Missing license file for {name} {version}")
            files = [Path("packaging/licenses/accesskit/LICENSE-APACHE")]
            if "accesskit" in (pkg["repository"] or "").lower() and "MIT" in pkg["license"]:
                files.append(Path("packaging/licenses/accesskit/LICENSE-MIT"))
        if name == "epaint_default_fonts":
            files.extend(sorted((root / "fonts").glob("*.txt")))
        print(f"\n{name} {version}\n{pkg['repository'] or ''}\n{pkg['license'] or ''}", file=out)
        for path in files:
            print(f"\n--- {path.name} ---", file=out)
            print(path.read_text(encoding="utf-8-sig", errors="replace"), file=out)
