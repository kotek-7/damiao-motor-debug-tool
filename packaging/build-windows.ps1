param(
    [string]$AssetsDir = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$meta = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
$version = ($meta.packages | Where-Object { $_.name -eq "dm-tool" } | Select-Object -First 1).version
if (-not $version) {
    throw "Could not determine dm-tool version"
}
if (-not $AssetsDir) {
    $AssetsDir = Join-Path "dist/assets" $version
}

if (Test-Path "dist/stage/docs") {
    Remove-Item -Recurse -Force "dist/stage/docs"
}
New-Item -ItemType Directory -Force -Path "dist/stage/docs/guide", "dist/stage/docs/images", $AssetsDir | Out-Null

Copy-Item "docs/guide/installation.md", "docs/guide/getting-started.md" "dist/stage/docs/guide/"
$manual = Get-Content -Raw -Encoding utf8 "packaging/manual.md.in"
Set-Content -NoNewline -Encoding utf8 "dist/stage/README.md" ($manual -replace '@command@', '.\dm-tool.exe')
Copy-Item "docs/images/gui-waveforms.png" "dist/stage/docs/images/"

cargo about generate --locked --fail --manifest-path crates/dm-tool/Cargo.toml --config about.toml `
    --features gui --output-file dist/stage/THIRD-PARTY.txt packaging/third-party.hbs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$notices = Get-Content -Raw -Encoding utf8 "dist/stage/THIRD-PARTY.txt"
$required = @(
    "epaint_default_fonts",
    "Source Foundry Authors",
    "Bitstream Vera",
    "emoji-icon-font.ttf",
    "Ubuntu Font Licence v1.0",
    "SIL Open Font License 1.1",
    "Rich Felker",
    "Frank Denis",
    "Copyright 2014-2020 The Rust Project Developers",
    "John McNamara",
    "Phosphor Icons",
    "socketcan",
    "nusb"
)
foreach ($entry in $required) {
    if (-not $notices.Contains($entry)) {
        throw "missing notice: $entry"
    }
}

$target = "x86_64-pc-windows-msvc"
dist build --artifacts=local --target $target --tag "v$version"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$archive = "dm-tool-$target.zip"
$archivePath = Join-Path "target/distrib" $archive
$shaPath = "$archivePath.sha256"
$expected = ((Get-Content -Raw $shaPath).Trim() -split '\s+')[0].ToLowerInvariant()
$actual = (Get-FileHash -Algorithm SHA256 $archivePath).Hash.ToLowerInvariant()
if ($actual -ne $expected) {
    throw "checksum mismatch for ${archive}: expected $expected, got $actual"
}

$destName = "dm-tool-$version-windows-x86_64.zip"
$destPath = Join-Path $AssetsDir $destName
Copy-Item $archivePath $destPath
Set-Content -Encoding ascii (Join-Path $AssetsDir "SHA256SUMS.windows") "$actual  $destName"
