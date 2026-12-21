[Home](../../README.md) / Guide / 設定

# 設定

**Registers** タブで、モーター内のレジスタを読み書きします。

<img src="../images/gui-registers.png" width="460" alt="レジスタごとに現在値と新しい値の入力欄が並ぶ Registers タブ">

## レジスタを書き換える

1. 書き換えるレジスタの **New value** に値を入力します。
2. <kbd>Write and verify</kbd> を押し、入力した値をモーターに書き込みます。
3. <kbd>Disable</kbd> でモーターの出力を無効にし、<kbd>Save to motor</kbd> を押します。書き込んだ値がモーターの不揮発メモリに保存され、電源を切っても残ります。

## CAN ID と通信速度を変更する

`ESC_ID` または `MST_ID` を書き換えると、GUI は新しい ID を使ってモーターとの通信を続けます。

`can_br` を書き換えると、モーターの CAN 通信速度が変わります。続けて、[CAN アダプタのビットレート](can-tools-and-canopen.md#can-リンクの設定device-manager)を同じ速度に変更してください。

## 別のモーターに同じ設定を書き込む

1. 設定元のモーターを選び、**Preset file** を開いて **Preset path** に保存先のパスを入力し、<kbd>Save preset</kbd> を押します。
2. 書き込み先のモーターを選び、同じパスを入力して <kbd>Load preset into new values</kbd> を押します。ファイルの値が **New value** に入力されます。
3. <kbd>Write and verify</kbd> を押し、値をモーターに書き込みます。

CAN ID と通信速度は、**Load CAN IDs and bit rate** をオンにした場合だけファイルから読み込みます。ファイルは公式の DMTool と同じ TXT 形式で、DMTool で保存したファイルも読み込めます。

## V0 プロトコルのモーターを設定する

V0 プロトコルで通信するモーターでは、**V0 parameters** でパラメータを読み書きします。

1. **Keys** にパラメータのキー番号を入力し、<kbd>Read keys</kbd> を押します。`0-15` や `0, 2, 5-10` のように、複数の番号を指定できます。
2. 書き換えるパラメータの **New value** に値を入力し、<kbd>Write and verify</kbd> を押します。
3. <kbd>Save V0 parameters</kbd> を押し、パラメータの値をモーターの不揮発メモリに保存します。

<kbd>Reset to defaults</kbd> を押すと、モーター内のすべてのパラメータが既定値に戻ります。
