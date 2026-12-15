# 旧版ファームウェアと新プロトコルの対応調査

2026-12-16。対象は DAMIAO の公開配布履歴と Linux x86_64 版 DMTool 2.2.4.0。ここでいう新プロトコルは [V0](can-protocol.md#新方式-v0) を指す。

**通常運転側で V0 に応答する機種と FW 版の組は、今回の公開資料では確定できなかった。** F12 は新ブートローダーによる CAN 更新の修正記録があり、優先して確認する候補。DM3520 には従来設定方式の資料がある。どちらもブート時の応答、通常時の機器照会、操作別の対応を分けて記録する必要がある。

- [FW 一覧](firmware-inventory.tsv)は内容が異なる177本を収録。旧版、別名、出典、SHA-256 から引ける。
- [機種別説明書の索引](motor-manuals.tsv)はリポジトリ別の56件。従来設定の読出・書込表がある PDF のページを記録した。
- [CAN 通信仕様](can-protocol.md#探索とプロトコルの自動識別)に判定手順、[フィールド辞書](can-fields.md#機器情報と更新)に機器情報の復号方法を示す。

## DM3520 と DM-S3519 の履歴

用途ごとに分けた。SHA-256 は先頭12桁。日付は配布リポジトリでの確認日付で、製造日・実機への適用日は不明。

| 系統 | 確認日 | ファイル名または版 | B | SHA-256 | 根拠 |
|---|---|---|---:|---|---|
| 分立 | 2025-01-20 | APP_DM3510_6616_02.bin → APP_DM3520_6616_02.bin | 59,596 | a83b3853f40c | [2025-03-03 の改名](https://github.com/dmBots/motor-firmware/commit/6acc0ba7ced15905861aebe84347cc161751528b)で DM3519 ディレクトリに移動。同じ内容を後に [3520 配下](https://github.com/dmBots/motor-firmware/tree/267911465a403ccc4aceac890fe21d855b9a3c91/固件/3520)へ移動 |
| 分立 | 2026-09-17 | APP_DM3520_6620_01.bin | 61,540 | f9d362d9f351 | [Gitee で追加](https://gitee.com/kit-miao/motor-firmware/commit/a8cae48ffb9e34976ada77bd32fad884d8176f55)。今回の GitHub 履歴には同一内容なし |
| 分立 | 2026-11-06 | APP_DM_S3519_66_V6620_0002_mr_2d88fddc_enc.bin | 61,564 | e0402f7fa596 | [Gitee の置換](https://gitee.com/kit-miao/motor-firmware/commit/3ceec41756a3a2a9a19c6aeb8660f76a1db7f3fc)。[GitHub の同日更新](https://github.com/dmBots/motor-firmware/commit/a28a6b12f923cc23c4a12d9c646326aaa3b1aa82)では 6616_02 から直接移行 |
| 一控四 | 2025-01-20 | APP_DM3520_6641_05.bin | 58,348 | f17a10d3bdd5 | [初期ツリー](https://github.com/dmBots/motor-firmware/tree/0acb86002a2e9822963925e34154f4e9f662364d/一拖四/V3硬件)の V3 ハード向け |
| 一控四 | 2025-03-12 | APP_DM3519_6641_06.bin → APP_DM3519_V6641_06.bin | 58,716 | 38628b3cbb0e | [同ディレクトリでの入替](https://github.com/dmBots/motor-firmware/commit/b84cbfcf007b7b40a787c76a4ce2b38a96fb513b)。後の V の追加では内容に変化なし |
| CANopen | 2025-11-12 | APP_DM3519_V6650_01.bin | 87,356 | a687ea2274c4 | [dm_canopen の配布物](https://github.com/dmBots/dm_canopen/tree/f6a822d9a8f691ae3c65e1d0a8e4d22c1407ab80/固件)。CANopen の別系統 |

[手元の受信例](can-protocol.md#モーターとドライバー)では ID 17 が従来の読出要求に対し RID 14 に ASCII の `6616`、RID 36 に `2` と NUL 3個を返した。副版を十進文字列と読むと、今回の一覧で一致するのは **DM3520_6616_02 の1本**。同じ主版の DM2325 は副版04。実機のバイナリの同一性、RID 37 の応答、V0 の併用はこの記録から確定できない。

この表は更新順序や相互互換性を示さない。特に 6641 と 6650 を 6620 の後継版として自動選択できない。分立の S2325 と S3519 の 6620_0002 はファイル名の `mr_2d88fddc` まで同じだが、サイズと SHA-256 が異なる。旧版の `GM62_Sen_2005.bin` は[メーカー説明](https://github.com/dmBots/motor-firmware/blob/d4669da3198b77750cff42f8c7d60d8106f15f61/版本说明/固件版本说明.md)でセンサー用と明記されている。

## 旧版番号とファイル末尾の関係

旧4桁版は先頭2桁が系列、残り2桁が系列内の版、アンダースコアの後が副版。例えば `6616_02` は系列66の V16、副版02。[メーカーの版説明](https://github.com/dmBots/motor-firmware/blob/d4669da3198b77750cff42f8c7d60d8106f15f61/版本说明/固件版本说明.md)は先頭2桁の照合を求めている。V13、V15、V17、一控四 V41 の通信上の差は[版別の仕様表](can-protocol.md#モーターとドライバー)を参照。

一覧の version_in_name は代表ファイル名から抽出した4桁版と副版。センサー用3本は除いた。tail4 は末尾4 Bの実測値で、末尾の `xx` はファイルに含まれる文字。モーター向け候補174本のうち152本は系列の2文字に `xx` が続く。残り22本には次の例外がある。

| 末尾4 B | 本数 | ファイル名との関係 |
|---|---:|---|
| TDxx / IDxx | 6 / 5 | 名前にそれぞれ STD、V3ID を含む。複数系列で共通 |
| 01xx | 5 | 4310・4340 の 7020_01・7120_01 と JH11_101 の 5222_0004 |
| 16xx / 6Lxx | 2 / 1 | 6216 の 8102 と 6216L の 9301 |
| 59xx / 51xx | 1 / 1 | G8518 の 7618 と JH11_51 の 5222 |
| EB 19 1B 11（16進） | 1 | 4310 V2_multi の 3121_01。唯一、全長を8で割った余りが0。他は4 |

分立、電流制御専用、CANopen の上記6本はいずれも `66xx`。末尾から用途や方式は区別できない。DMTool の autoMotorFirmwareVerfication には、取得版から MotorNameDetect で求めた名前と、ParseSelectedFirmware で抽出した名前を MatchFirmwareName に渡す経路がある（@130c6a, 130cdb, 130d8f, 130f99）。末尾4 B が機器側でどう使われるかは未確認。

## V0 対応の根拠

### 機種別の判定

| 機種・系列 | 確認したこと | 判定できないこと |
|---|---|---|
| F12 | [DMTool 2.2.3.0 の更新記録](https://github.com/dmBots/motor-debugging-tool/blob/931a40b1007adb59ac5fd9f94558e58f62fbf762/CHANGELOG.en.md#L23-L35)に新旧自動判定、F12 追加、F12 新 boot の CAN 更新修正を個別に記載 | 新 boot の名称だけでは V0 電文の採用を特定できない。通常側の対応、最低 FW 版も不明 |
| 6012 | F12 と同じ画面項目。従来分岐に 6012 専用の校正処理がある | F12 と同じ型式・FW・通信方式である根拠はない |
| DM-S3519-1EC ／ DM3520-1EC | [説明書 V1.1](https://github.com/dmBots/DM-S3519-1EC/tree/6e9749e25ba723ace1aab0fdda44354b4c6e7718/manual) p.16 に 0x7FF の 33、55。旧ファイルの 6616_02 と 6620_01 も確認 | 6620 で V0 に移行したという記述はない。V0 との併用も不明 |
| DM-J6216L / P | [L](https://github.com/dmBots/DM-J6216L-2EC/tree/c43c4ab0819dd1b0ca9f6db5e3f9106581e51c85/manual)・[P](https://github.com/dmBots/DM-J6216P-2EC/tree/feeb4f113f069ab1b64bfa4771bf6f969d03445d/manual)の各 pp.16–17 に従来設定表。配布名には DM6216 の 8102_0001・0002、DM6216L の 9301_0001 がある | 6216 の特殊ボタン、出力軸校正、FW 番号の大きさから V0 採用を決められない |
| H6215 / 3816 | H6215 は従来設定表と特殊分岐あり。3816 は下記の軸別分岐あり | 特殊分岐は V0 対応表ではない |
| その他 | 説明書索引のうち計27リポジトリで従来の読書き表を確認 | V0 の採否、併用、版の境界は未確認。CAN FD、CSP・CSV・CST、V3/V4、SDK V2 の表記からは決まらない |

調べた全版の .bin のパスに F12、6012、3816 の文字列はなかった。別名・非公開配布は除外できない。DMTool のリリース日と個々の FW の追加日が同じでも対応関係の証拠には使っていない。

### DMTool の機種選択と方式判定

アドレスは[解析した実行ファイル](can-protocol.md#配布物とタスクの突合せ)の ELF 基準。MainWindow::specialMotorSelection は文字列 `F12 / ` に翻訳した 6012 の名称を連結してボタンを1つ作る。ボタンと選択値2の対応は @117ab1–117af7, 117bfd, 117c0d, 117c1a。updateMotorUI は選択値を MainWindow +0x3B38 に保存する（@117790）。

| 選択値 | 表示対象 | 方式判定後に従来側へ進んだ場合の校正ボタン |
|---:|---|---|
| 0 | 通常 | モーター側 calibration_motor、出力側 calibration_output（@151b42, 151b48, 151d7a） |
| 1 | H6215 | 0x7FF、D2=66 の特殊経路（@151ac2, 151da0, 151df2, 151df7） |
| 2 | F12 / 6012 | calibration_motor_6012（@151acb, 151eb0） |
| 3 | 6216 | calibration_motor_6216（@151ad4, 151f60） |
| 4 | 3816 | モーター側 calibration_motor_6216、出力側 calibration_output（@151add, 151e47, 151e7c, 151e8c, 15201a） |

- **校正**では @151a43 で DetectProtocolKind を呼ぶ。0 は失敗、2 は @151be0 へ進み、CAN なら encoder_calibration_v0_can。従来側で初めて @151aa5 の機種値を読む。
- **同定**でも @15141f–15142f の判定値2は @1515e0 へ進み、CAN なら param_calibration_v0_can。従来側は @151443 で機種値を読み、選択値2は `01 00 55 5B 01 00 00 00`、1は `01 00 99 00 00 00 00 00` の特殊経路を通る（@15145b, 151464, 1516ba, 1516e1, 15170a）。
- **更新**では RunFirmwareUpgradeSync と firmwareUpgrage が TaskManager +0x3B4 の方式判定値を参照する。2かつ CAN なら firmware_upgrade_v0_can を選ぶ（@11f653, 11fab4, 11ffbf, 12f0d6, 12f4ab, 12f660, 12f8b0）。この経路でボタン番号2と判定値2を同一視できない。
- **画面表示**では ProbeOnce の戻り値を TaskManager +0x3B4 に格納し（@28c09d, 28c0ea）、DetectProtocolKind は保持値も読む（@1411c1）。検出後に判定値2を newProtoCheckBox に反映する（@141377–1413aa）。同梱 ui_mainwindow.h の初期状態は無効・未チェック。版読出、更新、同期の終了処理には値を0に戻す分岐もある（@f8cdd, 131bad, 14f910）。チェック表示単独では、どの機器・どの問い合わせで判定したかが残らない。

## 配布履歴の全数照合

| 索引の略号 | 固定した master の先端 | 到達コミット | 履歴全体の異なる .bin | 先端にある内容 | 履歴だけにある内容 |
|---|---|---:|---:|---:|---:|
| GH | [GitHub motor-firmware](https://github.com/dmBots/motor-firmware/tree/d4669da3198b77750cff42f8c7d60d8106f15f61) | 46 | 163 | 65 | 98 |
| GE | [Gitee motor-firmware](https://gitee.com/kit-miao/motor-firmware/tree/d25b6432376458911a2e51227e2578c009154d25) | 48 | 167 | 65 | 102 |
| CO | [GitHub dm_canopen](https://github.com/dmBots/dm_canopen/tree/f6a822d9a8f691ae3c65e1d0a8e4d22c1407ab80) | 25 | 11 | 6 | 5 |
| 内容で重複排除した合計 | 3配布元 | — | 177 | 70 | 107 |

GH と GE の先端の .bin は全件一致した。履歴に限ると GE にだけ DM3520_6620_01、DM8006(V4)_V7318_06、DM8009(V4)_V7318_06、hub_5406_03 がある。CO の DM5701_5350_01 は GH・GE と同じ内容。合計には GM62_Sen の3本を含めた。したがってモーター向けの候補は174本で、うち履歴のみは104本。旧版という分類は先端から消えたかどうかに基づく。先端の「历史固件」ディレクトリに残るものは先端側に数えた。

**同名異内容**は以下の5組。DM1h10L はどちらも50,780 Bで、ファイルサイズを併用しても識別できない。

| ファイル名 | SHA-256 の先頭12桁（初出順） |
|---|---|
| APP_DM4310(48V_mult)_V6041_05.bin | b0077569556d / d29564ba3179 |
| APP_DM4310(V3_mult)_V5041_05.bin | 5760dca29e71 / 5d158a73a1eb |
| APP_DM4340(48V_mult)_V6141_05.bin | a846427080e0 / 6b5de91f8552 |
| APP_DM4340(V3_mult)_V5141_05.bin | f78592aead75 / 17f53b39dafd |
| APP_DM1h10L(V3)_V6717_02.bin | 7574029fc3f1 / 93762f86dc09 |

### イメージ形式と通信方式

177本すべてを同梱の ParseUpgradeImageHeader にメモリ上で渡した。1024 B以上の全件で解析関数は true を返したが、構造体 +1 の識別子一致フラグは全件 false だった。全バイト列中にも ASCII の DMKJ、JKMD はなかった。対照入力は1023 Bで解析失敗、1024 Bのゼロ列で解析成功・識別子不一致、同じ長さで先頭4 Bを各識別子に置き換えた場合は両方一致した。

@2e84ea–2e855f の戻り値と識別子フラグは別。FirmwareUpgradeV0Task は @2bbb74 で不一致を検出すると警告を記録し、@2bc242 または @2bc24d から @2bbb81 に合流する。**不一致だけで V0 非対応とも、更新可能とも判定できない。** ブートローダーが受け付けるかは未確認。

ファイル全体のバイト頻度から求めた Shannon エントロピーは 7.989864～7.998180 bit/byte。モーター候補174本に絞ると下限は 7.995583。`_enc` の有無にかかわらず高い。先頭が ELF、ZIP（PK 03 04）、gzip の識別子に一致するものはなかった。4 B境界ごとにリトルエンディアンで、初期 SP 候補（上位8 bit が 10 または 20、4 B整列）と直後の3つの例外ハンドラー候補（上位8 bit が 08 の奇数、いずれも16進）を探したが、一致は0件。この検索条件外の配置は未調査。圧縮・暗号化等の区別や CPU 命令列の位置は特定できなかった。今回の配布履歴から [V0 の未解決フィールド](can-fields.md#再現と未解決項目)の意味を確定できる送信側実装は得られていない。

### 再現手順と資料の限界

1. 上記3つの先端から `git rev-list` と各コミットの `git ls-tree -rz` で .bin を列挙し、Git blob と SHA-256 で照合した。FW 一覧の history は出現した配布元、present は先端にもある配布元、ハイフンは先端にないことを表す。first_seen は同一内容の最古のコミット日付。source は同一内容を確認できる代表パスで、改名時には first_seen より後のコミットになる。aliases は同一内容の別ファイル名。v0_magic は先頭識別子だけの判定。
2. GitHub dmBots の機種別31リポジトリで manual 配下の PDF を列挙。DM-J8520P-2EC は[対象ツリー](https://github.com/dmBots/DM-J8520P-2EC/tree/c56c796e3de69e30e866c750e3e26fba5a3e2fe3/manual)に PDF がなく、30リポジトリの56件が対象。D5730-1EE 配下の資料は D5730-1EC と同じファイルで、重複を除くと55本。1EE 固有の仕様とは扱わない。Gitee の追加3機種 [J4310PM](https://gitee.com/kit-miao/DM-J4310PM-2EC/commit/037bd44c08a19e1046653bc882526ff21ffd1f40)、[J4340M](https://gitee.com/kit-miao/DM-J4340M-2EC/commit/3b39a8c15082922a558ba151322a13ae639973b8)、[J4340PM](https://gitee.com/kit-miao/DM-J4340PM-2EC/commit/a5245bfb111d6c140ec7ec188ed5d6c38fbc17f3) は調査時点の先端が空。履歴に図面と3Dモデルがあるが、FW・説明書は見つからなかった。
3. 説明書は Git blob を突合し、各ページの抽出テキストを NFKC 正規化、空白除去、小文字化。0x7FF、STD、CANID_L、CANID_H、0x33 または 0x55、RID が並ぶ表を検索した。両方があるのは46件、27リポジトリ。索引のページは PDF 先頭から1始まりで、ハイフンは当該パターンを抽出できなかったことを示す。G6220、J10010、J6006 の資料からはこの組を抽出できなかった。
4. 0x770、0x7B0、0x7FD、0x7FE、GET_DEV_INFO、MOTOR_PARAM_GET、DMKJ、新协议、新通信协议、新通讯协议、新架构、新框架、V0协议、协议V0、new protocol、new communication protocol の一致は機種別 PDF の抽出テキストで0件。図中だけの表記や非公開資料は対象外。特に 0x7FF は 0x7FFF の部分一致を除く。従来設定を記載した資料でも、V0 を併用する可能性がある。
5. GH・GE の履歴にある Markdown、TXT、DOCX の23種類も調査。DOCX は word/document.xml の段落を連結して抽出した。F12、6012、3816、新协议、新通讯、新通信、新架构、V0协议、0x770、0x7B0、新框架 の一致はなかった。

## 対応を確定するための記録

機種、ドライバー基板、FW・副版、ブート版、対象 ID と接続経路の分かる公式 GUI の両方向ログを用いる。単一対象の記録から以下の順で判定する。今回、実機操作・書換え・GUI による送受信は行っていない。

| 記録された事実 | 記載できる結論 |
|---|---|
| 通常宛先への 00/01 に、送信元ペア・CRC・長さが合う44 B以上の P と有効なアプリ版が返る | 当該機種・版の通常側で V0 機器照会に対応 |
| ブート探索時にだけ 00/01 に応答する | ブート側の機器照会のみ確認。通常側と FW 更新の完走は未確認 |
| 従来方式の RID 14 と37の返信が一致する | 従来版の照会に対応。V0 併用の有無は別途記録 |
| 校正・同定等の V0 コマンドに応答する | その操作の結果コードを確認。非対応の返信と正常完了を区別する |
| 無応答、別機器の応答、画面のチェックだけ、FW ファイル名のみ | 判定保留 |

この区別により、通常側とブート側が別方式の機器や、一部の設定だけ従来方式を使う機器を1個の対応フラグにまとめずに済む。
