"""Prepare one version for the workspace and its bundled documentation."""
import os
import re
import subprocess
import tomllib
from pathlib import Path

def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()

version = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]["version"]
tag = f"v{version}"
history = git("log", "--format=%s", f"{tag}..HEAD", "--", "crates", "packaging", "mise.toml", ".github", "scripts", "Cargo.toml", "Cargo.lock", "README.md", "LICENSE", "docs")
changes = [line for line in history.splitlines() if re.match(r"^(feat|fix|perf|docs|build|ci)(\([^)]+\))?!?: ", line)]
if not changes:
    raise SystemExit(0)
major, minor, patch = map(int, version.split("."))
if any("!:" in line.split(" ", 1)[0] for line in changes):
    next_version = f"{major+1}.0.0"
elif any(line.startswith("feat") for line in changes):
    next_version = f"{major}.{minor+1}.0"
else:
    next_version = f"{major}.{minor}.{patch+1}"
manifest = Path("Cargo.toml")
text, count = re.subn(r'(?m)^version = "' + re.escape(version) + '"$', f'version = "{next_version}"', manifest.read_text())
assert count == 1
manifest.write_text(text)
lock = Path("Cargo.lock")
data = lock.read_text()
members = tomllib.loads(text)["workspace"]["members"]
for member in members:
    name = tomllib.loads((Path(member) / "Cargo.toml").read_text())["package"]["name"]
    prefix = f'[[package]]\nname = "{name}"\nversion = "'
    old = prefix + version + '"\n'
    assert data.count(old) == 1
    data = data.replace(old, prefix + next_version + '"\n')
lock.write_text(data)
for path in [Path("README.md"), Path("docs/installation.md")]:
    if path.exists():
        path.write_text(re.sub(r"(?<![\d.])" + re.escape(version) + r"(?![\d.])", next_version, path.read_text()))
with open(os.environ["GITHUB_OUTPUT"], "a") as out:
    print(f"version={next_version}", file=out)
Path(os.environ["RUNNER_TEMP"], "release-notes.md").write_text(
    f"## v{next_version}\n\n" + "\n".join("- " + line for line in changes) + "\n"
)
