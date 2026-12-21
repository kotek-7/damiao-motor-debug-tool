# Spec Delta

## ADDED Requirements

### Requirement: Windows 向け CAN 操作 CLI とプラットフォーム別コマンド境界

システムは Windows 環境においても、`interfaces`（`gs_usb` チャネル一覧と詳細）、`discover`、`read`、`write`（再読照合付き）、`save`、`send`、`queue`、および `gui` を提供しなければならない（SHALL）。CAN 接続を開く Windows サブコマンドは通信速度（既定 1 Mbps）・データ相速度・手動ビットタイミング指定オプションを受け付けなければならない（SHALL）。一方、`link`・`simulate`・`desktop` は Linux 限定とし、Windows では対象外として混在させてはならない（SHALL）。

#### Scenario: Windows CLI で通信速度を指定して接続操作を実行する
- **WHEN** Windows 環境で `dm-tool interfaces`・`discover`・`read`・`write`・`save`・`send`・`queue` を実行し、必要に応じて `--bitrate`・`--data-bitrate`・`--timing`・`--data-timing` を指定する
- **THEN** 省略時は 1 Mbps（Classic CAN）で、指定時は検証済み速度・ビットタイミングで対象 `gs_usb` チャネルを開いて操作を実行し、範囲外指定は通信開始前に非ゼロ終了コードで拒否する

#### Scenario: Windows でのヘルプと Linux 限定コマンドの境界
- **WHEN** Windows 環境で `dm-tool --help` を実行する
- **THEN** オフライン復号コマンド、`gui`、および `interfaces`・`discover`・`read`・`write`・`save`・`send`・`queue` が表示され、Linux 専用の `link`・`simulate`・`desktop` は表示されない
