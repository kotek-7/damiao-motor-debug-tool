[Home](../../README.md) / Guide / CAN ツール・CANopen・CLI

# CAN ツール・CANopen・CLI

Device manager によるリンク設定と手動ビットタイミング、複数チャネル接続と自動再接続、CAN アナライザー、Raw CAN 送信キュー、CANopen ノード操作、および CLI コマンド群の使い方を解説します。

---

## Device manager と手動ビットタイミング

**Device manager** タブでは、Linux では **CAN links** でリンクの状態確認・速度変更・起動・停止を、**Drivers** で gs_usb 確認・SLCAN 割当・vcan 作成を行えます。Windows では検出済み `gs_usb` アダプタの識別情報・クロック・許容タイミング範囲・WinUSB ドライバ状態を確認できます（接続速度と手動ビットタイミングは接続バーで指定します）。

<img src="../images/gui-devices.png" width="820" alt="Device manager タブで CAN links と Drivers の vcan 作成欄を表示している画面">

> [!WARNING]
> **リンク変更時の自動安全停止**: 接続中のリンクに対して速度変更・タイミング適用・停止を実行すると、ツールは自動的にそのリンクの周期送信とキューを止め、モーターへ無効化指令を送って最大 0.5 秒応答を待ってから切断します。リンク設定はシステム全体で共有されるため、他のアプリケーションの通信にも影響します。

### 手動ビットタイミングの計算と適用

物理 CAN ドライバがクロックと範囲（TSEG1・TSEG2・SJW・BRP）を報告するリンクでは、リンク行の **Bit timing** を展開して両相（調停相 / CAN FD データ相）のタイミングを細かく設定できます。

1. **速度とサンプル点から計算**: ビットレート（bit/s）とサンプル点（%）を入力し、<kbd>Enter</kbd> またはフォーカス移動で `BRP`・`Propagation segment`・`Phase segment 1`・`Phase segment 2`・`SJW` を自動計算します。
2. **セグメントから逆算**: いずれかのセグメント値を変更すると、実際のビットレートとサンプル点が再計算されます。ドライバの範囲を外れる値は理由が表示され、適用できません。
3. **適用**: **Start with this timing instead of the bit rate** にチェックを入れて <kbd>Start with this timing</kbd> を押します。ドライバ非対応・権限拒否・リンク停止後の設定失敗は個別の理由と現在のリンク状態で報告されます。

端末から直接適用する例:

```sh
# Linux（root 権限が必要）
sudo dm-tool link up can0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1

# Windows（接続時に指定）
dm-tool.exe discover gsusb0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1
```

CAN FD のデータ相を併用する場合は `--data-timing`（または `--data-bitrate`）を追加します。

---

## 複数チャネル接続と自動再接続

画面左上の <kbd>＋</kbd>（Add channel）から 2 本目以降の CAN リンクを同時に接続できます。

- **チャネルの独立性**: リンクごとに独立したワーカーが送受信を管理します。複数チャネル接続時のモーター表示は `can1 · ESC 001 · Master 000` のようにリンク名付きで区別されます。
- **同型 USB 基板の見分け方**: 同じドライバ・型の基板が複数つながっている場合、リンク選択肢にカーソルを合わせると USB ベンダー ID・製品 ID・製造番号（なければ接続ポート）が表示されます。
- **抜去・外部停止後の自動再接続**: エラーや抜去で切れたリンクは行を残したまま 1 秒ごとに監視し、同じリンク名（USB 基板は同一基板のみ）で起動状態へ戻ると自動で再接続します。安全のため、探索結果・運転状態・周期送信・送信キューは引き継ぎません。操作者による切断および Device manager 経由の変更では自動再接続しません。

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

GUI を開かず端末やスクリプトから利用できるコマンド群です。

### オフライン復号・検証（CAN 接続不要）

```sh
# 取得済みのフィードバックフレームを復号
dm-tool feedback 002 1101234567892A35 011:002

# レジスタ読出要求をプレビュー（応答を引数に足すと照合も実行）
dm-tool read-register 011 003 0E

# 任意 CAN フレームの形式・長さを検証
dm-tool preview-frame std 123 classic 2 00FF
```

<details>
<summary><b>CAN 操作・模擬・デスクトップ統合コマンド一覧</b></summary>

```sh
# リンク列挙と能力確認（Linux / Windows 共通）
dm-tool interfaces --details

# モーター探索・レジスタ操作（Linux / Windows 共通。Windows では --bitrate / --data-bitrate / --timing 指定可、既定 1000000）
dm-tool discover can0
dm-tool read can0 01 00 0E
dm-tool write can0 01 00 18 1500
dm-tool save can0 01 00

# 任意フレーム送信・ファイルキュー送信（Linux / Windows 共通）
dm-tool send can0 std 123 classic 2 00FF
dm-tool queue can0 frames.txt 2 100

# 以下は Linux のみ
# リンク管理（root 権限が必要）
sudo dm-tool link up can0 --bitrate 1000000
sudo dm-tool link up can0 --bitrate 1000000 --data-bitrate 5000000
sudo dm-tool link down can0
sudo dm-tool link add-vcan vcan0
sudo dm-tool link delete-vcan vcan0
sudo dm-tool link attach-slcan /dev/ttyACM0 slcan0 1000000
sudo dm-tool link detach-slcan slcan0

# 仮想リンク向け模擬モーター（shared / distinct / dm3520 / canopen / v0）
dm-tool simulate vcan0 dm3520

# アプリメニュー登録の追加・削除
dm-tool desktop install
dm-tool desktop uninstall
```

</details>

---

次のステップ: 公式 DMTool との対応範囲を確認する → **[公式 DMTool との機能対応](compatibility.md)**
