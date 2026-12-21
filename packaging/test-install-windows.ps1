$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$version = $env:VERSION
if (-not $version) {
    throw "VERSION environment variable is required"
}

$repo = "https://github.com/kotek-7/damiao-motor-debug-tool"
$base = "$repo/releases/download/v$version"
$file = "dm-tool-$version-windows-x86_64.zip"

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("dm-tool-install-test-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null
try {
    $zipPath = Join-Path $work $file
    $sumsPath = Join-Path $work "SHA256SUMS"
    Invoke-WebRequest -Uri "$base/$file" -OutFile $zipPath
    Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile $sumsPath

    $line = Get-Content $sumsPath | Where-Object { ($_ -split '\s+')[1] -eq $file } | Select-Object -First 1
    if (-not $line) {
        throw "$file not found in SHA256SUMS"
    }
    $expected = ($line -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "checksum mismatch for ${file}: expected $expected, got $actual"
    }

    $extract = Join-Path $work "out"
    Expand-Archive -Path $zipPath -DestinationPath $extract -Force
    $root = Get-ChildItem -Directory $extract | Select-Object -First 1
    if ($null -eq $root) { $root = Get-Item $extract }
    $exe = Join-Path $root.FullName "dm-tool.exe"

    $verOut = (& $exe --version).Trim()
    if ($verOut -ne "dm-tool $version") {
        throw "unexpected --version output: $verOut"
    }
    $fbOut = (& $exe feedback 002 1101234567892A35 011:002) -join "`n"
    if ($LASTEXITCODE -ne 0 -or -not $fbOut.Contains("MOS 42")) {
        throw "unexpected feedback output: $fbOut"
    }
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
