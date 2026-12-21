<div align="center">

<img src="crates/dm-tool/assets/icon.svg" width="96" alt="DAMIAO Motor Debug Tool ロゴ">

# DAMIAO Motor Debug Tool

**Linux / Windows 向けの DAMIAO モーター設定・運転・保守・CAN 解析ツール**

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
> - **対応環境**: x86_64 Linux と、`gs_usb` 互換アダプタを使う x86_64 Windows です。Windows 版は実機でのテストを十分に行っていないため、問題があれば報告してください。
> - **対象外**: macOS、Windows での `gs_usb` 以外の変換基板と模擬モーター、UART 経路、変換基板自体の設定・FW 更新、FW のクラウド取得には対応していません。詳細は [機能対応表](docs/guide/compatibility.md) を参照してください。

---

## 主な機能

| 領域 | できること |
|---|---|
| **探索・複数チャネル接続** | 複数の CAN リンクを同時接続し、`0x00`–`0x7F` のモーターを探索。従来方式・V0 を自動判定し、抜去後の自動再接続にも対応 |
| **運転・波形解析** | MIT / Position–velocity / Velocity / PVT / CSP / CSV / CST の 7 モード運転、リアルタイム波形描画、2 点間の変化量・傾き計測、波形 CSV の保存と再表示 |
| **設定・プリセット** | 従来 39 レジスタの一括読出・書込後の再読照合・不揮発保存、公式 DMTool 互換 TXT プリセット入出力、V0 キー指定パラメータの読み書き・保存・初期化 |
| **保守・周波数掃引・解析** | パラメータ同定、エンコーダ校正・出力軸テーブル検査・変調、従来機種別手順（F12/6012・H6215 等）、V0 周波数掃引（ボーデ線図・余裕計算・CSV）、品質/高調波解析、FW 更新 |
| **CAN ツール・CANopen** | CAN リンクの管理、両相ビットタイミングの計算・適用、10 万件履歴の CAN アナライザー（HW/OS 時刻・CSV/XLSX）、自動加算付き Raw CAN キュー、EDS/SDO/NMT/PDO 対応の CANopen |
| **CLI・アクセシビリティ** | CAN 未接続で動作するフレーム復号・プレビュー CLI、仮想 CAN（`vcan`）上の模擬モーター、キーボード完結操作とスクリーンリーダー（AT-SPI / Orca）対応 |

---

## インストール

**Ubuntu 24.04 以降**では APT リポジトリを登録して導入できます。インストール後、アプリメニューに **DAMIAO Motor Debug Tool** が追加されます。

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
<summary><b>mise（GitHub リリース・Linux / Windows）</b></summary>

```sh
# Linux
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@latest'
```

```powershell
# Windows
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-windows-x86_64.zip]@latest'
```

</details>

<details>
<summary><b>Windows（Scoop / MSI インストーラ / ZIP ポータブル版）</b></summary>

```powershell
# Scoop（スタートメニューと PATH に自動登録）
scoop install https://kotek-7.github.io/damiao-motor-debug-tool/scoop/dm-tool.json
```

[最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) から MSI インストーラ（`dm-tool-*-windows-x86_64.msi`）またはポータブル ZIP（`dm-tool-*-windows-x86_64.zip`）でも導入できます。アダプタへの接続には WinUSB ドライバを使います。自動で割り当てられない場合は [WinUSB ドライバの割り当て](docs/guide/installation.md#winusb-ドライバの割り当て) を参照してください。

</details>

Cargo からのビルド、`.tar.gz` / `.zip` 展開、チェックサム検証、更新・アンインストール、動作要件の詳細は **[インストールガイド](docs/guide/installation.md)** を参照してください。

---

## クイックスタート

### 1. 実機なしで試す（Linux）

仮想 CAN リンク（`vcan0`）を作成し、GUI を起動します。

```sh
sudo dm-tool link add-vcan vcan0
dm-tool gui
```

1. 画面左上の接続先で `vcan0` を選び、<kbd>Connect</kbd> を押します。
2. **Virtual motors** でプリセットを選び、<kbd>Start virtual motors</kbd> を押します。
3. <kbd>Discover</kbd> を押すと模擬モーターが見つかり、運転・設定・波形・保守・CANopen を試せます。

### 2. 実機モーターへ接続する

> [!WARNING]
> モーターへ電源を入れる前に、軸に負荷や干渉物がないことと、緊急停止できる状態であることを確認してください。

1. CAN 変換基板を接続し、モーターと同じビットレートを設定します。
   - **Linux**: **Device manager** のリンク行でビットレートを選び、<kbd>Start at</kbd> を押します。
   - **Windows**: 画面左上の接続先でチャネルを選び、その下の速度欄でビットレートを選びます。
2. 接続先でリンクを選び、<kbd>Connect</kbd> → <kbd>Discover</kbd> を押します。
3. 見つかったモーターを選び、運転や設定を行います。

模擬モーターのプリセットや基板ごとの準備など、詳しい手順は **[Getting Started](docs/guide/getting-started.md)** にまとめています。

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
| **[インストール](docs/guide/installation.md)** | Linux / Windows への導入・更新・削除と動作要件 |
| **[Getting Started](docs/guide/getting-started.md)** | 模擬モーターでの体験と、実機モーターへの初回接続 |
| **[運転・波形・設定](docs/guide/drive-and-registers.md)** | 7 モード運転、波形計測・CSV、従来 39 レジスタ、V0 パラメータ、TXT プリセット |
| **[保守・周波数掃引・FW 更新](docs/guide/maintenance-and-sweep.md)** | 同定、校正、出力軸検査、変調、従来機種別手順、周波数掃引、高調波解析、FW 更新 |
| **[CAN ツール・CANopen・CLI](docs/guide/can-tools-and-canopen.md)** | Device manager、ビットタイミング、複数チャネル・再接続、アナライザー、送信キュー、CANopen、CLI |
| **[公式 DMTool との機能対応](docs/guide/compatibility.md)** | 対応環境、DMTool 2.2.4.0 との機能対応表、対象外範囲 |

### 開発・プロトコル仕様

| ドキュメント | 内容 |
|---|---|
| **[アーキテクチャ](docs/contributing/architecture.md)** | 4 クレート構成（`can` / `dm-motor` / `dm-motor-sim` / `dm-tool`）、OS 別 CAN トランスポート、ワーカー所有権、安全停止、状態機械設計 |
| **[開発とテスト](docs/contributing/development-and-testing.md)** | 開発環境、単体・vcan・QEMU・Orca・配布物の試験、波形 CSV 形式仕様 |
| **[CAN 通信仕様](docs/protocol/can-protocol.md)** | 探索・方式自動判定、従来 CAN、V0 論理フレームとコマンド一覧、従来特殊手順、CANopen |
| **[V0 フィールド辞書](docs/protocol/v0-fields.md)** | V0 ペイロード詳細（結果コード・機器情報・校正/同定・掃引・パラメータ・未確定境界） |
| **[FW 版と機種対応](docs/protocol/firmware-and-models.md)** | 機種別の対応範囲、機種選択分岐、イメージ形式、配布履歴 TSV の見方 |

---

## ライセンス

[MIT License](LICENSE)（サードパーティ権利表示は GUI の **Display → About and licenses** またはリリース添付の `THIRD-PARTY.txt` から参照できます）
