[Home](../../README.md) / Guide / インストール

# インストール

使っている OS と、更新のしかたに合う方法を選びます。

| OS | 方法 | 選ぶ場合 |
|---|---|---|
| Ubuntu 24.04 以降 | [APT](#ubuntuapt) | ほかのパッケージと一緒に `apt upgrade` で更新したい |
| Fedora 44 以降 | [RPM](#fedorarpm) | Fedora で使う |
| Linux | [mise](#linuxmise) | 開発ツールを mise で管理している |
| Linux | [tar.gz](#linuxtargz) | 管理者権限を使わずに、好きなディレクトリに置きたい |
| Windows | [Scoop](#windowsscoop) | コマンドでインストールと更新をしたい |
| Windows | [MSI](#windowsmsi) | インストーラを使いたい |
| Windows | [mise](#windowsmise) | 開発ツールを mise で管理している |
| Windows | [ZIP](#windowszip) | インストールせずに、展開したディレクトリから起動したい |
| Linux / Windows | [Cargo](#cargo) | ソースからビルドしたい、または CLI だけを使いたい |

対応する CPU は x86_64 です。Linux では glibc 2.39 以降が必要です。

> [!NOTE]
> Windows 版は、実際のアダプタとモーターで十分に試していないため、接続や運転に失敗することがあります。失敗した場合は [Issue](https://github.com/kotek-7/damiao-motor-debug-tool/issues) で報告してください。

## Ubuntu（APT）

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
sudo apt update && sudo apt install dm-tool
```

アプリメニューに **DAMIAO Motor Debug Tool** が追加されます。

アンインストールするときは、パッケージとリポジトリの設定を削除します。

```sh
sudo apt remove dm-tool
sudo rm /etc/apt/sources.list.d/dm-tool.sources
```

## Fedora（RPM）

最新版の RPM ファイルとチェックサムをダウンロードし、ファイルが壊れていないことを確かめてからインストールします。更新するときも、同じコマンドを実行します。

```sh
tag=$(basename "$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)")
base="https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/$tag"
asset="dm-tool-${tag#v}-linux-x86_64"
curl -fLO "$base/SHA256SUMS"
curl -fLO "$base/$asset.rpm"
grep -F "  $asset.rpm" SHA256SUMS | sha256sum -c -
sudo dnf install "./$asset.rpm"
```

アンインストールするときは、`sudo dnf remove dm-tool` を実行します。

## Linux（mise）

```sh
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@latest'
```

インストールの最後に `dm-tool desktop install` が実行され、アプリメニューに **DAMIAO Motor Debug Tool** が追加されます。

アンインストールするときは、アプリメニューの登録を先に削除します。

```sh
mise exec -- dm-tool desktop uninstall
mise unuse -g github:kotek-7/damiao-motor-debug-tool
```

## Linux（tar.gz）

最新版のアーカイブとチェックサムをダウンロードし、ファイルが壊れていないことを確かめてから展開します。

```sh
tag=$(basename "$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)")
base="https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/$tag"
asset="dm-tool-${tag#v}-linux-x86_64"
curl -fLO "$base/$asset.tar.gz"
curl -fLO "$base/SHA256SUMS"
grep -F "  $asset.tar.gz" SHA256SUMS | sha256sum -c -
mkdir -p "$asset"
tar xzf "$asset.tar.gz" -C "$asset"
cd "$(dirname "$(find "$asset" -type f -name dm-tool -print -quit)")"
./dm-tool desktop install
```

最後の `./dm-tool desktop install` は、アプリメニューに **DAMIAO Motor Debug Tool** を追加します。メニューには実行ファイルの場所が登録されるため、ディレクトリを移動したときや新しい版を展開したときは、移動先でもう一度実行してください。

アンインストールするときは、`./dm-tool desktop uninstall` を実行してから、展開したディレクトリを削除します。

## Windows（Scoop）

```powershell
scoop install https://kotek-7.github.io/damiao-motor-debug-tool/scoop/dm-tool.json
```

スタートメニューに **DAMIAO Motor Debug Tool** が追加され、端末で `dm-tool` コマンドを使えるようになります。

更新するときは `scoop update dm-tool`、アンインストールするときは `scoop uninstall dm-tool` を実行します。

## Windows（MSI）

1. [最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)から `dm-tool-<版>-windows-x86_64.msi` と `SHA256SUMS` をダウンロードします。
2. ダウンロードしたディレクトリで PowerShell を開き、次のコマンドを実行します。`True` と表示されれば、ファイルは壊れていません。

   ```powershell
   $msi = "dm-tool-<版>-windows-x86_64.msi"
   $line = (Select-String -Path SHA256SUMS -SimpleMatch $msi).Line
   (Get-FileHash -Algorithm SHA256 $msi).Hash -eq ($line -split '\s+')[0]
   ```

3. MSI ファイルを開き、画面の案内に従ってインストールします。管理者権限は必要ありません。

スタートメニューに **DAMIAO Motor Debug Tool** が追加され、新しく開いた端末で `dm-tool` コマンドを使えるようになります。

更新するときは、新しい版の MSI ファイルを開きます。アンインストールするときは、Windows の **設定 → アプリ → インストールされているアプリ** で **DAMIAO Motor Debug Tool** を削除します。

## Windows（mise）

```powershell
mise use -g 'github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-windows-x86_64.zip]@latest'
```

アンインストールするときは、`mise unuse -g github:kotek-7/damiao-motor-debug-tool` を実行します。

## Windows（ZIP）

1. [最新リリース](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)から `dm-tool-<版>-windows-x86_64.zip` と `SHA256SUMS` をダウンロードします。
2. ダウンロードしたディレクトリで PowerShell を開き、次のコマンドを実行します。`True` と表示されれば、ファイルは壊れていません。

   ```powershell
   $zip = "dm-tool-<版>-windows-x86_64.zip"
   $line = (Select-String -Path SHA256SUMS -SimpleMatch $zip).Line
   (Get-FileHash -Algorithm SHA256 $zip).Hash -eq ($line -split '\s+')[0]
   ```

3. ZIP ファイルを展開し、GUI を起動します。

   ```powershell
   Expand-Archive -Path $zip -DestinationPath .\dm-tool
   .\dm-tool\dm-tool.exe gui
   ```

更新するときは、展開したディレクトリを削除してから、新しい版を展開します。

## Cargo

[mise.toml](https://github.com/kotek-7/damiao-motor-debug-tool/blob/main/mise.toml) に記載した版の Rust が必要です。加えて、Linux では C リンカーと `pkg-config`、Windows では MSVC ビルドツールを用意します。`<版>` には、`0.10.0` のようにリリースの版番号を指定します。

```sh
cargo install --locked --git https://github.com/kotek-7/damiao-motor-debug-tool.git --tag "v<版>" --features gui dm-tool
```

CLI だけを使う場合は、`--features gui` を付けずに実行します。

Linux のアプリメニューに追加するには、続けて `dm-tool desktop install` を実行します。追加した場合は、`cargo uninstall dm-tool` でアンインストールする前に `dm-tool desktop uninstall` を実行してください。

## WinUSB ドライバの割り当て

Windows では、`gs_usb` 互換の CAN アダプタに WinUSB ドライバが必要です。candleLight 互換のアダプタの多くでは、PC に接続したときに Windows が自動で割り当てます。

GUI の **Device manager** タブでアダプタが `Unavailable` と表示された場合は、次の順に確認します。

1. 同じアダプタを使っているほかの CAN ツールを終了します。
2. [Zadig](https://zadig.akeo.ie/) を使い、アダプタの CAN インターフェースに WinUSB を割り当てます。
3. **Device manager** タブの再読み込みボタンを押し、表示が `Ready` に変わることを確認します。

## Linux で必要なプログラム

APT と RPM でインストールした場合は、必要なプログラムも一緒にインストールされます。ほかの方法でインストールした場合は、使う機能に応じて用意してください。

| 使う機能 | 必要なもの |
|---|---|
| GUI の表示 | X11 または Wayland、OpenGL / EGL ドライバ、XKB ライブラリ |
| CAN インターフェースの一覧表示 | `iproute2` |
| GUI でのビットレートの変更 | `pkexec`（polkit） |
| SLCAN アダプタ | `can-utils` |
| アプリメニューへの追加、GUI からマニュアルを開く操作 | `xdg-utils` |
