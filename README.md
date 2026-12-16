<div align="center">

<img src="docs/images/icon.svg" width="96" alt="">

# DAMIAO Motor Debug Tool

モーターの温度、設定値、CANの応答を1つの画面で調べる

[![Release](https://img.shields.io/github/v/release/kotek-7/damiao-motor-debug-tool?label=release&color=4f7fc4)](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) [![CI](https://img.shields.io/github/actions/workflow/status/kotek-7/damiao-motor-debug-tool/ci.yml?branch=main&label=CI)](https://github.com/kotek-7/damiao-motor-debug-tool/actions/workflows/ci.yml) [![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-a5c249?logo=linux&logoColor=white)](docs/installation.md) [![MIT](https://img.shields.io/github/license/kotek-7/damiao-motor-debug-tool?color=8795a1)](LICENSE)

[インストール](#インストール) · [画面で調べる](#画面で調べる) · [ログを復号する](#ログを復号する) · [資料](#資料)

<img src="docs/images/gui-waveforms.png" width="820" alt="MOSと巻線の温度波形。選択した点の時刻、温度、受信データが下に並ぶ">

</div>

> [!IMPORTANT]
> 通信できる相手は仮想CAN（vcan）上の機器です。物理CANは一覧表示まで対応し、実機の駆動・停止・設定保持は未検証です。[機能ごとの対応範囲](docs/requirements.md)

## インストール

**Ubuntu 24.04**

```sh
url=$(curl -fsSL https://api.github.com/repos/kotek-7/damiao-motor-debug-tool/releases/latest | grep -o 'https://[^"]*\.deb')
curl -fLO "$url" && sudo apt install "./${url##*/}"
```

<details>
<summary><b>Fedora 44</b></summary>

```sh
url=$(curl -fsSL https://api.github.com/repos/kotek-7/damiao-motor-debug-tool/releases/latest | grep -o 'https://[^"]*\.rpm')
curl -fLO "$url" && sudo dnf install "./${url##*/}"
```

</details>

<details>
<summary><b>mise</b></summary>

```sh
mise use 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz]@latest'
```

</details>

[Cargo・tar.gz、チェックサムの照合、更新と削除](docs/installation.md)

## 画面で調べる

```mermaid
flowchart LR
    A["dm-tool gui"] --> B["CAN devices<br>リンクを選ぶ"]
    B --> C["Connect"] --> D["Discover"] --> E["ESC · Master<br>モーターを選ぶ"]
    E --> F["Waveforms"]
    E --> G["Registers"]
    E --> H["CAN traffic"]
```

ESCはモーターのCAN ID、Masterは応答に使われるCAN IDです。[仮想CANの準備](docs/vcan.md)

### 温度や速度はいつ変わったか

**Waveforms** で間隔と回数を決めて <kbd>Start periodic transmission</kbd> を押すと、位置・速度・トルク・温度が波形になります。点を選べば、その時刻の値と元の受信データが並びます。2点を選ぶと傾きが分かり、波形はCSVに保存できます。

### 設定は書き込めたか

<img src="docs/images/gui-registers.png" align="right" width="400" alt="39項目の読出結果。応答のない2項目が赤字で先頭に並び、ゲインの現在値と新しい値を見比べられる">

**Registers → Batch registers** の <kbd>Read 39 registers</kbd> で設定を一度に読み出します。応答のない項目は、理由とともに先頭へ赤字で並びます。

**Edit gains** では電流帯域と速度・位置ループのゲインを変更できます。書き込みのたびに応答と再読値を照合し、一致した項目だけを完了と数えます。

<br clear="right">

### 要求に応答は返ったか

<img src="docs/images/gui-traffic.png" align="right" width="460" alt="送信要求、送信エコー、受信が時刻順に並ぶCAN通信の一覧">

**CAN traffic** には送受信したフレームが時刻順に並びます。

| 表示 | 意味 |
|---|---|
| `TX request` | 送信を要求した |
| `TX echo` | リンクへ送り出された |
| `RX` | 応答が届いた |

`TX echo` の後に `RX` がなければ、相手が応答していません。IDや方向で絞り込み、CSVかExcelに保存できます。

<br clear="right">

## ログを復号する

手元のログにある応答フレームは、CANにつながず1行で読めます。

```console
$ dm-tool feedback 002 1101234567892A35 011:002
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

引数は、受信したCAN ID、8バイトのデータ、モーターと応答のCAN IDの組です。データは次のように分かれます。

| `1` | `1` | `0123` | `456` | `789` | `2A` | `35` |
|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| 状態 | IDの下位 | 位置 | 速度 | トルク | パワー素子 | 巻線 |
| 1（有効） | 1 | 291 | 1110 | 1929 | **42 °C** | **53 °C** |

位置・速度・トルクはモーターごとの上限で換算する前の値です。

## 資料

| 知りたいこと | |
|---|---|
| フレームの形式とレジスタ | [CAN通信仕様](docs/can-protocol.md) · [フィールド一覧](docs/can-fields.md) |
| 使っているファームウェアの通信方式 | [ファームウェアの版とV0の対応](docs/firmware-history.md) |
| 公式DMToolとの違い | [機能対応表](docs/requirements.md) |
| ソースの構成とビルド・試験 | [設計](docs/design.md) · [開発環境](docs/offline-tests.md) |
