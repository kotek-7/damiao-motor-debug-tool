# オフライン試験

## 仮想CANでの別プロセス試験

Linux、iproute2、起動済みの専用vcanリンク2本を使用する。以下では `vcanA` がMTU 72（Classic/FD）、`vcanB` がMTU 16（Classic）。リンク名は環境に合わせて指定する。試験はカーネルが報告するリンク種別を検査する。

```sh
export DM_VCAN_A=vcanA DM_VCAN_B=vcanB
cargo test --locked -p can --test vcan -- --ignored --exact two_channel_round_trip
cargo test --locked -p dm-tool --test vcan -- --ignored --exact separate_motor_process_and_isolated_reader
```

1本目の試験では別プロセスがRTR要求を受け、拡張IDの64バイトFDフレームをBRS付きで返す。送信エコー、別プロセスの応答、もう一方のチャネルの無受信とClassicフレームを検査する。2本目では模擬モーターのプロセスを起動し、対象2台の読出、1台のI_BW変更・再読、他方の設定保持、誤ったID・RID・チャネルのタイムアウトを検査する。

GUIと同じワーカーを画面なしで試す場合は、まず別端末で模擬モーターを起動する。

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
| 3 画面試作 | Xvfb上のネイティブGUIをTabとEnterで操作し、AT-SPIツリー上の対象、読出値、接続状態を確認。200%表示・幅650ピクセルで接続、探索、対象選択、I_BW変更、再読、切断まで確認した。Orcaの音声による操作と全状態のコントラスト測定は未検証。 |
| 4 基本統合 | I_BWは現在値の取得、書込応答の4バイト一致、別要求での再読一致を順に確認。未応答・不正な現値・エコー不一致・再読不一致を区別する。履歴通知の512件が埋まっても読出が完了し、欠落数が増えることを模擬試験した。 |

従来CANにはトランザクション番号がない。タイムアウトした操作と同じ組の再送は、その接続中は受け付けない。新しい要求の送信後に到着した、以前の成功応答と同一内容の複製は、電文だけでは区別できない。探索でも、同じESC IDとMaster IDを使う2台から同一の応答が返る場合、物理台数は判定できない。

実機のビットタイミング、FD/BRS対応、モーター駆動、停止、再給電後の保存状態、機種・FWごとの方式判定は実機試験に残る。波形・周期送信・一括設定、OSリンク管理の開発状況は[工程表](implementation-plan.md)を参照。
