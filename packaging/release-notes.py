"""Render a release description from the selected Git history."""
import argparse
import re
import subprocess
import unicodedata

SECTIONS = ("互換性の変更", "新機能", "修正", "性能改善")
KINDS = {"feat": "新機能", "fix": "修正", "perf": "性能改善"}
TAG = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+")
HEADER = re.compile(r"([a-z]+)(?:\(([^()]+)\))?(!)?: (.+)")


def git(*args):
    return subprocess.check_output(["git", *args]).decode("utf-8", "replace")


def literal(text):
    # Leave ordinary subjects as prose. Isolate markup, links and mentions
    # as literal text, including subjects that themselves contain backticks.
    text = " ".join("".join(c for c in text if unicodedata.category(c) != "Cf").split())
    text = "".join(c for c in text if unicodedata.category(c) != "Cc")
    if re.search(r"[<>@#\[\]*_`~&|\\]|://|\bwww\.", text):
        fence = "`" * (1 + max(map(len, re.findall(r"`+", text)), default=0))
        return f"{fence} {text} {fence}"
    return text


def render(repository, previous, target):
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repository, re.ASCII):
        raise ValueError("invalid GitHub repository")
    sha = git("rev-parse", "--verify", "--end-of-options", target + "^{commit}").strip()
    revision = sha
    if previous:
        if not TAG.fullmatch(previous):
            raise ValueError("invalid previous release tag")
        base = git("rev-parse", "--verify", f"refs/tags/{previous}^{{commit}}").strip()
        subprocess.run(["git", "merge-base", "--is-ancestor", base, sha], check=True)
        revision = f"{base}..{sha}"

    sections = {name: [] for name in SECTIONS}
    history = git("log", "--reverse", "--topo-order", "--no-merges", "-z",
                  "--format=%s%x00%b", revision, "--").split("\0")
    for subject, body in zip(history[::2], history[1::2]):
        header = HEADER.fullmatch(subject)
        if not header:
            continue
        kind, scope, breaking, description = header.groups()
        footer = re.search(r"(?m)^BREAKING[ -]CHANGE: (.+)$", body)
        section = SECTIONS[0] if breaking or footer else KINDS.get(kind)
        if section is None:
            continue
        detail = footer[1] if footer else description
        label = literal(f"{scope}: {detail}" if scope else detail)
        if label:
            sections[section].append(label)

    paragraphs = []
    seen = set()
    for section, labels in sections.items():
        items = []
        for label in labels:
            key = label.casefold()
            if key not in seen:
                items.append(label)
                seen.add(key)
        if items:
            paragraphs.extend([f"## {section}", "\n".join(f"- {item}" for item in items)])
    if not paragraphs:
        paragraphs.append("利用者向けの機能・修正・互換性変更の記載はありません。")
    url = f"https://github.com/{repository}"
    manual = "docs/installation.md"
    if subprocess.run(["git", "cat-file", "-e", f"{sha}:{manual}"],
                      stderr=subprocess.DEVNULL).returncode:
        manual = "README.md"
    links = [f"[この版の導入手順]({url}/blob/{sha}/{manual})"]
    if previous:
        links.append(f"[{previous} からの差分]({url}/compare/{previous}...{sha})")
    else:
        links.append(f"[初版までの変更履歴]({url}/commits/{sha})")
    return "\n\n".join([*paragraphs, " · ".join(links)])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository")
    parser.add_argument("previous", help="previous published tag, or an empty string for the first release")
    parser.add_argument("target")
    args = parser.parse_args()
    print(render(args.repository, args.previous, args.target))
