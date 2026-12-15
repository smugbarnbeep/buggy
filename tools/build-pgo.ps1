# A profile-guided release build of larp.exe, in three steps:
#   1. an instrumented build (-C profile-generate, --cfg larp_pgo: it writes its profile every 10 s),
#   2. you play for a few minutes with LLVM_PROFILE_FILE set; the script waits,
#   3. the profiles are merged and the optimised build is made from them.
# usage: tools/build-pgo.ps1 [-ProfileDir <folder>] [-LlvmProfdata <llvm-profdata.exe>] [-ExtraRustFlags '<flags>'] [-SkipInstrumented]
# See docs/profile-guided-builds.md.
param(
    # Where the raw profiles (*.profraw) and the merged larp.profdata go. Made if missing.
    [string] $ProfileDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'pgo-profile'),
    # llvm-profdata of the same LLVM as rustc (`rustup component add llvm-tools`); found there or on PATH if not given.
    [string] $LlvmProfdata,
    # Flags for both builds (for example '-C target-cpu=znver4'): the profile only fits a build made with the same ones.
    [string] $ExtraRustFlags = '',
    # Use the instrumented build already made (same flags, same source) and go on to playing.
    [switch] $SkipInstrumented
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$ProfileDir = [IO.Path]::GetFullPath($ProfileDir)
$merged = Join-Path $ProfileDir 'larp.profdata'

if (-not $LlvmProfdata) {
    $sysroot = (& rustc --print sysroot).Trim()
    $hostTriple = ((& rustc -vV) | Where-Object { $_ -like 'host:*' }).Substring(5).Trim()
    $candidate = Join-Path $sysroot "lib\rustlib\$hostTriple\bin\llvm-profdata.exe"
    if (Test-Path -LiteralPath $candidate) { $LlvmProfdata = $candidate }
    elseif (Get-Command llvm-profdata -ErrorAction SilentlyContinue) { $LlvmProfdata = 'llvm-profdata' }
    else { throw 'llvm-profdata not found: run "rustup component add llvm-tools" or pass -LlvmProfdata.' }
}

# Each build has its own target folder: neither evicts the plain release build.
# The flags go to cargo one by one (RUSTFLAGS would split a path at its spaces).
function Invoke-Build([string] $TargetDir, [string[]] $RustFlags) {
    $saved = @{ T = $env:CARGO_TARGET_DIR; F = $env:CARGO_ENCODED_RUSTFLAGS; R = $env:RUSTFLAGS }
    try {
        $env:CARGO_TARGET_DIR = $TargetDir
        $env:CARGO_ENCODED_RUSTFLAGS = $RustFlags -join [char]0x1f
        $env:RUSTFLAGS = $null
        Push-Location $root
        & cargo build --release -p larp
        if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
    } finally {
        Pop-Location
        $env:CARGO_TARGET_DIR = $saved.T; $env:CARGO_ENCODED_RUSTFLAGS = $saved.F; $env:RUSTFLAGS = $saved.R
    }
}

$genTarget = Join-Path $root 'target-pgo-gen'
$useTarget = Join-Path $root 'target-pgo'
$extra = @($ExtraRustFlags -split '\s+' | Where-Object { $_ })
New-Item -ItemType Directory -Force $ProfileDir | Out-Null

if (-not $SkipInstrumented) {
    Get-ChildItem -LiteralPath $ProfileDir -Filter '*.profraw' | Remove-Item
    Invoke-Build $genTarget ($extra + @('-C', "profile-generate=$ProfileDir", '--cfg', 'larp_pgo'))
}
$genExe = Join-Path $genTarget 'release\larp.exe'

Write-Host ''
Write-Host "The instrumented build is $genExe"
Write-Host 'Put it in the bin folder of a package (in place of larp.exe), then in a PowerShell window'
Write-Host 'start the game as usual from that same window, with the profile name set first:'
Write-Host ''
Write-Host "    `$env:LLVM_PROFILE_FILE = '$(Join-Path $ProfileDir 'larp-%p.profraw')'"
Write-Host ''
Write-Host 'Play for a few minutes the way the game is normally played (the profile is written every 10 s,'
Write-Host 'so closing the game by any means is fine). The build is slower while it counts.'
Read-Host 'Press Enter when you have played and closed the game' | Out-Null

$raw = @(Get-ChildItem -LiteralPath $ProfileDir -Filter 'larp-*.profraw')
if (-not $raw) { throw "No larp-*.profraw in ${ProfileDir}: was LLVM_PROFILE_FILE set in the window the game was started from?" }
& $LlvmProfdata merge -o $merged ($raw.FullName)
if ($LASTEXITCODE) { throw "llvm-profdata merge failed ($LASTEXITCODE)" }

Invoke-Build $useTarget ($extra + @('-C', "profile-use=$merged"))
Write-Host ''
Write-Host "Done: $(Join-Path $useTarget 'release\larp.exe')"
