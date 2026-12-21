param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$manifestUrl = "https://kotek-7.github.io/damiao-motor-debug-tool/scoop/dm-tool.json"

# GitHub Pagesのキャッシュが前の版を返す間は待機する。
$ready = $false
for ($i = 0; $i -lt 40; $i++) {
    try {
        $manifest = Invoke-RestMethod -Uri $manifestUrl
        if ($manifest.version -eq $Version) {
            $ready = $true
            break
        }
    } catch {
        # デプロイ直後の404や一時エラーは再試行する。
    }
    Start-Sleep -Seconds 20
}
if (-not $ready) {
    throw "Scoop manifest at $manifestUrl did not reach version $Version"
}

$scoopShims = Join-Path $env:USERPROFILE "scoop\shims"
$existingScoop = Get-Command scoop.cmd -ErrorAction SilentlyContinue
if ($existingScoop) {
    $scoopCmd = $existingScoop.Source
    $scoopShims = Split-Path -Parent $scoopCmd
} else {
    $scoopCmd = Join-Path $scoopShims "scoop.cmd"
    if (-not (Test-Path $scoopCmd)) {
        $installer = Join-Path ([System.IO.Path]::GetTempPath()) "install-scoop.ps1"
        Invoke-RestMethod -Uri "https://get.scoop.sh" -OutFile $installer
        & $installer -RunAsAdmin
        if (-not (Test-Path $scoopCmd)) {
            throw "scoop installation failed: $scoopCmd not found"
        }
    }
}
$env:PATH = "$scoopShims;$env:PATH"

$installed = $false
try {
    & $scoopCmd install $manifestUrl
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $installed = $true

    $dmTool = Join-Path $scoopShims "dm-tool.exe"
    $verOut = (& $dmTool --version).Trim()
    if ($LASTEXITCODE -ne 0 -or $verOut -ne "dm-tool $Version") {
        throw "unexpected --version output: $verOut"
    }
    $fbOut = (& $dmTool feedback 002 1101234567892A35 011:002) -join "`n"
    if ($LASTEXITCODE -ne 0 -or -not $fbOut.Contains("MOS 42")) {
        throw "unexpected feedback output: $fbOut"
    }

    $shortcutPath = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Scoop Apps\DAMIAO Motor Debug Tool.lnk"
    if (-not (Test-Path $shortcutPath)) {
        throw "Scoop Start Menu shortcut not found: $shortcutPath"
    }
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($shortcutPath)
    if ($shortcut.Arguments -ne "gui") {
        throw "unexpected Scoop shortcut Arguments: $($shortcut.Arguments)"
    }

    & $scoopCmd update dm-tool
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    & $scoopCmd uninstall dm-tool
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $installed = $false

    if (Test-Path $dmTool) {
        throw "dm-tool shim still exists after scoop uninstall"
    }
} finally {
    if ($installed) {
        & $scoopCmd uninstall dm-tool | Out-Null
    }
}
