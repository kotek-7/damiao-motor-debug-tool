[Home](../../README.md) / Guide / インストール

# インストール

`dm-tool`（GUI・CLI 統合バイナリ）の Linux および Windows への導入、更新、削除の手順と動作要件をまとめています。

> [!NOTE]
> - **対応環境**: x86_64 Linux（glibc 2.39 以降）と、`gs_usb` 互換アダプタを使う x86_64 Windows です。Windows 版は実機でのテストを十分に行っていないため、問題があれば報告してください。
> - **対象外**: macOS、Windows での `gs_usb` 以外の変換基板と模擬モーター、UART 経路には対応していません。詳細は [機能対応表](compatibility.md) を参照してください。

---

## 導入方法の選び方

| OS | 方法 | 適した環境 | アプリメニュー登録 | 更新方法 |
|---|---|---|---|---|
| **Linux** | [APT リポジトリ](#ubuntuapt-リポジトリ) | Ubuntu 24.04 以降 | 自動 | `apt upgrade` |
| **Linux** | [RPM パッケージ](#その他の-linux-環境) | Fedora 44 以降 | 自動 | 新版 RPM で上書き |
| **Linux** | [mise](#その他の-linux-環境) | ツール管理に `mise` を使用している環境 | `postinstall` で自動 | `mise use` |
| **Linux** | [tar.gz アーカイブ](#その他の-linux-環境) | 管理者権限なしで任意のディレクトリに置く環境 | `./dm-tool desktop install` | 再展開 |
| **Windows** | [Scoop](#scoop) | パッケージマネージャ（`scoop`）で管理する環境 | 自動（スタートメニュー） | `scoop update dm-tool` |
| **Windows** | [MSI インストーラ](#msi-インストーラ) | インストーラで導入・PATH 登録する環境 | 自動（スタートメニュー） | 新版 MSI で上書き |
| **Windows** | [mise](#その他の-windows-導入方法) | ツール管理に `mise` を使用している環境 | なし | `mise use` |
| **Windows** | [ZIP アーカイブ](#その他の-windows-導入方法) | ポータブル版として任意のディレクトリに置く環境 | なし（展開先から起動） | 再展開 |
| **共通** | [Cargo](#ソースからのビルドcargo) | ソースからビルドする環境、CLI のみ使う環境 | Linux は `dm-tool desktop install` | 再インストール |

---

## Ubuntu（APT リポジトリ）

依存パッケージとアプリメニュー（**DAMIAO Motor Debug Tool**）も自動で設定されます。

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

## その他の Linux 環境

導入するバージョンを変数へ設定してから、環境に合う手順を実行します。最新版を使う場合はそのまま実行し、特定の版を使う場合は `tag` にリリースタグ（例: `v0.7.0`）を設定してください。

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

## Windows

### Scoop

管理者権限は不要です。導入すると `dm-tool` が PATH に追加され、スタートメニューに **DAMIAO Motor Debug Tool** が登録されます。

```powershell
scoop install https://kotek-7.github.io/damiao-motor-debug-tool/scoop/dm-tool.json
```

**更新**

```powershell
scoop update dm-tool
```

**アンインストール**

```powershell
scoop uninstall dm-tool
```

### MSI インストーラ

現在のユーザー（`%LocalAppData%\Programs\DAMIAO Motor Debug Tool`）へ導入するインストーラです。管理者権限なしで実行でき、スタートメニュー登録・ユーザー PATH 追加・「インストールされているアプリ」からのアンインストールに対応しています。

1. [最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) から `dm-tool-<版>-windows-x86_64.msi` と `SHA256SUMS` をダウンロードします。
2. ダウンロード先の PowerShell で SHA-256 を照合し、`True` と表示されたらインストーラを実行します。

```powershell
$msi = "dm-tool-<版>-windows-x86_64.msi"
$line = (Select-String -Path SHA256SUMS -SimpleMatch $msi).Line
(Get-FileHash -Algorithm SHA256 $msi).Hash -eq ($line -split '\s+')[0]
Start-Process msiexec.exe -Wait -ArgumentList "/i `"$msi`""
```

- **起動**: スタートメニューの **DAMIAO Motor Debug Tool**、または新しく開いた端末で `dm-tool gui` を実行します。
- **更新**: 新しい版の `.msi` を実行すると自動で上書き更新されます。
- **アンインストール**: Windows の **設定 → アプリ → インストールされているアプリ** から **DAMIAO Motor Debug Tool** をアンインストールします。

### その他の Windows 導入方法

<details>
<summary><b>mise（GitHub バックエンド）</b></summary>

```powershell
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-windows-x86_64.zip]@latest'
mise exec -- dm-tool --version
```

- 特定の版を指定する場合は `@latest` を `@<版>`（例: `@0.10.0`）に置き換えます。
- **更新**: `mise use -g 'github:kotek-7/damiao-motor-debug-tool@新しい版'`
- **アンインストール**: `mise unuse -g github:kotek-7/damiao-motor-debug-tool`

</details>

<details>
<summary><b>ZIP アーカイブ（ポータブル版・SHA-256 検証付き）</b></summary>

1. [最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest) から `dm-tool-<版>-windows-x86_64.zip` と `SHA256SUMS` をダウンロードします。
2. ダウンロード先の PowerShell で SHA-256 を照合し、`True` と表示されたら展開します。

```powershell
$zip = "dm-tool-<版>-windows-x86_64.zip"
$line = (Select-String -Path SHA256SUMS -SimpleMatch $zip).Line
(Get-FileHash -Algorithm SHA256 $zip).Hash -eq ($line -split '\s+')[0]
Expand-Archive -Path $zip -DestinationPath .\dm-tool
```

3. GUI を起動します。

```powershell
.\dm-tool\dm-tool.exe gui
```

- **更新**: 展開ディレクトリを削除してから新しい版を展開します。
- **アンインストール**: 展開ディレクトリを削除します。

</details>

### WinUSB ドライバの割り当て

アダプタへの接続には WinUSB ドライバを使います。candleLight 互換基板の多くでは、接続時に Windows が自動で割り当てます。**Device manager** でアダプタが `Unavailable` と表示される場合は、次の順に対処します。

1. 同じアダプタを使っている他の CAN ツールを閉じます。
2. [Zadig](https://zadig.akeo.ie/) などで、アダプタの CAN インターフェースに `WinUSB` を割り当てます。
3. **Device manager** の再読込ボタンを押し、`Ready` と表示されることを確認します。

---

## ソースからのビルド（Cargo）

Rust 1.100.1（[mise.toml](../../mise.toml) 参照）に加えて、Linux では C リンカーと `pkg-config`、Windows では MSVC ビルドツールが必要です。`<版>` はリリースのバージョン番号に置き換えてください。

```sh
cargo install --locked --git https://github.com/kotek-7/damiao-motor-debug-tool.git --tag "v<版>" --features gui dm-tool
```

- **CLI のみ導入**: `--features gui` を省略します。
- **アプリメニュー登録（Linux）**: GUI を含めて導入したあと `dm-tool desktop install` を実行します。
- **更新**: `<版>` を新しい版に変えて再度実行します。
- **アンインストール**: Linux でアプリメニューへ登録した場合は先に `dm-tool desktop uninstall` を実行し、`cargo uninstall dm-tool` で削除します。

---

## 導入後の動作確認

CAN 接続を使わない復号コマンドで確認します。

```sh
dm-tool feedback 002 1101234567892A35 011:002
```

末尾に `MOS 42 °C winding 53 °C` と表示されれば正常です。`.tar.gz` では展開ディレクトリで `./dm-tool`、Windows の ZIP では `.\dm-tool.exe` に読み替えてください。

---

## 動作要件と依存ツール

`.deb` / `.rpm` パッケージでは依存関係が自動で導入されます。それ以外の方法で導入した場合は、使う機能に応じて用意してください。

| OS | 機能 | 必要な環境・ツール |
|---|---|---|
| **Linux** | GUI 描画 | X11 または Wayland セッション、OpenGL / EGL ドライバ、XKB ライブラリ |
| **Linux** | CAN リンクの列挙 | `iproute2`（`ip` コマンド） |
| **Linux** | GUI からのリンク起動・速度変更 | `pkexec`（polkit） |
| **Linux** | SLCAN シリアル基板の割り当て | `can-utils`（`slcand`） |
| **Linux** | メニュー登録・GUI からマニュアルを開く | `xdg-utils` |
| **Windows** | GUI 描画 | OpenGL 対応の GPU ドライバ |
| **Windows** | CAN 接続 | `gs_usb` 互換アダプタ、[WinUSB ドライバ](#winusb-ドライバの割り当て) |

---

次のステップ: 模擬モーターまたは実機へ接続する → **[Getting Started](getting-started.md)**
