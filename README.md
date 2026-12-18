<div align="center">

<img src="crates/dm-tool/assets/icon.svg" width="96" alt="">

# DAMIAO Motor Debug Tool

DAMIAOモーターの設定、運転、CANの解析を1つの画面で

[![Release](https://img.shields.io/github/v/release/kotek-7/damiao-motor-debug-tool?label=release&color=4f7fc4)](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) [![CI](https://img.shields.io/github/actions/workflow/status/kotek-7/damiao-motor-debug-tool/ci.yml?branch=main&label=CI)](https://github.com/kotek-7/damiao-motor-debug-tool/actions/workflows/ci.yml) [![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-a5c249?logo=linux&logoColor=white)](docs/installation.md) [![MIT](https://img.shields.io/github/license/kotek-7/damiao-motor-debug-tool?color=8795a1)](LICENSE)

[インストール](#インストール) · [使い方](#使い方) · [ログを復号する](#ログを復号する) · [資料](#資料)

<img src="docs/images/gui-waveforms.png" width="820" alt="位置速度モードで目標位置を切り替えたときの位置、速度、トルクの波形。左に指令値の入力欄が並ぶ">

</div>

## インストール

アプリのメニューに **DAMIAO Motor Debug Tool** が追加されます。

**Ubuntu 24.04**

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
sudo apt update && sudo apt install dm-tool
```

<details>
<summary><b>Fedora 44</b></summary>

```sh
url=$(curl -fsSL https://api.github.com/repos/kotek-7/damiao-motor-debug-tool/releases/latest | grep -o 'https://[^"]*\.rpm')
curl -fLO "$url" && sudo dnf install "./${url##*/}"
```

</details>

<details>
<summary><b>mise</b></summary>

```sh
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@latest'
```

</details>

[Cargo・tar.gz、チェックサムの照合、更新と削除](docs/installation.md)

## 使い方

メニューから起動するか、`dm-tool gui` を実行します。

1. 変換基板をつなぎ、**Device manager** でモーターと同じ速度を選んで <kbd>Start at</kbd> を押します。SLCANの基板は **Attach SLCAN adapter** で割り当てます。リンクがすでに起動していれば不要です。
2. 画面の左上でリンクを選び、<kbd>Connect</kbd> → <kbd>Discover</kbd> を押すと、見つかったモーターの設定が読み出されます。

モーターは **ESC · Master** の組で表示されます。ESCはモーターのCAN ID、Masterは応答に使われるCAN IDです。その下には、モーターが応答した通信方式（従来方式またはV0）とファームウェアの版が出ます。

別のリンクも同時に使うときは <kbd>＋</kbd> から同じように接続します。リンクごとに送受信が独立し、モーターはリンク名を付けて `can1 · ESC 001 · Master 000` のように区別されます。操作の対象は、選んだモーターかリンク名のボタンで切り替えます。

### リンクが切れたとき

基板を抜いたり、外部でリンクを止めたりすると、そのリンクの周期送信とキューは止まり、モーターの状態は分からないと表示されます。同じ名前のリンクが戻ると（USBの基板は同じ基板のときだけ）自動で接続し直します。運転や送信は再開しないので、<kbd>Discover</kbd> から操作し直してください。ほかのリンクの送受信は続きます。

### 動かして波形を見る

**Drive and waveforms** で指令値を決め、<kbd>Start periodic transmission</kbd> → <kbd>Enable</kbd> の順に押すとモーターが動きます。送信中に変えた値はすぐに反映されます。<kbd>Disable</kbd> で力が抜けます。

位置・速度・トルク・温度は、指令への応答から波形になります。点を選べばその時刻の値と元の受信データが、2点を選べば時間差・変化量・傾きが分かります。

波形は **Waveform file** でCSVに保存し（2点を選んでいればその間だけ）、<kbd>Open waveform file</kbd> で開き直して同じように調べられます。開いた波形は橙色の線とファイル名で示され、<kbd>✕</kbd> で受信中の波形に戻ります。

| モード | 指令 |
|---|---|
| MIT | 位置、速度、トルク、Kp、Kd |
| Position–velocity / CSP | 位置、速度 |
| Velocity / CSV | 速度 |
| PVT | 位置、速度、電流の上限 |
| CST | トルク |

選べるモードはモーターの機種とファームウェアで決まります。モーターが切替を断ったモードは、次から選べなくなります。速度の単位は `rad/s` と `rpm` を切り替えられます。

### 設定を変える

<img src="docs/images/gui-registers.png" align="right" width="400" alt="設定の一覧。現在値の横に新しい値の入力欄が並ぶ">

**Registers** で **New value** に値を入れ、<kbd>Write and verify</kbd> を押します。1項目ごとに応答と再読値を照合し、一致した項目だけを完了と数えます。失敗した項目は理由とともに先頭へ並びます。V0のモーターでは **V0 parameters** でキー番号の範囲（例 `0-15`）を指定して読み書き・再読照合・保存・初期化もできます。

書き込んだ値は電源を切ると失われます。残すには、モーターを無効にして <kbd>Save to motor</kbd> を押します。

**Preset file** では設定を公式DMToolと同じTXT形式で保存し、別のモーターの入力欄へ読み込めます。CAN IDと通信速度も読み込むときは **Load CAN IDs and bit rate** を選びます。

<br clear="right">

### フレームの形式を確かめる

**Reference** には、選んだモードの指令のCAN IDとバイト配置、単位と範囲、フィードバックの配置と状態の意味、レジスタの型・範囲・読み書きの別が並びます。選択中のモーターがあれば、そのIDと読み出した上限値で示します。各行の先頭は <kbd>Tab</kbd> で移動でき、スクリーンリーダーは行全体を読み上げます。

### 要求に応答は返ったか

<img src="docs/images/gui-traffic.png" align="right" width="460" alt="送信要求、送信エコー、受信が時刻順に並ぶCAN通信の一覧">

**CAN traffic** には送受信したフレームが時刻順に並びます。

| 表示 | 意味 |
|---|---|
| `TX request` | 送信を要求した |
| `TX echo` | リンクへ送り出された |
| `RX` | 応答が届いた |

`TX echo` の後に `RX` がなければ、相手が応答していません。リンク、IDや方向で絞り込み、CSVかExcelに保存できます。

時刻はPCが受け取った時刻です。基板が受信時刻を付けるリンクでは **Device (s)** の列にその時刻が出て、**Order by device time** でリンクごとに受信順へ並べ替えられます。基板の時計はリンクごとに別なので、リンクをまたいでは比べられません。

画面の下には、リンクごとの毎秒の送受信数とバスの使用率、送信・送信失敗・受信の件数、画面の更新回数が出ます。<kbd>↺</kbd> で件数を0から数え直しても、履歴と運転は変わりません。

<br clear="right">

### 速度を細かく決める

**Device manager** の **Bit timing** に、ドライバが報告するクロックと、各値の範囲が出ます。速度とサンプル点を入れて <kbd>Enter</kbd> を押すか次の欄へ移ると、prescaler・各セグメント・SJWが計算されます。逆にセグメントを変えると速度とサンプル点が求まります。CAN FDではデータ相も同じように決めます。範囲外の値は理由を示し、適用しません。

**Start with this timing instead of the bit rate** を選ぶと、<kbd>Start with this timing</kbd> でリンクを止めて設定し、起動し直します。ドライバが対応しない、権限がない、止めた後に設定できなかった、のどれかで失敗したときは、その理由とリンクの状態を示します。

### 任意のフレームを送る

**Raw CAN queue** に並べたフレームを、決めた間隔と回数で順に送ります。

| 1巡ごとの変化 | 動き |
|---|---|
| **Increase ID each pass** | IDを指定の幅で増やし、終わりのIDを超えると元に戻る |
| **Write pass number into data** | データの先頭に、0から始まる巡回数を下位バイトから書く |

### CANopenのノードを操作する

**CANopen** で **Node ID** を選び、EDSのパスを入れて <kbd>Load EDS</kbd> を押すと、オブジェクト辞書が並びます。ノードが0x1021にEDSを持っていれば <kbd>Read EDS from node</kbd> でも開けます。項目を選ぶと、SDOのindex、sub-index、型が入ります。

| 画面 | できること |
|---|---|
| **SDO** | 型とバイト順を選んで読み書きする。5バイト以上は分割転送になる。<kbd>Read object</kbd> は選んだオブジェクトの全項目を読む |
| **Network** | ハートビートとブートアップから各ノードのNMT状態が分かる。1台または全台（node ID 0）へNMT指令を送り、任意のCOB-IDとDLCのフレームも送れる |
| **PDO mapping** | RPDO・TPDOの1～4に、辞書の項目をドラッグするか選んで <kbd>Add selected entry</kbd> で割り当てる。8バイトを超えると理由を示し、送信しない。<kbd>Apply to node</kbd> の後に読み直して順序と幅を照合する |
| **Motor** | 公式DMToolと同じく0x2002へ有効・無効・ゼロ点保存・エラー解除と指令値を書く。EDSが0x2002のsub 1～7を書込可能と定義しているときに使える |

ノードの中断はコードと意味で、1秒以内に応答がなければ中断を送ってタイムアウトとして示します。SDOの応答はCOB-IDで照合するので、同じリンクのモーターの応答とは混ざりません。

### 同定・校正・周波数掃引・ファームウェアの書換

**Maintenance** には、選んだモーターが応答した通信方式で使える操作だけが出ます。方式が決まらないモーターには何も行いません。周期送信中は保守操作を開始できません。モーターが回る操作は、既定で4桁の確認コードの入力を求めます（**Display** で切り替えられます）。

| 操作 | V0 | 従来方式 | 結果 |
|---|---|---|---|
| <kbd>Identify</kbd> | ○ | 機種選択（F12／6012、H6215） | V0は相抵抗・インダクタンス・磁束・粘性係数など10項目。従来方式の対応機種は要求フレームを送信 |
| <kbd>Identify then calibrate motor side</kbd> | ○ | — | 同定が成功したときだけ続けてモーター側を校正 |
| <kbd>Calibrate motor side</kbd> / <kbd>Calibrate output shaft</kbd> | ○ | F12／6012、H6215 | 実行中の角度誤差と完了後の補正表をグラフで示し、RMS・Peak-to-Peak・THDと高調波スペクトルを計算 |
| <kbd>Inspect output shaft table</kbd> / <kbd>Read motor table</kbd> | ○ | — | モーターを回さずに保存済みの補正表と係数を読み出して品質・高調波を解析 |
| <kbd>Modulate motor side</kbd> / <kbd>Modulate output shaft</kbd> | ○ | — | エンコーダ変調を実行し、完了結果と詳細を表示 |
| <kbd>Run frequency sweep</kbd> | ○ | — | 位置・電流・速度ループのボーデ線図（ゲイン・位相）、不採用点の理由別記号、−3 dB 帯域幅・余裕を表示し、CSVに保存 |
| <kbd>Write firmware</kbd> | ○ | ○ | 書き換えた後に読み直した版 |

同定・校正・変調・周波数掃引ではモーターが回ります。負荷を外してから始めてください。従来方式の通常・6216・3816はCANの校正・同定経路を持たないため、画面にUARTが必要である旨を示します。

ファームウェアは **Firmware file** にパスを入れて <kbd>Open</kbd> を押すと、大きさとイメージの版、プロジェクト名が出ます。先頭に `DMKJ`／`JKMD` がなければ警告しますが、受け付けるかどうかはモーター側が決めます。書換は進捗を示し、終わると版を読み直します。V0のモーターはブートローダーへ切り替えてから書き、従来方式のモーターは8 KiBずつ送ります。

<kbd>Cancel</kbd> や切断で止めたときは、成功とせず止まった段階を示します。書換を途中で止めたモーターは、ブートローダーだけが応答する状態になることがあります。もう一度書けば戻ります。

## ログを復号する

手元のログにある応答フレームは、CANにつながず1行で読めます。

```console
$ dm-tool feedback 002 1101234567892A35 011:002
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

引数は、受信したCAN ID、8バイトのデータ、モーターと応答のCAN IDの組です。データは次のように分かれます。

| `1` | `1` | `0123` | `456` | `789` | `2A` | `35` |
|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| 状態 | IDの下位 | 位置 | 速度 | トルク | パワー素子 | 巻線 |
| 1（有効） | 1 | 291 | 1110 | 1929 | **42 °C** | **53 °C** |

位置・速度・トルクはモーターごとの上限で換算する前の値です。

## 資料

| 知りたいこと | |
|---|---|
| フレームの形式とレジスタ | [CAN通信仕様](docs/can-protocol.md) · [フィールド一覧](docs/can-fields.md) |
| 使っているファームウェアの通信方式 | [ファームウェアの版とV0の対応](docs/firmware-history.md) |
| 公式DMToolとの違い | [機能対応表](docs/requirements.md) |
| ソースの構成とビルド・試験 | [設計](docs/design.md) · [開発環境](docs/offline-tests.md) |
