# オフライン試験

## 仮想CANでの別プロセス試験

Linux、iproute2、起動済みの専用vcanリンク2本を使用する。以下では `vcanA` がMTU 72（Classic/FD）、`vcanB` がMTU 16（Classic）。リンク名は環境に合わせて指定する。試験はカーネルが報告するリンク種別を検査する。

```sh
export DM_VCAN_A=vcanA DM_VCAN_B=vcanB
cargo test --locked -p can --test vcan -- --ignored --exact two_channel_round_trip
cargo test --locked -p dm-tool --test vcan -- --ignored --exact separate_motor_process_and_isolated_reader
```

1本目の試験では別プロセスがRTR要求を受け、拡張IDの64バイトFDフレームをBRS付きで返す。送信エコー、別プロセスの応答、もう一方のチャネルの無受信とClassicフレームを検査する。2本目では模擬モーターのプロセスを起動し、対象2台の読出、1台のI_BW変更・再読、他方の設定保持、誤ったID・RID・チャネルのタイムアウトを検査する。

GUI単体の任意試験では、CAN devicesの一覧でSimulatorを選択できる。一意なフィードバックが必要な場合はSeparate simulated master IDsを選び、Connect → Discover → ESC 011 · Master 003の順に操作する。GUIと同じワーカーを画面なしで試す場合は、まず別端末で模擬モーターを起動する。

```sh
cargo run --locked -p dm-tool -- simulate-vcan vcanA
```

```sh
DM_VCAN_A=vcanA cargo test --locked -p dm-tool --features gui --bin dm-tool -- --ignored --exact gui::worker::vcan_gui_worker_discovers_and_reads_both_motors
```

## 確認した範囲

| 工程 | 試験と結果 |
|---|---|
| 1 通信・codec | LinuxゲストのvcanでClassic/FDのソケット、送受信の絶対期限、2チャネルの分離を確認。リンクをDOWNにすると通信プロセスが切断を報告し、UP後の新規プロセスで再び往復した。 |
| 2 探索・設定 | 模擬モーターをID 0～127のRID 35要求で探索。Master ID、ESC ID、操作、RIDの照合、受信欠落、遅延、送信エコー、前回から残った重複応答を試験した。書込先のESC IDに相反する応答がある場合はI_BWを変更しない。 |
| 3 画面試作 | Xvfb上のネイティブGUIをTabとEnterで操作し、AT-SPIツリー上の対象、読出値、接続状態を確認。200%表示・幅650ピクセルで接続、探索、対象選択、I_BW変更、再読、切断まで確認した。音声出力と状態別の測定結果は下記。 |
| 4 基本統合 | I_BWは現在値の取得、書込応答の4バイト一致、別要求での再読一致を順に確認。未応答・不正な現値・エコー不一致・再読不一致を区別する。履歴通知の512件が埋まっても読出が完了し、欠落数が増えることを模擬試験した。 |

従来CANにはトランザクション番号がない。タイムアウト後は、同じ組の返信をその接続中の成功判定に使わない。速度モードを再読できた対象への明示的な無効化は2回送信し、状態が照合できない場合は未確認と報告する。新しい要求の送信後に到着した、以前の成功応答と同一内容の複製は、電文だけでは区別できない。探索でも、同じESC IDとMaster IDを使う2台から同一の応答が返る場合、物理台数は判定できない。

## 一括設定・速度指令・波形

| 対象 | オフラインで確認した内容 |
|---|---|
| 一括設定 | 従来方式のRID 0～36、39、40を順番に読んだ。模擬機は39、40に無応答。無応答と非有限値を区別し、不正値は元の4バイトを保持する。RID 24～28の書込は対象と範囲を確認し、書込エコーと再読を照合する。失敗・取消後の未実行行はスキップとして残る。 |
| 周期送信 | 状態要求と速度モードを試験した。対象の重複、モード不一致、無効状態、非有限値、VMAX超過を拒否する。回数・間隔の変更、停止、再接続後の送信ゼロを確認した。無効化では1回目の返信を待たず10 ms以上あけて2回送り、状態未確認を成功として扱わない。 |
| 波形 | 一意に識別した受信フレームから5系列・状態を記録し、直近4096サンプルを保持する。位置・速度・トルクの生値、対象の有効なPMAX/VMAX/TMAXを読んだ後の物理値、2点間の傾き、時間差ゼロ、CSVの既存ファイル保護を検査した。物理値が不明なCSV欄は空欄。 |
| 履歴 | 10万件を越えた際の先頭破棄、選択行とフィルターの整合、RTRのDLCと実データ長、FD/BRS、CSVエスケープを検証した。選択列をXLSXへ保存し、独立した読取ライブラリで行順、先頭ゼロ、式として扱わない文字列を確認した。512件の通知キューでの欠落と保持上限での破棄は別計数。切断時はワーカー終了後に残った記録も回収する。時刻はアプリの単調時計に基づく。 |
| 任意フレーム・キュー | 標準・拡張ID、Classic/RTR、FD 12・48・64バイト、BRS、末尾ゼロ埋めを検証した。3行×2回の受信順を別プロセスで確認。Classic専用リンクへの混在キューで1行目だけ送られる問題を再現し、全行の能力チェックで送信0件に修正した。ゲスト内のリンクDOWNで中断し、UP後は明示した新しいキューだけ送信した。GUIワーカーでも一時停止・再開行・停止・再接続を検査した。 |
| リンク情報 | `dm-tool interfaces --details` は列挙時のリンク種別、FD/BRS、調停・データ相速度を表示する。カーネルが速度を返さない場合は `unknown`。GUIで選んだリンクのifindexが変わった場合、vcanワーカーは送信前に接続を終了する。 |

別プロセスのキュー・単発試験は、上記の専用vcan 2本を指定して実行する。模擬モーターを起動する前に実行する。

```sh
cargo test --locked -p dm-tool --test vcan -- --ignored --exact raw_cli_submits_one_padded_frame
cargo test --locked -p dm-tool --test vcan -- --ignored --exact queue_validates_before_send_and_preserves_order
```

速度指令までのGUIワーカー試験は、別端末で `dm-tool simulate-vcan vcanA --distinct-masters` を起動してから実行する。

```sh
DM_VCAN_A=vcanA cargo test --locked -p dm-tool --features gui --bin dm-tool -- --ignored --exact gui::worker::vcan_batch_and_periodic_velocity
```

## キーボード・音声・コントラスト

Linuxの独立したXvfb、D-Bus、Speech Dispatcher、eSpeak NGで試験した。Orca 50.3（AT-SPI2 2.60.4）が、探索対象、書込前後の値、一括読出37件成功・2件失敗、書込2件成功、周期終了、有効・無効状態、明示切断を発話キューへ送った。幅650ピクセル・200%で、TabとEnterによる一括編集、速度指令、波形の前後移動、無効化と切断を確認した。合成音声のPCM出力も記録した。利用者による聞き取りや実機抜去時の読み上げは未評価。

```sh
bash scripts/test-orca.sh
cargo test --locked -p dm-tool --features gui text_boundaries -- --nocapture
```

音声試験にはXvfb、xauth、xwininfo、libXtst、Orca、PythonのPyGObjectとAT-SPI、Speech DispatcherのALSA出力とeSpeak NGが必要。スクリプトは一時ディレクトリに試験用の設定・ログ・音声を保存する。コントラスト比はテーマの指定色を背景に合成し、相対輝度から算出した。

| 状態 | 文字 | 操作境界 |
|---|---:|---:|
| 通常 | 11.35 | 7.14 |
| ホバー | 9.39 | 5.91 |
| フォーカス・押下 | 8.19 | 9.31 |
| 無効 | 8.01 | 5.22 |
| 処理中 | 14.61 | 9.19 |
| 警告 | 12.11 | 9.19 |
| 異常 | 9.75 | 9.19 |

表示倍率と波形点数はDisplay and aboutから明示的に保存できる。設定破損時の既定値、再接続後の表示設定保持、送信状態を復元しないことを検査した。

全機能ビルドの通常試験39件とfmt・Clippy（警告をエラー化）・buildが成功した。専用環境を要する7件は通常実行から除外し、QEMUゲスト内で別プロセス用の補助テストを含めて実行した。ホスト側のCAN設定は変更していない。

## Linux 配布物の導入試験

v0.1.0 の公開ファイルを匿名で取得し、Ubuntu 24.04 の apt、Fedora 44 の dnf、mise、Cargo の Git タグ指定、tar.gz の各経路で起動を確認した。共通のフィードバックフレームを読むと、MOS 温度は 42 °C、巻線温度は 53 °C になった。apt・dnf・mise・Cargo では削除操作も実行した。

deb・rpm・tar.gz は SHA256SUMS と一致した。Ubuntu では deb が宣言する依存ライブラリを導入し、Xvfb 上で GUI ウィンドウが開くことを確認した。[試験ログ](https://github.com/kotek-7/damiao-motor-debug-tool/actions/runs/49782933270) · [導入方法](installation.md)

## 残る受入条件

- 実機が必要な項目は、実バスの速度・FD/BRS・バス占有率、速度指令の周期許容差、負荷下の駆動・停止・温度、再給電後の設定保持、FW別の応答方式。
- 公式版との比較が必要な項目は、版付きTXTプリセット、キュー初期例の対象ID、任意送信の増分終端、波形の保存書式と時間差ゼロ時の表示。現行のCSVは本ツールの書式。
- 実画面のドラッグ選択の座標精度、言語切替、実際の描画ピクセル全体のコントラストと人による音声評価は未完了。
- OSリンクの変更やSLCAN割当には操作単位の認可設計、Windowsの受入にはSDK・基板と配布条件の確認が残る。[工程と完了判定](implementation-plan.md)
