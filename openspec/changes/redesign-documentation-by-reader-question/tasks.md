# Tasks

各ページは、`design.md` の核となるメッセージから書き起こし、セクション・段落・文・語の順に推敲する。

## 1. 推敲の加減を合わせる

- [x] 1.1 `drive-and-registers.md` を `drive.md` と `parameters.md` に分けて書き起こし、操作名を GUI と照合する
- [x] 1.2 `README.md` を書き起こし、導入コマンドを `installation.md` と照合する
- [x] 1.3 3 ページをユーザーに提示し、推敲の加減について確認を得る

## 2. 利用者ガイドを書き直す

- [x] 2.1 `installation.md` を書き起こし、コマンドを配布スクリプトと照合する
- [x] 2.2 `getting-started.md` を書き起こし、vcan 上で書いたとおりに探索まで進むことを確認する
- [x] 2.3 `can-tools-and-canopen.md` を `connection.md`・`can-frames.md`・`canopen.md`・`cli.md` に分けて書き起こし、CLI の例を `--help` と照合する
- [x] 2.4 `maintenance-and-sweep.md` を `maintenance.md` として書き起こし、操作名を GUI と照合する
- [x] 2.5 `compatibility.md` を書き起こし、公式機能の対応・一部・対象外の判定が旧版と一致することを確認する
- [x] 2.6 `packaging/manual.md.in` を書き起こし、`@command@ gui` の単独行と、展開後のリンクが有効であることを確認する

## 3. プロトコル仕様を書き直す

- [x] 3.1 `can-protocol.md` を書き起こし、バイト列・ID・値・待ち時間を旧版と照合する
- [x] 3.2 `v0-fields.md` を書き起こし、オフセットと型を旧版と照合する
- [x] 3.3 `firmware-and-models.md` を書き起こし、機種ごとの対応と SHA-256 を旧版と照合する
- [x] 3.4 `crates/` の doc コメントが参照するアンカーを検査し、変えた見出しへの参照を更新して `cargo test --locked --workspace --all-features` が通ることを確認する

## 4. 開発資料を書き直す

- [x] 4.1 `architecture.md` を書き起こし、クレートの依存関係を各 `Cargo.toml` と照合する
- [x] 4.2 `development-and-testing.md` を書き起こし、コマンドをスクリプトおよび CI 設定と照合する

## 5. 全体を検証する

- [x] 5.1 全ページを読者として通読し、各セクションの要点を一文で言えない箇所と、外せる語が残る箇所を直す
- [x] 5.2 相対リンク・アンカー・画像・代替テキスト・Mermaid 構文を検査し、エラーと旧パス参照が 0 件であることを確認する
- [x] 5.3 `openspec/specs/documentation/spec.md` の Purpose を新しい方針に合わせ、`openspec validate --all` が通ることを確認する
- [x] 5.4 `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`、配布物の生成と検証が通ることを確認する。手元で実行できない検証は CI の結果で確認する
