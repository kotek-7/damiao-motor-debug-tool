<div align="center">

<img src="crates/dm-tool/assets/icon.svg" width="96" alt="DAMIAO Motor Debug Tool ロゴ">

# DAMIAO Motor Debug Tool

DAMIAO 製モーターの運転、設定変更、校正、ファームウェア更新と、CAN 通信の記録を行う Linux / Windows 用ツールです。

[![Release](https://img.shields.io/github/v/release/kotek-7/damiao-motor-debug-tool?label=release&color=4f7fc4)](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/kotek-7/damiao-motor-debug-tool/ci.yml?branch=main&label=CI)](https://github.com/kotek-7/damiao-motor-debug-tool/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/kotek-7/damiao-motor-debug-tool?color=8795a1)](LICENSE)

<img src="docs/images/gui-waveforms.png" width="860" alt="目標位置を切り替えながらモーターを動かし、位置・速度・トルクの波形を表示している画面">

</div>

## 機能

| 機能 | 内容 |
|---|---|
| [運転と波形](docs/guide/drive.md) | 位置・速度・トルクなどの指令値をモーターに送信し、モーターから受信した位置・速度・トルク・温度をグラフに表示します |
| [設定](docs/guide/parameters.md) | モーターの CAN ID、制御ゲイン、保護値などのレジスタを読み書きします。レジスタの値はファイルに保存し、別のモーターに書き込めます |
| [保守](docs/guide/maintenance-and-sweep.md) | モーターの抵抗や慣性の同定、エンコーダの校正、周波数応答の測定、ファームウェアの更新を行います |
| [CAN 通信の記録と送信](docs/guide/can-tools-and-canopen.md#can-アナライザーとステータスバー) | CAN バス上のフレームを記録し、ID や送受信の方向で絞り込みます。ID とデータを指定してフレームを送信することもできます |
| [CANopen](docs/guide/can-tools-and-canopen.md#canopen-ノード操作) | EDS ファイルを読み込み、CANopen ノードのオブジェクトの読み書き、PDO マッピングの変更、NMT 状態の切り替えを行います |
| [CLI](docs/guide/can-tools-and-canopen.md#cli-リファレンス) | モーターの探索、レジスタの読み書き、CAN フレームの送信をコマンドで実行します |

公式の DMTool にある機能のうち、このツールで使えるものは[機能対応表](docs/guide/compatibility.md)にまとめています。

## インストール

| OS（x86_64） | 対応する CAN アダプタ |
|---|---|
| Linux | SocketCAN または SLCAN で接続できるもの |
| Windows | `gs_usb` 互換のもの（CANable、candleLight など） |

Windows 版は実際のアダプタとモーターで十分に試していないため、接続や運転に失敗することがあります。失敗した場合は [Issue](https://github.com/kotek-7/damiao-motor-debug-tool/issues) で報告してください。

**Ubuntu 24.04 以降**

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
sudo apt update && sudo apt install dm-tool
```

**Windows（Scoop）**

```powershell
scoop install https://kotek-7.github.io/damiao-motor-debug-tool/scoop/dm-tool.json
```

Fedora の RPM、Windows の MSI、mise、Cargo でインストールする手順は[インストール](docs/guide/installation.md)に記載しています。

## モーターに接続する

1. CAN アダプタを PC とモーターに接続し、モーターの電源を入れます。
2. `dm-tool gui` を実行して GUI を起動します。
3. [CAN アダプタのビットレート](docs/guide/getting-started.md#3-実機モーターへ初めて接続する)を、モーターの通信速度と同じ値に設定します。
4. ウィンドウ左上の選択欄で、CAN アダプタのインターフェース名（Linux は `can0`、Windows は `gsusb0` など）を選び、<kbd>Connect</kbd> を押します。
5. <kbd>Discover</kbd> を押します。応答したモーターの ESC ID と Master ID が表示されます。

Linux では、モーターの応答を模擬するプログラムを使い、[実機なしで GUI を操作する](docs/guide/getting-started.md#1-模擬モーターで試すlinux)こともできます。

## 開発

- [アーキテクチャ](docs/contributing/architecture.md)
- [開発とテスト](docs/contributing/development-and-testing.md)
- プロトコル: [CAN 通信](docs/protocol/can-protocol.md)、[V0 フィールド](docs/protocol/v0-fields.md)、[FW 版と機種](docs/protocol/firmware-and-models.md)

## ライセンス

[MIT License](LICENSE)
