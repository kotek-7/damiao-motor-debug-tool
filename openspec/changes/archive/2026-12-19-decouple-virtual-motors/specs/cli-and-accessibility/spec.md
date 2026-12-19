# GUI・CLI の模擬接続

## MODIFIED Requirements

### Requirement: Linux 向け CAN 操作・模擬モーター・デスクトップ統合 CLI

システムは Linux 環境において、`interfaces`（リンク一覧と詳細）、`link`（起動・停止・タイミング・vcan・SLCAN）、`discover`、`read`、`write`（再読照合付き）、`save`、`send`、`queue`、`simulate`（模擬モーター起動）、および `gui` / `desktop`（メニュー登録管理）のサブコマンドを提供しなければならない（SHALL）。

#### Scenario: 模擬モーターを用いたオフラインおよび vcan 動作検証
- **WHEN** GUI で起動済み vcan とプリセットを選んで Simulator を起動するか、同じリンクで `dm-tool simulate <vcan> <profile>` を起動する
- **THEN** 選択したプロファイル（Shared / Distinct / Dm3520 / Canopen / V0）に応じて、従来レジスタ、V0 パラメータ、同定、校正、変調、周波数掃引、FW 更新、および CANopen ノードの応答を実機なしで再現する。GUI・CLI は通常の SocketCAN 接続を使い、別プロセスからも同じリンク上で機器を探索・観測できる

#### Scenario: 模擬リンクが利用できない

- **WHEN** GUI の Simulator 起動時に選択できる起動済み vcan がない
- **THEN** 起動に必要なリンクと Device manager での準備方法を示し、模擬機器を起動しない

#### Scenario: 既に起動しているプリセットへの接続

- **WHEN** CLI でプリセットを起動済みの vcan に GUI が通常のインターフェースとして接続する
- **THEN** GUI は既存の機器を探索でき、同じ機器を重複起動しない
