param(
    [switch]$SkipBuild,
    [switch]$NoShortcut,
    [switch]$Launch
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$built = Join-Path $root 'target\release\rustikoh.exe'

if (-not $SkipBuild) {
    Push-Location $root
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw 'cargo build --release failed' }
    } finally {
        Pop-Location
    }
}
if (-not (Test-Path $built)) { throw "Release executable not found: $built" }

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\Rustikoh'
$installed = Join-Path $installDir 'rustikoh.exe'
$updatesDir = Join-Path $installDir 'updates'
$staged = Join-Path $updatesDir 'rustikoh.exe'
New-Item -ItemType Directory -Force -Path $installDir | Out-Null

$running = @(Get-Process -Name 'rustikoh' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path -ieq $installed })

if (-not (Test-Path $installed)) {
    Copy-Item $built $installed
    Write-Host "Installed: $installed"
} elseif ($running.Count -gt 0) {
    if ((Get-FileHash $built).Hash -eq (Get-FileHash $installed).Hash) {
        Remove-Item $staged -Force -ErrorAction SilentlyContinue
        Write-Host 'Installed build is already current; nothing staged.'
    } else {
        New-Item -ItemType Directory -Force -Path $updatesDir | Out-Null
        $tmp = Join-Path $updatesDir 'rustikoh.tmp'
        Copy-Item $built $tmp -Force
        Move-Item $tmp $staged -Force
        (Get-Item $staged).LastWriteTime = Get-Date
        Write-Host "Update staged for the running app: $staged"
        Write-Host "Use the 'Update available' button in Rustikoh to restart into it."
    }
} else {
    Copy-Item $built $installed -Force
    Remove-Item $staged -Force -ErrorAction SilentlyContinue
    Write-Host "Updated: $installed"
}

if (-not $NoShortcut) {
    $programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    $shortcutPath = Join-Path $programs 'Rustikoh.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($shortcutPath)
    $shortcut.TargetPath = $installed
    $shortcut.WorkingDirectory = $env:USERPROFILE
    $shortcut.IconLocation = "$installed,0"
    $shortcut.Description = 'Rustikoh'
    $shortcut.Save()
    Write-Host "Start Menu shortcut: $shortcutPath"
}

$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$startup = (Get-ItemProperty -Path $runKey -Name Rustikoh -ErrorAction SilentlyContinue).Rustikoh
if ($startup) {
    Set-ItemProperty -Path $runKey -Name Rustikoh -Value "`"$installed`""
    Write-Host 'Updated the Windows startup entry to the installed executable.'
}

if ($Launch) {
    Start-Process -FilePath $installed -WorkingDirectory $env:USERPROFILE
}
