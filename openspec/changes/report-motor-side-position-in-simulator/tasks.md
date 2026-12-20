# Tasks

## 1. 物理モデルの位置をモーター側の角度にする（`dm-motor-sim`）

- [x] 1.1 `crates/dm-motor-sim/src/physics.rs` の `Params` に減速比を追加し（非正・非有限は `1`）、位置の状態をモーター側の角度（`Gr` × 出力軸の角度）で進めて `±PMAX` で折り返す。Position–velocity・CSP・PVT は位置誤差を出力軸の角度に直して追従し、MIT はモーター側の位置誤差で駆動トルクを計算する。減速比付きの位置変化率・位置指令の収束・フォールバックの単体テストを追加し、`cargo test -p dm-motor-sim` が通ることを確認する

## 2. `Axis` への接続

- [x] 2.1 `crates/dm-motor-sim/src/axis.rs` で RID 20（`Gr`）の初期値を `1.0` にして `Params` へ渡し、`Gr = 19.2032` のモーターで CAN フィードバックの位置変化率が速度の `Gr` 倍になること、MIT の位置指令がモーター側の角度として収束すること、ゼロ点保存で位置が `0` になることを確かめるテストを追加して、`cargo test -p dm-motor-sim -p dm-tool --all-features` が通ることを確認する

## 3. 仕様・文書の同期と全体検証

- [x] 3.1 `openspec/specs/motor-simulator-physics/spec.md` の Purpose と `docs/guide/getting-started.md` のシミュレーター説明をモーター側の位置に合わせる
- [x] 3.2 `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`、`cargo test --locked --workspace --all-features`、`openspec validate --all` を実行し、すべて通ることを確認する
