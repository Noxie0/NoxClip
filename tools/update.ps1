# Brings a new Rewarp release into NoxClip and keeps our own changes.
#
#   pwsh -File tools/update.ps1          merge, test, build, install
#   pwsh -File tools/update.ps1 -Check   only look; changes no file
#
# Only finished releases (tags like v2.5.3) are taken. The merge is made on a
# branch of its own. Our branch and the installed NoxClip change only after
# every test and the build passed. Nothing is pushed: tools/release.ps1 does that.
# The original is the remote "upstream", our own repository is "origin".
param([switch]$Check)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-Native([string]$what, [scriptblock]$run) {
    Write-Host "==> $what" -ForegroundColor Cyan
    & $run | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Failed: $what" }
}

$ours = git branch --show-current
if (-not $ours -or $ours -eq 'main' -or $ours -like 'update/*') {
    throw "Switch to the branch with the NoxClip changes first (now: '$ours')."
}
# See .gitattributes.
git config merge.ours.driver true
Invoke-Native 'Looking for a new Rewarp release' { git fetch --quiet --tags upstream }

$release = git tag --list 'v*' --merged upstream/main --sort=-v:refname |
    Where-Object { $_ -match '^v\d+\.\d+\.\d+$' } | Select-Object -First 1
if (-not $release) { throw 'No release found.' }
git merge-base --is-ancestor $release HEAD
if ($LASTEXITCODE -eq 0) { "Up to date: $release is already in NoxClip."; exit 0 }
if ($LASTEXITCODE -ne 1) { throw "Could not compare with $release." }

"New release: $release, $(git rev-list --count "HEAD..$release") new commits."
# What NoxClip has removed stays removed, also when Rewarp still works on it.
$removed = @(git diff --no-renames --diff-filter=D --name-only (git merge-base HEAD $release) HEAD)
$trial = @(git merge-tree --write-tree --name-only --no-messages HEAD $release)
if ($LASTEXITCODE -gt 1) { throw 'The trial merge failed.' }
$clashes = @($trial | Select-Object -Skip 1 | Where-Object { $_ -and $_ -notin $removed })
if ($clashes) {
    Write-Host 'Both sides changed the same lines. Nothing was changed. Files to merge by hand:' -ForegroundColor Yellow
    $clashes | ForEach-Object { "  $_" }
    exit 2
}
'It merges without conflicts.'
if ($Check) { exit 0 }

if (git status --porcelain) { throw 'There are changes that are not committed. Commit them first.' }
$branch = "update/$release"
git show-ref --verify --quiet "refs/heads/$branch"
if ($LASTEXITCODE -eq 0) {
    throw "The branch $branch is left from an earlier try. Look at it, then remove it: git branch -D $branch"
}

try {
    Invoke-Native "Merging on $branch" {
        git switch --quiet -c $branch
        if ($LASTEXITCODE -ne 0) { return }
        git merge --no-ff --no-edit $release
        if ($LASTEXITCODE -eq 0) { return }
        $open = @(git diff --name-only --diff-filter=U)
        if (-not $open -or ($open | Where-Object { $_ -notin $removed })) { throw 'The merge has conflicts.' }
        git rm --quiet -- $open
        git commit --quiet --no-edit
    }
    Invoke-Native 'cargo check' { cargo check --workspace --all-targets --locked }
    Invoke-Native 'cargo test' { cargo test --workspace --locked }
    Invoke-Native 'Release build' { cargo build --release --locked --bin noxclip --bin noxclip-recorder }
    if (git status --porcelain) { throw 'The checks changed files.' }
} catch {
    Write-Host "$_" -ForegroundColor Red
    if ((git branch --show-current) -eq $branch) {
        # Only the merge that stopped halfway; the branch was clean before it.
        git rev-parse --verify --quiet MERGE_HEAD | Out-Null
        if ($LASTEXITCODE -eq 0) { git merge --abort }
        git switch --quiet $ours
        if ($LASTEXITCODE -ne 0) { Write-Host "Still on $branch; go back with: git switch $ours" -ForegroundColor Red }
    }
    Write-Host "NoxClip was not updated. The try is on the branch $branch." -ForegroundColor Yellow
    exit 1
}

Invoke-Native "Taking the update into $ours" {
    git switch --quiet $ours
    if ($LASTEXITCODE -eq 0) { git merge --ff-only --quiet $branch }
    if ($LASTEXITCODE -eq 0) { git branch --quiet -d $branch }
}
& (Join-Path $PSScriptRoot 'deploy.ps1') -NoBuild
"NoxClip now contains Rewarp $release."