# Tasks

## 1. 純粋物理・制御・熱モデルの実装（`dm-motor-sim`）

- [x] 1.1 `crates/dm-motor-sim/src/physics.rs` を作成し、1 軸運動方程式（慣性 `Inertia`・粘性 `Damp`）、固定 1 ms サブステップの半陰的積分、`[-PMAX, +PMAX]` 位置折り返し（`wrap_position`）、簡易熱モデル（MOS/巻線温度）、および異常・非有限レジスタ値の安全フォールバックを実装し、決定論的 `dt` による単体テスト（惰性減速・折り返し・発熱と冷却・長時間/高ゲイン安定性・異常値ガード）が `cargo test -p dm-motor-sim` で通過することを確認する
- [x] 1.2 `physics.rs` に 7 制御モード（MIT・Position–velocity・CSP・PVT・Velocity・CSV・CST）の制御則（速度ランプ・位置/速度 PI・PVT 電流比率トルク制限・モード切替時の指令/積分器クリア・ゼロ点リセット）を実装し、各モードの動的収束・制限・レジスタ書換反映を検証する単体テストが `cargo test -p dm-motor-sim` で通過することを確認する

## 2. `Axis`・`Bus`・プリセットへの統合と実機準拠 FB 化

- [x] 2.1 `crates/dm-motor-sim/src/axis.rs` と `crates/dm-motor-sim/src/lib.rs` を新 `physics.rs` へ接続し、レジスタ初期値（`Damp`・`Inertia`・`ACC`・`DEC`・`MAX_SPD`・`KP_ASR`・`KI_ASR`・`KP_APR`・`KI_APR`）とレジスタ連動・出力軸基準 FB（位置折り返し・無効時の惰性実速度・実発生トルク・熱モデル温度）・`CTRL_MODE` 書込クリア・`0xFE` ゼロ点保存を統合し、`cargo test -p dm-motor-sim` で既存および新規 CAN フレーム往復テストがすべて通過することを確認する
- [x] 2.2 `crates/dm-motor-sim/src/bus.rs` の `Device::tick(now)` でモーターの物理時間を進めるようにし（`Device::due()` は `None` を維持）、`crates/dm-tool/src/simulator.rs` の全プロファイル初期値（`Dm3520` の `MAX_SPD` 含む）を出力軸基準で整合させたうえで、`cargo test -p dm-motor-sim -p dm-tool --all-features` が通過することを確認する

## 3. 統合検証とドキュメント同期

- [x] 3.1 `docs/guide/getting-started.md` や `docs/guide/drive-and-registers.md` 等のシミュレーター記述が新しい物理ダイナミクス・FB 仕様と矛盾しないことを確認・必要箇所を同期する
- [x] 3.2 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo clippy --workspace --all-targets --no-default-features -- -D warnings`、`cargo test --workspace --all-features`、および `bash scripts/test-orca.sh` を実行し、全チェック・全テストが通ることを確認する
