[Home](../../README.md) / Guide / CLI

# CLI

GUI を開かずに、端末やスクリプトからモーターを探し、レジスタを読み書きし、CAN フレームを送信できます。

## モーターを探してレジスタを読み書きする

```sh
dm-tool interfaces                   # CAN インターフェースの一覧
dm-tool discover can0                # モーターを探す
dm-tool read can0 01 00 18           # レジスタ 0x18（I_BW）を読む
dm-tool write can0 01 00 18 1500     # 1500 を書き込み、読み直して確認する
dm-tool save can0 01 00              # 不揮発メモリに保存する
```

`read`、`write`、`save` では、インターフェース名に続けて、モーターの ESC ID、Master ID を十六進で指定します。どちらの ID も `discover` で表示されます。レジスタの番号は、GUI の **Registers** タブで確認できます。

### ビットレートを指定する

Linux では、インターフェースに設定されているビットレートで通信します。変更するには、接続する前に [`dm-tool link up`](#can-インターフェースを設定するlinux) を実行します。

Windows では、コマンドごとにビットレートを指定します。省略した場合は 1000 kbps になります。

```powershell
dm-tool discover gsusb0 --bitrate 500000
dm-tool discover gsusb0 --bitrate 1000000 --data-bitrate 5000000   # CAN FD
```

## 任意のフレームを送信する

```sh
dm-tool send can0 std 123 classic 2 00FF    # 1 フレームを送信する
dm-tool queue can0 frames.txt 2 100         # ファイルの全フレームを 100 ms 間隔で 2 回送信する
```

`frames.txt` には、`std 123 classic 2 00FF` のように、1 行に 1 フレームを書きます。書式は、GUI の [Raw CAN queue](can-frames.md#任意のフレームを送信する) と同じです。

## CAN に接続せずにフレームを調べる

記録済みのフレームを復号したり、送信するフレームの内容を確認したりできます。

```console
$ dm-tool feedback 002 1101234567892A35 011:002
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C

$ dm-tool read-register 011 003 0E
request 7FF#1100330E00000000

$ dm-tool preview-frame std 123 classic 2 00FF
std 123 Classic DLC 2 data 00FF
```

| コマンド | 結果 |
|---|---|
| `feedback` | モーターのフィードバックを復号する。受信 ID、データ、`ESC_ID:MST_ID` を指定する |
| `read-register` | レジスタを読み出すために送信するフレームを表示する。受信したフレームの ID とデータを末尾に加えると、正しい返信かどうかも確認する |
| `preview-frame` | `send` で送信するフレームの形式と長さを確認する |

## CAN インターフェースを設定する（Linux）

```sh
sudo dm-tool link up can0 --bitrate 1000000                           # ビットレートを設定して起動する
sudo dm-tool link up can0 --bitrate 1000000 --data-bitrate 5000000    # CAN FD を使う
sudo dm-tool link down can0                                           # 停止する

sudo dm-tool link attach-slcan /dev/ttyACM0 slcan0 --bitrate 1000000  # SLCAN アダプタを追加する
sudo dm-tool link detach-slcan slcan0

sudo dm-tool link add-vcan vcan0                                      # 仮想 CAN を作成する
sudo dm-tool link delete-vcan vcan0
```

> [!NOTE]
> GUI と異なり、`dm-tool link` はモーターの出力を無効にせずに、インターフェースの設定を変更します。モーターを運転している場合は、先に止めてください。

## サンプル点を指定する

ビットレートの代わりに、`--timing` で BRP や各セグメントの値を指定できます。CAN FD のデータ部分には `--data-timing` を使います。

```sh
# Linux
sudo dm-tool link up can0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1
```

```powershell
# Windows
dm-tool discover gsusb0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1
```

値は、GUI の [Bit timing](connection.md#サンプル点を調整する) にビットレートとサンプル点を入力すると計算できます。

## そのほかのコマンド

| コマンド | 用途 |
|---|---|
| `dm-tool simulate` | [模擬モーター](getting-started.md#端末から模擬モーターを使う)を起動する（Linux） |
| `dm-tool desktop install` / `uninstall` | アプリメニューに追加する / メニューから削除する（Linux） |

各コマンドの引数は、`dm-tool <コマンド> --help` で確認できます。
