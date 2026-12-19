# Tasks

## 1. ビジュアル素材の整備と旧ドキュメントの初期化

- [x] 1.1 Xvfb 上で `dm-tool gui` をシミュレーター接続で起動し、`docs/images/gui-maintenance.png`（V0 保守・周波数掃引・高調波スペクトル）、`docs/images/gui-canopen.png`（CANopen 辞書・PDO マッピング）、`docs/images/gui-devices.png`（Device manager・ビットタイミング）の 3 枚を撮影し、画像を目視確認してレイアウト崩れや欠けがないことを検証する
- [x] 1.2 現行 `docs/*.md` から保持すべき技術的事実（バイト配置・コマンド・エラーコード・導入コマンド・制約）を確認したうえで、旧 `docs/*.md`（8 ファイル）を削除して `docs/guide/`・`docs/contributing/`・`docs/protocol/` を作成し、`CHANGELOG.md` と `openspec/specs/` が一切変更されていないことを `git status` で確認する

## 2. 玄関口とユーザー向けガイド群の執筆

- [x] 2.1 `README.md` を白紙から書き直し、ヒーロー領域（ロゴ・バッジ・代表画面）・主な特徴・最短導入・目的別の自然なナビゲーション（ペルソナ名出しなし）を配置し、詳細手順の重複がないことを目視確認する
- [x] 2.2 `docs/guide/installation.md`（Ubuntu / Fedora / mise / Cargo / tar.gz、更新・削除・動作要件、折りたたみ活用）と `docs/guide/getting-started.md`（内蔵シミュレーター / 仮想 CAN / 実機初回接続、Mermaid 操作フロー、スクリーンショット付き）を作成し、記載コマンドが現行 CLI と一致することを `dm-tool --help` 等で検証する
- [x] 2.3 `docs/guide/drive-and-registers.md`（7 モード運転・波形解析・従来レジスタ・V0 パラメータ・TXT プリセット、実機スクショと安全 Alert 付き）を作成し、現行仕様（`openspec/specs/`）との齟齬がないことを確認する
- [x] 2.4 `docs/guide/maintenance-and-sweep.md`（方式/機種別分岐の Mermaid 図、安全 CAUTION、確認コード、同定・校正・連続実行・出力軸検査・変調・従来機種別・周波数掃引・品質/高調波解析・FW 更新、`gui-maintenance.png` 付き）を作成し、全保守経路が網羅されていることを確認する
- [x] 2.5 `docs/guide/can-tools-and-canopen.md`（Device manager・手動ビットタイミング・複数チャネル/自動再接続・CAN アナライザー・Raw CAN キュー・CANopen・CLI オフライン復号、`gui-devices.png` / `gui-traffic.png` / `gui-canopen.png` 付き）および `docs/guide/compatibility.md`（公式 DMTool 2.2.4.0 との見やすい対応表と対象外一覧）を作成し、対象外範囲が一貫していることを確認する
- [x] 2.6 `packaging/manual.md.in` を白紙から刷新し、`sed 's|@command@|dm-tool|g'` の展開結果に `dm-tool gui` の完全一致行と新しい `docs/guide/` への相対リンクが含まれることを検証する

## 3. コントリビューター向けドキュメント群の執筆

- [x] 3.1 `docs/contributing/architecture.md` を作成し、3 クレート構成（`can` / `dm-motor` / `dm-tool`）と独立利用境界、通信ワーカーと UI のスレッド所有権、リンク変更前安全停止シーケンス、状態機械ベースの保守設計を Mermaid 図と表で明快に図解し、実装構造と一致することを確認する
- [x] 3.2 `docs/contributing/development-and-testing.md` を作成し、環境構築（`mise.toml`）・ビルド・単体試験・vcan 別プロセス試験・QEMU ゲスト試験・Orca アクセシビリティ試験・配布パッケージ検証・波形 CSV 形式仕様を整理し、記載した主要テストコマンドの構文が実在スクリプト・テスト名と一致することを検証する

## 4. プロトコル参照ドキュメント群の執筆

- [x] 4.1 `docs/protocol/can-protocol.md` を作成し、探索・プロトコル自動判定フロー（Mermaid 図）・従来 CAN 通信・V0 論理フレーム構造とコマンド一覧・従来特殊保守/更新・CANopen 仕様を整理し、ELF アドレスや構造体オフセット等の逆解析ノイズが 0 件であることを `grep` で検証する
- [x] 4.2 `docs/protocol/v0-fields.md`（結果コード・機器情報・校正/同定・周波数掃引・パラメータ/診断・未確定境界）および `docs/protocol/firmware-and-models.md`（機種別対応・DMTool 機種選択と分岐・イメージ形式・`docs/*.tsv` の参照ガイド）を作成し、実装およびテストベクトルとの数値一致と逆解析ノイズ 0 件を検証する

## 5. パッケージング・設定・コード参照の整合更新

- [x] 5.1 `packaging/build.sh`、`packaging/nfpm.yaml`、`packaging/test-distribution.sh`、`release-plz.toml`、`openspec/config.yaml` のドキュメントパスを新構成へ更新し、配布ステージング先を `dist/stage/docs/guide/`（`installation.md`・`getting-started.md` 同梱、`docs/contributing/architecture.md` 非同梱）へ揃えたうえで参照先ファイルがすべて存在することを確認する
- [x] 5.2 `crates/dm-motor/` および `crates/dm-tool/` 内の doc コメントに含まれる旧 `docs/*.md` パス・見出しアンカーを新構成の正確なパス・アンカーへ更新し、旧パス参照が残っていないことを `grep` で検証する

## 6. 統合検証

- [x] 6.1 全 Markdown ファイル（`README.md`・`docs/**/*.md`・`packaging/manual.md.in`）を対象に、相対リンク・見出しアンカー・画像パス・`alt` 属性・禁止パターン（ELF アドレス表記 `@[0-9a-f]{5,}`、内部オフセット表記 `+0x[0-9a-fA-F]+`、自己言及的な読者ラベル「初見ユーザー」「中級ユーザー」「対象読者:」等）をスクリプトで全数検査し、エラー 0 件を確認する
- [x] 6.2 `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`、`cargo test --locked --workspace --all-features` を実行し、全チェック・全テストが通ることを確認する
- [x] 6.3 配布ステージング生成（`packaging/build.sh` のステージング手順および `packaging/test-distribution.sh` の同梱ファイル・`@command@ gui` 検証相当）を実行し、配布物側の整合性を確認する
