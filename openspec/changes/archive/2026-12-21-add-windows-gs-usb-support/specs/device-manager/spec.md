# Spec Delta

## ADDED Requirements

### Requirement: Windows での gs_usb 機器表示と接続時タイミング設定

Windows 環境において、システムは接続バーおよび Device manager で検出した `gs_usb` 機器の識別情報・クロック・ビットタイミング制限・CAN FD 対応有無と WinUSB ドライバ前提の案内を表示しなければならない（SHALL）。接続時には定型ビットレート選択または検証済み手動ビットタイミング（FD 対応機器ではデータ相を含む）を指定してチャネルを開けるようにし、Linux 固有の Netlink・`pkexec`・SLCAN・vcan 操作は表示してはならない（SHALL）。

#### Scenario: Windows でビットレートと手動ビットタイミングを指定して接続する
- **WHEN** Windows の GUI で検出済み `gs_usb` チャネルを選び、定型速度または機器報告の許容範囲内の手動ビットタイミングを指定して Connect する
- **THEN** 検証済みのタイミングが機器へ適用されて接続が開かれ、範囲外の値を入力した場合は理由を示して接続を拒否する

#### Scenario: Windows の Device manager 表示
- **WHEN** Windows で Device manager を開く
- **THEN** 検出した `gs_usb` 機器の USB 識別情報・対応速度情報と WinUSB（Zadig 等）の案内が表示され、Linux 専用の SLCAN・vcan・権限昇格リンク操作は表示されない

## MODIFIED Requirements

### Requirement: 速度指定および手動ビットタイミングの計算と検証

システムは Linux および Windows（`gs_usb`）の双方において、調停相および CAN FD データ相のビットレート選択に加え、ドライバまたは機器が報告するクロックと範囲（TSEG1・TSEG2・SJW・BRP）に基づいて、速度・サンプル点と各セグメント値の相互計算および範囲検証を行わなければならない（SHALL）。範囲外の値は理由を示して適用を拒否しなければならない（SHALL）。

#### Scenario: 速度とサンプル点からビットタイミングを算出する
- **WHEN** ユーザーが調停相またはデータ相の目標速度とサンプル点を入力する
- **THEN** カーネルと同等の計算で prescaler（BRP）・TSEG1・TSEG2・SJW が算出され、逆方向（セグメント編集からの速度・サンプル点再計算）も連動する

#### Scenario: 範囲外のビットタイミング指定をリンク停止前に拒否する
- **WHEN** 許容範囲外または不整合なビットタイミングを `dm-tool link up --timing`（FD は `--data-timing`）または Windows の接続設定へ渡す
- **THEN** リンク停止や機器開始の前に検証エラーで拒否され、現在の状態は維持される
