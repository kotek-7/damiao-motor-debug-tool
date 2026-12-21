param(
    [string]$AssetsDir = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

Add-Type -AssemblyName System.IO.Compression.FileSystem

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
# ZIP展開版はその場実行、MSI導入版はPATH上のコマンド名で案内する。
Set-Content -NoNewline -Encoding utf8 "dist/stage/README.md" ($manual -replace '@command@', '.\dm-tool.exe')
Set-Content -NoNewline -Encoding utf8 "dist/stage/system-manual.md" ($manual -replace '@command@', 'dm-tool')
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

$zipName = "dm-tool-$version-windows-x86_64.zip"
$zipDestPath = Join-Path $AssetsDir $zipName
Copy-Item $archivePath $zipDestPath

# Scoop等のショートカットアイコンに使うicon.icoをZIPルートへ同梱し、MSI用にdm-tool.exeを取り出す。
$zipFull = (Resolve-Path $zipDestPath).Path
$iconFull = (Resolve-Path "crates/dm-tool/assets/icon.ico").Path
$stagedExe = Join-Path (Resolve-Path "dist/stage").Path "dm-tool.exe"
$zip = [System.IO.Compression.ZipFile]::Open($zipFull, [System.IO.Compression.ZipArchiveMode]::Update)
try {
    $exeEntry = $zip.GetEntry("dm-tool.exe")
    if ($null -eq $exeEntry) {
        throw "dm-tool.exe not found in $zipName"
    }
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($exeEntry, $stagedExe, $true)

    $existingIcon = $zip.GetEntry("icon.ico")
    if ($null -ne $existingIcon) {
        $existingIcon.Delete()
    }
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $zip,
        $iconFull,
        "icon.ico",
        [System.IO.Compression.CompressionLevel]::Optimal
    ) | Out-Null
} finally {
    $zip.Dispose()
}

$zipHash = (Get-FileHash -Algorithm SHA256 $zipDestPath).Hash.ToLowerInvariant()

$msiVersion = ($version -split '-')[0]
$msiName = "dm-tool-$version-windows-x86_64.msi"
$msiDestPath = Join-Path $AssetsDir $msiName
wix build -arch x64 -ext WixToolset.UI.wixext -d "Version=$msiVersion" -out $msiDestPath packaging/dm-tool.wxs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$msiHash = (Get-FileHash -Algorithm SHA256 $msiDestPath).Hash.ToLowerInvariant()

$sumsContent = "$zipHash  $zipName`n$msiHash  $msiName`n"
[System.IO.File]::WriteAllText((Join-Path (Resolve-Path $AssetsDir).Path "SHA256SUMS.windows"), $sumsContent, [System.Text.Encoding]::ASCII)
