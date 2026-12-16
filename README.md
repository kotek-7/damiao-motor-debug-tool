# DAMIAO Motor Debug Tool

DAMIAOモーターのCAN通信を調べるためのRust製診断ツールです。CLIでは採録した応答の照合と送信フレームの組み立て、LinuxのGUIではレジスタの読出・書込照合、周期送信、波形と通信履歴の記録ができます。

> [!NOTE]
> 初期対象はDM3520の従来CAN方式です。通信試験はLinuxの仮想CAN（vcan）で実施しました。実機での駆動・停止、設定の永続化、機種やファームウェアごとの互換性は未検証です。

## 採録した応答を調べる

LinuxとRust 1.100.1で確認しています。次の例はCANデバイスを使わずに実行できます。初回はCargoが依存パッケージを取得します。

```sh
git clone https://github.com/kotek-7/damiao-motor-debug-tool.git
cd damiao-motor-debug-tool
cargo run --locked -q -p dm-tool -- read-register 11 02 0E 02 1100330E36363136
```

```text
request 7FF#1100330E00000000
value 36363136
```

ESC ID `11` のモーターに対する版レジスタ `0E` の読出要求と、Master ID `02` で採録した応答を照合した例です。IDとデータは16進数、結果の4バイトは通信上の並び順で表示します。

## GUIでCAN通信を調べる

GUIにはOpenGLを利用できるデスクトップ環境、ビルド時にはCリンカーとpkg-configが必要です。SocketCANデバイスの列挙にはiproute2の `ip` を使います。

```sh
cargo run --locked -p dm-tool --features gui -- gui
```

**CAN devices** で起動済みのvcanを選び、**Connect** で接続します。主な操作は次のとおりです。

| 調べたいこと | 操作 |
|---|---|
| 通信内容 | **CAN traffic** で送信要求、送信エコー、受信を区別。ID・形式・長さなどで絞り込み、選んだ列をCSVまたはExcelに保存 |
| レジスタ | **Discover** で対象を選択し、**Batch registers** で39項目を一括読出。変更した帯域幅・ゲインは書込応答と再読値を照合 |
| 時間変化 | **Periodic transmission and waveforms** で状態を周期取得。系列、時刻、2点間の傾きを確認し、全履歴または選択範囲をCSV保存 |
| 任意フレーム | 探索前の **Raw CAN queue** でClassic、RTR、FD/BRSを単発・順送。反復回数、間隔、一時停止・再開を指定 |

## 開発・仕様

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked --workspace --all-features
```

- [試験手順と検証結果](docs/offline-tests.md) — vcanの別プロセス試験、キーボード・Orca音声、実機待ちの項目
- [CAN通信仕様](docs/can-protocol.md)・[V0フィールド辞書](docs/can-fields.md)・[ファームウェアの世代差](docs/firmware-history.md)
- [機能対応表](docs/requirements.md)・[実装計画と完了条件](docs/implementation-plan.md)
