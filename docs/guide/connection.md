[Home](../../README.md) / Guide / CAN アダプタの設定

# CAN アダプタの設定

ビットレートの変更、CAN FD の有効化、複数のアダプタの同時接続を行います。はじめてモーターに接続する手順は、[はじめての接続](getting-started.md)にあります。

## ビットレートを変更する

### Linux

**Device manager** タブの **CAN links** で、ビットレートを選んで <kbd>Restart at</kbd> を押します。停止中のインターフェースでは、ボタンの表示が <kbd>Start at</kbd> になります。

<img src="../images/gui-devices.png" width="820" alt="Device manager タブの上段に CAN links の一覧、下段に gs_usb・SLCAN・vcan を選ぶ Drivers が並ぶ画面">

インターフェースが一覧に表示されない場合は、アダプタの種類に応じて **Drivers** で追加します。

| アダプタ | 追加する方法 |
|---|---|
| `gs_usb`、PEAK など、Linux がドライバを持つもの | PC に接続すると自動で追加される |
| SLCAN（シリアルポートとして認識されるもの） | **SLCAN** でシリアルポート、名前、ビットレートを指定し、<kbd>Attach</kbd> を押す |
| なし（仮想 CAN） | **vcan** で名前を指定し、<kbd>Create</kbd> を押す |

> [!NOTE]
> GUI が接続しているインターフェースを変更すると、GUI は指令値の送信を止め、モーターの出力を無効にしてから切断します。変更した後に、もう一度 <kbd>Connect</kbd> を押してください。

### Windows

<kbd>Disconnect</kbd> を押して切断し、ウィンドウ左上の **Bit rate** でビットレートを選んでから、<kbd>Connect</kbd> を押します。

**Device manager** タブには、アダプタが使用できる状態か（`Ready` / `Unavailable`）と、対応するビットタイミングの範囲が表示されます。

## CAN FD を使う

ビットレートを選ぶ欄で **CAN FD data** をオンにし、データ部分の通信速度を **Data bit rate** で選びます。この設定は、アダプタが CAN FD に対応している場合に表示されます。

## サンプル点を調整する

ビットレートが合っていても通信エラーが起きる場合は、**Bit timing** を開いてサンプル点を変更できます。

1. **Bit rate (bit/s)** と **Sample point (%)** を入力して <kbd>Enter</kbd> を押します。BRP や SJW などの値が計算されます。
2. **Start with this timing instead of the bit rate** をオンにします。
3. Linux では <kbd>Restart with this timing</kbd>、Windows では <kbd>Connect</kbd> を押します。

BRP や各セグメントの値を直接入力した場合は、その値から求めたビットレートとサンプル点が表示されます。

## 複数のアダプタに同時に接続する

接続中に <kbd>＋</kbd> を押すと、別のインターフェースを選んで接続できます。複数のインターフェースに接続している間、モーターは `can1 · ESC 001 · Master 000` のように、インターフェース名を付けて表示されます。

> [!NOTE]
> 同じ型のアダプタを区別するには、インターフェースの選択欄にカーソルを合わせます。アダプタの製造番号、または接続している USB ポートが表示されます。

## アダプタが抜けたとき

USB ケーブルが抜けるなどして通信が切れた場合、GUI は 1 秒ごとにアダプタを探し、同じアダプタが見つかると自動で接続し直します。

接続し直した後、指令値の送信と送信キューは再開しません。運転を続けるには、<kbd>Discover</kbd> でモーターを探し、もう一度 [Start periodic transmission](drive.md#モーターを動かす) を押してください。
