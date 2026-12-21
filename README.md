<div align="center">

<img src="crates/dm-tool/assets/icon.svg" width="96" alt="DAMIAO Motor Debug Tool ロゴ">

# DAMIAO Motor Debug Tool

**DAMIAO モーターを動かし、測り、設定する**

[![Release](https://img.shields.io/github/v/release/kotek-7/damiao-motor-debug-tool?label=release&color=4f7fc4)](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/kotek-7/damiao-motor-debug-tool/ci.yml?branch=main&label=CI)](https://github.com/kotek-7/damiao-motor-debug-tool/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/kotek-7/damiao-motor-debug-tool?color=8795a1)](LICENSE)

<img src="docs/images/gui-waveforms.png" width="860" alt="目標位置を切り替えながらモーターを動かし、位置・速度・トルクの波形を表示している画面">

</div>

## できること

- **[運転と波形](docs/guide/drive.md)** — 7 つの制御モードで動かし、応答を波形で測る
- **[設定](docs/guide/parameters.md)** — レジスタを一覧で読み書きし、別のモーターへ複製する
- **[保守](docs/guide/maintenance-and-sweep.md)** — パラメータ同定、エンコーダ校正、周波数掃引、FW 更新
- **[CAN 解析](docs/guide/can-tools-and-canopen.md#can-アナライザーとステータスバー)** — バスの通信を記録して絞り込み、任意のフレームを送る
- **[CANopen](docs/guide/can-tools-and-canopen.md#canopen-ノード操作)** — EDS を読み込み、SDO・PDO・NMT を操作する
- **[CLI](docs/guide/can-tools-and-canopen.md#cli-リファレンス)** — 端末やスクリプトから読み書きする

公式 DMTool から移る場合は、[機能の対応表](docs/guide/compatibility.md)で違いを確認できます。

## インストール

| OS（x86_64） | 使える CAN アダプタ |
|---|---|
| Linux | SocketCAN、SLCAN |
| Windows | `gs_usb` 互換（CANable、candleLight など） |

Windows 版は、実機での検証がまだ十分ではありません。

**Ubuntu 24.04 以降**

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
sudo apt update && sudo apt install dm-tool
```

**Windows（Scoop）**

```powershell
scoop install https://kotek-7.github.io/damiao-motor-debug-tool/scoop/dm-tool.json
```

Fedora、mise、MSI、Cargo などは[インストール](docs/guide/installation.md)にあります。

## はじめる

```sh
dm-tool gui
```

画面左上でリンクを選び、<kbd>Connect</kbd>、<kbd>Discover</kbd> の順に押すと、つながっているモーターが並びます。リンクの準備は [Getting Started](docs/guide/getting-started.md) で説明しています。Linux では、実機がなくても[模擬モーター](docs/guide/getting-started.md#1-模擬モーターで試すlinux)で試せます。

## 開発

- [アーキテクチャ](docs/contributing/architecture.md)
- [開発とテスト](docs/contributing/development-and-testing.md)
- プロトコル: [CAN 通信](docs/protocol/can-protocol.md)、[V0 フィールド](docs/protocol/v0-fields.md)、[FW 版と機種](docs/protocol/firmware-and-models.md)

## ライセンス

[MIT License](LICENSE)
