# Proposal

## Why

ドキュメントの多くの文が、読者に伝えるべきことを持たないまま置かれている。要点が補足や注意書きに埋もれ、読む意欲を失わせる。現行の `documentation` 仕様も、リード文・視覚要素・警告を置く義務を定めるだけで、何をどう伝えるかを定めていない。

## What Changes

- 文書・セクション・段落・文・語のそれぞれについて、核となる役割とメッセージを決め、読者に最も速く伝わるよう一語一句推敲する方針に改める。
- 警告は、読者が予想できず、取り返しのつかない結果に限る。一部の条件だけに当てはまる補足は NOTE に分ける。
- 長い文章が続く箇所は、表、図、スクリーンショットに置き換えられないかを見直す。
- README、ガイド、開発資料、プロトコル仕様、同梱マニュアルをこの方針で書き直す。
- 核となるメッセージを 1 つに絞れない `drive-and-registers.md` と `can-tools-and-canopen.md` を分割し、`maintenance-and-sweep.md` を `maintenance.md` に改名する。
- 同梱ページから同梱していないページへの、切れている相対リンク 5 件を直す。

## Capabilities

### New Capabilities

なし。

### Modified Capabilities

- `documentation`: 核となる役割とメッセージ、推敲に関する要件を追加し、README・ページ構造・視覚要素・対応範囲・同梱マニュアルの要件を改める。

## Impact

- `README.md`、`docs/**/*.md`、`packaging/manual.md.in`
- 見出しを変えた場合は、`crates/` の doc コメントにあるアンカー参照
- `docs/guide/` の 3 ファイルは URL が変わる。同梱対象の `installation.md` と `getting-started.md` のパスは変えない。

## Out of Scope

- アプリの動作、GUI の文言、CLI の変更
- 配布物に同梱するファイルの追加・削除
- `CHANGELOG.md`、`docs/*.tsv`、`documentation` 以外の仕様
- ドキュメントサイトの導入
