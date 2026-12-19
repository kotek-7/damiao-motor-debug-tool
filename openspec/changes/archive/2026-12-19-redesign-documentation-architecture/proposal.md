# Proposal

## Why

現在のドキュメント群（`README.md` および `docs/*.md`）は、初見ユーザー向けの導入手順、中級ユーザー向けの運用ガイド、コントリビューター向けの設計・試験手順、そして開発時の逆解析メモ（ELF アドレスや作業ログ）が混在しており、文節レベルでもリポジトリ全体レベルでも要点が定まっていない。`v0.7.0` で主要機能が揃った今、すべての Markdown ドキュメント（`openspec/` と自動生成の `CHANGELOG.md` を除く）をまっさらにしてゼロから再設計し、誰が読んでも迷わず使える、視覚的に魅力的なドキュメント体系へ刷新する。

## What Changes

- **ドキュメント構造の用途別再設計**: `README.md` と `docs/` の全 `.md` ファイルを削除・白紙化したうえで、想定する読者層（初見ユーザー・中級ユーザー・初見コントリビューター）を暗黙の前提としつつ、ガイド・開発・プロトコル参照の 3 領域へディレクトリとファイル責務をゼロから構成し直す。本文中に「初見ユーザーへ」「対象読者: 〜」のような自己言及的な読者ラベルは出さず、自然な構造と導線で機能させる。
- **配布同梱マニュアルの刷新**: バイナリ配布物（`.deb` / `.rpm` / `.tar.gz`）に同梱される `packaging/manual.md.in` も同じ情報設計と表現品質へ刷新する。
- **ビジュアル・装飾の強化**: 既存のスクリーンショット 3 枚に加え、シミュレーターを用いた新規スクリーンショット（保守・周波数掃引・CANopen・デバイス管理など）を撮影・配置し、Mermaid 図・GitHub Alerts・バッジ・機能カード表・`<details>` 折りたたみを用いて一目で構造がつかめる見た目にする。
- **不要な制作コンテキストの排除**: ELF メモリアドレス、構造体オフセット、逆解析時の試行ログなど、読者の判断や操作・開発に不要な調査痕跡を除去し、プロトコル仕様と対応範囲を「読んで使えるリファレンス」として整理する。
- **外部参照とパッケージングの整合**: `docs/` の再構成に合わせて、`packaging/build.sh`、`packaging/nfpm.yaml`、`packaging/test-distribution.sh`、`release-plz.toml`、`openspec/config.yaml`、および `crates/` 内 doc コメントの参照パス・アンカーを矛盾なく更新する。

### Out of Scope

- `openspec/` 配下の仕様書（本変更の `documentation` spec のみを OpenSpec として追加する）
- `CHANGELOG.md`（`release-plz` による自動管理を維持する）
- Rust 実装の動作や CLI/GUI 仕様そのものの変更（doc コメントのリンク整合を除く）
- `docs/firmware-inventory.tsv` / `docs/motor-manuals.tsv` のデータ再収集（必要な参照整備のみ行う）

## Capabilities

### New Capabilities

- `documentation`: リポジトリ全体のドキュメント構成、各ページの責務、ビジュアル・装飾、制作コンテキストおよび AI スロップ排除、安全警告、ならびに配布パッケージ・コード参照との整合性を規定する。なお、本変更の実装中は具体的なファイル構成・収録項目・検証条件まで規定し、アーカイブ時に長期保守向けの方針レベルへサニタイズしたうえでメイン spec（`openspec/specs/documentation/spec.md`）へ統合する。

### Modified Capabilities

<!-- 既存のソフトウェア機能仕様に変更はないため空とする -->

## Impact

- **ドキュメント**: `README.md`、`docs/` 配下の全 `.md` ファイル、`docs/images/`（新規スクリーンショット追加）、`packaging/manual.md.in`
- **パッケージング・リリース設定**: `packaging/build.sh`、`packaging/nfpm.yaml`、`packaging/test-distribution.sh`、`release-plz.toml`
- **プロジェクト設定・コードコメント**: `openspec/config.yaml`、`crates/dm-motor/`・`crates/dm-tool/` 内の `docs/*.md` 参照コメント
- **検証への影響**: `packaging/test-distribution.sh`、`cargo test`、および全 Markdown の内部リンク・アンカー整合チェックが引き続き通過することを確認する
