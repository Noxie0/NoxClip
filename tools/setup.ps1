# Makes Setup (dist\Rewarp-Setup-x64.exe) from the two programs in dist.
#   powershell -ExecutionPolicy Bypass -File tools/setup.ps1
# Needs Inno Setup 6.7 or later: https://jrsoftware.org/isdl.php
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$compiler = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
if (-not $compiler) { $compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
$version = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).packages[0].version
& $compiler /Q "/DVersion=$version" installer\setup.iss
exit $LASTEXITCODE
