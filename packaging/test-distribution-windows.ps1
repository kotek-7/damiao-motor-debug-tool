param(
    [Parameter(Mandatory = $true)]
    [string]$AssetsDir
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$assets = (Resolve-Path $AssetsDir).Path
$sumLine = (Get-Content -Raw (Join-Path $assets "SHA256SUMS.windows")).Trim()
$parts = $sumLine -split '\s+'
$expectedHash = $parts[0].ToLowerInvariant()
$zipName = $parts[1]
$zipPath = Join-Path $assets $zipName

$actualHash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
if ($actualHash -ne $expectedHash) {
    throw "SHA256SUMS.windows mismatch for ${zipName}: expected $expectedHash, got $actualHash"
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("dm-tool-dist-test-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null
try {
    Expand-Archive -Path $zipPath -DestinationPath $work -Force
    $root = Get-ChildItem -Directory $work | Select-Object -First 1
    if ($null -eq $root) { $root = Get-Item $work }
    $dir = $root.FullName

    $readme = Get-Content -Raw -Encoding utf8 (Join-Path $dir "README.md")
    if (-not ($readme -match '(?m)^.\\dm-tool\.exe gui\r?$')) {
        throw "README.md does not contain standalone '.\dm-tool.exe gui' line"
    }
    foreach ($mustExist in @("LICENSE", "THIRD-PARTY.txt", "docs/guide/installation.md", "docs/guide/getting-started.md")) {
        if (-not (Test-Path (Join-Path $dir $mustExist))) {
            throw "missing file in archive: $mustExist"
        }
    }
    foreach ($mustNotExist in @("docs/contributing/architecture.md", "docs/design.md")) {
        if (Test-Path (Join-Path $dir $mustNotExist)) {
            throw "unexpected developer file in archive: $mustNotExist"
        }
    }

    $notices = Get-Content -Raw -Encoding utf8 (Join-Path $dir "THIRD-PARTY.txt")
    foreach ($entry in @("epaint_default_fonts", "Phosphor Icons", "nusb")) {
        if (-not $notices.Contains($entry)) {
            throw "missing notice in archive THIRD-PARTY.txt: $entry"
        }
    }

    $exe = Join-Path $dir "dm-tool.exe"
    $output = & $exe feedback 002 1101234567892A35 011:002
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if (-not ($output -join "`n").Contains("MOS 42")) {
        throw "unexpected feedback output: $output"
    }
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
