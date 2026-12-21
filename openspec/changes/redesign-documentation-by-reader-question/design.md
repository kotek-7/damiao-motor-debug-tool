# Design

## Context

動機は `proposal.md` を参照。設計上の制約は次のとおり。

- 同梱される `installation.md`・`getting-started.md`・`gui-waveforms.png` のパスは、Linux と Windows のビルド・検査スクリプト、`release-plz.toml` が参照する。
- `crates/` の doc コメントは、`docs/protocol/` の見出しアンカーを約 20 か所で参照する。
- GUI の文言は英語なので、ガイドは操作名を英語のまま示す。

## Goals / Non-Goals

**Goals:** 読者の問い、ページ、事実を一対一に対応させ、対応表だけで重複と抜けを判定できるようにする。

**Non-Goals:** 文字数の目標は設けない。プロトコルのバイト配置のように、量そのものが読者の必要とする情報もある。

## Decisions

### 1. ページは読者の問いで分ける

| ページ | 読者の問い | 変更 |
|---|---|---|
| `README.md` | これは何で、自分の環境で使え、どう始めるか | 書き直し |
| `packaging/manual.md.in` | 手元に置いた配布物をどう起動するか | 書き直し |
| `guide/installation.md` | どう入れ、更新し、消すか。何が必要か | 書き直し |
| `guide/getting-started.md` | 最初の 1 台をどう見つけるか | 書き直し |
| `guide/connection.md` | リンクの速度・タイミング・複数接続をどう扱うか | `can-tools-and-canopen.md` から分割 |
| `guide/drive.md` | どう回し、応答をどう測るか | `drive-and-registers.md` から分割 |
| `guide/parameters.md` | 設定をどう変え、残し、複製するか | `drive-and-registers.md` から分割 |
| `guide/maintenance.md` | 同定・校正・掃引・FW 更新をどう安全に行うか | `maintenance-and-sweep.md` を改名 |
| `guide/can-frames.md` | バスの通信をどう見て、任意フレームをどう送るか | `can-tools-and-canopen.md` から分割 |
| `guide/canopen.md` | CANopen ノードをどう読み書きし、動かすか | `can-tools-and-canopen.md` から分割 |
| `guide/cli.md` | 端末やスクリプトからどう使うか | `can-tools-and-canopen.md` から分割 |
| `guide/compatibility.md` | 公式 DMTool のあの機能は使えるか | 書き直し |
| `contributing/architecture.md` | どこを変え、何を壊してはいけないか | 書き直し |
| `contributing/development-and-testing.md` | どうビルドし、何で確かめるか | 書き直し |
| `protocol/can-protocol.md` | どのフレームを、どの順で送受信するか | 書き直し |
| `protocol/v0-fields.md` | V0 ペイロードの各バイトは何を表すか | 書き直し |
| `protocol/firmware-and-models.md` | この機種・FW はどの方式と手順に当たるか | 書き直し |

GUI のタブとは、Drive and waveforms → `drive.md`、Registers → `parameters.md`、Maintenance → `maintenance.md`、CAN traffic と Raw CAN queue → `can-frames.md`、CANopen → `canopen.md`、Device manager → `connection.md` と対応する。Reference と Display は画面だけで完結するため、ページを設けない。

*代替案:* 現行の 13 ページのまま文を削る方法では、「CAN ツール・CANopen・CLI」のように問いの異なる内容が同居し、必要な節を探す負担が残る。FW 更新の独立も検討したが、同じ Maintenance タブで方式と機種の選択を共有するため、分けない。

### 2. 重複している事実の記載先を決める

| 事実 | 記載先 | 消す場所 |
|---|---|---|
| OS 別の対応環境、必要なツール、WinUSB の割り当て | `installation.md` | compatibility、can-tools（README と manual は対応環境の一文だけを残す） |
| 接続から探索までの手順、模擬モーターのプリセット | `getting-started.md` | README、manual |
| リンクの起動・速度・タイミング、自動再接続 | `connection.md` | architecture の利用者向け説明、compatibility |
| 波形 CSV の列定義 | `drive.md` | development-and-testing |
| 保存しないと電源断で失われること | `parameters.md` の警告 1 か所 | 同ページの手順と Tip、manual |
| 回転を伴う保守の確認コード、中止時の挙動 | `maintenance.md` の警告 1 か所 | architecture |
| オフライン復号と全コマンド | `cli.md` | README、manual、installation（動作確認は `dm-tool --version` にする） |
| 方式判定の手順 | `can-protocol.md` の表 | 同ページの図、architecture |
| 論理フレームのヘッダー（`W` を含む） | `can-protocol.md` | v0-fields |
| V0 の要求・返信の各バイト | `v0-fields.md` | can-protocol のコマンド一覧にある内訳 |
| イメージのヘッダーと更新手順 | `can-protocol.md` | firmware-and-models、architecture、maintenance |
| 機種別の校正・同定フレーム | `can-protocol.md` | firmware-and-models、maintenance |
| 機種・FW ごとの差異と対応の根拠 | `firmware-and-models.md` | can-protocol 末尾 |
| 従来 CAN で応答を区別できない場合 | `can-protocol.md` | development-and-testing |
| 位置がモーター側の角度であること | `can-protocol.md` | architecture（`getting-started.md` は指令値を誤る危険があるためリンク付きの一文を残す） |
| V0 の未確定事項 | `v0-fields.md` の各フィールド行 | 同ページ末尾の一覧、maintenance |

### 3. 文と語は役割で採否を決める

読み手の次の行動を想定し、上から順に問う。

1. 削ると、判断・行動・理解が変わるか。変わらなければ消す。
2. このページの問いへの答えか。違えば記載先へ移し、必要ならリンクにする。
3. 画面・`--help`・コードで分かるか。分かるなら消す。
4. 前提、行動、結果のどれか。1 文に 1 つだけ載せる。
5. 語を外しても意味が変わらないか。変わらなければ外す。

消す対象の典型は、自己言及（「〜を解説します」）、括弧書きの同義語、効果の宣伝（「一貫して」「安全のため」）、太字ラベルと本文の重複、画面項目の列挙である。

波形を保存する説明の例:

> **現行**: **Waveform file（独自 CSV）**: パスを指定して <kbd>Save samples</kbd> を押すと波形を CSV へ保存します（2 点を選択していればその区間のみ）。<kbd>Open waveform file</kbd> で読み込んだ波形は橙色の線とファイル名で区別され、<kbd>✕</kbd> でリアルタイム波形へ戻ります。
>
> **変更後**: 2 点を選ぶと、<kbd>Save samples</kbd> はその区間だけを保存します。

保存に関する説明の例:

> **現行**: 警告、手順 4、Tip の 3 か所で保存に触れる。
>
> **変更後**: 警告の「<kbd>Write and verify</kbd> だけでは、電源を切ると元に戻ります。残すにはモーターを無効にして <kbd>Save to motor</kbd> を押します。」だけにする。

README の機能一覧の例:

> **現行**: 「主な機能」の 6 行と「ドキュメント」の 11 行が、同じ機能を別々に列挙する。
>
> **変更後**: 「[運転と波形](docs/guide/drive.md) — 7 つの制御モードで動かし、応答を測る」のような、リンクと一言だけの一覧 1 つにする。

### 4. プロトコル仕様は言い換えだけを削る

`docs/protocol/` では、バイト位置、型、値、タイムアウト、判定条件、未確定の境界を残し、同じ内容の再掲と実装の自己説明を削る。開発資料にあるタイムアウト等の値は、通信の契約なら `can-protocol.md` に移し、実装だけの定数なら消す。

コードから参照されている見出しは維持する。変える必要がある場合は、同じコミットで doc コメントを更新する。

### 5. 公式機能の管理番号を対応表から外す

`compatibility.md` の `A01a` などの番号は、コードにも仕様にも使われておらず、読者には意味がない。表は「公式の機能」「対応」「違い」の 3 列とし、対応済みで違いのない機能は、違いの欄を空けてガイドへリンクする。

### 6. 同梱ページから外へのリンクは絶対 URL にする

同梱する 2 ページは `compatibility.md`、`mise.toml`、分割後のガイドを同梱しない。これらへのリンクは `https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/...` とする。

*代替案:* ガイドをすべて同梱すればオフラインでも読めるが、画像を含む配布構成と検査スクリプトの変更が必要になるため、今回は見送る。

## Risks / Trade-offs

- [削りすぎて必要な事実が失われる] → ページごとに旧版の文と表の行を「残す・移す・消す」に分け、移した事実が記載先にあることを確認してからコミットする。安全と未確定に関する記述は消す対象にしない。
- [簡潔さの感覚がユーザーとずれる] → README と `drive.md` を先に書き直し、確認を得てから残りへ進む。
- [ガイド 3 ファイルの URL が変わり、外部リンクが切れる] → リポジトリ内の参照をすべて更新する。転送用のファイルは、問いを持たないページになるため残さない。
- [絶対 URL は `main` を指すため、古い版の配布物では内容が一致しないことがある] → 同梱ページだけで初回接続まで完結させ、外部リンクは発展的な内容に限る。
