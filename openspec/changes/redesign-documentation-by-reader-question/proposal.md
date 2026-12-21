# Proposal

## Why

ドキュメントに重複と自明な記述が多く、読者が必要な情報に届く前に読む意欲を失う。現行の `documentation` 仕様は、リード文・視覚要素・警告などを「置く義務」だけを定め、何を書かないか、同じ事実をどこに書くかを定めていない。方針を改め、プロダクト全体のドキュメントをその方針で設計し直す。

## What Changes

- **方針**
  - 1 ページは 1 つの読者の問いに答える。
  - 1 つの事実は 1 か所に書き、ほかのページからはリンクする。
  - 削っても読者の判断・行動・理解が変わらない記述は、語の単位まで置かない。
  - 画面、`--help`、コードを見れば分かることは書かない。
  - リード文、図、Alert、末尾の案内は、役割があるときだけ置く。
- **ページ構成**
  - 複数の問いを抱える `drive-and-registers.md` と `can-tools-and-canopen.md` を分割し、利用者ガイドを GUI のタブと対応させる。
  - `maintenance-and-sweep.md` は `maintenance.md` に改名する。
- **本文**
  - README、ガイド、開発資料、プロトコル仕様、同梱マニュアルのすべてを書き直す。
- **配布物**
  - 同梱ページから同梱していないページへの相対リンク（現在 5 件が切れている）をなくす。

## Capabilities

### New Capabilities

なし。

### Modified Capabilities

- `documentation`: 読者の問い、事実の記載先、記述の採否に関する要件を追加し、README・ページ構造・視覚要素・安全警告・同梱マニュアルの要件を改める。

## Impact

- `README.md`、`docs/**/*.md`、`packaging/manual.md.in`
- 見出しを変えた場合は、`crates/` の doc コメントにあるアンカー参照
- `docs/guide/` の 3 ファイルは URL が変わる。同梱対象の `installation.md` と `getting-started.md` のパスは変えない。

## Out of Scope

- アプリの動作、GUI の文言、CLI の変更
- 配布物に同梱するファイルの追加・削除
- `CHANGELOG.md`、`docs/*.tsv`、`documentation` 以外の仕様
- スクリーンショットの撮り直しと、ドキュメントサイトの導入
