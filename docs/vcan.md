# 仮想CANで接続する

変換基板やモーターがなくても、仮想リンクと付属の模擬モーターで操作を試せます。

GUIの **Device manager → Create virtual link** で `vcan0` を作ります。端末では次のコマンドで作れます。

```sh
sudo dm-tool link add-vcan vcan0
```

別の端末で模擬モーターを起動します。

```sh
dm-tool simulate vcan0 distinct
```

`Ready on vcan0` と表示されたら、GUIの左上で `vcan0` を選び、**Connect → Discover** を押します。2台のモーターが見つかります。模擬モーターは Ctrl+C で終了します。

| 模擬モーター | 台数 | 内容 |
|---|---|---|
| `distinct` | 2 | 速度モード。応答のCAN IDが別々 |
| `shared` | 2 | 速度モード。応答のCAN IDが同じ |
| `dm3520` | 1 | 版6620の減速機付きDM3520。MITモードで、状態要求には応答しない |
| `canopen` | 1 | 速度モードのモーター1台と、CANopenのノード2・3。ノードのEDSは **CANopen → Read EDS from node** で読める |

tar.gzから起動する場合は展開先で `./dm-tool` を使います。リンクは **Device manager** の **Delete** か `sudo dm-tool link delete-vcan vcan0` で削除できます。
