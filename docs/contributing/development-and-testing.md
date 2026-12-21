[Home](../../README.md) / Contributing / 開発とテスト

# 開発とテスト

開発環境のセットアップ、標準チェック、仮想 CAN・QEMU ゲスト・Orca アクセシビリティ・配布パッケージの各検証手順、および波形 CSV 出力形式の仕様をまとめています。

---

## 開発環境と標準チェック

Rust のバージョンは [mise.toml](../../mise.toml)（Rust `1.100.1`）、依存クレートは `Cargo.lock` で固定しています。C リンカーと `pkg-config` を用意し、リポジトリルートで以下の 4 コマンドを実行します。

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked --workspace --all-features
```

> [!TIP]
> `--no-default-features` ビルドの警告チェックも CI と同じ条件で確認したい場合は、`cargo clippy --locked --workspace --all-targets --no-default-features -- -D warnings` をあわせて実行してください。

---

## 統合・結合テスト

| テスト種別 | 検証内容 | 主な前提 |
|---|---|---|
| **vcan 別プロセス試験** | 2 チャネル間の FD/BRS 往復・送信エコー・分離、模擬モーター別プロセスとの読書・タイムアウト | Linux、`iproute2`、専用 `vcan` 2 本 |
| **QEMU ゲスト試験** | ゲスト内でのリンク切断・自動再接続、仮想リンク作成/削除、擬似端末での SLCAN 割当/送受信/解除 | QEMU、カーネル・モジュール（[ci.yml](../../.github/workflows/ci.yml) 参照） |
| **Orca 読み上げ試験（手動）** | Xvfb + D-Bus 環境でキーボードのみによる全主要画面操作と AT-SPI / Orca 発話検証 | Xvfb、D-Bus、Orca、Speech Dispatcher、eSpeak NG、PyGObject、専用 `vcan` または QEMU ゲスト |
| **Windows CI 検証** | `windows-latest` での `clippy`（2 通り）・単体試験・オフライン CLI スモーク・`.zip` 配布物生成と展開確認 | GitHub Actions（`windows-latest`、実機 `gs_usb` 検証は含まない） |
| **配布パッケージ検証** | Linux の `.deb` / `.rpm` / `.tar.gz` と Windows の `.zip` 生成、SHA-256 照合、導入・CLI/GUI 起動・削除 | `cargo-dist`、`nfpm`、`cargo-about`、Docker / PowerShell |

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
- **`independent_virtual_motors_add_stop_and_reconnect_on_vcan`**: 起動済みの専用 `vcan`（`DM_VCAN_A`）上で仮想モーター 1 台目へレジスタを書き込んだあと 2 台目を追加・停止し、停止した 2 台目の読出がタイムアウトすること、残った 1 台目が書込み済みの値を返し別クライアントからの再探索でも応答することを検査します。

### 2. QEMU ゲスト試験と Orca アクセシビリティ試験

通常の CI（`push` / `pull_request` および `orca_speech` 未指定の `workflow_dispatch`）は SocketCAN・切断/再接続・SLCAN のゲスト試験のみを実行します。Orca の読み上げを GitHub Actions 上で手動実行するには、**Actions → CI → Run workflow** で **Run the Orca screen reader speech test** にチェックを入れるか、リポジトリへの書き込み権限を持つアカウントで以下を実行します。

```sh
gh workflow run ci.yml -f orca_speech=true
# 特定ブランチを対象にする場合
gh workflow run ci.yml --ref <branch> -f orca_speech=true
```

ローカルで QEMU ゲスト試験を実行する場合は、x86_64 Linux に QEMU（`qemu-system-x86`）、`busybox-static`、`iproute2`、`can-utils`、`cpio`、モジュール展開用の `zstd` / `xz`、`python3`、`binutils`（`strip`）を用意します。読み取り可能なカーネルイメージ（`VCAN_KERNEL`）と同一バージョンのモジュールディレクトリ（`VCAN_MODULES`）を指定します（Ubuntu のパッケージから展開する例は [ci.yml](../../.github/workflows/ci.yml)）。`/dev/kvm` への読み書き権限があれば KVM で高速実行されます。`scripts/test-orca-guest.sh` は 9p・overlayfs・仮想 CAN を使い、ホスト側の読み上げ用パッケージも参照します。

```sh
export VCAN_KERNEL="/path/to/boot/vmlinuz-$(uname -r)"
export VCAN_MODULES="/lib/modules/$(uname -r)"
cargo fetch --locked
cargo build --locked --workspace --all-features
bash scripts/test-vcan-guest.sh

# 手動の読み上げ試験（専用の vcan0 はゲスト内に作成される）
bash scripts/test-orca-guest.sh
```

ホスト側に起動済みの専用 `vcan` リンク（例: `sudo dm-tool link add-vcan vcan0`）と読み上げ用パッケージがある場合は、QEMU を使わずホスト上で直接実行することもできます（既存バイナリを使う場合は `DM_ORCA_BIN` で指定可）。

```sh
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

### 3. 配布パッケージの構築と検証

```sh
# 変更履歴検証
bash packaging/test-changelog.sh

# 配布アーカイブ・deb・rpm・権利表示・SHA256SUMS の生成（Linux）
bash packaging/build.sh dist/candidates

# Ubuntu 24.04 / Fedora 44 コンテナでの導入・CLI・GUI 起動・削除検証
bash packaging/test-distribution.sh dist/candidates

# Windows 配布アーカイブ（.zip）の生成と展開・CLI スモーク検証（PowerShell）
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
