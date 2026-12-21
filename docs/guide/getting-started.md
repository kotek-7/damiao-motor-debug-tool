[Home](../../README.md) / Guide / はじめての接続

# はじめての接続

CAN アダプタのビットレートをモーターに合わせ、<kbd>Connect</kbd>、<kbd>Discover</kbd> の順に押すと、モーターが見つかります。Linux では、モーターがなくても[模擬モーター](#模擬モーターに接続するlinux)で同じ操作を試せます。

## 実機のモーターに接続する

### 1. ビットレートを設定する

モーターに設定されている通信速度と、CAN アダプタのビットレートを同じ値にします。モーターの通信速度が分からない場合は、まず 1000 kbps を試してください。

**Linux**

1. CAN アダプタを PC に接続し、`dm-tool gui` を実行して GUI を起動します。
2. **Device manager** タブの **CAN links** で、アダプタのインターフェース（`can0` など）のビットレートを選びます。
3. <kbd>Start at</kbd> を押し、管理者権限の確認に応答します。

SLCAN アダプタを使う場合は、先に **Drivers → SLCAN** でシリアルポートとビットレートを選び、<kbd>Attach</kbd> を押します。すると、**CAN links** にインターフェースが追加され、起動した状態になります。

**Windows**

1. CAN アダプタを PC に接続し、GUI を起動します。
2. ウィンドウ左上でアダプタのチャネル（`gsusb0` など）を選びます。
3. チャネルの下に表示される **Bit rate** で、ビットレートを選びます。

### 2. モーターを探す

1. モーターの電源を入れます。
2. ウィンドウ左上でインターフェースを選び、<kbd>Connect</kbd> を押します。
3. <kbd>Discover</kbd> を押します。応答したモーターが `ESC 001 · Master 000` のように表示されます。

<img src="../images/gui-waveforms.png" width="800" alt="can0 に接続し、見つかったモーター ESC 001 を選択して、位置・速度・トルクの波形を表示している画面">

### モーターが見つからない場合

| 表示 | 対処 |
|---|---|
| `No replies` | モーターの電源、CAN の配線と終端抵抗、ビットレートを確認し、もう一度 <kbd>Discover</kbd> を押す |
| 接続したモーターより少ない台数しか表示されない、または `conflicting replies` と表示される | 複数のモーターが同じ `ESC_ID` と `MST_ID` を使っている。モーターを 1 台ずつ接続し、[ID を変更する](https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/docs/guide/parameters.md#can-id-と通信速度を変更する) |
| Windows でアダプタのチャネルを選べない | [WinUSB ドライバを割り当てる](installation.md#winusb-ドライバの割り当て) |

## 模擬モーターに接続する（Linux）

模擬モーターは、実機と同じ CAN フレームを仮想 CAN インターフェース（vcan）上で送受信するプログラムです。モーターを探した後は、実機と同じ画面で運転、設定、保守、CANopen を試せます。

1. **Device manager** タブの **Drivers → vcan** で <kbd>Create</kbd> を押し、管理者権限の確認に応答します。仮想 CAN インターフェース `vcan0` が作成されます。
2. ウィンドウ左上で `vcan0` を選び、<kbd>Connect</kbd> を押します。
3. **Virtual motors** で模擬するモーターを選び、<kbd>Start virtual motors</kbd> を押します。
4. <kbd>Discover</kbd> を押します。

| Virtual motors | 試せること |
|---|---|
| **One DM3520** | 減速機付きモーターの運転と設定 |
| **Two motors, one master ID** | 同じ Master ID を使う 2 台のモーターとの通信 |
| **Two motors, separate master IDs** | Master ID が異なる 2 台のモーターとの通信 |
| **One V0 motor** | V0 プロトコルを使う設定、同定、校正、周波数掃引 |
| **Two CANopen nodes and a motor** | CANopen ノードの読み書きと PDO マッピング |

<kbd>Disconnect</kbd> を押しても、模擬モーターは動作を続けます。止めるには、<kbd>Stop virtual motors</kbd> を押すか、GUI を終了します。

> [!NOTE]
> DM3520 のような減速機付きモーターの位置は、実機と模擬モーターのどちらでも、減速前の軸の角度です。出力軸が 1 回転すると、位置は減速比（`Gr`）の分だけ、つまり `2π × Gr` 変化します。速度は出力軸の値です。

### 端末から模擬モーターを使う

`dm-tool simulate` で模擬モーターを起動すると、GUI を開かずに CLI や自作のプログラムを試せます。

```sh
sudo dm-tool link add-vcan vcan0
dm-tool simulate vcan0 distinct
```

`Ready on vcan0` と表示されたら、別の端末からモーターを探せます。

```sh
dm-tool discover vcan0
```

`distinct` の部分には、模擬するモーターを指定します。指定できる名前は `dm-tool simulate --help` で確認できます。模擬モーターを止めるには、`Ctrl+C` を押します。
