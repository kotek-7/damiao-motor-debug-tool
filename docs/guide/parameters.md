[Home](../../README.md) / Guide / 設定

# 設定

**Registers** タブで、モーター内のレジスタを読み書きします。

<img src="../images/gui-registers.png" width="460" alt="レジスタごとに現在値と新しい値の入力欄が並ぶ Registers タブ">

## レジスタを書き換える

1. 書き換えるレジスタの **New value** に値を入力します。
2. <kbd>Write and verify</kbd> を押し、入力した値をモーターに書き込みます。
3. <kbd>Disable</kbd> を押してモーターの出力を無効にしてから、<kbd>Save to motor</kbd> を押します。

<kbd>Write and verify</kbd> で書き込んだだけの値は、モーターの電源を切ると失われます。<kbd>Save to motor</kbd> を押すと、値がモーターの不揮発メモリに保存され、電源を切った後も維持されます。

## CAN ID と通信速度を変更する

`ESC_ID` または `MST_ID` を書き換えると、それ以降、GUI は新しい ID を使ってモーターと通信します。そのため、<kbd>Discover</kbd> でモーターを探し直す必要はありません。

`can_br` を書き換えると、モーターの CAN 通信速度が変わるため、それまでのビットレートではモーターと通信できなくなります。[CAN アダプタのビットレート](can-tools-and-canopen.md#can-リンクの設定device-manager)を新しい通信速度に変更してから、もう一度接続してください。

## 別のモーターに同じ設定を書き込む

1. 設定元のモーターを選び、**Preset file** を開いて **Preset path** に保存先のパスを入力し、<kbd>Save preset</kbd> を押します。
2. 書き込み先のモーターを選び、同じパスを入力して <kbd>Load preset into new values</kbd> を押します。ファイルの値が **New value** に入力されますが、この時点ではまだモーターに書き込まれていません。
3. **New value** の内容を確認してから <kbd>Write and verify</kbd> を押し、モーターに書き込みます。

2 台のモーターの CAN ID が同じになると、同じ CAN バス上で区別できなくなります。そのため、ファイルを読み込んでも、CAN ID と通信速度は **New value** に入力されません。モーターを交換する場合など、CAN ID と通信速度も同じ値にしたいときは、**Load CAN IDs and bit rate** をオンにしてから読み込んでください。

ファイルの形式は、公式の DMTool が使う TXT 形式と同じです。そのため、DMTool で保存した設定ファイルを読み込むことも、このツールで保存したファイルを DMTool で読み込むこともできます。

## V0 プロトコルのモーターを設定する

V0 プロトコルで通信するモーターでは、**V0 parameters** でパラメータを読み書きします。

1. **Keys** にパラメータのキー番号を入力し、<kbd>Read keys</kbd> を押します。`0-15` や `0, 2, 5-10` のように、複数の番号を指定できます。
2. 書き換えるパラメータの **New value** に値を入力し、<kbd>Write and verify</kbd> を押します。
3. 書き込んだ値をモーターの電源を切った後も維持するには、<kbd>Save V0 parameters</kbd> を押して不揮発メモリに保存します。

<kbd>Reset to defaults</kbd> を押すと、モーター内のすべてのパラメータが既定値に戻ります。
