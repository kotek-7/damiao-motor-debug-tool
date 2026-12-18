# 開発環境とオフライン試験

Rustの版は [mise.toml](../mise.toml)、依存クレートは Cargo.lock に従う。Cリンカーとpkg-configを用意して、リポジトリのルートで実行する。

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked --workspace --all-features
```

## 仮想CANでの別プロセス試験

Linux、iproute2、起動済みの専用vcanリンク2本を使用する。以下では `vcanA` がMTU 72（Classic/FD）、`vcanB` がMTU 16（Classic）。リンク名は環境に合わせて指定する。試験はカーネルが報告するリンク種別を検査する。

```sh
export DM_VCAN_A=vcanA DM_VCAN_B=vcanB
cargo test --locked -p can --test vcan -- --ignored --exact two_channel_round_trip
cargo test --locked -p dm-tool --test vcan -- --ignored --exact separate_motor_process_and_isolated_reader
```

1本目の試験では別プロセスがRTR要求を受け、拡張IDの64バイトFDフレームをBRS付きで返す。送信エコー、別プロセスの応答、もう一方のチャネルの無受信とClassicフレームを検査する。2本目では模擬モーターのプロセスを起動し、対象2台の読出、1台のI_BW変更・再読、他方の設定保持、誤ったID・RID・チャネルのタイムアウトを検査する。

[ゲスト試験](../scripts/test-vcan-guest.sh)はQEMU内に2本のリンクを用意し、通信中のリンク切断と再接続、仮想リンクの作成と削除、擬似端末を使ったSLCANの割当・送受信・解除も検査する。カーネルとモジュールの指定は[CIの実行例](../.github/workflows/ci.yml)を参照。

## GUIと配布パッケージ

`bash scripts/test-orca.sh` は独立したXvfbとD-Busで、探索、失敗行への移動、設定の編集、運転、波形の確認と保存・読込、CANopenのEDS読込とPDO割当、切断、Referenceの表の行への移動をキーボード操作する。Orca、Speech Dispatcher、eSpeak NG、PythonのPyGObject・AT-SPI、xauth、xwininfo、libXtstを使用する。テーマの指定色と人が実際に見聞きする表示・音声は評価条件が異なる。

`bash packaging/build.sh dist/candidates` はdist、nFPM、cargo-aboutを使用する。`bash packaging/test-distribution.sh dist/candidates` はチェックサムを照合し、UbuntuとFedoraのコンテナでインストール、CLI復号、GUI起動、削除を試す。

波形CSVの `worker_elapsed_ns` は接続中にアプリがフレームを観測した単調時計の経過時間（ns）。モーター内部やCANコントローラーのタイムスタンプは使用しない。

## 通信試験の限界

従来CANにはトランザクション番号がない。要求を送る前に届いていた返信は成功判定に使わない。期限切れの要求への遅れた返信が、同じ内容の次の要求の後に届いた場合は、電文だけでは区別できない。有効化と無効化は10 ms間隔で2回送る。探索でも、同じESC IDとMaster IDを使う2台から同一の応答が返る場合、物理台数は判定できない。

## CSVの形式

波形と通信履歴のCSVは本ツール独自の列構成で、公式ツールの保存形式との互換性はない。

波形CSVは1行が1回の受信で、1つのモーターの値だけを持つ。

| 列 | 内容 |
|---|---|
| `worker_elapsed_ns` | 受信時刻（ns）。上の行より前の時刻は読み込めない |
| `esc_id`、`master_id`、`state` | 十進のID、状態コード |
| `position_raw`、`velocity_raw`、`torque_raw` | 換算前のコード（16 bit、12 bit、12 bit） |
| `mos_c`、`winding_c` | 温度（°C） |
| `position_rad`、`velocity_rad_s`、`torque_nm` | 物理値。上限値が分からない行は空 |
| `observation_interval_ns` | 前の行からの間隔。先頭行は空 |
| `pmax_rad`、`vmax_rad_s`、`tmax_nm` | 換算に使った PMAX、VMAX、TMAX。分からない行は空 |

開くときは換算前のコードと上限値から物理値を計算し直す。上限値の列がないファイルは換算前のコードで表示する。
