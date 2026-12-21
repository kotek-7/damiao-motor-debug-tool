[Home](../../README.md) / Guide / 運転と波形

# 運転と波形

<img src="../images/gui-waveforms.png" width="800" alt="左に制御モードと指令値、右に位置・速度・トルクの波形が並ぶ Drive and waveforms タブ">

## モーターを動かす

1. **Mode** で制御モードを選び、目標位置や目標速度などの指令値を入力します。
2. <kbd>Start periodic transmission</kbd> を押し、指令値を一定間隔でモーターに送信します。
3. <kbd>Enable</kbd> を押し、モーターの出力を有効にします。モーターは、受信した指令値に従って回転します。

送信中に指令値を変更すると、次の送信から新しい値になります。モーターを止めるときは、<kbd>Stop periodic transmission</kbd> で送信を止め、<kbd>Disable</kbd> で出力を無効にします。

## 制御モードを選ぶ

| モード | モーターの動作 |
|---|---|
| **MIT** | 目標位置との差に Kp、目標速度との差に Kd を掛け、指令トルクを足したトルクを出力する |
| **Position–velocity** | 指定した速度以下で、目標位置まで回転する |
| **Velocity** | 目標速度で回転する |
| **PVT** | 指定した速度と電流以下で、目標位置まで回転する |
| **CSP** | 一定間隔で受信する目標位置に追従する |
| **CSV** | 一定間隔で受信する目標速度に追従する |
| **CST** | 一定間隔で受信する目標トルクに追従する |

対応する制御モードは、モーターの機種とファームウェアによって異なります。モーターが切り替えを拒否した制御モードは、選択できなくなります。

## 波形を測る

グラフ上をドラッグすると、始点と終点の時間差と、その間の位置・速度・トルクの変化量と傾きが表示されます。グラフをクリックすると、その時刻の測定値と、受信した CAN フレームが表示されます。

指令値を送らずにモーターの位置や速度をグラフに表示するには、**Send** で **Status request** を選び、<kbd>Start periodic transmission</kbd> を押します。ファームウェア 6620 など、この要求に応答しないモーターもあります。

## 波形を保存する

**Waveform file** を開いて **CSV path** に保存先のパスを入力し、<kbd>Save samples</kbd> を押します。グラフ上で 2 点を選んでいる場合は、その 2 点の間の測定値だけを保存します。

保存した CSV ファイルのパスを入力して <kbd>Open waveform file</kbd> を押すと、保存した波形がグラフに表示されます。

CSV ファイルには、モーターからフィードバックを 1 回受信するごとに 1 行を記録します。

| 列 | 内容 |
|---|---|
| `worker_elapsed_ns` | 接続を開始してからフィードバックを受信するまでの時間（ns） |
| `esc_id`, `master_id`, `state` | ESC ID、Master ID、状態コード（十進） |
| `position_raw`, `velocity_raw`, `torque_raw` | フィードバックに含まれる、物理量に換算する前の整数値 |
| `mos_c`, `winding_c` | MOSFET と巻線の温度（°C） |
| `position_rad`, `velocity_rad_s`, `torque_nm` | 物理量に換算した位置（rad）、速度（rad/s）、トルク（N·m） |
| `observation_interval_ns` | 直前の行との受信時刻の差（ns） |
| `pmax_rad`, `vmax_rad_s`, `tmax_nm` | 物理量への換算に使ったレジスタ `PMAX`・`VMAX`・`TMAX` の値 |

モーターの `PMAX`・`VMAX`・`TMAX` を読み出していない場合、`position_rad`・`velocity_rad_s`・`torque_nm` とこの 3 つの値の列は空になります。
