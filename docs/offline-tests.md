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

[ゲスト試験](../scripts/test-vcan-guest.sh)はQEMU内に2本のリンクを用意し、通信中のリンク切断と再接続も検査する。カーネルとモジュールの指定は[CIの実行例](../.github/workflows/ci.yml)を参照。

## GUIと配布パッケージ

`bash scripts/test-orca.sh` は独立したXvfbとD-Busで、探索、失敗行からの復帰、編集、波形、切断をキーボード操作する。Orca、Speech Dispatcher、eSpeak NG、PythonのPyGObject・AT-SPI、xauth、xwininfo、libXtstを使用する。テーマの指定色と人が実際に見聞きする表示・音声は評価条件が異なる。

`bash packaging/build.sh dist/candidates` はdist、nFPM、cargo-aboutを使用する。`bash packaging/test-distribution.sh dist/candidates` はチェックサムを照合し、UbuntuとFedoraのコンテナでインストール、CLI復号、GUI起動、削除を試す。

波形CSVの `worker_elapsed_ns` は接続中にアプリがフレームを観測した単調時計の経過時間（ns）。モーター内部やCANコントローラーのタイムスタンプは使用しない。

## 通信試験の限界

従来CANにはトランザクション番号がない。タイムアウト後は、同じ組の返信をその接続中の成功判定に使わない。速度モードを再読できた対象への明示的な無効化は2回送信し、状態が照合できない場合は未確認と報告する。新しい要求の送信後に到着した、以前の成功応答と同一内容の複製は、電文だけでは区別できない。探索でも、同じESC IDとMaster IDを使う2台から同一の応答が返る場合、物理台数は判定できない。

## 試験の対象外

- 実バスの速度・FD/BRS、速度指令の周期精度、負荷下の駆動・停止・温度、再給電後の設定保持、FWごとの応答方式。確認には実機が必要。
- ドラッグ選択の座標精度、描画後の画面全体のコントラスト、人が聞いたときの読み上げの分かりやすさ。

波形と通信履歴のCSVは本ツール独自の列構成で、公式ツールの保存形式との互換性はない。未対応の機能は[設計と対応範囲](design.md#未対応の機能と受入条件)を参照。
