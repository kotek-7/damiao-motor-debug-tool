#!/usr/bin/env bash
# Check the rendered release text with direct commits in an isolated repository.
set -euo pipefail
config=$(realpath cliff.toml)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"
git init -q
git config user.name Test
git config user.email test@example.invalid
commit() { git commit --allow-empty -qm "$1"; }
commit "feat: Initial display"
git tag v1.0.0
git-cliff --config "$config" --current --strip header | grep -F 'Initial display'
commit "docs: internal test log"
git tag v1.0.1
git-cliff --config "$config" --current --strip header > notes
grep -F '記載はありません' notes
commit 'feat: 変換処理に外部クレートを採用'
commit 'feat: Show temperature'
commit 'fix: Restore selection'
commit 'fix: Restore selection'
commit 'fix!: Rename export column'
commit 'fix: [link](https://example.invalid) @someone <img> $(touch sentinel)'
commit 'chore: release v2.0.0'
git tag v2.0.0
git-cliff --config "$config" --strip header v1.0.1..v2.0.0 > notes
grep -F 'v1.0.1...v2.0.0' notes
grep -F '互換性の変更' notes
grep -F 'Show temperature' notes
test "$(grep -c 'Restore selection' notes)" = 1
grep -F '&#91;link]' notes
grep -F '&lt;img&gt;' notes
if grep -Eq 'Initial display|internal test log|外部クレート|@someone|chore:' notes; then exit 1; fi
test ! -e sentinel
