<div align="center">

<img src="crates/dm-tool/assets/icon.svg" width="96" alt="DAMIAO Motor Debug Tool ロゴ">

# DAMIAO Motor Debug Tool

**Linux / Windows（`gs_usb`）向けの DAMIAO モーター設定・運転・保守・CAN 解析ツール**

[![Release](https://img.shields.io/github/v/release/kotek-7/damiao-motor-debug-tool?label=release&color=4f7fc4)](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/kotek-7/damiao-motor-debug-tool/ci.yml?branch=main&label=CI)](https://github.com/kotek-7/damiao-motor-debug-tool/actions/workflows/ci.yml)
[![Linux](https://img.shields.io/badge/Linux-x86__64-a5c249?logo=linux&logoColor=white)](docs/guide/installation.md)
[![Windows gs_usb](https://img.shields.io/badge/Windows-gs__usb%20x86__64-0078d4?logo=windows&logoColor=white)](docs/guide/installation.md)
[![License: MIT](https://img.shields.io/github/license/kotek-7/damiao-motor-debug-tool?color=8795a1)](LICENSE)

[主な機能](#主な機能) · [インストール](#インストール) · [クイックスタート](#クイックスタート) · [ドキュメント](#ドキュメント)

<br>

<img src="docs/images/gui-waveforms.png" width="860" alt="位置速度モードで目標位置を切り替えたときの位置・速度・トルクの波形と指令パネルを表示する DAMIAO Motor Debug Tool のメイン画面">

</div>

> [!NOTE]
> 本ツールは **Linux** および **Windows（`gs_usb`）** に対応しています。Windows 版は実機でのテストを十分に行っていないため、問題があれば報告してください。macOS、Windows での仮想モーターおよび `gs_usb` 以外の変換基板、UART 経路（シリアル端末・UART 経由の保守/更新）、変換基板（USB2FDCAN）自体の設定・FW 更新、および FW のクラウド検索・ダウンロードは対象外です。詳細は [公式 DMTool との機能対応表](docs/guide/compatibility.md) を参照してください。

---

## 主な機能

| 領域 | できること |
|---|---|
| **探索・複数チャネル接続** | 複数の CAN リンク（Linux の SocketCAN / SLCAN、Windows の `gs_usb`）を同時接続し、`0x00`–`0x7F` のモーターを探索。従来方式・V0 を自動判定し、抜去後の自動再接続にも対応 |
| **運転・波形解析** | MIT / Position–velocity / Velocity / PVT / CSP / CSV / CST の 7 モード運転、リアルタイム波形描画、2 点間の変化量・傾き計測、波形 CSV の保存と再表示 |
| **設定・プリセット** | 従来 39 レジスタの一括読出・書込後の再読照合・不揮発保存、公式 DMTool 互換 TXT プリセット入出力、V0 キー指定パラメータの読み書き・保存・初期化 |
| **保守・周波数掃引・解析** | パラメータ同定、エンコーダ校正・出力軸テーブル検査・変調、従来機種別手順（F12/6012・H6215 等）、V0 周波数掃引（ボーデ線図・余裕計算・CSV）、品質/高調波解析、FW 更新 |
| **CAN ツール・CANopen** | Device manager でのリンク管理と両相ビットタイミング計算・適用、10 万件履歴の CAN アナライザー（HW/OS 時刻・CSV/XLSX）、自動加算付き Raw CAN キュー、EDS/SDO/NMT/PDO 対応の CANopen |
| **CLI・アクセシビリティ** | CAN 未接続で動作するフレーム復号・プレビュー CLI、仮想 CAN（`vcan`）上の模擬モータープリセット、キーボード完結操作とスクリーンリーダー（AT-SPI / Orca）対応 |

---

## インストール

Ubuntu 24.04 以降では APT リポジトリを登録して導入できます。インストール後、アプリメニューに **DAMIAO Motor Debug Tool** が追加されます。

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
sudo apt update && sudo apt install dm-tool
```

<details>
<summary><b>Fedora 44（RPM）</b></summary>

```sh
url=$(curl -fsSL https://api.github.com/repos/kotek-7/damiao-motor-debug-tool/releases/latest | grep -o 'https://[^"]*\.rpm')
curl -fLO "$url" && sudo dnf install "./${url##*/}"
```

</details>

<details>
<summary><b>mise（GitHub リリース）</b></summary>

```sh
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@latest'
```

</details>

<details>
<summary><b>Windows（ZIP アーカイブ・gs_usb）</b></summary>

[最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) から `dm-tool-*-windows-x86_64.zip` をダウンロードして展開し、`dm-tool.exe gui` を実行します（必要に応じて Zadig 等でアダプタに WinUSB ドライバを割り当てます）。

</details>

Cargo からのビルド、`.tar.gz` / `.zip` 展開、チェックサム検証、更新・アンインストール、動作要件の詳細は **[インストールガイド](docs/guide/installation.md)** を参照してください。

---

## クイックスタート

### 1. 実機なしで試す（仮想 CAN 上の模擬モーター）

Linux の仮想 CAN リンク（`vcan0`）を作成してから GUI を起動します（GUI 内の **Device manager** からも作成できます）。

```sh
sudo dm-tool link add-vcan vcan0
dm-tool gui
```

1. 画面左上の接続先で `vcan0` を選び、<kbd>Connect</kbd> を押します。
2. `vcan0` の行の下の **Virtual motors** でプリセットを選んで <kbd>Start virtual motors</kbd> を押すと、GUI が `dm-tool simulate` を別プロセスで起動します（実機でモーターの電源を入れる操作に当たります）。
3. <kbd>Discover</kbd> を押すと模擬モーターが見つかります。実機がなくても運転・設定・波形・保守・CANopen を試せます。
4. 同じ `vcan0` を別端末の CLI（例: `dm-tool discover vcan0`、`dm-tool read vcan0 01 00 0E`）から同時に観測できます。

### 2. 実機モーターへ接続する

1. **Linux**: CAN 変換基板を接続し、**Device manager → CAN links** でモーターと同じビットレートを選んで <kbd>Start at</kbd> を押します（SLCAN 基板は **Drivers → SLCAN** で割り当てます）。**Windows**: `gs_usb` 変換基板（CANable / candleLight 等）を接続し、画面左上でチャネルとビットレート（既定 1000 kbps）を選びます。
2. <kbd>Connect</kbd> → <kbd>Discover</kbd> を押します。
3. 見つかったモーター（`ESC · Master` と判定された通信方式・FW 版）を選び、運転や設定を行います。

仮想 CAN（`vcan0`）を使った模擬モーターの運用や初回接続の詳しい手順は **[Getting Started](docs/guide/getting-started.md)** にまとめています。

### 3. 手元のログをオフライン復号する

CAN インターフェースを開かず、取得済みの 8 バイト応答フレームを 1 行で復号できます。

```console
$ dm-tool feedback 002 1101234567892A35 011:002
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

---

## ドキュメント

### はじめる・使う

| ドキュメント | 内容 |
|---|---|
| **[インストール](docs/guide/installation.md)** | Linux（Ubuntu / Fedora / mise / Cargo / tar.gz）および Windows（ZIP / Cargo）の導入・更新・削除と動作要件 |
| **[Getting Started](docs/guide/getting-started.md)** | 仮想 CAN（`vcan`）上の模擬モーター・外部クライアント観測・実機初回接続までのステップ |
| **[運転・波形・設定](docs/guide/drive-and-registers.md)** | 7 モード運転、波形計測・CSV、従来 39 レジスタ、V0 パラメータ、TXT プリセット |
| **[保守・周波数掃引・FW 更新](docs/guide/maintenance-and-sweep.md)** | 同定、校正、出力軸検査、変調、従来機種別手順、周波数掃引、高調波解析、FW 更新 |
| **[CAN ツール・CANopen・CLI](docs/guide/can-tools-and-canopen.md)** | Device manager、ビットタイミング、複数チャネル・再接続、アナライザー、送信キュー、CANopen、CLI |
| **[公式 DMTool との機能対応](docs/guide/compatibility.md)** | DMTool 2.2.4.0 との機能対応表および対象外範囲の一覧 |

### 開発・プロトコル仕様

| ドキュメント | 内容 |
|---|---|
| **[アーキテクチャ](docs/contributing/architecture.md)** | 4 クレート構成（`can` / `dm-motor` / `dm-motor-sim` / `dm-tool`）、ワーカー所有権、安全停止と状態機械設計 |
| **[開発とテスト](docs/contributing/development-and-testing.md)** | 開発環境、単体・vcan・QEMU・Orca・配布パッケージ試験、波形 CSV 形式仕様 |
| **[CAN 通信仕様](docs/protocol/can-protocol.md)** | 探索・方式自動判定、従来 CAN、V0 論理フレームとコマンド一覧、従来特殊手順、CANopen |
| **[V0 フィールド辞書](docs/protocol/v0-fields.md)** | V0 ペイロード詳細（結果コード・機器情報・校正/同定・掃引・パラメータ・未確定境界） |
| **[FW 版と機種対応](docs/protocol/firmware-and-models.md)** | 機種別の対応範囲、機種選択分岐、イメージ形式、配布履歴 TSV の見方 |

---

## ライセンス

[MIT License](LICENSE)（サードパーティ権利表示は GUI の **Display → About and licenses** またはリリース添付の `THIRD-PARTY.txt` から参照できます）
