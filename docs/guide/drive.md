[Home](../../README.md) / Guide / 運転と波形

# 運転と波形

<img src="../images/gui-waveforms.png" width="800" alt="左に制御モードと指令値、右に位置・速度・トルクの波形が並ぶ Drive and waveforms タブ">

## モーターを動かす

1. **Mode** を選び、指令値を入力します。
2. <kbd>Start periodic transmission</kbd> で指令を送り始めます。
3. <kbd>Enable</kbd> でモーターを動かします。

指令値は運転中も変えられます。終えるときは <kbd>Stop periodic transmission</kbd>、<kbd>Disable</kbd> の順に押します。

## 制御モードを選ぶ

| モード | 動き |
|---|---|
| **MIT** | 位置・速度・トルクの指令を、ゲイン Kp・Kd で合成する |
| **Position–velocity** | 速度の上限を守って目標位置へ動く |
| **Velocity** | 目標速度で回る |
| **PVT** | 速度と電流の上限を守って目標位置へ動く |
| **CSP** / **CSV** / **CST** | 周期的に送る位置 / 速度 / トルクに追従する |

使えるモードは機種と FW で異なります。モーターが受け付けなかったモードは、選択できなくなります。

## 波形を測る

波形の上をドラッグすると、2 点間の時間差、変化量、傾きが出ます。クリックすると、その時点の値と受信フレームを確認できます。

モーターを動かさずに波形を見るには、**Send** を **Status request** に切り替えて周期送信します。FW 6620 など、応答しない版もあります。

## 波形を保存する

**Waveform file** で保存先を入力し、<kbd>Save samples</kbd> を押します。2 点を選んでいる間は、その区間だけを保存します。保存した波形は <kbd>Open waveform file</kbd> で開き、同じように測れます。

CSV の 1 行は、1 回のフィードバックです。

| 列 | 値 |
|---|---|
| `worker_elapsed_ns` | 受信時刻。接続からの経過時間（ns） |
| `esc_id`, `master_id`, `state` | ESC ID、Master ID、状態コード（十進） |
| `position_raw`, `velocity_raw`, `torque_raw` | 換算前の値 |
| `mos_c`, `winding_c` | MOS と巻線の温度（°C） |
| `position_rad`, `velocity_rad_s`, `torque_nm` | 換算後の値 |
| `observation_interval_ns` | 前の行からの時間（ns） |
| `pmax_rad`, `vmax_rad_s`, `tmax_nm` | 換算に使った `PMAX`・`VMAX`・`TMAX` |

`PMAX`・`VMAX`・`TMAX` を読み出していないモーターでは、換算後の値と上限の列が空になります。
