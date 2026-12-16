# 仮想CANで接続する

起動済みのLinux vcanリンクと、同じリンクで要求に応答する機器またはプロセスが必要です。利用できるリンクは `dm-tool interfaces --details` で確認できます。一覧が空なら利用できるリンクはありません。以下の `vcan0` を一覧の名前に置き換えてください。tar.gzから起動する場合は展開先で `./dm-tool` を使います。

応答側として付属の模擬モーターを使う場合は、別の端末で起動します。

```sh
dm-tool simulate-vcan vcan0 --distinct-masters
```

端末に **Ready** が表示されたら、GUIの **CAN devices** で同じリンクを選び、**Connect → Discover** を押します。画面上部で応答した2台のうち調べたい **ESC · Master** を選びます。0台の場合はリンク名と応答側の起動を確認し、**Reconnect and rescan** を押します。

再接続前の通信を保存するには **CAN traffic → Traffic session** で前のセッションを選び、**Filters and export** から書き出します。

**Stop periodic transmission** はアプリの周期送信を止めます。**Disable motor** は選択した対象に無効化を要求します。状態を確認するには対象からの応答が必要です。**Disconnect channel** で切断すると、その後の状態は確認できません。模擬モーターは端末で Ctrl+C を押すと終了します。
