# Tasks

各ページの書き直しでは、旧版の文と表の行を「残す・移す・消す」に分け、移した事実が `design.md` の記載先にあることを確認する。

## 1. 文章の基準を合わせる

- [ ] 1.1 `drive-and-registers.md` を `drive.md` と `parameters.md` に分割して書き直し、波形 CSV の列定義を `drive.md` へ移す。GUI の Drive and waveforms・Registers タブと操作名を照合する
- [ ] 1.2 `README.md` を書き直し、機能紹介と導線を 1 つの一覧にする。導入コマンドが `installation.md` と一致することを確認する
- [ ] 1.3 README と `drive.md`・`parameters.md` をユーザーに提示し、簡潔さと情報の過不足について確認を得る

## 2. 利用者ガイドを書き直す

- [ ] 2.1 `installation.md` を書き直し、対応環境・必要なツール・WinUSB の説明を集約する。コマンドを配布スクリプトと照合し、同梱外へのリンクを絶対 URL にする
- [ ] 2.2 `getting-started.md` を書き直す。模擬モーターの手順を vcan 上で実行し、書いたとおりに探索まで進むことを確認する
- [ ] 2.3 `can-tools-and-canopen.md` を `connection.md`・`can-frames.md`・`canopen.md`・`cli.md` に分割して書き直す。CLI の例を `--help` と照合し、オフラインのコマンドは実行して確認する
- [ ] 2.4 `maintenance-and-sweep.md` を `maintenance.md` に改名して書き直す。回転を伴う操作と FW 更新の直前に、固有の危険と中断時の結果を示す警告があることを確認する
- [ ] 2.5 `compatibility.md` を書き直す。旧表の全機能が、対応・一部・対象外のいずれかで新しい表に残っていることを確認する
- [ ] 2.6 `packaging/manual.md.in` を書き直す。`@command@ gui` の単独行があり、展開後のリンク先が配布物内に存在するか絶対 URL であることを確認する

## 3. プロトコル仕様を書き直す

- [ ] 3.1 `can-protocol.md` を書き直し、V0 ヘッダー・更新手順・機種別フレーム・応答を区別できない場合の説明を集約する。旧版のバイト列・ID・値・待ち時間が失われていないことを差分で確認する
- [ ] 3.2 `v0-fields.md` を書き直し、未確定事項を各フィールドの行へ移す。旧版の全オフセットと型が一致することを確認する
- [ ] 3.3 `firmware-and-models.md` を書き直し、機種・FW ごとの差異を集約する。全機種の対応根拠と SHA-256 が残っていることを確認する
- [ ] 3.4 `crates/` の doc コメントが参照するファイルとアンカーを検査し、変えた見出しへの参照を更新する。`cargo test --locked --workspace --all-features` が通ることを確認する

## 4. 開発資料を書き直す

- [ ] 4.1 `architecture.md` を、変更箇所の見つけ方と守る制約に絞って書き直す。クレートの依存関係を各 `Cargo.toml` と照合する
- [ ] 4.2 `development-and-testing.md` を書き直す。コマンドと前提をスクリプトおよび CI 設定と照合する

## 5. 全体を検証する

- [ ] 5.1 全 Markdown の相対リンク・アンカー・画像・代替テキスト・Mermaid 構文を検査し、エラーと旧パス参照が 0 件であることを確認する
- [ ] 5.2 全ページを通読し、`design.md` の記載先の表と照合して、同じ事実の説明が 2 か所以上にないことを確認する
- [ ] 5.3 `openspec/specs/documentation/spec.md` の Purpose を新しい方針に合わせ、`openspec validate --all` が通ることを確認する
- [ ] 5.4 `cargo fmt --all -- --check` と `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`、および配布物の生成と検証が通ることを確認する。手元で実行できない検証は CI の結果で確認する
