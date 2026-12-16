# Linuxへのインストール

GitHub ReleasesではGUIとCLIを含む `dm-tool` を配布しています。バイナリはUbuntu 24.04でビルドしたx86_64用です。動作確認には `dm-tool --version` または下記のオフライン診断を使えます。

[公開済みの最新版](https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)を選ぶ場合は次の行を実行します。特定の版を導入する場合は、そのReleaseに表示されたタグを `tag` に設定します。

```sh
tag=$(basename "$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/kotek-7/damiao-motor-debug-tool/releases/latest)")
```

## 選んだ版を導入する

```sh
version=${tag#v}
base="https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v$version"
asset="dm-tool-$version-linux-x86_64"
```

## Ubuntu・Fedora

**Ubuntu 24.04** ではdebを取得し、依存ライブラリと一緒にインストールします。

```sh
curl -fLO "$base/SHA256SUMS"
curl -fLO "$base/$asset.deb"
grep -F "  $asset.deb" SHA256SUMS | sha256sum -c -
sudo apt install "./$asset.deb"
```

**Fedora 44** では同じ手順でrpmを選びます。

```sh
curl -fLO "$base/SHA256SUMS"
curl -fLO "$base/$asset.rpm"
grep -F "  $asset.rpm" SHA256SUMS | sha256sum -c -
sudo dnf install "./$asset.rpm"
```

アプリのメニューに **DAMIAO Motor Debug Tool** が追加され、パッケージを削除すると消えます。

どちらもローカルファイルから導入します。新しい版へ更新するには、その版のパッケージを取得して同じインストール操作を実行します。削除は `sudo apt remove dm-tool` または `sudo dnf remove dm-tool` です。

## mise

GitHubバックエンドからLinux用アーカイブを指定します。`postinstall` は、導入と更新のたびにアプリのメニューへ登録します。

```sh
tool='github:kotek-7/damiao-motor-debug-tool'
mise use -g "${tool}[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@$version"
mise exec -- dm-tool --version
```

更新は `mise use -g "${tool}@新しい版"` です。削除は次の順に実行します。

```sh
mise exec -- dm-tool desktop uninstall
mise unuse -g "$tool"
```

## Cargo

タグに対応するソースからビルドします。Rust 1.100.1、Cリンカー、pkg-configを使用します。

```sh
cargo install --locked --git https://github.com/kotek-7/damiao-motor-debug-tool.git --tag "$tag" --features gui dm-tool
dm-tool desktop install
```

2行目でアプリのメニューに登録します。

CLIだけ必要な場合は `--features gui` と2行目を省略できます。更新はタグを替えて再度インストールします。削除は `dm-tool desktop uninstall` の後に `cargo uninstall dm-tool` を実行します。

## tar.gz

アーカイブは任意のディレクトリに展開して使用できます。

```sh
curl -fLO "$base/$asset.tar.gz"
curl -fLO "$base/SHA256SUMS"
grep -F "  $asset.tar.gz" SHA256SUMS | sha256sum -c -
mkdir -p "$asset"
tar xzf "$asset.tar.gz" -C "$asset"
cd "$(dirname "$(find "$asset" -type f -name dm-tool -print -quit)")"
./dm-tool desktop install
```

最後の行で、展開した場所の `dm-tool` をアプリのメニューに登録します。ディレクトリを移したときと新版を展開したときは、その場所でもう一度実行してください。削除するときは `./dm-tool desktop uninstall` の後に展開ディレクトリを取り除きます。

## 起動と動作環境

パッケージやCargoで導入した場合は次のコマンドを使います。tar.gzでは展開ディレクトリで各行の先頭を `./dm-tool` にしてください。

```sh
dm-tool feedback 002 1101234567892A35 011:002
dm-tool gui
```

1行目はCAN接続を使わず、末尾に `MOS 42 °C winding 53 °C` と表示します。2行目はGUIを起動します。GUIはX11またはWaylandのグラフィカルセッション、OpenGL/EGL・表示ドライバ、XKBのライブラリを使用します。SocketCANの列挙にはiproute2、メニューへの登録とGUIからマニュアルを開く操作にはxdg-utilsが必要です。miseやtar.gzで導入する場合、これらはOS側で用意してください。配布バイナリの対象はglibc 2.39以降です。
