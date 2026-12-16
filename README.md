# DAMIAO Motor Debug Tool

DAMIAOモーターの設定値とCAN通信を調べるLinux向けの診断ツールです。帯域幅やゲインを変更した後の値を読み直し、位置・速度・トルク・温度の変化を、ワーカーがフレームを観測した時刻とCANフレームに照らして確認できます。

![MOS温度と巻線温度の波形、選択したサンプルの値、CAN受信履歴を表示したGUI](docs/images/gui-waveforms.png)

*模擬通信で取得したMOS温度と巻線温度。CAN ID `003` の受信履歴を画面下部に表示しています。*

## インストールと起動

Linux x86_64向けの配布物にはGUIとCLIが入っています。Ubuntuはdeb、Fedoraはrpmで表示ライブラリもまとめて導入できます。miseで版を切り替えたい場合や、Cargoでソースからビルドしたい場合は次のコマンドを使えます。

| 方法 | インストール |
|---|---|
| Ubuntu 24.04 | [debを取得](https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v0.1.0/dm-tool-0.1.0-linux-x86_64.deb)し、ダウンロード先で `sudo apt install ./dm-tool-0.1.0-linux-x86_64.deb` |
| Fedora 44 | [rpmを取得](https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v0.1.0/dm-tool-0.1.0-linux-x86_64.rpm)し、ダウンロード先で `sudo dnf install ./dm-tool-0.1.0-linux-x86_64.rpm` |
| mise | `mise use 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz]@0.1.0'` |
| Cargo | `cargo install --locked --git https://github.com/kotek-7/damiao-motor-debug-tool.git --tag v0.1.0 --features gui dm-tool` |

GUIはOpenGLを利用できるX11またはWayland環境で動作します。CANデバイスの列挙にはiproute2の `ip` が必要です。[チェックサムの照合・tar.gz・更新と削除](docs/installation.md)

```sh
dm-tool gui
```

**CAN devices** で対向が応答する起動済みのvcanを選び、**Connect → Discover** で応答したモーターを探します。**Registers** に並ぶ **ESC** はモーターのID、**Master** は応答のCAN IDです。調べたい組を選んでください。[対向の起動と再探索](docs/vcan.md)

> [!NOTE]
> 初期対象はDM3520の従来CAN方式です。現在のGUIで物理CANデバイスは一覧表示までです。駆動・停止、再給電後の設定保持、機種・ファームウェアごとの互換性は実機未検証です。

## 調べたいことから操作を選ぶ

| 調べたいこと | 画面での操作 | 結果の見方 |
|---|---|---|
| 設定変更は反映されたか | **Batch registers → Read 39 registers**。帯域幅やゲインを編集し、**Write and verify** | 変更した行ごとに、変更前の値・書込応答・再読値を照合します。一括処理は成功・失敗・未実行を分けて表示します。 |
| 温度や速度はいつ変わったか | **Periodic transmission and waveforms → Request status** で間隔・回数を指定して開始。見たい系列を選択 | 波形上の点を選ぶと、その時刻の値と状態を読めます。2点を選ぶと傾きを確認でき、選択範囲をCSVに保存できます。 |
| 要求に対する応答は届いたか | **CAN traffic → Filters and export** でIDや方向を絞り込み | `TX request` は送信要求、`TX echo` はそのエコーです。受信行の時刻とデータを確認し、必要な列をCSV・Excelに保存できます。 |
| 指定したフレームを順番に送りたい | 接続後、探索前に **Raw CAN queue** で行を追加。Classic・RTR・FD/BRS、回数、間隔を指定 | 最後に送った行を確認でき、一時停止した位置から再開できます。1行・1回なら単発送信です。 |

<details>
<summary>手元にCANデバイスがない場合の操作例</summary>

1. **CAN devices → Simulator** を選び、**Separate simulated master IDs** にチェックを入れて **Connect → Discover** を押します。2台が検出されるので **ESC 011 · Master 003** を選びます。Master IDを分けると、この2台からのフィードバックを識別できます。
2. **Periodic transmission and waveforms** を開き、**Request status**、間隔 **100 ms**、回数 **64** で **Start periodic transmission** を押します。`Periodic count completed` と `64 samples` が終了の目印です。
3. **Position (raw)** を外し、**MOS (°C)** と **Winding (°C)** を選びます。**Follow latest** では64点目のMOS温度が33 °C、巻線温度が42 °Cと表示されます。**Previous sample** で一つ前の時刻と温度を比較できます。
4. **CAN traffic → Filters and export → CAN ID (hex)** に `3` を入力すると、この対象からの受信行を絞り込めます。

</details>

## 採録したフレームをCLIで読む

CAN接続を開かずに、ログに残った8バイトのフィードバックを読み解けます。次の例は、受信ID `002`、データ `1101234567892A35` を、対象候補 `ESC_ID:MASTER_ID` と照合します。

```sh
dm-tool feedback 002 1101234567892A35 011:002
```

```text
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

この応答のMOS温度は42 °C、巻線温度は53 °Cです。位置・速度・トルクは、対象の換算上限を取得していないため生の整数値で表示します。

[CAN通信仕様](https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/docs/can-protocol.md) · [ファームウェアによる違い](https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/docs/firmware-history.md) · [vcanの接続例](docs/vcan.md)
