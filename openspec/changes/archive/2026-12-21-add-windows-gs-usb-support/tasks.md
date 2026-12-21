# Tasks

## 1. `crates/can` の共通ビットタイミングと `gs_usb` プロトコル層

- [x] 1.1 `crates/dm-tool/src/device_manager/timing.rs` を `crates/can/src/timing.rs` へ移設して `dm-tool` から共通参照するようにし、`cargo test -p can -p dm-tool --all-features` で既存のビットタイミング計算・検証テストがすべて通ることを確認する
- [x] 1.2 `crates/can/src/gs_usb.rs` に OS 非依存の `gs_usb` 電文・状態層（既知 VID:PID 判定、`HOST_FORMAT`/`DEVICE_CONFIG`/`BT_CONST`/`BT_CONST_EXT`/`BITTIMING`/`DATA_BITTIMING`/`MODE` の符号化・復号、Classic/FD `gs_host_frame`・`PAD_PKTS_TO_MAX_PKT_SIZE`、`echo_id` による `OwnEcho`/`Bus` 判定、32 bit HW タイムスタンプの 64 bit 連続展開、CAN エラーフレームの `BusOff` 変換）を実装し、`cargo test -p can` で既知バイト列と境界条件の単体テストが通ることを確認する

## 2. Windows 向け `gs_usb`（`nusb`）トランスポート実装

- [x] 2.1 `Cargo.toml` と `crates/can/Cargo.toml` に Windows ターゲット限定の `nusb` 依存を追加し、`crates/can/src/windows.rs` に `gs_usb` 機器列挙（複数チャネル `icount`・USB 識別情報・クロック・タイミング制限・FD 対応有無の取得）、単一 USB デバイス共有ルーター、および `Connection`（`Channel` トレイト実装・`OpenConfig` による速度/タイミング検証適用・終了時 `GS_CAN_MODE_RESET`）を実装して、`crates/can/src/lib.rs` から公開し、Linux 側テストと Windows ターゲット型検査（利用可能なら `cargo check --target x86_64-pc-windows-gnu` または Windows CI）でコンパイルエラーがないことを確認する

## 3. `dm-tool` の CLI と GUI の Windows 対応

- [x] 3.1 `crates/dm-tool/Cargo.toml` で `eframe` の `wayland`/`x11` feature を Linux 限定へ分離し、`crates/dm-tool/src/main.rs`・`src/raw.rs` で `interfaces`・`discover`・`read`・`write`・`save`・`send`・`queue`・`gui` を Windows でも有効化（Windows 用接続速度・データ相速度・手動ビットタイミング引数を追加し、`link`・`simulate`・`desktop` は Linux 限定を維持）して、オフライン CLI テスト（`cargo test -p dm-tool --test offline --all-features`）とヘルプ出力テストが通ることを確認する
- [x] 3.2 `crates/dm-tool/src/gui/`（`mod.rs`・`worker.rs`・`channel.rs`・`devices.rs`）を更新し、Windows での `gs_usb` チャネル列挙・接続時ビットレート/FD データ相速度/手動ビットタイミング検証（既存 `Phase` UI 共有）・複数チャネルと USB 識別による自動再接続（直前の接続設定保持）・Device manager の `gs_usb` 情報＋WinUSB 案内表示を実装し、`cargo test -p dm-tool --all-features` の GUI 単体テストがすべて通ることを確認する

## 4. CI・通常リリース・ライセンス表示とドキュメント同期

- [x] 4.1 `about.toml`・`dist-workspace.toml`・`packaging/`（Windows 用ビルド・検証スクリプト追加）・`.github/workflows/ci.yml`（`verify-windows` と `distribution-windows` ジョブ）・`.github/workflows/release.yml`（Linux/Windows 統合 `SHA256SUMS` 公開と Windows `.zip` 展開スモーク）を更新し、Linux 側配布検証（`bash packaging/test-changelog.sh` 等）と YAML 構文に問題がないことを確認する
- [x] 4.2 `README.md`、`docs/guide/installation.md`、`docs/guide/getting-started.md`、`docs/guide/compatibility.md`、`docs/guide/can-tools-and-canopen.md`、`docs/contributing/architecture.md`、`docs/contributing/development-and-testing.md`、`packaging/manual.md.in` を更新し、対象環境を Linux および Windows（`gs_usb`）へ揃え、Windows 導入・WinUSB 案内と「Windows 実機では十分にテストしていない」旨の一文を追記したうえで、Markdown 内部リンク・アンカー・画像パスに不整合がないことを確認する

## 5. 統合検証

- [x] 5.1 `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`、`cargo clippy --locked --workspace --all-targets --no-default-features -- -D warnings`、`cargo test --locked --workspace --all-features`、および `openspec validate --all` を実行し、全チェック・全テストが通ることを確認する
