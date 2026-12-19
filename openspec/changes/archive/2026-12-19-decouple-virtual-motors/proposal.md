# 仮想モーターの独立と vcan 接続

## Why

現在の GUI は接続のたびにシミュレーターと全軸の状態を生成する。仮想モーターの寿命を GUI 接続から切り離し、同じバスを別のクライアントからも観測できるようにする。

## What Changes

- モーター1台の状態とプロトコル応答を独立した Rust crate に分離する。同一バス上で他のモーターを動かしたまま1台を起動・停止できる構造にする。
- GUI と CLI で既存の5プリセットを維持し、プリセットに属する機器を別プロセスから vcan に接続する。
- **BREAKING** GUI の Simulator 利用にも Linux の起動済み vcan が必要になる。リンクの作成には既存の Device manager を利用できる。
- 個別モーターの編集画面、個別起動用 CLI、物理モデルの変更は対象外とする。

## Capabilities

### New Capabilities

- `virtual-motors` — 同一バスに参加する仮想モーターごとの状態と稼働期間。

### Modified Capabilities

- `cli-and-accessibility` — GUI のプリセット接続と既存の simulate コマンドによる vcan 上の模擬運転。

## Impact

Rust ワークスペース、dm-tool の Simulator・GUI 接続処理・模擬機器を使うテスト、初回接続ガイドと配布マニュアルに影響する。既存の CAN フレーム型とモータープロトコルを共用する。
