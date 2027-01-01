# Builds the recorder and test harness with --features dev for scripted input.
# Records for real with a recorder of its own: other folder, settings, library
# and pipe than the installed one, no sounds and no shortcuts. Records the
# screen for about 30 seconds into a temporary folder, which is removed again.
#   powershell -ExecutionPolicy Bypass -File tools/live.ps1 [-Keep]
# With -Test games_come_and_go a small game takes the screen, closes and comes back.
param([switch]$Keep, [string]$Test = 'records_and_saves')
$ErrorActionPreference = 'Stop'
# Quick to build, nearly as fast as a release.
$env:CARGO_PROFILE_RELEASE_LTO = 'off'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16'
$env:CARGO_TARGET_DIR = "$PWD\target\quick"
cargo build --release --locked --features dev --bin noxclip-recorder
if ($LASTEXITCODE) { exit 1 }
$built = cargo test --release --locked --features dev --lib --no-run --message-format=json | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.executable -and $_.profile.test }
if (-not $built) { Write-Error 'the test was not built' }

$dir = Join-Path $env:TEMP "rewarp-live-$PID"
New-Item -ItemType Directory -Force "$dir\data", "$dir\clips" | Out-Null
Copy-Item "$env:CARGO_TARGET_DIR\release\noxclip-recorder.exe" $dir
# The recorder only listens to the program with this name.
Copy-Item $built.executable "$dir\noxclip.exe"
New-Item "$dir\portable.flag" | Out-Null
$settings = @"
clips_folder = '$dir\clips'
replay_on = true
auto_start_capture = true
mic_enabled = false
ui_sounds = false
discord_rich_presence = false
record_countdown = 0
onboarding_completed = true
$( 'save_clip', 'toggle_mic', 'add_bookmark', 'toggle_recording', 'toggle_replay', 'screenshot', 'push_to_talk' | ForEach-Object { "hotkey_$_ = 'None'`n" })
"@
[IO.File]::WriteAllText("$dir\data\config.toml", $settings)
$env:REWARP_DEV_ALONE = '1'
$recorder = Start-Process "$dir\noxclip-recorder.exe" -WindowStyle Hidden -PassThru
try {
    & "$dir\noxclip.exe" --ignored --nocapture --exact "ipc::live::$Test"
    $failed = $LASTEXITCODE
    # Closes its window, like Setup does.
    taskkill /PID $recorder.Id | Out-Null
    if (-not $recorder.WaitForExit(15000)) { Write-Host 'The recorder did not end.'; $failed = 1 }
    elseif ($recorder.ExitCode) { Write-Host "The recorder crashed: $($recorder.ExitCode)"; $failed = 1 }
} finally {
    if (-not $recorder.HasExited) { $recorder.Kill(); $recorder.WaitForExit() }
    Get-ChildItem "$dir\data\logs" -ErrorAction SilentlyContinue | Get-Content
    if ($Keep) { Write-Host "Kept: $dir" } else { Remove-Item -Recurse -Force $dir }
}
exit $failed
