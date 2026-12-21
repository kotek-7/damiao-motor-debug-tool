[Home](../../README.md) / Contributing / 開発とテスト

# 開発とテスト

## 開発環境を準備する

Rust のバージョンは [mise.toml](../../mise.toml) で指定しています。[mise](https://mise.jdx.dev/) を使う場合は、リポジトリのルートで `mise install` を実行すると、同じバージョンの Rust がインストールされます。

Rust のほかに、次のものが必要です。

| OS | 必要なもの |
|---|---|
| Linux | C リンカー、`pkg-config` |
| Windows | MSVC ビルドツール |

ビルドした GUI は、次のコマンドで起動します。

```sh
cargo run --locked -p dm-tool --features gui -- gui
```

## 変更を確認する

プルリクエストを作成する前に、次のコマンドを実行します。CI でも同じコマンドを実行します。

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo build --locked --workspace --all-features
```

これらのコマンドは、CAN アダプタやモーターがなくても実行できます。変更した内容によっては、次の試験も実行します。

| 変更した内容 | 実行する試験 | CI での実行 |
|---|---|:---:|
| `gui` フィーチャーの有無で変わるコード | [GUI を含まない構成の検査](#gui-を含まない構成を検査する) | ○ |
| CAN の送受信、模擬モーター | [`vcan` を使う試験](#vcan-で通信を試験する) | ○ |
| CAN インターフェースの設定、自動再接続 | [仮想マシンでの試験](#仮想マシンで試験する) | ○ |
| GUI のキーボード操作、読み上げ | [Orca での試験](#スクリーンリーダーでの操作を試験する) | 手動 |
| 配布物、導入手順 | [配布物の試験](#配布物を試験する) | ○ |
| Windows の `gs_usb` の通信 | 実物のアダプタで確認する | — |

## GUI を含まない構成を検査する

```sh
cargo clippy --locked --workspace --all-targets --no-default-features -- -D warnings
```

## `vcan` で通信を試験する

Linux の仮想 CAN インターフェース `vcan` を使い、複数のプロセスの間で実際に通信します。インターフェースは 2 つ必要で、一方を CAN FD 用、もう一方を Classic CAN 用にします。

```sh
sudo modprobe vcan
sudo ip link add vcanA mtu 72 type vcan   # CAN FD
sudo ip link add vcanB mtu 16 type vcan   # Classic CAN
sudo ip link set vcanA up
sudo ip link set vcanB up

export DM_VCAN_A=vcanA DM_VCAN_B=vcanB
cargo test --locked -p can --test vcan -- --ignored --exact two_channel_round_trip
cargo test --locked -p dm-tool --test vcan -- --ignored --exact separate_motor_process_and_isolated_reader
cargo test --locked -p dm-tool --test vcan -- --ignored --exact independent_virtual_motors_add_stop_and_reconnect_on_vcan
```

| 試験 | 確認する動作 |
|---|---|
| `two_channel_round_trip` | CAN FD と Classic CAN のフレームを送受信でき、もう一方のチャネルには届かない |
| `separate_motor_process_and_isolated_reader` | 2 台の模擬モーターのうち、1 台のレジスタだけを変更できる。ID、RID、チャネルが誤っている場合はタイムアウトになる |
| `independent_virtual_motors_add_stop_and_reconnect_on_vcan` | 模擬モーターを追加、停止しても、ほかの模擬モーターの設定が保たれる |

## 仮想マシンで試験する

QEMU の仮想マシンの中で、`vcan` の試験に加え、CAN インターフェースの作成と削除、切断と自動再接続、SLCAN の設定を試験します。PC のネットワーク設定は変わりません。

x86_64 の Linux に、次のものを用意します。

- QEMU（`qemu-system-x86`）、`busybox-static`、`iproute2`、`can-utils`、`cpio`、`zstd`、`xz`、`python3`、`binutils`
- 読み取り可能なカーネルイメージと、同じバージョンのカーネルモジュール。Ubuntu のパッケージから取り出す方法は、[ci.yml](../../.github/workflows/ci.yml) にあります。

```sh
export VCAN_KERNEL="/path/to/boot/vmlinuz-$(uname -r)"
export VCAN_MODULES="/lib/modules/$(uname -r)"
cargo fetch --locked
cargo build --locked --workspace --all-features
bash scripts/test-vcan-guest.sh
```

`/dev/kvm` を読み書きできる場合は、KVM を使って短い時間で終了します。

## スクリーンリーダーでの操作を試験する

キーボードだけで GUI を操作し、各操作の結果をスクリーンリーダーの Orca が読み上げることを確認します。探索、レジスタの書き込み、運転、波形の保存、CANopen の操作が対象です。

ローカルに環境を準備しない場合は、GitHub Actions で実行できます。リポジトリへの書き込み権限が必要です。

```sh
gh workflow run ci.yml --ref <branch> -f orca_speech=true
```

ローカルで実行する場合は、仮想マシンを使う方法と、PC で直接実行する方法があります。

```sh
cargo fetch --locked

# 仮想マシンで実行する。VCAN_KERNEL と VCAN_MODULES が必要
bash scripts/test-orca-guest.sh

# PC で直接実行する。起動済みの vcan0 が必要
bash scripts/test-orca.sh
```

<details>
<summary>ローカルでの実行に必要な Ubuntu のパッケージ</summary>

```sh
sudo apt-get install xvfb xauth x11-utils libxtst6 libxkbcommon-x11-0 libgl1-mesa-dri dbus-daemon \
  orca speech-dispatcher-espeak-ng python3-gi gir1.2-atspi-2.0
```

</details>

## 配布物を試験する

配布するファイルを生成し、インストール、起動、アンインストールができることを確認します。

**Linux**

`cargo-dist`、`nfpm`、`cargo-about`、`jq`、Docker が必要です。Ubuntu と Fedora のコンテナで、`.deb` と `.rpm` をインストールします。

```sh
bash packaging/build.sh dist/candidates
bash packaging/test-distribution.sh dist/candidates
```

**Windows**

`cargo-dist`、`cargo-about`、WiX Toolset v5 と `WixToolset.UI.wixext` が必要です。実行した PC に MSI をインストールし、確認した後に削除します。

```powershell
pwsh -File packaging/build-windows.ps1 dist/candidates-windows
pwsh -File packaging/test-distribution-windows.ps1 dist/candidates-windows
```

CI で使っているツールのバージョンは、[ci.yml](../../.github/workflows/ci.yml) にあります。

変更履歴の生成方法を変更した場合は、`git-cliff` を用意して `bash packaging/test-changelog.sh` を実行します。
