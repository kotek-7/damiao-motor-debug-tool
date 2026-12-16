# DAMIAO Motor Debug Tool

DAMIAOモーターの従来CANフレームを読み、設定変更の応答と、位置・速度・トルク・温度の推移を調べるLinux用ツールです。DM3520の採録フレームを解析でき、仮想CANでは設定要求と応答を照合できます。物理CANデバイスは一覧表示まで対応しています。実機での駆動・停止・設定保持は未検証です。

![ESC 011・Master 003のMOS温度と巻線温度、選択点の値と受信データ](docs/images/gui-waveforms.png)

模擬通信で取得した温度波形。

## インストール

[Linux x86_64向けの最新版](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) にGUIとCLIが入っています。

| 環境 | 導入方法 |
|---|---|
| Ubuntu 24.04 / Fedora 44 | リリースのdebまたはrpmを保存して[パッケージをインストール](docs/installation.md#ubuntufedora) |
| mise | `mise use 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz]@latest'` |
| Cargo | [公開タグからGUIまたはCLIをビルド](docs/installation.md#cargo) |

tar.gzを使う場合は展開先で、以下の `dm-tool` を `./dm-tool` として実行してください。[チェックサム・実行時ライブラリ・更新と削除](docs/installation.md)

## ログの1フレームから温度を読む

手元にCAN機器がなくても、採録した応答をCLIで復号できます。次はモーターID `011`、応答ID `002` の組から届いた8バイトの例です。

```sh
dm-tool feedback 002 1101234567892A35 011:002
```

```text
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

MOSはパワー素子、windingは巻線の温度です。位置・速度・トルクは対象モーターの換算上限が必要なため、生の整数値で表示しています。

## GUIで応答を追う

`dm-tool gui` を起動し、**CAN devices** で応答する対向が接続されたリンクを選びます。**Connect → Discover** の後、画面上部で **ESC**（モーターID）と **Master**（応答ID）の組を選びます。[vcanで対向を起動する](docs/vcan.md)

| 調べたいこと | 操作と読み方 |
|---|---|
| 温度や速度の変化 | **Waveforms → Request status** で間隔と回数を入力し、**Start periodic transmission** を押します。系列を選び、**Previous sample / Next sample** で観測時刻・値・状態を確認します。 |
| 帯域幅やゲインの設定 | **Registers → Batch registers → Read 39 registers** で読出します。失敗した場合は **Inspect failed registers** で対象行を確認します。**Show failed registers only** を解除し、**Edit gains** で値を編集します。**Write and verify** で書込応答と再読値を照合します。 |
| 応答が届かない要求 | **CAN traffic → Filters and export** で応答IDを絞ります。`TX request` は送信要求、`TX echo` は送信エコーです。`RX` の行で応答の時刻と内容を確認します。 |

[CAN通信仕様](docs/can-protocol.md) · [機種・ファームウェア別の対応](docs/firmware-history.md) · [実装範囲と設計](docs/implementation-plan.md) · [開発環境とテスト](docs/offline-tests.md)
