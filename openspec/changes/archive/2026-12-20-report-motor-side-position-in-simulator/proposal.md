# Proposal

## Why

実機の DM3520-1EC（減速比 `Gr` 19.2032）では、フィードバックの位置はモーター側（減速前）の軸の角度で、速度は出力軸の値である（`docs/protocol/can-protocol.md`）。そのため位置の変化率は速度の約 `Gr` 倍になる。現在の仮想モーターは位置を出力軸の角度で返し、位置指令も出力軸の角度として解釈しているため、実機と食い違っている。`motor-simulator-physics` の仕様も「出力軸基準で実機仕様と一致する」と記述しており、実機の観測結果と矛盾する。

## What Changes

- 仮想モーターのフィードバック位置を、実機と同じくモーター側の角度（出力軸の角度 × `Gr`）にする。速度・トルクは出力軸の値のまま変えない。
- 位置の指令（MIT・Position–velocity・CSP・PVT）を、実機と同じくモーター側の角度として受け取る。
- 減速比は各モーターの `Gr`（RID 20）の値を使う。`Gr` が `0`・負・非有限のときは `1` とみなす。プリセットのモーターは `Gr` の初期値を `1`（`Dm3520` は従来どおり `19.2032`）とする。
- `±PMAX` の折り返しと `Set zero position`（`0xFE`）は、フィードバック位置と同じモーター側の角度を基準にする。
- `motor-simulator-physics` の仕様、単体テスト、シミュレーターの説明文書をこれに合わせる。

### Out of Scope

- GUI・CLI での `Gr` による位置の換算（ツールはプロトコルの値をそのまま扱う）
- `dm-motor` のプロトコル codec の変更
- 模擬モーターの起動方法・プリセット構成（vcan リンクとの関係）の変更
- 慣性・粘性・熱モデル・速度系モード（Velocity・CSV・CST）の制御則の変更

## Capabilities

### New Capabilities

<!-- なし -->

### Modified Capabilities

- `motor-simulator-physics`: フィードバック位置と位置指令をモーター側の角度（出力軸の角度 × `Gr`）とし、`±PMAX` の折り返しとゼロ点保存の基準をそろえる。

## Impact

- **対象クレート**: `crates/dm-motor-sim/`（`physics.rs`・`axis.rs`）。`crates/dm-tool/src/simulator.rs` のプリセットは変更しない。
- **テスト**: `dm-motor-sim` の物理・CAN フレーム往復テストに減速比付きの検証を追加する。`dm-tool` の既存テストは `Gr = 1` のプリセットでは挙動が変わらない。
- **ドキュメント**: `docs/guide/getting-started.md` のシミュレーター説明と `motor-simulator-physics` の Purpose。
