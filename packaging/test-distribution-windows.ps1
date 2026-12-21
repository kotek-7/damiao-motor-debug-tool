param(
    [Parameter(Mandatory = $true)]
    [string]$AssetsDir
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$assets = (Resolve-Path $AssetsDir).Path
$sumLines = @(Get-Content (Join-Path $assets "SHA256SUMS.windows") | Where-Object { $_.Trim() -ne "" })
if ($sumLines.Count -lt 2) {
    throw "SHA256SUMS.windows must list both .zip and .msi"
}

$zipPath = $null
$msiPath = $null
foreach ($line in $sumLines) {
    $parts = $line.Trim() -split '\s+'
    $expectedHash = $parts[0].ToLowerInvariant()
    $name = $parts[1]
    $path = Join-Path $assets $name
    $actualHash = (Get-FileHash -Algorithm SHA256 $path).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) {
        throw "SHA256SUMS.windows mismatch for ${name}: expected $expectedHash, got $actualHash"
    }
    if ($name -like "*.zip") { $zipPath = $path }
    if ($name -like "*.msi") { $msiPath = $path }
}
if (-not $zipPath) { throw "missing .zip entry in SHA256SUMS.windows" }
if (-not $msiPath) { throw "missing .msi entry in SHA256SUMS.windows" }

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("dm-tool-dist-test-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$msiInstalled = $false
try {
    # 1. ZIP展開版の検証
    $zipDir = Join-Path $work "zip"
    New-Item -ItemType Directory -Force -Path $zipDir | Out-Null
    Expand-Archive -Path $zipPath -DestinationPath $zipDir -Force

    $readme = Get-Content -Raw -Encoding utf8 (Join-Path $zipDir "README.md")
    if (-not ($readme -match '(?m)^.\\dm-tool\.exe gui\r?$')) {
        throw "README.md does not contain standalone '.\dm-tool.exe gui' line"
    }
    foreach ($mustExist in @("LICENSE", "THIRD-PARTY.txt", "icon.ico", "docs/guide/installation.md", "docs/guide/getting-started.md")) {
        if (-not (Test-Path (Join-Path $zipDir $mustExist))) {
            throw "missing file in archive: $mustExist"
        }
    }
    foreach ($mustNotExist in @("docs/contributing/architecture.md", "docs/design.md")) {
        if (Test-Path (Join-Path $zipDir $mustNotExist)) {
            throw "unexpected developer file in archive: $mustNotExist"
        }
    }

    $notices = Get-Content -Raw -Encoding utf8 (Join-Path $zipDir "THIRD-PARTY.txt")
    foreach ($entry in @("epaint_default_fonts", "Phosphor Icons", "nusb")) {
        if (-not $notices.Contains($entry)) {
            throw "missing notice in archive THIRD-PARTY.txt: $entry"
        }
    }

    $exe = Join-Path $zipDir "dm-tool.exe"
    $output = & $exe feedback 002 1101234567892A35 011:002
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if (-not ($output -join "`n").Contains("MOS 42")) {
        throw "unexpected feedback output from zip: $output"
    }

    # 2. MSIインストーラの導入・ショートカット・PATH・削除の検証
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
    foreach ($mustExist in @("dm-tool.exe", "LICENSE", "THIRD-PARTY.txt", "icon.ico", "README.md", "docs\guide\installation.md", "docs\guide\getting-started.md", "docs\images\gui-waveforms.png")) {
        if (-not (Test-Path (Join-Path $installDir $mustExist))) {
            throw "missing file in MSI install directory: $mustExist"
        }
    }
    $installedReadme = Get-Content -Raw -Encoding utf8 (Join-Path $installDir "README.md")
    if (-not ($installedReadme -match '(?m)^dm-tool gui\r?$')) {
        throw "installed README.md does not contain standalone 'dm-tool gui' line"
    }

    $userPath = [Environment]::GetEnvironmentVariable("PATH", "User")
    if (-not $userPath) { $userPath = "" }
    $pathEntries = @($userPath -split ';' | ForEach-Object { $_.Trim().TrimEnd('\') })
    if (-not ($pathEntries -contains $installDir.TrimEnd('\'))) {
        throw "MSI did not add '$installDir' to user PATH: $userPath"
    }

    $shortcutPath = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\DAMIAO Motor Debug Tool\DAMIAO Motor Debug Tool.lnk"
    if (-not (Test-Path $shortcutPath)) {
        throw "Start Menu shortcut not found: $shortcutPath"
    }
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($shortcutPath)
    if ($shortcut.TargetPath -ne $installedExe) {
        throw "unexpected shortcut TargetPath: $($shortcut.TargetPath)"
    }
    if ($shortcut.Arguments -ne "gui") {
        throw "unexpected shortcut Arguments: $($shortcut.Arguments)"
    }

    $msiOutput = & $installedExe feedback 002 1101234567892A35 011:002
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if (-not ($msiOutput -join "`n").Contains("MOS 42")) {
        throw "unexpected feedback output from MSI: $msiOutput"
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
    if (Test-Path $shortcutPath) {
        throw "Start Menu shortcut still exists after MSI uninstall"
    }
    $userPathAfter = [Environment]::GetEnvironmentVariable("PATH", "User")
    if (-not $userPathAfter) { $userPathAfter = "" }
    $pathEntriesAfter = @($userPathAfter -split ';' | ForEach-Object { $_.Trim().TrimEnd('\') })
    if ($pathEntriesAfter -contains $installDir.TrimEnd('\')) {
        throw "user PATH still contains '$installDir' after MSI uninstall"
    }
} finally {
    if ($msiInstalled -and $msiPath) {
        Start-Process -FilePath "msiexec.exe" -Wait -ArgumentList @("/x", $msiPath, "/qn", "/norestart") | Out-Null
    }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
