[Home](../../README.md) / Guide / 設定

# 設定

**Registers** タブで、モーター内のレジスタを読み書きします。

<img src="../images/gui-registers.png" width="460" alt="レジスタごとに現在値と新しい値の入力欄が並ぶ Registers タブ">

## レジスタを書き換える

1. 書き換えるレジスタの **New value** に値を入力します。
2. <kbd>Write and verify</kbd> を押し、入力した値をモーターに書き込みます。
3. <kbd>Disable</kbd> を押してモーターの出力を無効にしてから、<kbd>Save to motor</kbd> を押します。

手順 2 で書き込んだ値は、手順 3 で不揮発メモリに保存するまで、モーターの電源を切ると失われます。

```mermaid
flowchart LR
    N["New value<br>（GUI の入力欄）"] -->|"Write and verify"| R["モーターのメモリ<br>電源を切ると失われる"]
    R -->|"Save to motor"| F["モーターの不揮発メモリ<br>電源を切っても残る"]
```

## CAN ID と通信速度を変更する

CAN ID と通信速度も、ほかのレジスタと同じ手順で書き換えます。

| レジスタ | 内容 | 書き込んだ後に必要な操作 |
|---|---|---|
| `ESC_ID` | モーターが受信に使う ID | なし。GUI は新しい ID で通信を続ける |
| `MST_ID` | モーターが返信に使う ID | なし。GUI は新しい ID で通信を続ける |
| `can_br` | モーターの CAN 通信速度 | [CAN アダプタのビットレート](can-tools-and-canopen.md#can-リンクの設定device-manager)を同じ速度に変更し、接続し直す |

## 別のモーターに同じ設定を書き込む

1. 設定元のモーターを選び、**Preset file** を開いて **Preset path** に保存先のパスを入力し、<kbd>Save preset</kbd> を押します。
2. 書き込み先のモーターを選び、同じパスを入力して <kbd>Load preset into new values</kbd> を押します。ファイルの値が **New value** に入力されます。
3. **New value** の内容を確認してから <kbd>Write and verify</kbd> を押し、モーターに書き込みます。

ファイルの形式は、公式の DMTool が使う TXT 形式と同じなので、DMTool で保存したファイルも読み込めます。

> [!NOTE]
> 2 台のモーターの CAN ID が同じになるのを防ぐため、CAN ID と通信速度は **New value** に入力されません。モーターを交換する場合など、これらも同じ値にしたいときは、**Load CAN IDs and bit rate** をオンにしてからファイルを読み込みます。

## V0 プロトコルのモーターを設定する

V0 プロトコルで通信するモーターでは、**V0 parameters** でパラメータを読み書きします。

1. **Keys** にパラメータのキー番号を入力し、<kbd>Read keys</kbd> を押します。`0-15` や `0, 2, 5-10` のように、複数の番号を指定できます。
2. 書き換えるパラメータの **New value** に値を入力し、<kbd>Write and verify</kbd> を押します。
3. 書き込んだ値をモーターの電源を切った後も維持するには、<kbd>Save V0 parameters</kbd> を押して不揮発メモリに保存します。

<kbd>Reset to defaults</kbd> を押すと、モーター内のすべてのパラメータが既定値に戻ります。
