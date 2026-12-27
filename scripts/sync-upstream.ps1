# Automatically fetches upstream PixelPerch updates, merges them into your
# local fork branch, runs tests, builds release, and installs to your local
# PixelPerch folder without touching your data/config.toml.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\sync-upstream.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\sync-upstream.ps1 -Push
#
# If a merge conflict occurs, the merge is aborted cleanly and your currently
# installed PixelPerch is left untouched.
param(
    [string]$Remote = "upstream",
    [string]$Branch = "main",
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\PixelPerch",
    [switch]$Push,
    [switch]$SkipTests
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root

function Invoke-Cargo {
    param([string[]]$CargoArgs)
    $vcvars = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
    if (Test-Path $vcvars) {
        $argStr = $CargoArgs -join ' '
        cmd /c "call `"$vcvars`" >nul && set PATH=$env:USERPROFILE\.cargo\bin;%PATH% && set TEMP=$root\.tmp && set TMP=$root\.tmp && cargo $argStr"
    } else {
        & cargo @CargoArgs
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo $($CargoArgs -join ' ') failed with exit code $LASTEXITCODE" }
}

try {
    $env:TEMP = Join-Path $root '.tmp'
    $env:TMP = $env:TEMP
    if (Test-Path 'E:\Rust\cargo\bin') {
        $env:RUSTUP_HOME = 'E:\Rust\rustup'
        $env:CARGO_HOME = 'E:\Rust\cargo'
        $env:Path = "E:\Rust\cargo\bin;$env:Path"
    } elseif (Test-Path "$env:USERPROFILE\.cargo\bin") {
        $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
    }
    New-Item -ItemType Directory -Force $env:TEMP | Out-Null

    # 1. Ensure clean working tree before merging.
    $dirty = git status --porcelain
    if ($dirty) {
        throw "Working tree has uncommitted changes. Commit or stash them first."
    }

    # 2. Fetch upstream.
    Write-Host "Fetching $Remote/$Branch..."
    git fetch $Remote $Branch
    if ($LASTEXITCODE -ne 0) { throw "git fetch failed" }

    $behind = (git rev-list --count "HEAD..$Remote/$Branch").Trim()
    if ([int]$behind -eq 0) {
        Write-Host "Already up to date with $Remote/$Branch."
        exit 0
    }
    Write-Host "Found $behind new commit(s) from $Remote/$Branch:"
    git log --oneline "HEAD..$Remote/$Branch" --first-parent -n 15

    # 3. Attempt clean merge (abort safely on conflict so the installed copy stays intact).
    Write-Host "`nMerging $Remote/$Branch..."
    git merge "$Remote/$Branch" --no-edit
    if ($LASTEXITCODE -ne 0) {
        $conflicts = git diff --name-only --diff-filter=U
        git merge --abort
        throw "Merge conflict in:`n$($conflicts -join "`n")`nMerge aborted cleanly; resolve manually and re-run."
    }

    # 4. Run unit tests.
    if (-not $SkipTests) {
        Write-Host "`nRunning unit tests..."
        Invoke-Cargo @('test', '--offline', '--quiet')
    }

    # 5. Build optimized release binary.
    Write-Host "`nBuilding release binary..."
    Invoke-Cargo @('build', '--offline', '--release')

    # 6. Swap into install directory and restart PixelPerch (preserving data\).
    $exeSrc = Join-Path $root 'target\release\pixelperch.exe'
    $exeDst = Join-Path $InstallDir 'pixelperch.exe'
    New-Item -ItemType Directory -Force $InstallDir | Out-Null

    Write-Host "`nInstalling to $exeDst..."
    Get-Process -Name pixelperch -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 400
    if (Test-Path $exeDst) {
        $ts = Get-Date -Format "yyyyMMdd-HHmmss"
        Rename-Item $exeDst "pixelperch.old.$ts"
    }
    Copy-Item -Force $exeSrc $exeDst
    Start-Process $exeDst
    Write-Host "Updated and restarted PixelPerch from $exeDst."

    # 7. Optionally push merged main to origin fork.
    if ($Push) {
        Write-Host "`nPushing to origin/$Branch..."
        git push origin $Branch
        if ($LASTEXITCODE -ne 0) { throw "git push failed" }
    }
} finally {
    Pop-Location
}
