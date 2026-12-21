[Home](../../README.md) / Guide / インストール

# インストール

x86_64 Linux および Windows（`gs_usb`）環境への `dm-tool`（GUI・CLI 統合バイナリ）の導入、更新、削除、および動作要件をまとめています。

> [!NOTE]
> 配布バイナリの対象は **x86_64 Linux（glibc 2.39 以降）** および **x86_64 Windows（`gs_usb`）** です。Windows 版は実機でのテストを十分に行っていないため、問題があれば報告してください。macOS 向けの配布はありません。

---

## 導入方法の選び方

| 方法 | 適した環境 | アプリメニュー登録 | 自動更新 |
|---|---|---|---|
| **APT リポジトリ** | Ubuntu 24.04 以降 | 自動 | `apt upgrade` |
| **RPM パッケージ** | Fedora 44 以降 | 自動 | 新版 RPM で上書き |
| **Windows ZIP アーカイブ** | x86_64 Windows（`gs_usb` アダプタ） | なし（展開先から起動） | 再展開 |
| **mise** | ツール管理に `mise` を使用している環境（Linux） | `postinstall` で自動 | `mise use` |
| **Cargo** | ソースからビルドしたい環境 / CLI のみ導入 | Linux は `dm-tool desktop install` | 再インストール |
| **tar.gz アーカイブ** | 管理者権限なしで任意ディレクトリに置きたい環境（Linux） | `./dm-tool desktop install` | 再展開 |

---

## Ubuntu（APT リポジトリ）

Ubuntu 24.04 以降では APT リポジトリを登録して導入します。依存パッケージとアプリメニュー（**DAMIAO Motor Debug Tool**）も自動で設定されます。

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
sudo apt update && sudo apt install dm-tool
```

**更新**

```sh
sudo apt update && sudo apt upgrade
```

**アンインストール**

```sh
sudo apt remove dm-tool
sudo rm /etc/apt/sources.list.d/dm-tool.sources
```

---

## Windows（ZIP アーカイブ・`gs_usb`）

> [!NOTE]
> Windows 版は `gs_usb` 互換アダプタ（CANable / candleLight 等）を対象としており、実機でのテストはまだ十分に行っていません。

1. [最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) から `dm-tool-<版>-windows-x86_64.zip` と `SHA256SUMS` をダウンロードします。
2. PowerShell でチェックサムを検証して任意のフォルダへ展開します。

```powershell
$zip = "dm-tool-<版>-windows-x86_64.zip"
(Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
Select-String -Path SHA256SUMS -Pattern $zip
Expand-Archive -Path $zip -DestinationPath .\dm-tool
```

3. 展開先ディレクトリで動作確認と GUI 起動を行います。

```powershell
.\dm-tool\dm-tool.exe feedback 002 1101234567892A35 011:002
.\dm-tool\dm-tool.exe gui
```

- **WinUSB ドライバ**: 多くの candleLight 互換基板は WCID により WinUSB ドライバが自動割当されます。**Device manager** で `Unavailable` と表示される場合は、[Zadig](https://zadig.akeo.ie/) 等で対象インターフェースに `WinUSB` ドライバを割り当て、他の CAN ツールを閉じてから再読込してください。
- **更新・アンインストール**: 新版 ZIP で上書き展開して更新し、展開ディレクトリを削除してアンインストールします。

---

## その他の導入方法（Linux / Cargo）

以下の手順では、あらかじめ導入したいバージョンを変数へ設定しておきます。最新版を使う場合はそのまま実行し、特定の版を指定したい場合は `tag` にリリースタグ（例: `v0.7.0`）を設定してください。

```sh
tag=$(basename "$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)")
version=${tag#v}
base="https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v$version"
asset="dm-tool-$version-linux-x86_64"
```

<details>
<summary><b>Fedora 44（RPM パッケージ・SHA-256 検証付き）</b></summary>

```sh
curl -fLO "$base/SHA256SUMS"
curl -fLO "$base/$asset.rpm"
grep -F "  $asset.rpm" SHA256SUMS | sha256sum -c -
sudo dnf install "./$asset.rpm"
```

- **更新**: 新しい版の RPM で上記と同じコマンドを実行します。
- **アンインストール**: `sudo dnf remove dm-tool`

</details>

<details>
<summary><b>mise（GitHub バックエンド）</b></summary>

`postinstall` により、導入と更新のたびにアプリメニューへの登録も自動で行われます。

```sh
tool='github:kotek-7/damiao-motor-debug-tool'
mise use -g "${tool}[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@$version"
mise exec -- dm-tool --version
```

- **更新**: `mise use -g "${tool}@新しい版"`
- **アンインストール**:

```sh
mise exec -- dm-tool desktop uninstall
mise unuse -g "$tool"
```

</details>

<details>
<summary><b>Cargo（ソースからビルド）</b></summary>

Rust 1.100.1（[mise.toml](../../mise.toml) 参照）、C リンカー、`pkg-config` が必要です。

```sh
cargo install --locked --git https://github.com/kotek-7/damiao-motor-debug-tool.git --tag "$tag" --features gui dm-tool
dm-tool desktop install
```

CLI のみ必要な場合は `--features gui` と `dm-tool desktop install` を省略できます。

- **更新**: `$tag` を新しい版に変えて再度 `cargo install` を実行します。
- **アンインストール**:

```sh
dm-tool desktop uninstall
cargo uninstall dm-tool
```

</details>

<details>
<summary><b>tar.gz アーカイブ（任意ディレクトリへの展開）</b></summary>

```sh
curl -fLO "$base/$asset.tar.gz"
curl -fLO "$base/SHA256SUMS"
grep -F "  $asset.tar.gz" SHA256SUMS | sha256sum -c -
mkdir -p "$asset"
tar xzf "$asset.tar.gz" -C "$asset"
cd "$(dirname "$(find "$asset" -type f -name dm-tool -print -quit)")"
./dm-tool desktop install
```

- 展開先ディレクトリを移動した場合や新版を展開した場合は、移動先で `./dm-tool desktop install` を再実行してください。
- **アンインストール**: `./dm-tool desktop uninstall` を実行したあと、展開ディレクトリを削除します。

</details>

---

## 導入後の動作確認

パッケージ・Cargo・`mise` で導入した場合は `dm-tool` をそのまま実行します（`.tar.gz` の場合は展開ディレクトリで `./dm-tool` とします）。

```sh
# 1. CAN 接続を使わないオフライン復号テスト
dm-tool feedback 002 1101234567892A35 011:002

# 2. GUI を起動
dm-tool gui
```

1 行目の末尾に `MOS 42 °C winding 53 °C` と表示されれば CLI の動作は正常です。

---

## 動作要件と依存ツール

`.deb` / `.rpm` パッケージでは必要な依存関係が自動で導入されます。`mise`・Cargo・`.tar.gz`（Linux）や Windows で導入する場合は、用途に応じて以下の環境を用意してください。

| 機能 | 必要な環境・ツール |
|---|---|
| **Linux GUI 描画** | X11 または Wayland セッション、OpenGL / EGL ドライバ、XKB ライブラリ |
| **Linux CAN 列挙** | `iproute2`（`ip` コマンド） |
| **Linux GUI からのリンク起動・速度変更** | `pkexec`（polkit） |
| **Linux SLCAN シリアル基板の割り当て** | `can-utils`（`slcand`） |
| **Linux メニュー登録・GUI からマニュアルを開く** | `xdg-utils` |
| **Windows `gs_usb` 接続** | 64 bit Windows、OpenGL 対応 GPU ドライバ、対象アダプタへの WinUSB ドライバ割当（未割当時は Zadig 等） |

---

次のステップ: **[Getting Started](getting-started.md)** でvcan 上の模擬モーターまたは実機へ接続してみましょう。
