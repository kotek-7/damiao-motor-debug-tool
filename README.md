# DAMIAO Motor Debug Tool

DAMIAOモーターのCANフレームを調べるRust製の診断ツールです。Linuxで模擬モーターを探索し、レジスタの読出、電流制御帯域幅（I_BW）の変更と再読照合、通信履歴の確認ができます。採録済みのフレームはCLIだけで照合できます。

初期対象はDM3520の従来CAN方式です。GUIと操作用CLIの接続先は、内蔵シミュレーターまたはLinuxの仮想CAN（vcan）です。実機との互換性、モーターの駆動・停止、設定の永続化は未検証です。

## 模擬モーターで試す

LinuxとRust 1.100.1で検証しています。GUIにはデスクトップ環境、OpenGL、Cリンカーと開発用のpkg-configが必要です。初回ビルドでCargoが依存を取得します。

```sh
git clone https://github.com/kotek-7/damiao-motor-debug-tool.git
cd damiao-motor-debug-tool
cargo run --locked -p dm-tool --features gui -- gui
```

1. **Connect → Discover** を押すと、同じMaster IDを使う模擬モーター2台が表示されます。
2. **ESC 011 · Master 002 → Firmware · RID 0E → Read register** で、生の4バイト `74657374` を確認できます。
3. **I_BW · RID 18 → Read register** で現在値を読み、100～10000の値を入力して **Write and verify** を押します。書込応答と再読値の両方が一致すると変更前後の値が表示されます。内蔵シミュレーターの設定は接続中だけ保持されます。
4. **CAN traffic** では送信要求、送信エコー、受信フレームを区別できます。**Stop and disconnect** で通信ワーカーを終了します。

## 採録データを確認する

ID・RID・ペイロードは16進表記です。次の例は、ESC ID `11` の版レジスタ `0E` に対する要求を組み立て、Master ID `02` の受信データと照合します。

```sh
cargo run --locked -q -p dm-tool -- read-register 11 02 0E 02 1100330E36363136
```

```text
request 7FF#1100330E00000000
value 36363136
```

通常フィードバックには、同じチャネルにいるモーターを `ESC_ID:MASTER_ID` で指定します。下位4ビットとMaster IDが重なる候補が複数あるときは、対象を特定できないと表示します。位置・速度・トルクは生の整数値、温度は℃です。

```sh
cargo run --locked -q -p dm-tool -- feedback 002 1101234567892A35 011:002
```

```text
ESC 011 state 1 position 291 velocity 1110 torque 1929 (raw) MOS 42 °C winding 53 °C
```

## 開発と検証

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked --workspace --all-features
```

SocketCANの列挙にはiproute2の `ip` を使います。既に起動したvcan上で、別端末の `dm-tool simulate-vcan vcanA` に `dm-tool gui vcanA` や `dm-tool read-vcan vcanA 11 02 0E` を接続できます。リンクの作成・設定変更は行いません。

- [仮想CANの試験手順と検証範囲](docs/offline-tests.md)
- [機能対応表](docs/requirements.md)・[実装計画](docs/implementation-plan.md)
- [モーターCAN通信仕様](docs/can-protocol.md)・[V0フィールド辞書](docs/can-fields.md)・[ファームウェアの世代差](docs/firmware-history.md)

## ライセンス

本プロジェクトのコードと独自に作成した文書は[MITライセンス](LICENSE)で提供します。参照先のメーカー製ソフトウェア、SDK、ファームウェア、マニュアル、および依存ライブラリには各権利者の利用条件が適用されます。
