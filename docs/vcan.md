# 仮想CANで接続する

起動済みのLinux vcanリンクと、同じリンクで要求に応答する対向が必要です。利用できるリンクは `dm-tool interfaces --details` で確認できます。以下の `vcan0` を一覧の名前に置き換えてください。tar.gzから起動する場合は展開先で `./dm-tool` を使います。

別の端末で対向を起動します。

```sh
dm-tool simulate-vcan vcan0 --distinct-masters
```

GUIでそのリンクを選び、**Connect → Discover** を押します。2台のESCが一覧に現れます。探索結果が0台なら、対向の端末にReadyが表示された後で再探索します。v0.1.0では履歴を保存してから切断し、再接続して **Discover** を押します。開発版では **Reconnect and rescan** を使えます。対向はCtrl+Cで終了できます。

**Stop periodic transmission** は周期送信の終了、**Disable motor** は対象への無効化要求です。開発版の **Disconnect channel**（v0.1.0では **Stop and disconnect**）で接続を閉じると、その後のモーター状態は確認できません。開発版は再接続後も **Traffic session** から前回の受信履歴を選んで保存できます。
