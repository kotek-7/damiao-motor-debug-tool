# 接続済み vcan リンクでの模擬モーター起動

## Context

GUI の接続元は `Source::Interface(name)` と `Source::Simulation` の 2 種類で、後者は起動済み vcan の選択とプリセットの子プロセス起動を接続処理に含めていた。子プロセスは `SimulatorManager` がリンク名単位で保持し、Disconnect では止めず、同じプリセットの再接続では再利用し、GUI 終了時に回収する。

## Goals / Non-Goals

実機と同じく「リンクを起動 → 接続 → 機器の電源を入れる → Discover」の順で模擬モーターを使えるようにする。子プロセスの起動方式・準備完了待ち・回収の扱いは変えない。

## Decisions

1. 接続元はリンク名だけを持つ。`Source::Simulation` と仮想リンクの二重選択を廃止し、vcan も他のリンクと同じ並びから選んで Connect する。
2. 模擬モーターの操作はチャネル行の下に置き、チャネル名が UP の vcan リンクで、そのチャネルが接続済みのときだけ表示する。プリセットはリンクごとに選択を保持する。
3. 「Start virtual motors」は `SimulatorManager::ensure` を呼ぶ。同じプリセットが稼働中なら何もせず、別のプリセットならこの GUI の子だけを止めて起動し直す。「Stop virtual motors」はこの GUI の子だけを止める。どちらもチャネルを閉じず、結果はそのチャネルの状態欄に出す。
4. 外部の `dm-tool simulate` は GUI から見えないため、利用者は起動操作を飛ばして Discover する。GUI は起動操作をしない限り子を起動しないので、重複起動しない。

## Risks / Trade-offs

- 模擬モーターを停止しても候補一覧は残り、以降の要求はタイムアウトする。実機の電源断と同じ扱いになる。
- 起動の準備完了待ち（最大 5 秒）は従来どおり UI スレッドで行う。

## Migration Plan

接続先の並びから Simulator が消えるため、README・初回接続ガイド・配布マニュアルの手順を「vcan0 に接続 → 模擬モーターを起動 → Discover」に書き換える。
