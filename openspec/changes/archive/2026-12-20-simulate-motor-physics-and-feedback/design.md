# Design

## Context

`proposal.md` に示した通り、現行の `dm-motor-sim::Axis` は位置を `position += velocity * dt` で単純積分するだけで物理ダイナミクスを持たず、送信時に `position.clamp(-PMAX, PMAX)` しているため連続回転で `±12.5` rad に張り付く。また温度も `30 + (n % 12)` のダミー値であり、無効化時は即座に `velocity = 0` へ落ちる。

クレート構成上の前提として、`dm-motor-sim` は `can` と `dm-motor` のみに依存し、GUI や SocketCAN イベントループから独立している。`Bus` は `deliver(&frame)` と `tick(now)` を持ち、`serve_loop`（vcan プロセス）と `Loopback`（インメモリ試験）の双方から駆動される。

## Goals / Non-Goals

**Goals:**
- 1 軸剛体モデル（慣性 $J$・粘性 $b$）・7 制御モード・簡易熱モデルを純粋な計算モジュールとして `dm-motor-sim` 内に分離し、決定論的な `dt` 駆動テストと実時間駆動の両方を安定に支える。
- `[-PMAX, +PMAX]` の連続折り返し、無効化中の惰性減速と実速度返却、実発生トルク、周囲温度ベースの熱モデル、モード切替時の指令クリアにより、DAMIAO 実機と同等の FB 仕様を実現する。
- 既存の `dm-motor-sim`・`dm-tool` 単体試験および `scripts/test-orca.py` との完全互換を維持する。

**Non-Goals:**
- 障害状態（過温・過電流・低電圧・過負荷・`TIMEOUT` トリップ）および `Clear error` 状態遷移の模擬（状態コードは `0` / `1` のみ）。
- 電磁界や PWM 電流ループの高周波シミュレーション（1 ms サブステップの剛体機械＋簡易熱モデルで十分な忠実度と性能を両立する）。
- `dm-motor` のプロトコル codec・GUI の操作仕様変更。

## Decisions

### 1. 純粋物理モジュール `crates/dm-motor-sim/src/physics.rs` の分離

**選択**: `Axis` から運動方程式・制御器・熱モデル・位置折り返しを独立モジュール `physics.rs` へ切り出す。`physics.rs` は `Instant` を持たず `step(dt: f32, enabled: bool, params: &Params)` で状態を進める純粋な状態構造体とする。

**理由**:
- `Axis`（すでに 1100 行超で V0 保守・従来更新・レジスタ処理を担当）の肥大化を防ぎ、ドメイン関心事を明確に分離できる。
- `Instant::now()` に依存せず任意の `dt`（1 ms〜数秒）を直接与えて厳密な単体テスト（収束性、折り返し、惰性減速、熱時定数、異常値ガード）を書ける。

**検討した代替案**:
- `axis.rs` 内にそのまま実装する案 → ファイルがさらに肥大化し、時間依存のため単体テストが不安定・低速になるため不採用とした。

### 2. 固定サブステップ積分と半陰的ダンピングによる無条件安定化

**選択**: 1 回の時間進行で経過時間 `dt` を上限 `0.25 s` にクランプしたうえで、最大 `1 ms`（`0.001 s`）のサブステップへ分割して積分する。各サブステップで駆動トルク $\tau_{\text{motor}}$ を算出し、`[-TMAX, +TMAX]`（PVT ではさらに `current_fraction * TMAX`）で制限する。

MIT モードで高 $K_d$ や低 $J$ が与えられた場合でも数値振動・発散しないよう、速度更新には粘性 $b$（および MIT の有効ダンピング）を陰的に扱う安定化更新を用いる：

- 通常トルク駆動（Velocity/PositionVelocity/CSP/CSV/CST/PVT/無効化）:
  $$v_{k+1} = \frac{v_k + \frac{\tau_{\text{motor}}}{J} \Delta t}{1 + \frac{b}{J} \Delta t}$$
- MIT モード（$\tau_{\text{cmd}} = K_p \cdot \text{err}_p + K_d (v_{\text{ref}} - v_k) + \tau_{\text{ff}}$ をクランプ後、非飽和領域で $K_d$ を陰的減衰に織り込むことで $K_d \Delta t / J > 1$ でも発散を完全に防止）:
  - まず $\tau_{\text{raw}} = K_p (p_{\text{ref}} - p_k) + K_d (v_{\text{ref}} - v_k) + \tau_{\text{ff}}$ を評価し、飽和していれば $\tau_{\text{motor}} = \text{clamp}(\tau_{\text{raw}}, -T_{\max}, T_{\max})$ で上記通常更新を行う。
  - 非飽和であれば $v_{k+1} = \frac{v_k + \frac{K_p(p_{\text{ref}} - p_k) + K_d v_{\text{ref}} + \tau_{\text{ff}}}{J}\Delta t}{1 + \frac{b + K_d}{J}\Delta t}$ とし、実効トルク $\tau_{\text{motor}} = \text{clamp}(J \frac{v_{k+1} - v_k}{\Delta t} + b v_{k+1}, -T_{\max}, T_{\max})$ を記録する。
- 位置更新: $p_{k+1} = \text{wrap}(p_k + v_{k+1} \Delta t, P_{\max})$

**理由**:
- ユーザーが GUI から極端な `Kp = 500`・`Kd = 5` や低い `Inertia` を入れても、1 ms 固定サブステップ＋半陰的ダンピングにより絶対に `NaN` や爆発的振動へ陥らない。
- 同時に、正常領域では連続時間モデル $J \dot{v} + b v = \tau$ と高精度に一致する。

**検討した代替案**:
- 陽的オイラー法のみ → `Kd = 5, J = 0.002, dt = 0.01` で $K_d \Delta t / J = 25 \gg 2$ となり即座に発散するため不採用。
- RK4 → クランプ（非線形飽和）や高 $K_d$ でのスティッフ性に対しては依然としてステップ制限が厳しく、半陰的更新の方が堅牢で実装も簡潔。

### 3. 7 制御モードの制御則とレジスタ連動設計

`Axis` のレジスタ表から `Params` を毎ステップ組み立てる（不正値・非有限値・非正値には安全下限/既定値へフォールバック）。

| レジスタ（RID） | 既定値（`Axis::new`） | 物理・制御での役割 | 安全ガード |
|---|---:|---|---|
| `ACC` (4) / `DEC` (5) | `50.0` / `-50.0` rad/s² | 速度ランプの加速/減速上限 | `ACC`: 非正/非有限→既定値、`DEC`: 非負/非有限→既定値（絶対値を使用） |
| `MAX_SPD` (6) | `30.0` rad/s（`Dm3520`: `200.0`） | 速度指令の上限 | 非正/非有限→`VMAX` |
| `Damp` (11) | `0.005` N·m·s/rad | 粘性係数 $b$ | 負/非有限→`0.0` |
| `Inertia` (12) | `0.002` kg·m² | 慣性モーメント $J$ | `< 1e-4` または非有限→`1e-4` |
| `PMAX` (21) / `VMAX` (22) / `TMAX` (23) | `12.5` / `30.0` / `10.0` | 位置折り返し・FB/指令クランプ・トルク上限 | 非正/非有限→各既定値 |
| `KP_ASR` (25) / `KI_ASR` (26) | `0.5` / `2.0` | 速度ループ PI ゲイン | 負/非有限→`0.0` |
| `KP_APR` (27) / `KI_APR` (28) | `8.0` / `0.0` | 位置ループ PI ゲイン | 負/非有限→`0.0` |
| `KP_MAX` (39) / `KD_MAX` (40) | `0`（既定 `500`/`5`） | MIT モードの Kp/Kd 復号上限 | `<= 0` または非有限→`500.0`/`5.0` |

- **Velocity / CSV**: 目標速度を `±min(MAX_SPD, VMAX)` へ制限し、`ACC` / `|DEC|` で速度参照値 $v^*$ をランプ生成、速度 PI（$K_{p,\text{asr}}(v^* - v) + I_{\text{vel}}$、アンチワインドアップ付き）でトルクを算出。
- **Position–velocity / CSP / PVT**: 目標位置との誤差 $e_p = p_{\text{ref}} - p$ に対し、位置ループ（$K_{p,\text{apr}} e_p + I_{\text{pos}}$）および制動距離制約 $\sqrt{2 |d| |e_p|}$ で目標速度 $v^*$ を指令の速度上限・`MAX_SPD`・`VMAX` 内へ制限し、内側速度 PI ループへ渡す。これにより目標位置変更時に滑らかな台形速度プロファイルとトルクスパイクが自然に現れる。PVT ではトルク上限を `clamp(current_fraction, 0.0, 1.0) * TMAX` に追加制限する。
- **CST**: 指令トルクを `[-TMAX, +TMAX]` クランプしてそのまま駆動トルクとして適用。
- **MIT**: 上述の $\tau = K_p (p_{\text{ref}} - p) + K_d (v_{\text{ref}} - v) + \tau_{\text{ff}}$。
- **モード切替（RID 10 書込）**: 保持中の指令をクリアし、速度・位置の積分器および速度ランプを現在状態へ初期化（再設定）する。
- **ゼロ点保存（`0xFE`）**: 位置 $p = 0$ にリセットし、位置系モードの現在目標も不連続ジャンプを避けるためクリアする。

### 4. 位置折り返し（ラップアラウンド）とフィードバック仕様

- `wrap_position(pos: f32, pmax: f32) -> f32`:
  - `span = 2.0 * pmax`
  - `((pos + pmax).rem_euclid(span)) - pmax`（`pos == pmax` の境界のみ `+pmax` として扱い得るが、連続回転時は `[-pmax, pmax)` で折り返すため端の張り付きは完全に解消する）。
- `feedback()`:
  - 位置: `wrap_position(p, pmax)` を `[-pmax, +pmax]` → `0..=65535` へ線形量子化。
  - 速度: 実速度 `v`（無効化中の惰性速度を含む）を `[-vmax, +vmax]` → `0..=4095` へ量子化。
  - トルク: 有効時の実発生トルク（無効時は `0.0`）を `[-tmax, +tmax]` → `0..=4095` へ量子化。
  - 温度: 周囲温度 `25.0 °C` ベース、MOS・巻線の 1 次遅れ熱モデル：
    $$\frac{d T_{\text{mos}}}{dt} = \frac{k_{\text{mos}} \tau^2 - (T_{\text{mos}} - T_{\text{amb}})}{\tau_{\text{th,mos}}}, \quad \frac{d T_{\text{wnd}}}{dt} = \frac{k_{\text{wnd}} \tau^2 - (T_{\text{wnd}} - T_{\text{amb}})}{\tau_{\text{th,wnd}}}$$
    巻線の方が熱容量が大きくやや高めに推移する自然な係数（例: `T_amb = 25°C`, $\tau_{\text{th,mos}} = 12\text{ s}$, $\tau_{\text{th,wnd}} = 20\text{ s}$, 定格トルク 10 N·m で +25〜35°C 上昇する係数）とし、`0..=255` の `u8` へ丸める。

### 5. `Bus::tick(now)` との統合

- `Device::tick(&mut self, now: Instant)` の `Self::Motor(axis)` 分岐で `axis.tick(now)` を呼び出し、フレーム未到着時（無効化後の惰性減速や冷却など）も `serve_loop` の 50 ms 周期で物理状態を進行させる。
- `Device::due()` は `Motor` が自発フレームを出さないため引き続き `None` を返す（`Bus` の既存タイマー契約を壊さない）。

## Risks / Trade-offs

- **[Risk] 既存テスト（`worker::tests::drives_while_reading_registers` や `scripts/test-orca.py`）が即応モデルの応答速度を暗黙前提にして落ちる可能性** → 対策: `J = 0.002`、`KP_ASR = 0.5`、`ACC = 50` なら目標速度 `2 rad/s`（MIT `Kd = 1` や Velocity `2 rad/s`）は 40〜60 ms で立ち上がり、100 ms 走行する既存テストの `enabled.last().position > enabled[0].position` や `test-orca.py` の `KP_ASR = 4` 書換・周期運転を余裕で満たす。実装後に全単体試験と `scripts/test-orca.sh` で必ず確認する。
- **[Risk] `Position–velocity` で `±PMAX` 境界付近を跨ぐ目標位置を与えたときに遠回りする可能性** → 対策: 指令位置は `[-PMAX, +PMAX]` 内の絶対目標として与えられるため、通常の `p_ref - p` で最短ではなく直線的な絶対位置追従とし、実機同様に動作させる。
- **[Risk] 既存ドキュメント（`docs/guide/getting-started.md` 等）とシミュレーター挙動の表現ずれ** → 対策: 実装後にドキュメントを確認し、必要に応じて物理モデル対応を簡潔に反映する。

## Migration Plan

1. `crates/dm-motor-sim/src/physics.rs` を新設し、純粋な物理・制御・熱モデルと決定論的単体テストを実装する。
2. `crates/dm-motor-sim/src/axis.rs` と `bus.rs`、および `crates/dm-tool/src/simulator.rs` のプリセット初期値を新物理モデルへ接続する。
3. ワークスペース全体（`fmt` / `clippy` / `test` / `scripts/test-orca.sh`）を実行して既存テストとの互換性と新物理挙動を検証する。
