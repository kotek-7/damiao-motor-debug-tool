[Home](../../README.md) / Guide / Getting Started

# Getting Started

Linux の仮想 CAN（`vcan`）と模擬モーターを使った実機なしの体験と、Linux / Windows での実機モーターへの初回接続を順に説明します。

```mermaid
flowchart LR
    A["起動 (dm-tool gui)"] --> B{"接続するモーター"}
    B -->|"模擬モーター (Linux)"| C["vcan0 を作成"]
    B -->|"実機 (Linux)"| D["Device manager でリンクを起動"]
    B -->|"実機 (Windows)"| E["チャネルとビットレートを選択"]
    C --> F["Connect"]
    D --> F
    E --> F
    F -->|"模擬モーター"| G["Start virtual motors"]
    F -->|"実機"| H["Discover"]
    G --> H
    H --> I["通信方式の自動判定 (従来 / V0)"]
    I --> J["運転・設定・保守・解析"]
```

---

## 1. 模擬モーターで試す（Linux）

変換基板やモーターがなくても、仮想 CAN インターフェース（`vcan`）と模擬モーターで運転・設定・波形・保守・CANopen を試せます。操作の順番は実機と同じで、モーターの電源を入れる代わりに模擬モーターを起動します。

### ステップ 1: `vcan0` を作成する

GUI の **Device manager → Drivers → vcan** で <kbd>Create</kbd> を押すか、端末で以下を実行します。

```sh
sudo dm-tool link add-vcan vcan0
```

### ステップ 2: 接続して模擬モーターを起動する

1. アプリメニューまたは端末から `dm-tool gui` を起動します。
2. 画面左上の接続先で `vcan0` を選び、<kbd>Connect</kbd> を押します。
3. `vcan0` の行の下にある **Virtual motors** でプリセットを選び、<kbd>Start virtual motors</kbd> を押します。
4. <kbd>Discover</kbd> を押すと模擬モーターが見つかり、設定の読出まで自動で完了します。

| プリセット | CLI 名 | 内容 |
|---|---|---|
| **One DM3520** | `dm3520` | FW 6620 の減速機付き DM3520（MIT モード、状態要求には無応答） |
| **Two motors, one master ID** | `shared` | 応答 ID（Master ID）を共有する速度モードのモーター 2 台 |
| **Two motors, separate master IDs** | `distinct` | 応答 ID が別々の速度モードのモーター 2 台 |
| **One V0 motor** | `v0` | V0 通信に対応したモーター 1 台（V0 パラメータ・同定・校正・変調・周波数掃引に対応） |
| **Two CANopen nodes and a motor** | `canopen` | CANopen ノード 2・3（EDS 搭載）と速度モードのモーター 1 台 |

> [!NOTE]
> 模擬モーターの位置は、フィードバック・指令ともにモーター側（減速前）の軸の角度です。減速比 `Gr` のモーターでは出力軸の角度の `Gr` 倍になります。速度は出力軸の値です。

### 停止・切替・再接続

| 操作 | 模擬モーター | `vcan0` への接続 |
|---|---|---|
| <kbd>Stop virtual motors</kbd> | 停止する | 接続したまま |
| 別のプリセットを選んで <kbd>Start virtual motors</kbd> | 新しいプリセットで起動し直す（続けて <kbd>Discover</kbd> で探索し直す） | 接続したまま |
| <kbd>Disconnect</kbd> | 動作を続け、書き込んだレジスタ値も保持する | 切断する |
| GUI の終了 | GUI から起動したものだけが停止する | 切断する（`vcan0` リンクは残る） |

使い終わった `vcan0` は、**Device manager** の <kbd>Delete</kbd> または `sudo dm-tool link delete-vcan vcan0` で削除できます。

---

## 2. CLI から模擬モーターを操作する（Linux）

`vcan` 上の模擬モーターは、GUI・CLI・`candump` などの SocketCAN クライアントから同時に観測・操作できます。GUI で **Two motors, separate master IDs** を起動した状態で、別の端末から次を実行します。

```sh
dm-tool discover vcan0
dm-tool read vcan0 01 02 0E
```

模擬モーター自体を CLI から起動する場合は、プリセットの CLI 名を指定します（省略時は `shared`）。`Ready on vcan0` と表示されたら応答を始めており、`Ctrl+C` で終了します。

```sh
dm-tool simulate vcan0 distinct
```

> [!TIP]
> CLI から起動した模擬モーターへ GUI で接続するときは、<kbd>Connect</kbd> のあと <kbd>Start virtual motors</kbd> を押さずに <kbd>Discover</kbd> を押します。

---

## 3. 実機モーターへ初めて接続する

> [!WARNING]
> - モーターへ電源を入れる前に、軸に負荷や干渉物がないことと、緊急停止できる状態であることを確認してください。
> - Linux の CAN リンク設定はシステム全体で共有されます。起動・停止・速度変更は、同じリンクを使う他のアプリケーションの通信にも影響します。

### ステップ 1: CAN 変換基板を準備する

#### Linux

**Device manager** タブで、基板の種類に応じてリンクを起動します。起動済みのリンクはそのまま使えます。

- **SocketCAN 基板（gs_usb / peak_usb 等）**: リンク行でモーターと同じビットレート（多くは 1000 kbps）を選び、<kbd>Start at</kbd> を押して管理者権限の確認に応答します。
- **SLCAN シリアル基板**: **Drivers → SLCAN** でシリアルポート・リンク名・速度を指定し、<kbd>Attach</kbd> を押します。

SocketCAN 基板のリンクは端末からも起動できます。

```sh
sudo dm-tool link up can0 --bitrate 1000000
```

#### Windows

`gs_usb` 互換アダプタ（CANable / candleLight 等）を使います。Windows 版は実機でのテストを十分に行っていません。

1. アダプタを接続し、画面左上の接続先でチャネル（例: `gsusb0`）を選びます。選べない場合は [WinUSB ドライバの割り当て](installation.md#winusb-ドライバの割り当て) を確認してください。
2. 接続先の下に表示される速度欄で、モーターと同じビットレート（既定 1000 kbps）を選びます。

### ステップ 2: 接続してモーターを探索する

1. 画面左上の接続先でリンク（Linux は `can0`、Windows は `gsusb0` など）を選び、<kbd>Connect</kbd> を押します。
2. <kbd>Discover</kbd> を押すと、ESC ID `0x00`–`0x7F` を走査して応答したモーターを列挙します。
3. 見つかったモーターは `ESC 001 · Master 000` のように表示され、その下に自動判定された通信方式（従来方式または V0）とファームウェア版が表示されます。

<img src="../images/gui-waveforms.png" width="800" alt="can0 に接続し、ESC 001 のモーターを選択して運転とリアルタイム波形を表示している画面">

> [!NOTE]
> 複数台が同じ `ESC_ID` と `MST_ID` の組を使っていると、1 台分にまとまって表示されるか、`conflicting replies` と表示されて選択できません。1 台ずつ接続して、重複しない値へ変更してください。

---

## 次のステップ

- モーターを動かし、波形を測る → **[運転と波形](drive.md)**
- モーターの設定を変える → **[設定](parameters.md)**
- 同定・エンコーダ校正・周波数掃引・FW 更新を行う → **[保守・周波数掃引・FW 更新](maintenance-and-sweep.md)**
- 複数チャネル接続・ビットタイミング・アナライザー・CANopen を使う → **[CAN ツール・CANopen・CLI](can-tools-and-canopen.md)**
