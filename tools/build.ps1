# Builds all programs without the folders of this computer in them. Rust
# writes the path of every source file into a program, and with it the name of
# the Windows user.
#
# Three rounds, since some have others in them: the window has the helper for
# the overlay, and Setup has the window and the recorder.
#
#   pwsh -File tools/build.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }

# Added to the flags in .cargo/config.toml. RUSTFLAGS would replace those.
$flags = "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$root=noxclip", '-Clink-arg=/PDBALTPATH:%_PDB%'
$list = ($flags | ForEach-Object { "'$_'" }) -join ', '
Push-Location $root
$release = Join-Path $root 'target\release'
$inside = 'NOXCLIP_SENSORS', 'NOXCLIP_APP', 'NOXCLIP_RECORDER'
function Build-Program([string[]]$names) {
    $bins = $names | ForEach-Object { '--bin', $_ }
    cargo build --release --locked @bins --config "target.x86_64-pc-windows-msvc.rustflags=[$list]"
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
}
try {
    $inside | ForEach-Object { Remove-Item "Env:$_" -ErrorAction Ignore }
    Build-Program 'noxclip-sensors'
    $env:NOXCLIP_SENSORS = Join-Path $release 'noxclip-sensors.exe'
    Build-Program 'noxclip', 'noxclip-recorder'
    $env:NOXCLIP_APP = Join-Path $release 'noxclip.exe'
    $env:NOXCLIP_RECORDER = Join-Path $release 'noxclip-recorder.exe'
    Build-Program 'noxclip-setup'
} finally {
    $inside | ForEach-Object { Remove-Item "Env:$_" -ErrorAction Ignore }
    Pop-Location
}
# Without them it could not install anything.
$parts = (Get-Item "$release\noxclip.exe", "$release\noxclip-recorder.exe" | Measure-Object Length -Sum).Sum
if ((Get-Item "$release\noxclip-setup.exe").Length -lt $parts) { throw 'The programs are not in Setup.' }

foreach ($name in 'noxclip.exe', 'noxclip-recorder.exe', 'noxclip-sensors.exe', 'noxclip-setup.exe') {
    $bytes = [IO.File]::ReadAllBytes((Join-Path $root "target\release\$name"))
    # One character is one byte, or two of them in the texts of Windows.
    $text = [Text.Encoding]::Latin1.GetString($bytes)
    foreach ($folder in $env:USERPROFILE, $root, $cargo) {
        foreach ($path in $folder, $folder.Replace('\', '/')) {
            $wide = [Text.Encoding]::Latin1.GetString([Text.Encoding]::Unicode.GetBytes($path))
            foreach ($form in $path, $wide) {
                $at = $text.IndexOf($form, [StringComparison]::OrdinalIgnoreCase)
                if ($at -ge 0) {
                    $found = $text.Substring($at, [Math]::Min(120, $text.Length - $at)) -replace '[^\x20-\x7e]', ''
                    throw "$name has a folder of this computer in it: $found"
                }
            }
        }
    }
}
