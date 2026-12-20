# 模擬モーターを接続済み vcan リンクの機器として扱う

## Why

現在の GUI は接続先の並びに `vcan0` などのリンクと **Simulator** を同列に表示し、Simulator を選ぶと仮想リンクの選択がもう一度表示される。Simulator で Connect すると模擬モーターを起動してから接続するため、実機（リンクを起動して接続し、モーターの電源を入れて探索する）と操作の順番が異なる。

## What Changes

- 接続先の並びから **Simulator** を外し、vcan リンクは他のリンクと同じく 1 か所だけに表示する。
- 接続済みの vcan リンクの行にだけ、プリセット選択と「模擬モーターを起動 / 停止」の操作を表示する。模擬モーターはリンクに付く機器として扱い、起動・停止・プリセット切替で接続を切らない。
- 模擬モーターは通常の Discover で探索する。CLI の `dm-tool simulate` で起動済みのリンクでは起動操作を省いて探索でき、GUI は機器を重複起動しない。
- README、初回接続ガイド、互換性一覧、配布マニュアル、Orca 読み上げ試験、既存の GUI 試験を新しい手順に合わせる。

## Out of Scope

- 模擬モーターの物理モデル・プロトコル応答・プリセット構成の変更。
- `dm-tool simulate` の引数や出力の変更。
- vcan の作成・削除・起動・停止（既存の Device manager を使う）。

## Capabilities

### Modified Capabilities

- `cli-and-accessibility` — GUI で模擬モーターを起動する手順と、接続済み vcan リンクでの起動・停止。

## Impact

dm-tool の GUI 接続処理（接続先の選択、チャネル行、模擬モーターの子プロセス管理）、GUI 試験、Orca 読み上げ試験、README・`docs/guide/getting-started.md`・`docs/guide/compatibility.md`・`docs/contributing/architecture.md`・`packaging/manual.md.in` に影響する。
