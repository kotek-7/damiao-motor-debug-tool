$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$version = $env:VERSION
if (-not $version) {
    throw "VERSION environment variable is required"
}
$route = if ($env:ROUTE) { $env:ROUTE } else { "archive" }

$repo = "https://github.com/kotek-7/damiao-motor-debug-tool"
$base = "$repo/releases/download/v$version"

function Fetch-File {
    param(
        [Parameter(Mandatory = $true)][string]$Uri,
        [Parameter(Mandatory = $true)][string]$OutFile
    )
    for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
            Invoke-WebRequest -Uri $Uri -OutFile $OutFile
            return
        } catch {
            if ($attempt -eq 5) { throw }
            Start-Sleep -Seconds (5 * $attempt)
        }
    }
}

function Get-VerifiedAsset {
    param(
        [Parameter(Mandatory = $true)][string]$Extension,
        [Parameter(Mandatory = $true)][string]$WorkDir
    )
    $file = "dm-tool-$version-windows-x86_64.$Extension"
    $assetPath = Join-Path $WorkDir $file
    $sumsPath = Join-Path $WorkDir "SHA256SUMS"
    Fetch-File -Uri "$base/$file" -OutFile $assetPath
    Fetch-File -Uri "$base/SHA256SUMS" -OutFile $sumsPath

    $line = Get-Content $sumsPath | Where-Object { ($_ -split '\s+')[1] -eq $file } | Select-Object -First 1
    if (-not $line) {
        throw "$file not found in SHA256SUMS"
    }
    $expected = ($line -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -Algorithm SHA256 $assetPath).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "checksum mismatch for ${file}: expected $expected, got $actual"
    }
    return $assetPath
}

function Invoke-Smoke {
    param([Parameter(Mandatory = $true)][string]$ExePath)
    $verOut = (& $ExePath --version).Trim()
    if ($LASTEXITCODE -ne 0 -or $verOut -ne "dm-tool $version") {
        throw "unexpected --version output: $verOut"
    }
    $fbOut = (& $ExePath feedback 002 1101234567892A35 011:002) -join "`n"
    if ($LASTEXITCODE -ne 0 -or -not $fbOut.Contains("MOS 42")) {
        throw "unexpected feedback output: $fbOut"
    }
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("dm-tool-install-test-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$msiInstalled = $false
$msiPath = $null
try {
    switch ($route) {
        "archive" {
            $zipPath = Get-VerifiedAsset -Extension "zip" -WorkDir $work
            $extract = Join-Path $work "out"
            Expand-Archive -Path $zipPath -DestinationPath $extract -Force
            Invoke-Smoke -ExePath (Join-Path $extract "dm-tool.exe")
        }
        "msi" {
            $msiPath = Get-VerifiedAsset -Extension "msi" -WorkDir $work
            $installLog = Join-Path $work "msi-install.log"
            $uninstallLog = Join-Path $work "msi-uninstall.log"
            $installProc = Start-Process -FilePath "msiexec.exe" -Wait -PassThru -ArgumentList @("/i", $msiPath, "/qn", "/norestart", "/l*v", $installLog)
            if ($installProc.ExitCode -ne 0) {
                if (Test-Path $installLog) { Get-Content $installLog -Tail 80 | Out-Host }
                throw "msiexec install failed with exit code $($installProc.ExitCode)"
            }
            $msiInstalled = $true

            $installDir = Join-Path $env:LOCALAPPDATA "Programs\DAMIAO Motor Debug Tool"
            $installedExe = Join-Path $installDir "dm-tool.exe"
            Invoke-Smoke -ExePath $installedExe

            $shortcutPath = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\DAMIAO Motor Debug Tool\DAMIAO Motor Debug Tool.lnk"
            if (-not (Test-Path $shortcutPath)) {
                throw "Start Menu shortcut not found: $shortcutPath"
            }

            $uninstallProc = Start-Process -FilePath "msiexec.exe" -Wait -PassThru -ArgumentList @("/x", $msiPath, "/qn", "/norestart", "/l*v", $uninstallLog)
            if ($uninstallProc.ExitCode -ne 0) {
                if (Test-Path $uninstallLog) { Get-Content $uninstallLog -Tail 80 | Out-Host }
                throw "msiexec uninstall failed with exit code $($uninstallProc.ExitCode)"
            }
            $msiInstalled = $false
            if (Test-Path $installedExe) {
                throw "dm-tool.exe still exists after MSI uninstall"
            }
        }
        "mise" {
            $miseZip = Join-Path $work "mise.zip"
            Fetch-File -Uri "https://github.com/jdx/mise/releases/download/v2026.12.9/mise-v2026.12.9-windows-x64.zip" -OutFile $miseZip
            $expectedMiseHash = "5d4c9f31c490fbee0cd7490927d3da95005c2783969faf6b55321c0c636340a6"
            $actualMiseHash = (Get-FileHash -Algorithm SHA256 $miseZip).Hash.ToLowerInvariant()
            if ($actualMiseHash -ne $expectedMiseHash) {
                throw "mise checksum mismatch: expected $expectedMiseHash, got $actualMiseHash"
            }
            $miseDir = Join-Path $work "mise"
            Expand-Archive -Path $miseZip -DestinationPath $miseDir -Force
            $miseExe = Get-ChildItem -Path $miseDir -Recurse -Filter "mise.exe" | Select-Object -First 1
            if ($null -eq $miseExe) {
                throw "mise.exe not found in extracted archive"
            }

            $env:MISE_DATA_DIR = Join-Path $work "data"
            $env:MISE_CACHE_DIR = Join-Path $work "cache"
            $env:MISE_CONFIG_DIR = Join-Path $work "config"
            $env:MISE_STATE_DIR = Join-Path $work "state"

            $tool = "github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-windows-x86_64.zip]@$version"
            & $miseExe.FullName install $tool
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

            $verOut = (& $miseExe.FullName exec $tool -- dm-tool --version).Trim()
            if ($LASTEXITCODE -ne 0 -or $verOut -ne "dm-tool $version") {
                throw "unexpected mise --version output: $verOut"
            }
            $fbOut = (& $miseExe.FullName exec $tool -- dm-tool feedback 002 1101234567892A35 011:002) -join "`n"
            if ($LASTEXITCODE -ne 0 -or -not $fbOut.Contains("MOS 42")) {
                throw "unexpected mise feedback output: $fbOut"
            }

            & $miseExe.FullName uninstall $tool
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        }
        default {
            throw "unknown ROUTE: $route"
        }
    }
} finally {
    if ($msiInstalled -and $msiPath) {
        Start-Process -FilePath "msiexec.exe" -Wait -ArgumentList @("/x", $msiPath, "/qn", "/norestart") | Out-Null
    }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
