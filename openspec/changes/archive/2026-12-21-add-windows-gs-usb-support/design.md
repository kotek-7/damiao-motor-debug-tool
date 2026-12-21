# Design

## Context

`proposal.md` に示した通り、`dm-motor`・`dm-motor-sim`・`can` コア・`dm-tool` の GUI（`eframe` / `egui`）はすでに OS 非依存で構築されており、Linux 依存は以下に局所化されている。

- `crates/can/src/linux.rs`: SocketCAN ソケット、`ip -j link` 列挙、`SO_TIMESTAMPING`
- `crates/dm-tool/src/device_manager/`: Netlink ビットタイミング設定、`pkexec`、`slcand`、`vcan`、および純 Rust の `timing.rs`
- `crates/dm-tool/src/gui/` と `src/main.rs`: `#[cfg(target_os = "linux")]` で囲まれた接続処理・CLI サブコマンド・`vcan` 模擬モーター管理
- `.github/workflows/ci.yml`・`release.yml`・`packaging/`・`dist-workspace.toml`・`about.toml`: Linux x86_64 のみの検証・配布パイプライン

本設計では既存の 4 クレート境界と「1 チャネル 1 通信ワーカー所有」の原則を維持したまま、Windows 向け `gs_usb` バックエンド・接続時速度設定・CI/リリース経路を追加する。

## Goals / Non-Goals

**Goals:**
- `can::timing` と `can::gs_usb::wire` を OS 非依存の純 Rust として実装し、Linux と Windows の双方でビットタイミング計算および `gs_usb` プロトコル電文を完全に単体テストできるようにする。
- Windows の `gs_usb` 実装に純 Rust の `nusb`（WinUSB 直叩き）を採用し、外部 C ライブラリや DLL 同梱なしで Classic CAN・CAN FD・HW タイムスタンプ・エコー分離・複数チャネル基板（`icount`）を扱う。
- GUI と主要 CLI（`interfaces` / `discover` / `read` / `write` / `save` / `send` / `queue` / `gui`）の使い勝手を Linux と可能な限り揃え、OS 固有の差異（接続時のビットレート/タイミング指定、WinUSB 案内）だけを自然に切り替える。
- `windows-latest` CI と通常の GitHub Release パイプラインへ `dm-tool-<ver>-windows-x86_64.zip`（ライセンス表示・マニュアル同梱）を統合する。

**Non-Goals:**
- Linux 側 `SocketCAN` / `Device manager` / `vcan` 仮想モーターの挙動変更。
- Windows 上の仮想 CAN バス・仮想モーター（`dm-tool simulate`）や、非 `gs_usb` バックエンド（SLCAN・PCAN・DAMIAO 独自 USB-CAN DLL 等）。
- Windows 実機ハードウェアでの自動・手動 E2E 検証。

## Decisions

### 1. ビットタイミング計算の `crates/can` への移設
- **決定**: `crates/dm-tool/src/device_manager/timing.rs`（`Limits`・`Timing`・`calculate`・`default_sample_point`・`check`）を `crates/can/src/timing.rs` へ移設し、`dm-tool` からは再エクスポートまたは直接参照する。
- **理由**: `gs_usb` の `GS_USB_BREQ_BITTIMING` / `GS_USB_BREQ_DATA_BITTIMING` は Linux カーネルと同一の `(prop_seg, phase_seg1, phase_seg2, sjw, brp)` モデルを採用しており、`BT_CONST` / `BT_CONST_EXT` が返す制限値も `IFLA_CAN_BITTIMING_CONST` と 1 対 1 で対応する。`can` に置くことで `dm-tool` と `can::windows` の二重実装を避けられる。
- **代替案**: `can::windows` 側に簡易ビットレート表だけ持つ案は、アダプタごとのクロック差（48 MHz / 80 MHz / 160 MHz 等）や手動ビットタイミング指定で Linux との差異が大きくなるため却下した。

### 2. USB バックエンドに `nusb` を採用し、電文層を OS 非依存に分離
- **決定**: Windows の USB I/O には `[target.'cfg(target_os = "windows")'.dependencies]` として `nusb` を採用する。`crates/can/src/gs_usb.rs` に以下の OS 非依存プロトコル層を分離し、`crates/can/src/windows.rs` は `nusb` の制御転送・Bulk 転送・スレッド管理に徹する。
  - 既知の `gs_usb` VID:PID 判定（`1D50:606F`・`1209:2323`・`1CD2:606F`・`16D0:10B8`・`16D0:0F30`）
  - 制御転送ペイロードの符号化・復号（`HOST_FORMAT` `0x0000BEEF`、`DEVICE_CONFIG`、`BT_CONST`、`BT_CONST_EXT`、`BITTIMING`、`DATA_BITTIMING`、`MODE`）
  - Classic（20 B / HW 時刻付き 24 B）および CAN FD（76 B / HW 時刻付き 80 B）の `gs_host_frame` エンコード・デコード、ならびに `PAD_PKTS_TO_MAX_PKT_SIZE` 対応
  - `echo_id`（`0..MAX_ECHO_SLOTS` vs `0xFFFFFFFF`）による `Origin::OwnEcho` / `Origin::Bus` 判定、送信スロット満杯タイムアウトの `TransportError::Unacknowledged` 変換、CAN エラーフレーム（`CAN_ERR_FLAG` / `CAN_ERR_BUSOFF`）の `TransportError::BusOff` 変換
  - `GS_CAN_FEATURE_HW_TIMESTAMP` 有効時の `timestamp_us`（`u32` wrap 補正または基準単調変換）→ `TimeSource::Hardware`、非対応時は受信時刻の `TimeSource::Kernel`（ホスト時刻）
- **理由**: `rusb` は Windows MSVC で `libusb` の C ビルドまたは DLL 同梱が必要になるが、`nusb` は純 Rust で WinUSB を直接呼べるため CI・配布が極めて簡潔になる。また電文層を OS 非依存にすることで、Windows 実機がなくても Linux/Windows 両方の `cargo test` でバイト列レベルの正確性を検証できる。

### 3. 単一 USB 機器の複数チャネル共有ルーター
- **決定**: `gs_usb` は 1 つの USB インターフェース（1 組の Bulk IN/OUT エンドポイント）上で複数チャネル（`channel = 0..=icount`）を多重化する仕様であるため、Windows 側では USB デバイス単位の共有ルーター（Bulk IN リーダースレッド＋チャネル別受信キュー＋送信エコー管理）を内部管理し、`can::Connection` としては 1 チャネル専有の `Channel` トレイト実装として見せる。
- **理由**: 上位の `dm-tool` ワーカー（「1 チャネル 1 `Connection`」）と複数チャネル同時接続・片側切断の設計を一切崩さずに、CANable Dual 等の複数チャネル `gs_usb` 基板へ対応できる。最後のチャネルがドロップされたときに USB インターフェースを解放し、各チャネル終了時に `GS_CAN_MODE_RESET` を送る。

### 4. `Interface` と接続設定（`OpenConfig`）のプラットフォーム統一
- **決定**: `can::Interface` にプラットフォーム共通のメタデータ（`name`・`index`・`up`・`virtual_can`・`fd_capable`・`clock_hz`・`nominal_limits`・`data_limits`・`identity`・`bitrate`・`data_bitrate` 等）を持たせ、Windows では接続時に渡す `OpenConfig`（`bitrate`・`data_bitrate`・任意の `timing` / `data_timing`）で `Connection::open_with(&interface, &config)`（Linux の `Connection::open(&interface)` はそのまま維持）を提供する。
  - Windows のリンク名は決定的な形式（単一チャネル機は `gsusb0` 等、複数チャネル機は `gsusb0:0` / `gsusb0:1` のように識別可能かつシリアル番号・接続ポートを `identity` に保持）とし、抜去後の再接続判定（`returned`）が Linux と同じロジックで機能するようにする。
  - 接続中に自動再接続が走った場合、Windows では切断直前のチャネル接続設定（速度・タイミング）を保持して同じ条件で開き直し、運転・周期送信・キューは Linux 同様に引き継がない。

### 5. `dm-tool` の GUI / CLI 統合
- **決定**:
  - `crates/dm-tool/Cargo.toml`: `eframe` の `"wayland"` / `"x11"` feature を `[target.'cfg(target_os = "linux")'.dependencies]` 側へ分離し、Windows ではネイティブ Win32/WGL（`glow` + `accesskit` + `clipboard` + `default_fonts` + `persistence`）でビルドする。
  - `crates/dm-tool/src/main.rs`: `interfaces`・`discover`・`read`・`write`・`save`・`send`・`queue`・`gui` の `#[cfg(target_os = "linux")]` を `#[cfg(any(target_os = "linux", target_os = "windows"))]`（または OS 共通）へ広げ、Windows では `--bitrate`（既定 `1000000`）・`--data-bitrate`・`--timing`・`--data-timing` を受け付ける共通 `OpenArgs` を付与する。`link`・`simulate`・`desktop` は `#[cfg(target_os = "linux")]` に残す。
  - `crates/dm-tool/src/gui/`: 接続バーで Windows の場合はビットレート選択（既定 1000 kbps）・FD データ相速度（FD 対応機器のみ）・折りたたみ可能な手動ビットタイミング入力（既存の `Phase` 計算 UI を共有）を表示する。Device manager タブは Windows では検出済み `gs_usb` 機器一覧（クロック・制限範囲・USB 識別情報）と WinUSB（Zadig 等）の案内を表示する。

### 6. CI・ライセンス表示・通常リリース統合
- **決定**:
  - `about.toml`: `targets` に `"x86_64-pc-windows-msvc"` を追加し、Windows 固有依存（`nusb`・`windows-sys` 等）を含めて `cargo about` のライセンス・著作権検証が通るようにする。
  - `dist-workspace.toml`: `targets` に `"x86_64-pc-windows-msvc"`、`windows-archive = ".zip"` を追加する。
  - `.github/workflows/ci.yml`:
    - `verify-windows` ジョブ（`windows-latest`）: `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`、`cargo clippy --locked --workspace --all-targets --no-default-features -- -D warnings`、`cargo test --locked --workspace --all-features`、`cargo build --locked --workspace --all-features`、オフライン CLI スモーク（`dm-tool.exe feedback ...`）。
    - `distribution-windows` ジョブ（`windows-latest`）: Windows 向けステージング（`dm-tool.exe` 呼び出しに置換した `README.md`・`LICENSE`・`THIRD-PARTY.txt`・`docs/guide/`・`docs/images/gui-waveforms.png`）、`cargo about` 検証、`dist build` による `dm-tool-<ver>-windows-x86_64.zip` と `dm-tool-<ver>-windows-x86_64.zip.sha256` 生成、展開・オフラインスモーク検査、`distribution-windows` アーティファクトのアップロード。
  - `.github/workflows/release.yml`: `publish` ジョブで `distribution` と `distribution-windows` の両方を取得し、統合 `SHA256SUMS` を再検証して GitHub Release へアップロードする。さらに `install` マトリクスに Windows `.zip` 展開＆実行確認（`windows-latest`）を追加する。

## Risks / Trade-offs

- **[Risk] Windows 実機（WinUSB / 各種 candleLight FW 版）での実地確認が未実施** → **Mitigation**: Linux カーネル `gs_usb.c` と同一の定数・構造体レイアウト・バイト順・制御転送方向・パディング規則を忠実に実装し、既知バイト列との単体テストを網羅する。さらにドキュメント（`README.md`・導入ガイド・対応表・同梱マニュアル）に「Windows 実機では十分なテストを行っていない」旨を明記する。
- **[Risk] Windows で一部の互換アダプタに WinUSB ドライバが自動割当されず `nusb` が開けない** → **Mitigation**: オープン失敗時に WinUSB ドライバ未割当の可能性を案内するエラーメッセージを返し、Device manager と導入ガイドに Zadig 等での WinUSB 割当手順を記載する。
- **[Risk] `gs_usb` の `u32` マイクロ秒 HW タイムスタンプが約 71.5 分でラップする** → **Mitigation**: 接続内の前回値との差分を `wrapping_sub` で 64 bit マイクロ秒へ拡張し、長時間計測でもアナライザーの時系列が逆転しないようにする。
- **[Risk] `cargo about` で Windows 固有クレートのライセンスファイル自動検出が漏れる** → **Mitigation**: `distribution-windows` ジョブで `cargo about generate --fail` と `check-notices` を必ず実行し、不足があれば `about.toml` に `clarify` を追加して CI で保証する。

## Migration Plan

1. `crates/can` に `timing` を移設し、OS 非依存の `gs_usb` 電文・状態層と単体テストを構築する。
2. `crates/can/src/windows.rs` に `nusb` ベースの `gs_usb` 列挙・複数チャネルルーター・`Connection` を実装する。
3. `crates/dm-tool` の `Cargo.toml`・CLI・GUI（接続バー・ワーカー・Device manager）を Windows 対応させる。
4. `about.toml`・`dist-workspace.toml`・`packaging/`・`.github/workflows/ci.yml`・`release.yml` を更新する。
5. ドキュメント群と `packaging/manual.md.in` を更新し、Linux 側チェック＋Windows クロス/CI 検証を通す。
