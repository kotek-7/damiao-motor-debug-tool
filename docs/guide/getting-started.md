[Home](../../README.md) / Guide / Getting Started

# Getting Started

内蔵シミュレーターや仮想 CAN（`vcan`）を使った安全な初回体験から、実機 CAN 変換基板への初回接続とモーター探索までの流れを解説します。

```mermaid
flowchart LR
    A["起動 (dm-tool gui)"] --> B{"接続先の選択"}
    B -->|"実機なしですぐ試す"| C["Simulator を選択"]
    B -->|"仮想リンクで試す"| D["vcan0 作成 + dm-tool simulate"]
    B -->|"実機を使う"| E["Device manager でリンク起動"]
    C --> F["Connect -> Discover"]
    D --> F
    E --> F
    F --> G["プロトコル自動判定 (従来 / V0)"]
    G --> H["運転・設定・保守・解析"]
```

---

## 1. 内蔵シミュレーターで試す

変換基板も管理者権限も不要で、アプリ起動直後から全画面の操作感を試せます。

> [!TIP]
> 実機をつなぐ前に、まず内蔵シミュレーターで画面遷移やキーボード操作を確認しておくと安心です。

1. アプリメニューまたは端末から `dm-tool gui` を起動します。
2. 画面左上の接続先ドロップダウンで **Simulator** を選び、試したい構成を選びます。
3. <kbd>Connect</kbd> → <kbd>Discover</kbd> を押すと、模擬モーターが見つかり、設定の読出まで自動で完了します。

| プロファイル | 内容 |
|---|---|
| **One DM3520** | FW 6620 の減速機付き DM3520（MIT モード・状態要求に無応答の挙動を再現） |
| **Two motors, one master ID** | 応答 ID（Master ID）を共有する速度モードのモーター 2 台 |
| **Two motors, separate master IDs** | 応答 ID が別々の速度モードのモーター 2 台 |
| **One V0 motor** | V0 通信に対応したモーター 1 台（V0 パラメータ・同定・校正・変調・周波数掃引に対応） |
| **Two CANopen nodes and a motor** | CANopen ノード 2・3（EDS 搭載）と速度モードのモーター 1 台 |

---

## 2. 仮想 CAN（`vcan`）で別プロセス模擬を試す

SocketCAN の実フレーム送受信や CLI 連携を実機なしで試したいときは、Linux カーネルの仮想 CAN インターフェース（`vcan`）と `dm-tool simulate` を使います。

### ステップ 1: `vcan0` を作成する

GUI の **Device manager → Drivers → vcan** で `vcan0` を作成するか、端末で以下を実行します。

```sh
sudo dm-tool link add-vcan vcan0
```

### ステップ 2: 模擬モーターを起動する

別の端末で、任意のプロファイル（`shared` / `distinct` / `dm3520` / `canopen` / `v0`）を指定して起動します。

```sh
dm-tool simulate vcan0 distinct
```

`Ready on vcan0` と表示されたら待機状態です（終了するときは `Ctrl+C`）。

### ステップ 3: GUI または CLI から接続する

- **GUI**: 左上の接続先で `vcan0` を選び、<kbd>Connect</kbd> → <kbd>Discover</kbd> を押します。
- **CLI**: `dm-tool discover vcan0` や `dm-tool read vcan0 01 02 0E` を実行できます。

使い終わった仮想リンクは **Device manager** の <kbd>Delete</kbd> または `sudo dm-tool link delete-vcan vcan0` で削除できます。

---

## 3. 実機モーターへ初めて接続する

> [!WARNING]
> モーターへ電源を入れる前に、軸に負荷や干渉物がないことと、緊急停止できる状態であることを確認してください。

### ステップ 1: CAN リンクを起動する

CAN 変換基板を PC へ接続し、**Device manager** タブを開きます。

- **通常の SocketCAN 基板（gs_usb / peak_usb 等）**: リンク行でモーターと同じビットレート（既定は多くが 1000 kbps）を選び、<kbd>Start at</kbd> を押します。管理者権限の確認（`pkexec`）が表示されます。すでに起動済みのリンクはそのまま使えます。
- **SLCAN シリアル基板**: **Drivers → SLCAN** でシリアルポート・リンク名・速度を指定して割り当てます。

端末から直接起動する場合は以下を実行します。

```sh
sudo dm-tool link up can0 --bitrate 1000000
```

### ステップ 2: 接続してモーターを探索する

1. 画面左上の接続先でリンク（例: `can0`）を選び、<kbd>Connect</kbd> を押します。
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
