[Home](../../README.md) / Guide / 設定

# 設定

**Registers** タブで、モーターの設定を読み書きします。

<img src="../images/gui-registers.png" width="460" alt="レジスタごとに現在値と新しい値の入力欄が並ぶ Registers タブ">

## 設定を変える

1. **New value** に新しい値を入力します。
2. <kbd>Write and verify</kbd> で書き込みます。
3. モーターを無効にして <kbd>Save to motor</kbd> を押すと、電源を切っても残ります。

## ID と通信速度を変える

`ESC_ID` と `MST_ID` は、書き込んだ直後から新しい ID で通信が続きます。

`can_br` を書き込むと、モーターの通信速度が切り替わります。[リンクの速度](can-tools-and-canopen.md#can-リンクの設定device-manager)も合わせてください。

## 設定を複製する

**Preset file** で、設定を公式 DMTool と同じ TXT 形式で保存し、別のモーターに読み込めます。

<kbd>Load preset into new values</kbd> は **New value** に値を入れるところまで行います。<kbd>Write and verify</kbd> で書き込んでください。ID と通信速度も複製するには、**Load CAN IDs and bit rate** を選んでから読み込みます。

## V0 モーターの設定

V0 で通信するモーターでは、**V0 parameters** にキー番号を入力して読み書きします。`0-15` や `0, 2, 5-10` のように、まとめて指定できます。

電源を切っても残すには <kbd>Save V0 parameters</kbd>、すべてを既定値に戻すには <kbd>Reset to defaults</kbd> を押します。
