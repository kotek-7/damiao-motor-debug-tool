# Changelog
## [0.10.1](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.10.0...v0.10.1)

### 修正

- シミュレーターの位置をモーター側の角度で返し指令もモーター側で受け取る (&#91;#19](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;19))

### 新機能

- 仮想モーターを dm-motor-sim へ分離し GUI の Simulator を vcan 接続へ統一 (&#91;#9](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;9))
- 仮想モーターに1軸物理ダイナミクス・熱モデルと実機準拠のFBを追加

## [0.10.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.9.0...v0.10.0)

### 修正

- シミュレーターの位置をモーター側の角度で返し指令もモーター側で受け取る (&#91;#19](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;19))

### 新機能

- 仮想モーターを dm-motor-sim へ分離し GUI の Simulator を vcan 接続へ統一 (&#91;#9](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;9))
- 仮想モーターに1軸物理ダイナミクス・熱モデルと実機準拠のFBを追加
- canクレートに共通ビットタイミング計算とWindows向けgs_usbトランスポートを追加
- dm-toolのCLIとGUIでWindows向けgs_usb接続とビットタイミング設定に対応

## [0.9.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.8.0...v0.9.0)

### 修正

- シミュレーターの位置をモーター側の角度で返し指令もモーター側で受け取る (&#91;#19](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;19))

### 新機能

- 仮想モーターを dm-motor-sim へ分離し GUI の Simulator を vcan 接続へ統一 (&#91;#9](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;9))
- 仮想モーターに1軸物理ダイナミクス・熱モデルと実機準拠のFBを追加
- 模擬モーターを接続済みvcanリンクから起動・停止する (&#91;#16](https:&#x2F;&#x2F;github.com&#x2F;kotek-7&#x2F;damiao-motor-debug-tool&#x2F;pull&#x2F;16))

## [0.8.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.7.0...v0.8.0)

### 新機能

- organize device setup by CAN driver

## [0.7.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.6.0...v0.7.0)

### 修正

- 使用中のCANリンクを変更する前にモーターを無効化
- 波形の縦軸に0以外の目盛りの値も表示

### 新機能

- レジスタの範囲とフレームの配置を表として公開
- V0の電文の符号化・分割・再構成と機器情報の解釈を追加
- V0の機器情報と従来の版読出による方式判定を追加
- CANopenのEDS解析・SDO転送・NMT・PDO割当の処理を追加
- V0の同定・エンコーダ校正・FW更新と従来方式のFW更新の手順を追加
- CANフレームのビット数計算とID・データの差し替えを追加
- 実機のCANに接続し、全モードの運転と全レジスタの設定に対応
- CANリンクの起動・速度変更・SLCAN・仮想リンクをGUIから管理
- 増分送信・通信統計・rpm・公式TXTプリセットに対応し、画面をアイコン中心に整理
- 波形のCSVを開き直し、2点間の時間差と変化量を表示
- 模擬モーターにV0・ブートのみの応答とRID 37を追加
- 選択したモーターの通信方式を判定し、V0の機器情報を表示
- 模擬にCANopenノード2台とモーター1台の構成を追加
- 通信方式の判定を運転画面に統合
- V0とCANopenの模擬ノードを統合
- 制御モード別の指令・状態・レジスタの参照画面を追加
- 波形解析と参照画面を統合
- CANopenの辞書・SDO・NMT・PDO割当・運転を行う画面を追加
- CANopen画面を統合
- 模擬モーターに同定・校正・FW更新の応答と失敗例を追加
- 選択したモーターの同定・校正・FW更新を行う保守画面を追加
- 複数のチャネルを同時に接続し、モーターをチャネルとESC IDで区別
- 抜去や外部の停止で切れたリンクが戻ると、運転を再開せずに再接続
- チャネルごとの送信成功・失敗・受信数と描画速度を示すステータスバーを追加
- 受信フレームに機器と OS の受信時刻を付け、アナライザーで機器時刻順に並べる
- デバイス管理で両相のビットタイミングを計算・検証して適用
- V0のモーターでキーを指定してパラメータを読み書きし、再読照合・保存・初期化する
- 従来方式で機種を選んで校正・同定する手順と画面を追加
- 保守操作の確認コードと周期送信中の抑止、同定から校正への連続実行を追加
- V0のエンコーダ変調と出力軸テーブルの検査手順を追加
- V0の周波数掃引と校正データの品質・高調波解析を追加

## [0.6.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.5.0...v0.6.0)

### 新機能

- デスクトップアプリとしてメニューに登録

## [0.5.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.4.0...v0.5.0)

### 修正

- 一括読出の一部が失敗しても読み取れた値を表示し、モーターを切り替えても結果を保持
- CAN受信履歴の絞り込みで、項目名を対応する入力欄の左に配置
- 波形画面の操作欄をまとめ、選択した点の値を初期サイズの窓内に表示

### 新機能

- 表示倍率と波形の表示点数を終了時に自動保存

## [0.4.0](https://github.com/kotek-7/damiao-motor-debug-tool/compare/v0.2.0...v0.4.0)

### 修正

- 波形の選択点に対応する受信データを表示し別対象の応答との混同を防止
- 配布形式に合う起動手順をパッケージ同梱のマニュアルに記載

### 新機能

- GUIから使用中の版のマニュアルと権利表示を開く操作を追加
- サブコマンドのヘルプに引数の説明と使用例を表示
