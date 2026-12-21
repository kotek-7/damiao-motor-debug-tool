# Proposal

## Why

現在の `dm-tool` はプロトコル層（`dm-motor`）と GUI 層（`eframe` / `egui`）がほぼ OS 非依存である一方、CAN トランスポート・CLI・CI・配布が Linux の SocketCAN に限定されており、Windows 環境から `gs_usb`（CANable / candleLight 等）アダプタ経由で DAMIAO モーターを診断・操作できない。シンプルな設計の範囲で Linux との機能差を最小限に抑えた Windows（`gs_usb`）対応を追加し、通常のリリースフローで Windows バイナリも配布できるようにする。

## What Changes

- **`crates/can` に共有ビットタイミング計算と `gs_usb` トランスポートを追加**
  - `dm-tool` の純 Rust ビットタイミング計算（`timing`）を `crates/can` へ移設し、Linux（Netlink）と Windows（`gs_usb`）で共有する。
  - `gs_usb` のプロトコル電文（`HOST_FORMAT`・`DEVICE_CONFIG`・`BT_CONST` / `BT_CONST_EXT`・`BITTIMING` / `DATA_BITTIMING`・`MODE`・Classic/FD `gs_host_frame`・HW タイムスタンプ・`echo_id` による `OwnEcho`/`Bus` 判定・CAN エラーフレーム分類）を OS 非依存モジュールとして実装し、Linux/Windows 両方の単体テストで検証可能にする。
  - Windows 向け `can::interfaces()` と `can::Connection` を `nusb`（WinUSB 直叩き・DLL 不要）で実装し、複数チャネル搭載アダプタ（`icount`）と USB 識別情報による再接続判定にも対応する。
- **`crates/dm-tool` の GUI / CLI を Windows で動作可能にし、Linux との機能差を最小化**
  - `interfaces`・`discover`・`read`・`write`・`save`・`send`・`queue`・`gui` を Windows でも有効化する。Windows の CLI では接続時の通信速度・データ相速度・手動ビットタイミング指定オプション（既定 1 Mbps）を受け付ける。
  - GUI の接続バーおよび Device manager を Windows に対応させ、検出済み `gs_usb` チャネルの選択・通信速度/FD データ相速度・手動ビットタイミング検証（機器報告のクロックと許容範囲に基づく）・WinUSB 案内を提供する。
  - Linux 固有機能（`dm-tool link`・`dm-tool desktop`・`dm-tool simulate` および vcan 仮想モーター操作）は Linux 限定のまま維持する。
- **CI・通常リリース・ドキュメントの更新**
  - GitHub Actions の CI（`.github/workflows/ci.yml`）に `windows-latest` のビルド・`clippy`・単体テスト・オフライン CLI スモーク・`dm-tool-<ver>-windows-x86_64.zip` 生成（`THIRD-PARTY.txt` 検査含む）を追加する。
  - リリースワークフロー（`.github/workflows/release.yml`）と `dist-workspace.toml` を更新し、Windows 向け `.zip` アーカイブを Linux 配布物と同じ `SHA256SUMS` に統合して通常どおり GitHub Release へ公開し、Windows 展開スモーク試験を行う。
  - `README.md`・`docs/guide/`・`docs/contributing/architecture.md`・`packaging/manual.md.in` を更新し、Windows（`gs_usb`）の導入手順・WinUSB 案内と、Windows 実機でのテストが十分ではない旨の一文を明記する。

### Out of Scope

- Windows 上での仮想モーター（`vcan` 相当の仮想 CAN バスや `dm-tool simulate`）
- Windows での `gs_usb` 以外のアダプタバックエンド（SLCAN・PCAN・Kvaser・DAMIAO 独自 USB-CAN DLL 等）
- Windows への WinUSB ドライバ自動導入（必要に応じて利用者が Zadig 等で割り当てる前提をドキュメントで案内する）
- Windows 実機ハードウェアでの手動 E2E 検証（本変更の完了条件は Windows CI でのビルド・単体テスト・アーカイブ検証とドキュメント明記までとする）

## Capabilities

### New Capabilities

（なし。既存の 4 領域の仕様を拡張する。）

### Modified Capabilities

- `can-transport`: Linux に加えて Windows（`gs_usb`）でのインターフェース列挙、Classic/FD 能力検証、HW/OS 受信時刻、接続時速度・タイミング適用、複数チャネルおよび USB 識別による自動再接続を規定する。
- `device-manager`: Linux の Netlink / `pkexec` / `slcand` / `vcan` 管理と、Windows の `gs_usb` 機器情報表示・接続前ビットレート/手動ビットタイミング計算検証の責務境界を規定する。
- `cli-and-accessibility`: CAN 接続を伴う主要 CLI サブコマンドと GUI の Windows 対応、接続時速度/タイミング引数、および Linux 限定サブコマンドの境界を規定する。
- `documentation`: 対応環境表記を Linux および Windows（`gs_usb`）へ更新し、Windows 実機での検証状況に関する注意書きと配布同梱整合性を規定する。

## Impact

- **クレート**: `crates/can`（`timing` 移設、`gs_usb` 電文モジュール、`windows` バックエンド、`nusb` 依存追加）、`crates/dm-tool`（`eframe` プラットフォーム別 feature 整理、`main.rs`・`gui/` の `target_os` 境界整理、接続時設定 UI/CLI）
- **設定・CI・配布**: `Cargo.toml`、`Cargo.lock`、`about.toml`（必要時）、`dist-workspace.toml`、`.github/workflows/ci.yml`、`.github/workflows/release.yml`、`packaging/`
- **ドキュメント**: `README.md`、`docs/guide/installation.md`、`docs/guide/getting-started.md`、`docs/guide/compatibility.md`、`docs/guide/can-tools-and-canopen.md`、`docs/contributing/architecture.md`、`docs/contributing/development-and-testing.md`、`packaging/manual.md.in`
