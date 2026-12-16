# DAMIAO Motor Debug Tool

DAMIAOモーターの従来CANフレームを読み、設定変更の応答と、位置・速度・トルク・温度の推移を調べるLinux用ツールです。DM3520を初期対象とし、採録済みのフレームと仮想CANで診断できます。物理CANデバイスは一覧表示まで対応しています。実機での駆動・停止・設定保持は未検証です。

![ESC 011のMOS温度と巻線温度の波形、選択した時刻の測定値、同じ対象からのCAN受信履歴](docs/images/gui-waveforms.png)

*開発版（main）の画面。模擬通信で得た64点の温度波形。最新の受信フレームも同じ画面で参照できます。*

## インストール

[Linux x86_64向け v0.2.0](https://github.com/kotek-7/damiao-motor-debug-tool/releases/tag/v0.2.0) にGUIとCLIが入っています。

| 環境 | 導入方法 |
|---|---|
| Ubuntu 24.04 | [deb](https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v0.2.0/dm-tool-0.2.0-linux-x86_64.deb) を保存し、同じ場所で `sudo apt install ./dm-tool-0.2.0-linux-x86_64.deb` |
| Fedora 44 | [rpm](https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v0.2.0/dm-tool-0.2.0-linux-x86_64.rpm) を保存し、同じ場所で `sudo dnf install ./dm-tool-0.2.0-linux-x86_64.rpm` |
| mise | `mise use 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz]@0.2.0'` |
| Cargo | `cargo install --locked --git https://github.com/kotek-7/damiao-motor-debug-tool.git --tag v0.2.0 --features gui dm-tool` |

tar.gzを使う場合は展開先で、以下の `dm-tool` を `./dm-tool` として実行してください。[チェックサム・実行時ライブラリ・更新と削除](docs/installation.md)

## ログの1フレームから温度を読む

手元にCAN機器がなくても、採録した応答をCLIで復号できます。次はモーターID `011`、応答ID `002` の組から届いた8バイトの例です。

```sh
dm-tool feedback 002 1101234567892A35 011:002
```

```text
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

この時点でMOS温度は42 °C、巻線温度は53 °Cです。位置・速度・トルクは対象モーターの換算上限が必要なため、生の整数値で表示しています。

## GUIで応答を追う

`dm-tool gui` で起動し、**CAN devices** で通信先を選びます。vcanには同じリンク上に応答する対向が必要です。空のリンクでは探索結果が0台になります。[仮想CANの対向を起動する](docs/vcan.md)

**Connect → Discover** を押し、**Registers** から対象のESCとMaster IDの組を選びます。

| 調べたいこと | 操作と読み方 |
|---|---|
| ゲインや帯域幅は変わったか | **Batch registers → Read 39 registers** で現在値を取得します。編集後の **Write and verify** は対象行ごとに書込応答と再読値を照合します。 |
| 温度や速度はいつ変わったか | **Periodic transmission and waveforms → Request status** で間隔と回数を設定します。系列と点を選ぶと時刻・値・状態を読めます。範囲選択で勾配の比較とCSV保存ができます。 |
| 送信した要求に応答があるか | **CAN traffic → Filters and export** で応答IDを絞ります。TX requestは送信要求、TX echoは送信エコーです。RX行のデータを波形と照合してください。 |

v0.1.0では、探索をやり直す前に通信履歴を保存してください。開発版（main）では **Registers**、**Waveforms**、**CAN traffic** を切り替えて操作します。一括読出に失敗した場合、**Inspect failed registers** で該当行を確認できます。ゲインは失敗行の絞り込みを解除し、**Edit gains** で編集します。**Reconnect and rescan** で再探索した後は **CAN traffic → Traffic session** から前回の履歴を選んで保存できます。周期を止める操作、モーターへの無効化要求、通信の切断はそれぞれ独立しています。

[CAN通信仕様とレジスタ辞書](https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/docs/can-protocol.md) · [機種・ファームウェア別の対応](https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/docs/firmware-history.md)
