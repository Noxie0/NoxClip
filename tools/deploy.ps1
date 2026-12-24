# Builds NoxClip, puts it into its folder and starts it.
#
#   pwsh -File tools/deploy.ps1            build, install, start the recorder
#   pwsh -File tools/deploy.ps1 -Open      and open the window
#   pwsh -File tools/deploy.ps1 -NoBuild   with the programs built last
#
# A NoxClip that runs from that folder is closed the normal way, so a recording
# is finished first. The replay that was not saved is lost.
param([switch]$Open, [switch]$NoBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$to = Join-Path $env:LOCALAPPDATA 'Programs\NoxClip'
$programs = 'noxclip.exe', 'noxclip-recorder.exe'

if (-not $NoBuild) {
    Push-Location $root
    try {
        cargo build --release --locked --bin noxclip --bin noxclip-recorder
        if ($LASTEXITCODE -ne 0) { throw 'The build failed; nothing was changed.' }
    } finally { Pop-Location }
}
$built = $programs | ForEach-Object { Join-Path $root "target\release\$_" }
foreach ($file in $built) { if (-not (Test-Path $file)) { throw "Missing: $file" } }

Add-Type -Namespace NoxClip -Name Window -MemberDefinition @"
[DllImport("user32.dll")] public static extern bool IsIconic(System.IntPtr window);
[DllImport("user32.dll")] public static extern bool ShowWindowAsync(System.IntPtr window, int how);
"@
# The window first, or it would start the recorder again.
foreach ($name in 'noxclip', 'noxclip-recorder') {
    foreach ($p in @(Get-Process $name -ErrorAction Ignore | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $to })) {
        # A minimised window does not notice that it should close.
        $window = $p.MainWindowHandle
        if ($window -ne 0 -and [NoxClip.Window]::IsIconic($window)) {
            [void][NoxClip.Window]::ShowWindowAsync($window, 4) # SW_SHOWNOACTIVATE
        }
        taskkill /PID $p.Id 2>&1 | Out-Null
        # The recorder may still be writing a clip.
        if (-not $p.WaitForExit(130000)) { throw "$name does not close. Quit it from the tray icon, then try again." }
    }
}

New-Item -ItemType Directory -Force $to | Out-Null
Copy-Item $built $to -Force
$start = if ($Open) { 'noxclip.exe' } else { 'noxclip-recorder.exe' }
Start-Process (Join-Path $to $start) -WorkingDirectory $to
"NoxClip is in $to and runs."
