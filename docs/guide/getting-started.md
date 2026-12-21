[Home](../../README.md) / Guide / Getting Started

# Getting Started

仮想 CAN（`vcan`、Linux）上の模擬モーターを使った安全な初回体験から、外部クライアントでの同時観測、実機 CAN 変換基板（Linux および Windows の `gs_usb`）への初回接続とモーター探索までの流れを解説します。

```mermaid
flowchart LR
    A["起動 (dm-tool gui)"] --> B{"接続先の選択"}
    B -->|"実機なしで試す"| C["vcan0 作成 -> Connect -> 模擬モーター起動"]
    B -->|"外部起動済み vcan へ接続"| D["dm-tool simulate 起動済み vcan0 に Connect"]
    B -->|"実機を使う"| E["Device manager でリンク起動 -> Connect"]
    C --> F["Discover"]
    D --> F
    E --> F
    F --> G["プロトコル自動判定 (従来 / V0)"]
    G --> H["運転・設定・保守・解析"]
```

---

## 1. 仮想 CAN（`vcan`）上の模擬モーターで試す（Linux）

> [!NOTE]
> 仮想 CAN（`vcan`）と模擬モーター（`dm-tool simulate`）は Linux のみ対応しています。Windows で実機へ接続する場合は [3. 実機モーターへ初めて接続する](#3-実機モーターへ初めて接続する) へ進んでください。

実機モーターや CAN 変換基板がなくても、Linux の仮想 CAN インターフェース（`vcan`）を用意すれば全画面の操作感を試せます。操作の順番は実機と同じです。`vcan0` を起動して接続し、モーターの電源を入れる代わりに模擬モーターを起動してから探索します。GUI は選んだプリセットを別プロセス（`dm-tool simulate`）として起動し、通常の SocketCAN 接続で通信します。

### ステップ 1: `vcan0` を作成する

GUI の **Device manager → Drivers → vcan** で `vcan0` を作成して起動するか、端末で以下を実行します。

```sh
sudo dm-tool link add-vcan vcan0
```

### ステップ 2: `vcan0` に接続して模擬モーターを起動する

1. アプリメニューまたは端末から `dm-tool gui` を起動します。
2. 画面左上の接続先で `vcan0` を選び、<kbd>Connect</kbd> を押します。
3. 接続した `vcan0` の行の下に表示される **Virtual motors** で試したいプリセットを選び、<kbd>Start virtual motors</kbd> を押します。
4. <kbd>Discover</kbd> を押すと、模擬モーターが見つかり、設定の読出まで自動で完了します。

| プロファイル | CLI 名 | 内容 |
|---|---|---|
| **One DM3520** | `dm3520` | FW 6620 の減速機付き DM3520（MIT モード・状態要求に無応答の挙動を再現） |
| **Two motors, one master ID** | `shared` | 応答 ID（Master ID）を共有する速度モードのモーター 2 台 |
| **Two motors, separate master IDs** | `distinct` | 応答 ID が別々の速度モードのモーター 2 台 |
| **One V0 motor** | `v0` | V0 通信に対応したモーター 1 台（V0 パラメータ・同定・校正・変調・周波数掃引に対応） |
| **Two CANopen nodes and a motor** | `canopen` | CANopen ノード 2・3（EDS 搭載）と速度モードのモーター 1 台 |

- **停止とプリセットの切替**: <kbd>Stop virtual motors</kbd> は模擬モーターだけを止め、`vcan0` の接続はそのまま残ります。別のプリセットを選んで <kbd>Start virtual motors</kbd> を押すと、接続したまま起動し直します。切替後は <kbd>Discover</kbd> で探索し直します。
- **切断と再接続**: <kbd>Disconnect</kbd> は GUI の通信だけを閉じ、仮想モーターは稼働を続けます。`vcan0` に接続し直して探索すると、変更済みのレジスタ値がそのまま保たれます。
- **物理モデルとフィードバック**: 仮想モーターは慣性・粘性・レジスタ値（`ACC`・`DEC`・`MAX_SPD`・`KP_*`・`KI_*`・`PMAX` 等）に応じた 1 軸ダイナミクスと簡易熱モデルで応答します。位置は実機と同じくモーター側（減速前）の軸の角度（出力軸の角度 × `Gr`（RID 20））で、`±PMAX` で連続折り返しされます。速度は出力軸の値です。位置の指令（MIT・Position–velocity・CSP・PVT）もモーター側の角度として受け取ります。
- **終了**: プリセットの切替・停止時と GUI の終了時は、GUI が起動したプリセットだけを終了します。外部から起動した模擬モーターや `vcan` リンク自体は停止しません。

---

## 2. 外部クライアントからの観測と CLI 起動

仮想モーターは通常の `vcan` バス上で動作するため、GUI と別端末の CLI（あるいは `candump` 等の SocketCAN クライアント）から同じ機器を同時に観測・操作できます。

### GUI で起動したプリセットを外部 CLI から観測する

GUI で `vcan0` 上にプリセット（例: **Two motors, separate master IDs**）を起動した状態で、別端末から次を実行します。

```sh
dm-tool discover vcan0
dm-tool read vcan0 01 02 0E
```

### CLI から先に模擬モーターを起動して GUI で接続する

別の端末で、任意のプロファイル（`shared` / `distinct` / `dm3520` / `canopen` / `v0`、省略時は `shared`）を指定して起動します。

```sh
dm-tool simulate vcan0 distinct
```

`Ready on vcan0` と表示されたら待機状態です（終了するときは `Ctrl+C`）。

- **GUI**: 左上の接続先で `vcan0` を選び、<kbd>Connect</kbd> を押したら、<kbd>Start virtual motors</kbd> は押さずに <kbd>Discover</kbd> を押します。既存の模擬機器をそのまま探索でき、重複起動しません。GUI を終了しても CLI 側の模擬機器は動き続けます。
- **CLI**: `dm-tool discover vcan0` や `dm-tool read vcan0 01 02 0E` を実行できます。

使い終わった仮想リンクは **Device manager** の <kbd>Delete</kbd> または `sudo dm-tool link delete-vcan vcan0` で削除できます。

---

## 3. 実機モーターへ初めて接続する

> [!WARNING]
> モーターへ電源を入れる前に、軸に負荷や干渉物がないことと、緊急停止できる状態であることを確認してください。

### ステップ 1: CAN リンクを準備する

#### Linux

CAN 変換基板を PC へ接続し、**Device manager** タブを開きます。

- **通常の SocketCAN 基板（gs_usb / peak_usb 等）**: リンク行でモーターと同じビットレート（既定は多くが 1000 kbps）を選び、<kbd>Start at</kbd> を押します。管理者権限の確認（`pkexec`）が表示されます。すでに起動済みのリンクはそのまま使えます。
- **SLCAN シリアル基板**: **Drivers → SLCAN** でシリアルポート・リンク名・速度を指定して割り当てます。

端末から直接起動する場合は以下を実行します。

```sh
sudo dm-tool link up can0 --bitrate 1000000
```

#### Windows（`gs_usb`）

> [!NOTE]
> Windows 版は `gs_usb` アダプタ（CANable / candleLight 等）に対応しています。実機でのテストはまだ十分に行っていません。

1. `gs_usb` アダプタを PC に接続し、`dm-tool.exe gui` を起動します（**Device manager** で `Unavailable` が出る場合は WinUSB ドライバの割当と他ツールの終了を確認してください）。
2. 画面左上の接続先で検出されたチャネル（例: `gsusb0`）を選び、直下の速度欄でモーターと同じビットレート（既定 `1000 kbps`、FD 対応機はデータ相速度や **Bit timing** も指定可能）を選びます。

### ステップ 2: 接続してモーターを探索する

1. 画面左上の接続先でリンク（例: Linux は `can0`、Windows は `gsusb0`）を選び、<kbd>Connect</kbd> を押します。
2. <kbd>Discover</kbd> を押すと、ESC ID `0x00`–`0x7F` を走査して応答したモーターを列挙します。
3. 見つかったモーターは `ESC 001 · Master 000` のように表示され、その下に自動判定された通信方式（従来方式または V0）とファームウェア版が表示されます。

<img src="../images/gui-waveforms.png" width="800" alt="can0 に接続し、ESC 001 のモーターを選択して運転とリアルタイム波形を表示している画面">

> [!NOTE]
> 同じ ESC ID や同じ Master ID で複数台のモーターが応答すると、`conflicting replies` と表示されて状態表示が保護されます。まず 1 台ずつ接続して `ESC_ID` と `MST_ID` を重複しない値へ変更してください。

---

## 次のステップ

- モーターの運転・波形計測・レジスタ変更を行う → **[運転・波形・設定](drive-and-registers.md)**
- 同定・エンコーダ校正・周波数掃引・FW 更新を行う → **[保守・周波数掃引・FW 更新](maintenance-and-sweep.md)**
- 複数チャネル接続・ビットタイミング・アナライザー・CANopen を使う → **[CAN ツール・CANopen・CLI](can-tools-and-canopen.md)**
