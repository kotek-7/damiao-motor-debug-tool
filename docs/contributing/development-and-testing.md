[Home](../../README.md) / Contributing / 開発とテスト

# 開発とテスト

開発環境のセットアップ、標準チェック、仮想 CAN・QEMU ゲスト・Orca 読み上げ・配布物の各検証手順、および波形 CSV 出力形式の仕様をまとめています。

---

## 開発環境と標準チェック

Rust のバージョンは [mise.toml](../../mise.toml)（Rust `1.100.1`）、依存クレートは `Cargo.lock` で固定しています。Linux では C リンカーと `pkg-config`、Windows では MSVC ビルドツールを用意し、リポジトリルートで以下を実行します。

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked --workspace --all-features
```

GUI を含まない構成を変更した場合は、`cargo clippy --locked --workspace --all-targets --no-default-features -- -D warnings` もあわせて実行してください。

CI は Linux と Windows の両方で `clippy`・単体試験・ビルド・オフライン CLI の動作確認・配布物の生成と検証を行います。`--no-default-features` の `clippy` は Windows、書式の検査と QEMU ゲスト試験は Linux で実行します。

> [!NOTE]
> `gs_usb` の実機通信は CI に含まれません。電文の符号化・復号とビットタイミング計算は単体試験で検証しています。

---

## 統合・結合テスト

| テスト種別 | 検証内容 | 主な前提 |
|---|---|---|
| **vcan 別プロセス試験** | 2 チャネル間の FD/BRS 往復・送信エコー・分離、模擬モーター別プロセスとの読書・タイムアウト | Linux、`iproute2`、専用 `vcan` 2 本 |
| **QEMU ゲスト試験** | ゲスト内でのリンク切断・自動再接続、仮想リンク作成/削除、擬似端末での SLCAN 割当/送受信/解除 | QEMU、カーネル・モジュール（[ci.yml](../../.github/workflows/ci.yml) 参照） |
| **Orca 読み上げ試験** | Xvfb + D-Bus 環境でキーボードのみによる全主要画面操作と AT-SPI / Orca 発話検証 | Xvfb、D-Bus、Orca、Speech Dispatcher、eSpeak NG、PyGObject、専用 `vcan` または QEMU ゲスト |
| **Linux 配布物の検証** | `.deb` / `.rpm` / `.tar.gz` の生成、SHA-256 照合、Ubuntu / Fedora コンテナでの導入・GUI 起動・削除 | `cargo-dist`、`nfpm`、`cargo-about`、Docker |
| **Windows 配布物の検証** | `.zip` / `.msi` の生成、SHA-256 照合、ZIP 展開、MSI の導入・ショートカット・PATH・削除、CLI の動作確認 | Windows、PowerShell、`cargo-dist`、`cargo-about`、WiX Toolset v5（`WixToolset.UI.wixext`） |

### 1. 仮想 CAN（`vcan`）での別プロセス試験

起動済みの専用 `vcan` リンクを 2 本用意します（`vcanA`: MTU 72 で Classic/FD 両対応、`vcanB`: MTU 16 で Classic 専用）。テストはカーネルが報告するリンク種別を検証します。

```sh
export DM_VCAN_A=vcanA DM_VCAN_B=vcanB
cargo test --locked -p can --test vcan -- --ignored --exact two_channel_round_trip
cargo test --locked -p dm-tool --test vcan -- --ignored --exact separate_motor_process_and_isolated_reader
cargo test --locked -p dm-tool --test vcan -- --ignored --exact independent_virtual_motors_add_stop_and_reconnect_on_vcan
```

- **`two_channel_round_trip`**: 別プロセスが RTR 要求を受け、拡張 ID の 64 B FD+BRS フレームを返します。送信エコー・別プロセス応答・他方チャネルの無受信・Classic フレームを検査します。
- **`separate_motor_process_and_isolated_reader`**: `dm-tool simulate`（既定 `shared` および `simulate-vcan` エイリアス）の別プロセスを起動し、準備完了通知、2 台読出、1 台の `I_BW` 変更と再読、他方の設定保持、誤 ID / RID / チャネルのタイムアウトを検査します。
- **`independent_virtual_motors_add_stop_and_reconnect_on_vcan`**: 起動済みの専用 `vcan`（`DM_VCAN_A`）上で模擬モーター 1 台目へレジスタを書き込んだあと 2 台目を追加・停止し、停止した 2 台目の読出がタイムアウトすること、残った 1 台目が書込み済みの値を返し別クライアントからの再探索でも応答することを検査します。

### 2. QEMU ゲスト試験

CI で常に実行する試験です。ローカルでは x86_64 Linux に次のものを用意します。

- **コマンド**: QEMU（`qemu-system-x86`）、`busybox-static`、`iproute2`、`can-utils`、`cpio`、`zstd` / `xz`、`python3`、`binutils`（`strip`）
- **カーネル**: 読み取り可能なカーネルイメージ（`VCAN_KERNEL`）と、同じバージョンのモジュールディレクトリ（`VCAN_MODULES`）。Ubuntu のパッケージから展開する例は [ci.yml](../../.github/workflows/ci.yml) にあります。

`/dev/kvm` への読み書き権限があれば KVM で高速に実行されます。

```sh
export VCAN_KERNEL="/path/to/boot/vmlinuz-$(uname -r)"
export VCAN_MODULES="/lib/modules/$(uname -r)"
cargo fetch --locked
cargo build --locked --workspace --all-features
bash scripts/test-vcan-guest.sh
```

### 3. Orca 読み上げ試験

通常の CI では実行しない手動の試験です。実行場所を次の 3 つから選べます。

| 実行場所 | 前提 |
|---|---|
| **GitHub Actions** | リポジトリへの書き込み権限 |
| **QEMU ゲスト** | QEMU ゲスト試験の環境と、ホスト側の読み上げ用パッケージ。`vcan0` はゲスト内に作成される |
| **ホスト** | 起動済みの専用 `vcan` リンクと、読み上げ用パッケージ |

```sh
# GitHub Actions（Actions → CI → Run workflow の「Run the Orca screen reader speech test」と同じ）
gh workflow run ci.yml --ref <branch> -f orca_speech=true

# QEMU ゲスト（VCAN_KERNEL と VCAN_MODULES を設定しておく）
cargo fetch --locked
bash scripts/test-orca-guest.sh

# ホスト（DM_ORCA_BIN でビルド済みバイナリも指定可）
cargo fetch --locked
bash scripts/test-orca.sh
```

<details>
<summary><b>scripts/test-orca.sh が検証する操作と必要パッケージ</b></summary>

`scripts/test-orca.sh` は独立した Xvfb と D-Bus 上で `scripts/test-orca.py` を駆動し、マウスを使わず以下を一連で検証します。

- Raw CAN キュー送信、探索、失敗レジスタへの移動、`Write and verify` 書込照合
- 周期運転・停止・無効化、サンプル移動、2 点マーク、波形 CSV 保存・再読込
- CANopen の `0x1021` EDS 読出、TPDO1 の 8 B 超過抑止と適用後再読照合
- 切断、Reference 表の行フォーカス移動と読み上げ音声の生成確認

Ubuntu で使う読み上げ用パッケージは `xvfb`、`xauth`、`x11-utils`（`xwininfo`）、`libxtst6`、`libxkbcommon-x11-0`、`libgl1-mesa-dri`、`dbus-daemon`（`dbus-run-session`。`dbus-x11` でも可）、`orca`、`speech-dispatcher-espeak-ng`、`python3-gi`、`gir1.2-atspi-2.0` です。

</details>

### 4. 配布物の生成と検証

```sh
# 変更履歴の検証
bash packaging/test-changelog.sh

# Linux: アーカイブ・deb・rpm・権利表示・SHA256SUMS を生成し、コンテナで導入から削除までを検証
bash packaging/build.sh dist/candidates
bash packaging/test-distribution.sh dist/candidates
```

```powershell
# Windows: ZIP と MSI を生成し、展開・MSI 導入/削除・CLI の動作を検証
pwsh -File packaging/build-windows.ps1 dist/candidates-windows
pwsh -File packaging/test-distribution-windows.ps1 dist/candidates-windows
```

---

## 通信試験における仕様上の限界

- **従来 CAN にトランザクション番号がない**: 要求送信前に届いていた応答は成功判定に使いません。ただし期限切れ要求への遅延応答が同一内容の次要求の直後に届いた場合、電文だけでは区別できません。
- **有効化・無効化の 2 回送信**: 安全のため 10 ms 間隔で 2 回送ります。
- **同一 ID 競合**: 同じ `ESC_ID` と `MST_ID` を持つ 2 台が同一応答を返す場合、物理台数は CAN 電文だけでは確定できません。

---

## 波形 CSV 形式の仕様

波形および通信履歴の CSV は本ツール独自の列構成であり、公式 DMTool の保存形式との互換性はありません。波形 CSV は 1 行が 1 回のフィードバック受信に対応し、単一モーターの値だけを保持します。

| 列名 | 内容・制約 |
|---|---|
| `worker_elapsed_ns` | 接続中にアプリがフレームを観測した単調時計の経過時間（ns）。モーター内部や CAN 基板の時刻は使用しない。前の行より小さい値は読込エラー |
| `esc_id`, `master_id`, `state` | 十進の ESC ID、Master ID、状態コード |
| `position_raw`, `velocity_raw`, `torque_raw` | 換算前の生コード（16 bit / 12 bit / 12 bit） |
| `mos_c`, `winding_c` | MOS 温度・巻線温度（°C） |
| `position_rad`, `velocity_rad_s`, `torque_nm` | 物理値。上限値が不明な行は空欄 |
| `observation_interval_ns` | 直前行との時間差（ns）。先頭行は空欄 |
| `pmax_rad`, `vmax_rad_s`, `tmax_nm` | 換算に使用した `PMAX`・`VMAX`・`TMAX`。不明な行は空欄 |

> [!NOTE]
> 波形 CSV を再度開くときは、生コードと上限値列から物理値を再計算します。上限値列を持たないファイルは生コードのまま表示します。

---

関連資料: 通信プロトコルとバイト配置の詳細 → **[CAN 通信仕様](../protocol/can-protocol.md)**
