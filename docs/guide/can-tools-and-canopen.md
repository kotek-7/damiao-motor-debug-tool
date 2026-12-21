[Home](../../README.md) / Guide / CAN ツール・CANopen・CLI

# CAN ツール・CANopen・CLI

CAN リンクの設定と手動ビットタイミング、複数チャネル接続と自動再接続、CAN アナライザー、Raw CAN 送信キュー、CANopen ノード操作、および CLI コマンド群の使い方を解説します。

---

## CAN リンクの設定（Device manager）

### Linux

**Device manager** タブは、既存リンクを操作する **CAN links** と、リンクを用意する **Drivers** に分かれています。

> [!WARNING]
> **リンク変更時の自動安全停止**: 接続中のリンクに対して速度変更・タイミング適用・停止を実行すると、GUI はそのリンクの周期送信とキューを止め、モーターへ無効化指令を送って最大 0.5 秒応答を待ってから切断します。リンク設定はシステム全体で共有されるため、他のアプリケーションの通信にも影響します。

<img src="../images/gui-devices.png" width="820" alt="Device manager タブの CAN links に起動中の vcan0 が、Drivers に vcan の作成欄が表示されている画面">

| 区分 | できること |
|---|---|
| **CAN links** | リンクの状態確認、起動・停止、ビットレートと CAN FD データ相速度の変更、`vcan` の削除、SLCAN の解除 |
| **Drivers → gs_usb** | 接続中の gs_usb 基板のリンク名と USB 識別情報の確認 |
| **Drivers → SLCAN** | シリアルポート・リンク名・速度を指定した SLCAN 基板の割り当て |
| **Drivers → vcan** | 仮想 CAN リンクの作成 |

### Windows

通信速度は、画面左上の接続先でチャネルを選ぶと下に表示される設定欄で指定し、<kbd>Connect</kbd> を押したときに適用します。接続中の速度を変えるには、<kbd>Disconnect</kbd> してから接続し直します。

- **Bit rate**: 調停相の速度（既定 1000 kbps）
- **CAN FD data**: FD 対応アダプタで CAN FD を使う場合に有効にし、データ相の速度を選択

**Device manager** タブには、検出した `gs_usb` アダプタの状態（`Ready` / `Unavailable`）、USB 識別情報、クロック、ビットタイミングの許容範囲が表示されます。`Unavailable` の場合は [WinUSB ドライバの割り当て](installation.md#winusb-ドライバの割り当て) を確認してください。

---

## 手動ビットタイミング

基板がクロックと許容範囲（TSEG1・TSEG2・SJW・BRP）を報告する場合は、**Bit timing** を展開して調停相と CAN FD データ相のタイミングを個別に設定できます。**Bit timing** は、Linux では **CAN links** のリンク行、Windows では接続先の設定欄にあります。

1. **速度とサンプル点から計算**: ビットレート（bit/s）とサンプル点（%）を入力し、<kbd>Enter</kbd> またはフォーカス移動で `BRP`・`Propagation segment`・`Phase segment 1`・`Phase segment 2`・`SJW` を自動計算します。
2. **セグメントから逆算**: いずれかのセグメント値を変更すると、実際のビットレートとサンプル点が再計算されます。許容範囲を外れる値は理由が表示され、適用できません。
3. **適用**: **Start with this timing instead of the bit rate** にチェックを入れ、Linux では <kbd>Start with this timing</kbd>（起動中のリンクでは <kbd>Restart with this timing</kbd>）、Windows では <kbd>Connect</kbd> を押します。

CLI では `--timing` で指定します。CAN FD のデータ相も手動で指定する場合は `--data-timing` を加えます。

```sh
# Linux: リンクの起動時に適用
sudo dm-tool link up can0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1
```

```powershell
# Windows: 接続時に適用
.\dm-tool.exe discover gsusb0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1
```

---

## 複数チャネル接続と自動再接続

画面左上の <kbd>＋</kbd>（Add channel）から 2 本目以降の CAN リンクを同時に接続できます。

- **チャネルの独立性**: リンクごとに独立したワーカーが送受信を管理します。複数チャネル接続時のモーター表示は `can1 · ESC 001 · Master 000` のようにリンク名付きで区別されます。
- **同型 USB 基板の見分け方**: 同じドライバ・型の基板が複数つながっている場合、リンク選択肢にカーソルを合わせると USB ベンダー ID・製品 ID・製造番号（なければ接続ポート）が表示されます。
- **抜去・外部停止後の自動再接続**: エラーや抜去で切れたリンクは行を残したまま 1 秒ごとに監視し、同じリンク名（USB 基板は同一基板のみ）で使える状態へ戻ると、切断前と同じ設定で自動的に再接続します。安全のため、探索結果・運転状態・周期送信・送信キューは引き継ぎません。<kbd>Disconnect</kbd> による切断と **Device manager** からのリンク変更では自動再接続しません。

---

## CAN アナライザーとステータスバー

**CAN traffic** タブには、接続中すべてのリンクでやり取りしたフレームが時系列で最大 10 万件記録されます。

<img src="../images/gui-traffic.png" width="520" alt="CAN traffic タブで TX request、TX echo、RX bus の各フレームが時刻順に並んでいる画面">

| 方向表示 | 意味 |
|---|---|
| `TX request` | ツールが送信を要求した |
| `TX echo` | リンクへ実際に送り出された |
| `RX bus` | バスからフレームを受信した |

> [!TIP]
> `TX echo` の直後に `RX bus` が現れない場合は、配線・終端抵抗・ビットレート・ESC ID のいずれかが相手モーターと一致していません。

- **絞り込みと出力**: リンク、方向、Classic/FD 種別、標準/拡張 ID、フラグ、ID、長さの 7 条件で絞り込み、行のコピーや列を選択した CSV / XLSX 出力ができます。
- **ハードウェア受信時刻**: 変換基板がハードウェアタイムスタンプを付与するリンクでは **Device (s)** 列が表示され、**Order by device time** でチャネルごとに機器時刻順へ並べ替えられます（基板の時計はリンクごとに独立しています）。機器時刻のないリンクではホスト受信時刻である旨が表示されます。
- **セッション分離**: 全チャネルを閉じたあとの再接続は新しいセッションとして記録され、**Traffic session** から過去のセッションも参照できます。
- **ステータスバー**: 画面下部にチャネルごとの毎秒送受信数・バス占有率・TX 成功/失敗/RX 件数・描画 FPS が並びます。<kbd>↺</kbd> で件数をリセットしても履歴と運転は維持されます。

---

## Raw CAN 送信キュー

**Raw CAN queue** タブでは、標準/拡張 ID・Classic/RTR/FD/BRS・長さ・データバイトを並べた任意フレーム列を、指定した回数と間隔（1〜60,000 ms）で送信できます。

| 自動変化オプション | 1 巡ごとの動き |
|---|---|
| **Increase ID each pass** | 指定した十進の幅で ID を加算し、十六進の終了 ID を超えると元の ID へ戻る |
| **Write pass number into data** | データ先頭へ 0 始まりの巡回数をリトルエンディアンで書き込む |

不正な ID・長さ・形式は送信前に理由が表示され、送信は抑止されます。

---

## CANopen ノード操作

**CANopen** タブでは、EDS 辞書に基づいた SDO 読み書き、NMT ネットワーク監視・制御、PDO マッピング、およびモーター操作を行えます。

<img src="../images/gui-canopen.png" width="840" alt="CANopen タブでノード 2 から読み込んだ EDS 辞書と TPDO1 のマッピング設定を表示している画面">

1. **EDS の読み込み**: **Node ID** を選び、ローカルの EDS パスを指定して <kbd>Load EDS</kbd> を押すか、ノードが `0x1021` に EDS を保持していれば <kbd>Read EDS from node</kbd> を押します。
2. **SDO**: 辞書項目を選ぶと index・sub-index・型が自動入力されます。5 バイト以上は自動で分割転送され、ノードの中断コードや 1 秒タイムアウトは意味付きで表示されます。<kbd>Read object</kbd> でオブジェクト全体を一括読出できます。
3. **Network**: ハートビートおよびブートアップ（`0x700 + Node ID`）から各ノードとネットワーク最低 NMT 状態を表示します。単体または一斉（Node ID `0`）への NMT 指令と任意フレーム送信に対応します。
4. **PDO mapping**: RPDO / TPDO の 1〜4 へ辞書項目をドラッグまたは <kbd>Add selected entry</kbd> で割り当てます。合計 8 バイトを超える構成は送信前にブロックされ、<kbd>Apply to node</kbd> 実行後は必ず再読照合を行います。
5. **Motor**: 読み込んだ EDS が `0x2002` の sub 1〜7 を書込可能と定義しているノードに対して、有効・無効・ゼロ保存・エラー解除および運転指令を送れます。

---

## CLI リファレンス

GUI を開かず端末やスクリプトから利用できるコマンド群です。各コマンドの引数は `dm-tool <コマンド> --help` で確認できます。

### オフライン復号・検証（CAN 接続不要）

```sh
# 取得済みのフィードバックフレームを復号
dm-tool feedback 002 1101234567892A35 011:002

# レジスタ読出要求をプレビュー（応答を引数に足すと照合も実行）
dm-tool read-register 011 003 0E

# 任意 CAN フレームの形式・長さを検証
dm-tool preview-frame std 123 classic 2 00FF
```

### 探索・レジスタ操作・フレーム送信

> [!WARNING]
> `write`・`save`・`send`・`queue` は、実行するとすぐにフレームを送信します。モーターが動いても安全な状態で、対象のリンクと ID を確認してから実行してください。

```sh
# リンク列挙と能力確認
dm-tool interfaces --details

# モーター探索とレジスタの読出・書込（再読照合付き）・不揮発保存
dm-tool discover can0
dm-tool read can0 01 00 0E
dm-tool write can0 01 00 18 1500
dm-tool save can0 01 00

# 任意フレーム送信・ファイルに列挙したフレームの順次送信（2 回、100 ms 間隔）
dm-tool send can0 std 123 classic 2 00FF
dm-tool queue can0 frames.txt 2 100
```

Linux では起動済みリンクの速度をそのまま使います。Windows では `can0` を `gsusb0` などのチャネル名に置き換え、接続時の速度を次のオプションで指定します（`interfaces` を除く）。

| Windows のオプション | 内容 |
|---|---|
| `--bitrate` | 調停相の速度（bit/s、既定 `1000000`） |
| `--data-bitrate` | CAN FD データ相の速度（bit/s）。`--timing` とは併用不可 |
| `--timing` | `--bitrate` の代わりに使う調停相のビットタイミング |
| `--data-timing` | CAN FD データ相のビットタイミング。`--timing` と併用 |

### リンク管理・模擬モーター・メニュー登録（Linux）

> [!WARNING]
> `dm-tool link` は、GUI からの変更と異なりモーターを無効化せずにリンクを変更します。運転中のモーターを停止してから実行してください。

<details>
<summary><b>Linux 専用コマンド一覧</b></summary>

```sh
# リンク管理（root 権限が必要）
sudo dm-tool link up can0 --bitrate 1000000
sudo dm-tool link up can0 --bitrate 1000000 --data-bitrate 5000000
sudo dm-tool link down can0
sudo dm-tool link add-vcan vcan0
sudo dm-tool link delete-vcan vcan0
sudo dm-tool link attach-slcan /dev/ttyACM0 slcan0 --bitrate 1000000
sudo dm-tool link detach-slcan slcan0

# 模擬モーター（shared / distinct / dm3520 / canopen / v0）
dm-tool simulate vcan0 dm3520

# アプリメニュー登録の追加・削除
dm-tool desktop install
dm-tool desktop uninstall
```

</details>

---

次のステップ: 公式 DMTool との対応範囲を確認する → **[公式 DMTool との機能対応](compatibility.md)**
