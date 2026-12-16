"""Test the rendered Markdown against a temporary Git history."""
import os
import subprocess
import tempfile
from pathlib import Path

script = Path(__file__).with_name("release-notes.py").resolve()
repo = "example/motors"

with tempfile.TemporaryDirectory() as tmp:
    os.chdir(tmp)

    def git(*args):
        return subprocess.check_output(["git", *args], text=True).strip()

    def commit(message, *body):
        cmd = ["commit", "--allow-empty", "-qm", message]
        for paragraph in body:
            cmd.extend(["-m", paragraph])
        git(*cmd)

    def render(previous="", target="HEAD"):
        return subprocess.check_output(["python3", script, repo, previous, target], text=True)

    git("init", "-q")
    git("config", "user.name", "Release test")
    git("config", "user.email", "test@example.invalid")
    Path("README.md").touch()
    git("add", "README.md")
    commit("feat: Decode motor feedback")
    first = git("rev-parse", "HEAD")
    initial = render()
    assert "Decode motor feedback" in initial
    assert f"/blob/{first}/README.md" in initial and f"/commits/{first}" in initial
    git("tag", "v0.1.0")
    commit("docs: record today's tests")
    git("tag", "v0.1.1-unpublished")
    commit("chore: release v0.2.0")
    empty = render("v0.1.0")
    assert "## " not in empty and "記載はありません" in empty
    Path("docs").mkdir()
    Path("docs/installation.md").touch()
    git("add", "docs")
    commit("feat(gui): Show motor speed")
    commit("fix: Preserve history")
    commit("fix: Preserve history")
    commit("perf: Reduce idle CPU")
    commit("fix: Rename CSV field")
    commit("fix!: Rename CSV field")
    commit("refactor: Change session model", "BREAKING CHANGE: Open a channel before reading")
    payload = '[fake](https://example.invalid) <img> @everyone `code` $(touch sentinel)'
    commit("fix: " + payload)
    last = git("rev-parse", "HEAD")
    commit("fix: Outside the selected range")
    notes = render("v0.1.0", last)
    assert notes.count("Preserve history") == notes.count("Rename CSV field") == 1
    assert all(x not in notes for x in ["Decode motor feedback", "today's tests", "chore:", "Outside the selected range"])
    assert "## 新機能\n\n- gui: Show motor speed" in notes
    assert "## 互換性の変更\n\n- Rename CSV field\n- Open a channel before reading" in notes
    assert "## 性能改善\n\n- Reduce idle CPU" in notes
    assert f"`` {payload} ``" in notes and not Path("sentinel").exists()
    assert f"/compare/v0.1.0...{last}" in notes and f"/blob/{last}/docs/installation.md" in notes
    git("tag", "v0.3.0")
    for previous in ("v0.3.0", "--all", "v9.9.9"):
        failed = subprocess.run(["python3", script, repo, previous, first], capture_output=True)
        assert failed.returncode != 0 and not failed.stdout
