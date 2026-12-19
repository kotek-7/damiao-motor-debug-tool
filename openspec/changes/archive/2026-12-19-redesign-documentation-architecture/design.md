# Design

## Context

`proposal.md` に示した通り、現行のドキュメント群は `README.md` への過度な集約、`docs/` フラット配置による読者層の混在、および逆解析作業時のメモ（ELF アドレス・内部オフセット・試行ログ）の残存が課題となっている。

外部との技術的制約として、以下を把握している。
- `packaging/build.sh`・`packaging/nfpm.yaml`・`packaging/test-distribution.sh`・`dist-workspace.toml` が配布物同梱ドキュメントのパスと `packaging/manual.md.in` 内の起動コマンド行（`@command@ gui`）を検査している。
- `release-plz.toml` がリリースノートの導入手順リンクとしてインストールガイドのパスを参照している。
- `crates/dm-motor/`・`crates/dm-tool/` の doc コメント（約 20 箇所）および `openspec/config.yaml` がプロトコル参照ドキュメントのパス・アンカーを参照している。
- `CHANGELOG.md` は `release-plz` が自動管理しており、`openspec/specs/` はベースライン仕様として独立維持される。

## Goals / Non-Goals

**Goals:**
- 想定読者（初見ユーザー・中級ユーザー・初見コントリビューター）を暗黙の前提として構造と説明粒度を設計し、最短距離で目的ページへ到達できる 3 領域ディレクトリ構成を確立する。本文中に自己言及的な読者ラベルや定型メタ枠（AI スロップ）を出さない。
- 既存の実機スクリーンショット 3 枚に加え、シミュレーター駆動による新規スクリーンショット 3 枚を撮影・追加し、Mermaid 図・GitHub Alerts・バッジ・`<details>` 折りたたみ・構造化テーブルで視覚的に美しいドキュメント体系を構築する。
- 既存の `docs/*.md` と `README.md`、`packaging/manual.md.in` を白紙から書き直し、制作コンテキスト（ELF アドレス、内部構造体オフセット、調査経緯メモ）を完全に排除する。
- パッケージング設定・CI 検証・コード内参照リンクを新構成と 100% 整合させ、リンク切れと配布試験失敗をゼロにする。

**Non-Goals:**
- Rust クレート（`can` / `dm-motor` / `dm-tool`）の実行時ロジック・CLI 引数・GUI 挙動の変更。
- `CHANGELOG.md` や既存 `openspec/specs/*` の内容書き換え。
- 外部ドキュメントサイトジェネレーター（mdBook / Docusaurus 等）の導入（GitHub 上およびローカル Markdown ビューアでそのまま美しく描画される標準 GFM + Mermaid を採用する）。

## Decisions

### 1. 読者別 3 ディレクトリ構成の採用

**選択**: `README.md` を玄関口に徹し、`docs/` 配下を `guide/`（ユーザー向け）・`contributing/`（開発者向け）・`protocol/`（技術仕様・プロトコル参照）の 3 ディレクトリへ再編する。

```text
README.md                               # 玄関口（ヒーロー・価値・最短導入・代表画面・目的別ナビゲーション）
packaging/manual.md.in                  # バイナリ配布物同梱クイックマニュアル
docs/
  images/                               # GUI スクリーンショット（既存 3 枚 + 新規 3 枚）
    gui-waveforms.png                   # 運転と波形解析（既存・実機）
    gui-registers.png                   # レジスタ設定（既存・実機）
    gui-traffic.png                     # CAN アナライザー（既存・実機）
    gui-maintenance.png                 # 保守・周波数掃引・品質/高調波解析（新規・V0 シミュレーター）
    gui-canopen.png                     # CANopen 辞書・PDO マッピング（新規・CANopen シミュレーター）
    gui-devices.png                     # Device manager・手動ビットタイミング（新規）
  guide/                                # ユーザー向け（初見〜中級）
    installation.md                     # インストール・更新・削除・動作要件（Ubuntu/Fedora/mise/Cargo/tar.gz）
    getting-started.md                  # 初回体験（内蔵シミュレーター / 仮想 CAN）と実機初回接続
    drive-and-registers.md              # 運転（7 モード）・波形解析・従来レジスタ・V0 パラメータ・プリセット
    maintenance-and-sweep.md            # 同定・校正・連続実行・出力軸検査・変調・従来機種別・周波数掃引・高調波解析・FW 更新
    can-tools-and-canopen.md            # Device manager・ビットタイミング・複数チャネル/自動再接続・アナライザー・送信キュー・CANopen・CLI
    compatibility.md                    # 公式 DMTool 2.2.4.0 との機能対応表・未対応範囲
  contributing/                         # 初見コントリビューター向け
    architecture.md                     # 3 クレート構成（can / dm-motor / dm-tool）・通信ワーカー所有権・状態機械・安全設計
    development-and-testing.md          # 開発環境・ビルド・単体/vcan/QEMU/Orca/配布テスト・波形 CSV 仕様
  protocol/                             # 通信仕様・プロトコル参照（中級者・コントリビューター向け）
    can-protocol.md                     # 探索・方式判定・従来 CAN・V0 論理フレーム/コマンド一覧・従来特殊手順・CANopen
    v0-fields.md                        # V0 ペイロード詳細辞書（結果コード・機器情報・校正/同定・掃引・パラメータ・未確定境界）
    firmware-and-models.md              # 機種別対応・DMTool 機種選択と分岐・イメージ形式・配布履歴 TSV の見方
```

**理由**:
- 読者が「自分の立場に合うフォルダ」を見るだけで必要なドキュメント群が一覧でき、ユーザー向け文書に開発・逆解析情報が混ざる構造的問題を根絶できる。
- `README.md` は 1〜2 画面のスクロールで価値・導入・次の一歩が完結するスリムな玄関口に保てる。

**検討した代替案**:
- 既存の `docs/*.md` のフラット構造を維持して中身だけ書き直す案 → 外部パスの変更は不要になるが、ユーザー向けガイドとプロトコル仕様・開発設計が同列に並び続け、リポジトリ全体レベルの情報設計の迷子問題が残るため不採用とした。

### 2. ビジュアル・装飾デザインガイドラインの統一

**選択**: すべてのドキュメントで一貫した視覚言語（GitHub Flavored Markdown + Mermaid + スクリーンショット + GitHub Alerts）を採用する。

- **ヒーロー・ナビゲーション**: `README.md` 先頭に中央揃えロゴ・タイトル・バッジ・アンカー目次・代表画面（`gui-waveforms.png`）を配置し、直下に目的別（はじめる・操作ガイド・開発と仕様など）の自然なナビゲーションテーブルを置く。本文中に「初見ユーザーへ」「中級ユーザー向け」といったペルソナ表記は出さない。
- **統一ヘッダーとパンくず**: `docs/` 配下の各ファイル冒頭に「ホームへ戻るパンくず」と「このページが扱う内容を 1〜2 文で端的に示す自然なリード文」を置く。「対象読者: 〜」「このページで学べること: 〜」のような形式的なメタブロックは設けない。
- **新規スクリーンショット 3 枚の撮影**: 既存の Xvfb 環境（`scripts/test-orca.sh` と同様のヘッドレス表示）で `dm-tool gui` をシミュレーター接続で起動し、`gui-maintenance.png`（V0 の保守・ボーデ線図・高調波スペクトル）、`gui-canopen.png`（CANopen 辞書/PDO）、`gui-devices.png`（Device manager とビットタイミング）を撮影して `docs/images/` に追加する。
- **Mermaid 図の計画的配置**:
  - `getting-started.md`: 接続から運転・保守までの操作フロー（`flowchart LR`）
  - `architecture.md`: 3 クレート依存と所有権（`flowchart LR`）、ワーカー/UI スレッド境界、リンク変更前の安全停止シーケンス（`sequenceDiagram`）
  - `can-protocol.md`: プロトコル自動判定フロー（`flowchart TD`）、V0 論理フレーム分割・再構成図
  - `maintenance-and-sweep.md`: 方式判定・機種選択による保守経路の分岐図（`flowchart TD`）
- **GitHub Alerts の意味別運用**:
  - `[!TIP]`: 最短手順・おすすめの使い方（例: 実機前のシミュレーター体験）
  - `[!NOTE]`: 前提条件・仕様上の補足（例: 未確定単位の扱い）
  - `[!WARNING]`: 操作時の注意（例: 電源断で失われる設定、周期送信中の制限）
  - `[!CAUTION]`: 物理的危険や復旧が必要な操作（例: モーター回転前の無負荷確認、FW 更新の中断）
- **折りたたみ（`<details>`）**: Linux ディストリビューション別の副次導入手順、長いレジスタ一覧の補足、詳細な検証コマンド例に限定して使い、本文のリズムを保つ。

### 3. 逆解析メモの除去とプロトコル根拠の純化

**選択**: `docs/protocol/` の 3 ファイルでは、現行 `can-protocol.md` / `can-fields.md` / `firmware-history.md` に含まれていた正確なバイト配置・コマンド対・エラーコード・未確定境界（仕様上の事実）のみを引き継ぎ、ELF アドレス（`@2d9aaf` 等）・内部構造体オフセット（`+0x3B38` 等）・調査手法の作業ログはすべて削除する。

**理由**:
- 読者（中級ユーザー・初見コントリビューター）が求めるのは「送受信バイト列と判定ルール、どこまでが確定でどこからが未確定か」であり、逆解析ツールのアドレス表記はノイズにしかならない。
- 元の詳細データが必要になった場合も Git 履歴および `docs/*.tsv` から追跡可能であり、現行ドキュメントの可読性を損ねる理由がない。

### 4. クレート境界の尊重と外部参照・配布物の整合方針

**選択**: `can` / `dm-motor` / `dm-tool` の 3 クレート境界と I/O 分離方針（`can` と `dm-motor` は独立利用可能、`dm-tool` が GUI・ワーカー・リンク管理を担う）は `docs/contributing/architecture.md` の主軸として明確に図解する。バイナリ配布物のステージング先は `dist/stage/docs/guide/` とし、リポジトリと配布物で `packaging/manual.md.in` からの相対リンク（`docs/guide/installation.md`・`docs/guide/getting-started.md`・`docs/images/gui-waveforms.png`）を一致させる。あわせてファイル再編に伴う外部参照を以下の通り一括整合させる。

| 既存パス | 新パス | 主な外部参照の更新箇所 |
|---|---|---|
| `README.md` | `README.md` | `crates/dm-tool/src/gui/mod.rs`（維持） |
| `packaging/manual.md.in` | `packaging/manual.md.in` | `packaging/build.sh`・`packaging/test-distribution.sh`（`@command@ gui` 行維持） |
| `docs/installation.md` | `docs/guide/installation.md` | `packaging/build.sh`, `packaging/nfpm.yaml`, `release-plz.toml`, `packaging/manual.md.in` |
| `docs/vcan.md` | `docs/guide/getting-started.md` | `packaging/build.sh`, `packaging/nfpm.yaml`, `packaging/test-distribution.sh`, `packaging/manual.md.in` |
| `docs/requirements.md` | `docs/guide/compatibility.md` | `openspec/config.yaml` |
| `docs/design.md` | `docs/contributing/architecture.md` | `packaging/test-distribution.sh`（非同梱確認）, `openspec/config.yaml` |
| `docs/offline-tests.md` | `docs/contributing/development-and-testing.md` | 内部リンク |
| `docs/can-protocol.md` | `docs/protocol/can-protocol.md` | `crates/dm-motor/`・`crates/dm-tool/` doc コメント、`openspec/config.yaml` |
| `docs/can-fields.md` | `docs/protocol/v0-fields.md` | `crates/dm-motor/` doc コメント、`openspec/config.yaml` |
| `docs/firmware-history.md` | `docs/protocol/firmware-and-models.md` | `crates/dm-motor/` doc コメント、`openspec/config.yaml` |

## Risks / Trade-offs

- **[Risk] `docs/installation.md` や `docs/vcan.md` の移動により配布物テスト（`packaging/test-distribution.sh`）やリリースノート URL が壊れる** → 対策: `packaging/build.sh`・`packaging/nfpm.yaml`・`packaging/test-distribution.sh`・`release-plz.toml` を同一変更内で更新し、配布テスト（またはステージング検証）と全リンク検査を実施する。
- **[Risk] 既存タグ（`v0.7.0` 以前）のリリースノートにある `blob/v0.7.0/docs/installation.md` リンクはタグ時点のファイルを参照するため影響しないが、外部ブックマークから `docs/installation.md` 等を参照している可能性がある** → 対策: 今回はユーザー指定通り既存ファイルをまっさらにしてゼロから再構成することを優先し、`README.md` と `release-plz.toml` から常に最新の `docs/guide/installation.md` へ誘導する。
- **[Risk] 新規スクリーンショット撮影時にソフトウェアレンダリング環境（Xvfb）のウィンドウ寸法やテーマが崩れる** → 対策: 既存画像と同じ Dark テーマ・適切な解像度で撮影し、実際に画像を読み込んで目視確認してから採用する。
- **[Risk] 逆解析メモを除去する際、プロトコル実装に必須の制約（例: バイト位置・タイムアウト・エラーコード・未確定境界）まで誤って削ってしまう** → 対策: 削除前に既存 `docs/can-protocol.md` / `docs/can-fields.md` / `docs/firmware-history.md` と `openspec/specs/`・実装コードを突合し、仕様上の数値・条件が欠落していないかチェックリストで検証する。

## Migration Plan

1. 現行ドキュメント群から保持すべき技術的事実（バイト定義・コマンド・エラーコード・制約・導入コマンド）を抽出確認したうえで、旧 `docs/*.md`（8 ファイル）をすべて削除し、`README.md`・`packaging/manual.md.in` を白紙から作り直す。
2. 新規スクリーンショット 3 枚をシミュレーターで撮影・目視確認して `docs/images/` に追加する。
3. 新構造（`README.md`、`packaging/manual.md.in`、`docs/guide/`、`docs/contributing/`、`docs/protocol/`）を順に執筆し、Mermaid 構文・画像 `alt`・Alert・折りたたみ・パンくずと自然なリード文を整える。
4. `packaging/` スクリプト群（`dist/stage/docs/guide/` への同梱と `docs/contributing/architecture.md` 非同梱確認を含む）、`release-plz.toml`、`openspec/config.yaml`、および `crates/` 内 doc コメントの参照パス・アンカーを更新する。
5. リンク・アンカー・禁止パターン自動検査、`cargo fmt` / `cargo clippy` / `cargo test`、および配布ステージング確認（`packaging/build.sh` / `test-distribution.sh` 相当）を通して整合性を検証する。
6. 実装と検証が完了し変更をアーカイブする直前に、`specs/documentation/spec.md` を長期保守に適した方針レベルへサニタイズしてからメイン spec（`openspec/specs/documentation/spec.md`）へ統合する。
