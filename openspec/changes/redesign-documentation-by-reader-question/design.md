# Design

## Context

動機は `proposal.md` を参照。設計上の制約は次のとおり。

- 同梱される `installation.md`・`getting-started.md`・`gui-waveforms.png` のパスは、Linux と Windows のビルド・検査スクリプト、`release-plz.toml` が参照する。
- `crates/` の doc コメントは、`docs/protocol/` の見出しアンカーを約 20 か所で参照する。

## Goals / Non-Goals

**Goals:** 読者が、どの単位を読んでも要点をすぐにつかめるようにする。

**Non-Goals:** 重複の排除や文字数の削減そのものは目標にしない。その場で必要なら、同じことを別のページでも書く。

## Decisions

### 1. ページの核を先に決める

| ページ | 核となるメッセージ |
|---|---|
| `README.md` | DAMIAO モーターの設定から解析までを、Linux と Windows で行える。すぐ始められる |
| `packaging/manual.md.in` | このコマンドで起動する。次は初回接続のガイドを読む |
| `guide/installation.md` | 自分の環境では、このコマンドで入る |
| `guide/getting-started.md` | つないで `Connect`、`Discover` でモーターが見つかる。実機がなくても試せる |
| `guide/connection.md` | モーターと同じ速度でリンクを開く |
| `guide/drive.md` | 指令を送り始め、有効化すると回る。応答は波形で測る |
| `guide/parameters.md` | 読み、変え、`Save to motor` で残す |
| `guide/maintenance.md` | 方式と機種に合う手順で、同定・校正・掃引・FW 更新を行う |
| `guide/can-frames.md` | バスの通信を記録して調べ、任意のフレームを送る |
| `guide/canopen.md` | EDS を読み込めば、ノードを名前で読み書きし、動かせる |
| `guide/cli.md` | GUI の主な操作を、端末やスクリプトから行える |
| `guide/compatibility.md` | 公式 DMTool の機能のうち、使えるものと違い |
| `contributing/architecture.md` | 責務は 4 クレートに分かれ、通信はチャネルごとのワーカーが所有する |
| `contributing/development-and-testing.md` | このコマンドでビルドし、変更に応じた試験で確かめる |
| `protocol/can-protocol.md` | このフレームをこの順で送ると、こう返る |
| `protocol/v0-fields.md` | V0 ペイロードの各バイトの意味 |
| `protocol/firmware-and-models.md` | 機種と FW から、使える方式と手順が決まる |

現行の「運転・波形・設定」と「CAN ツール・CANopen・CLI」は、核を 1 つに絞れないため分割する。

各セクションの核は、ページの核から導く。どの核にもつながらない内容は、つながるページへ移すか、外す。主な移動先は次のとおり。

| 内容 | 現在 | 移動先 |
|---|---|---|
| 波形 CSV の列 | `development-and-testing.md` | `drive.md` |
| 従来 CAN で応答を区別できない場合 | `development-and-testing.md` | `can-protocol.md` |
| 機種・FW ごとの差異 | `can-protocol.md` | `firmware-and-models.md` |
| オフライン復号 | `README.md`、同梱マニュアル | `cli.md` |

### 2. 大きい単位から順に推敲する

1. ページ: 核となるメッセージを一文で書く。
2. セクション: 読者が必要とする順に並べ、それぞれの核を決める。
3. 段落: 要点から始める。
4. 文: 伝えることを 1 つにする。
5. 語: 外せる語を外し、曖昧な語を具体的な語に替える。

旧版の文を縮めるのではなく、核から書き起こす。旧版は事実の確認に使う。

「基本的な運転手順」の見本:

> **現行**: 警告、4 つの手順、3 つの補足。送信間隔、無効化の再送回数、再接続時の挙動も並ぶ。
>
> **推敲後**:
>
> 1. **Mode** を選び、指令値を入力します。
> 2. <kbd>Start periodic transmission</kbd> で指令を送り始めます。
> 3. <kbd>Enable</kbd> でモーターを動かします。
>
> 指令値は運転中も変えられます。終えるときは <kbd>Stop periodic transmission</kbd>、<kbd>Disable</kbd> の順に押します。

レジスタの保存の見本:

> **現行**: **電源断で設定は失われます**: <kbd>Write and verify</kbd> で書き込んだ値はモーターの揮発メモリに反映されます。電源を切っても保持するには、モーターを **無効（Disabled）** にしてから <kbd>Save to motor</kbd> を押してください。
>
> **推敲後**: 書き込んだ値を電源を切っても残すには、モーターを無効にして <kbd>Save to motor</kbd> を押します。

### 3. 注意書きは予想できない結果に限る

モーターを有効にすれば回る、リンクを止めれば通信が切れる、といった結果は書かない。Alert の候補は次の 2 つだけとする。

- V0 の同定・校正・変調・掃引は、`Cancel` してもモーターが止まらないことがある。
- FW の書き込みを中断すると、モーターが起動しなくなることがある。

保存しないと設定が消えること、V0 の初期化で全項目が戻ることなどは、手順の文として書く。

Windows 版の検証状況は `README.md` の対応環境に一度だけ書く。プロトコルの未確定な値は、その欄に「未確定」とだけ書く。

### 4. プロトコル仕様は事実を保って推敲する

バイト位置、型、値、タイムアウト、判定条件は、読者が求めるメッセージそのものなので残す。推敲するのは説明文と表の備考である。

コードから参照される見出しは維持する。変える必要がある場合は、同じコミットで doc コメントを更新する。

### 5. 対応表は移行する人の言葉にする

`A01a` などの管理番号は、読者に意味がないため外す。各行は公式の機能名から始め、公式と違う点だけを書く。

### 6. 同梱ページから外へのリンクは絶対 URL にする

`https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/...` を使う。全ガイドの同梱は、配布構成と検査の変更が必要になるため見送る。

## Risks / Trade-offs

- [推敲の加減がユーザーとずれる] → README、`drive.md`、`parameters.md` を先に書き、確認を得てから残りへ進む。
- [書き起こす際に事実を誤る] → 操作名・コマンド・値を、GUI、`--help`、旧版の仕様と照合する。
- [ガイド 3 ファイルの URL が変わり、外部リンクが切れる] → リポジトリ内の参照を更新し、転送用のファイルは残さない。
- [絶対 URL は `main` を指し、古い配布物とは内容がずれることがある] → 初回接続までは同梱ページだけで完結させる。
