# Publishes NoxClip on GitHub: tests, builds, packs, pushes, makes the release.
#
#   pwsh -File tools/release.ps1                    notes from the commits
#   pwsh -File tools/release.ps1 -Notes notes.md    notes from a file
#
# Versions are the Rewarp version and a number of our own: v2.5.2-noxclip.1,
# v2.5.2-noxclip.2 and so on. It is made on this computer, not by GitHub.
param([string]$Notes)
$ErrorActionPreference = 'Stop'
if ($Notes) { $Notes = (Resolve-Path $Notes).Path }
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-Native([string]$what, [scriptblock]$run) {
    Write-Host "==> $what" -ForegroundColor Cyan
    & $run | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Failed: $what" }
}

$branch = git branch --show-current
if ($branch -ne 'noxclip') { throw "Releases are made from the branch noxclip (now: '$branch')." }
if (git status --porcelain) { throw 'There are changes that are not committed. Commit them first.' }
$url = git remote get-url origin
if ($LASTEXITCODE -ne 0) { throw 'There is no remote called origin.' }
if ($url -match 'reqonn/') { throw 'origin is the original Rewarp, not our repository.' }
$repo = $url -replace '^.*github\.com[/:]', '' -replace '\.git$', ''

Invoke-Native 'Looking for earlier releases' { git fetch --quiet --tags origin }
$base = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$numbers = git tag --list "v$base-noxclip.*" | ForEach-Object { [int]($_ -replace '^.*\.', '') }
$version = "$base-noxclip.$(1 + ($numbers | Measure-Object -Maximum).Maximum)"
$tag = "v$version"

# The program has to know its number, or it would offer itself as an update.
$fork = Join-Path $PWD 'src\fork.rs'
$before = [IO.File]::ReadAllText($fork)
$line = [regex]'(?m)^pub const BUILD: u32 = \d+;'
if ($line.Matches($before).Count -ne 1) { throw 'src/fork.rs has no line for BUILD.' }
[IO.File]::WriteAllText($fork, $line.Replace($before, "pub const BUILD: u32 = $($version -replace '^.*\.', '');"))
try {
    Invoke-Native 'cargo test' { cargo test --workspace --locked --quiet }
    Invoke-Native 'Release build' { & (Join-Path $PSScriptRoot 'build.ps1') }
} catch {
    [IO.File]::WriteAllText($fork, $before)
    throw
}

$out = Join-Path $PWD "target\noxclip-release\$tag"
$folder = Join-Path $out 'NoxClip'
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item target\release\noxclip.exe, target\release\noxclip-recorder.exe, LICENSE, NOTICE.md $folder
$zip = Join-Path $out "NoxClip-$version-x64.zip"
Compress-Archive -Path $folder -DestinationPath $zip
$setup = Join-Path $out 'NoxClip-Setup-x64.exe'
Copy-Item target\release\noxclip-setup.exe $setup
$sums = Join-Path $out 'SHA256SUMS.txt'
# By themselves too: the update in the program takes these two.
$programs = 'noxclip.exe', 'noxclip-recorder.exe' | ForEach-Object { Join-Path $folder $_ }
@($setup, $zip) + $programs | ForEach-Object { "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLower())  $(Split-Path -Leaf $_)" } | Set-Content $sums

if (-not $Notes) {
    $Notes = Join-Path $out 'notes.md'
    $last = git tag --list 'v*-noxclip.*' --merged HEAD --sort=-creatordate | Select-Object -First 1
    $since = if ($last) { "$last..HEAD" } else { "v$base..HEAD" }
    git log $since --no-merges --format='- %s' | Set-Content $Notes
}

if (git status --porcelain -- . ':!src/fork.rs') { throw 'The build changed files. Nothing was published.' }
if (git status --porcelain) { Invoke-Native "Version $version" { git commit --quiet -m "chore: NoxClip $version" -- src/fork.rs } }
Invoke-Native "Pushing $branch" { git push --quiet origin $branch }
Invoke-Native "Tag $tag" {
    git tag -a $tag -m "NoxClip $version"
    if ($LASTEXITCODE -eq 0) { git push --quiet origin "refs/tags/$tag" }
}
Invoke-Native 'GitHub release' {
    gh release create $tag $setup $zip $sums @programs --repo $repo --verify-tag --latest --title "NoxClip $version" --notes-file $Notes
}