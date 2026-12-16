"""Exercise release selection in a disposable history with the workspace layout."""
import os
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

root = Path(__file__).resolve().parents[1]
for path, subject, bumps in [
    ("mise.toml", "build: update Rust", True),
    (".github/workflows/ci.yml", "ci: test packages", True),
    ("README.md", "docs: explain reconnect", True),
    ("example.tmp", "docs: unrelated", False),
]:
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)
        def run(*args, **kwargs):
            return subprocess.run(args, cwd=repo, check=True, stdout=subprocess.DEVNULL, **kwargs)
        for f in ["Cargo.toml", "Cargo.lock", "README.md", "docs/installation.md",
                  *[str(p.relative_to(root)) for p in (root / "crates").glob("*/Cargo.toml")]]:
            (repo / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / f, repo / f)
        version = tomllib.loads((repo / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        run("git", "init", "-q")
        run("git", "config", "user.name", "Release test")
        run("git", "config", "user.email", "test@example.invalid")
        run("git", "add", ".")
        run("git", "commit", "-qm", "initial")
        run("git", "tag", "v"+version)
        changed = repo / path
        changed.parent.mkdir(parents=True, exist_ok=True)
        with changed.open("a") as f:
            f.write("\nchange\n")
        run("git", "add", path)
        run("git", "commit", "-qm", subject)
        output = repo / "output"
        run("python3", str(root / "packaging/prepare-release.py"),
            env={**os.environ, "GITHUB_OUTPUT": str(output), "RUNNER_TEMP": tmp})
        assert output.exists() == bumps, subject
        if bumps:
            next_version = output.read_text().strip().removeprefix("version=")
            readme = (repo / "README.md").read_text()
            assert "releases/download/v" + next_version in readme
            if "v0.1.0では" in (root / "README.md").read_text():
                assert "v0.1.0では" in readme
