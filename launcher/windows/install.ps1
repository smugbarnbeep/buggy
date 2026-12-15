# Puts this repository's launcher window and its translations into an unpacked larp-amd package (the folder
# that holds launcher.cmd and bin\). What it copies:
#   launcher\windows\launcher2.ps1         -> <package>\bin\launcher2.ps1
#   launcher\windows\launcher-options.json -> <package>\bin\launcher-options.json
#   locales\launcher\*.json                -> <package>\bin\locales\
# The package's own launcher2.ps1 and launcher-options.json are kept once beside them, as *.before-translation.
# "Check for updates" in the launcher puts the release's English launcher back: run this again after an update.
#
#   powershell -ExecutionPolicy Bypass -File launcher\windows\install.ps1 -Package F:\larp-run
param([Parameter(Mandatory = $true)][string]$Package)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$bin = Join-Path $Package 'bin'
if (-not (Test-Path (Join-Path $bin 'launcher2.ps1'))) { throw "$Package is not an unpacked larp-amd package (no bin\launcher2.ps1)" }
foreach ($name in 'launcher2.ps1', 'launcher-options.json') {
    $kept = Join-Path $bin "$name.before-translation"
    if (-not (Test-Path $kept)) { Copy-Item -LiteralPath (Join-Path $bin $name) -Destination $kept }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination (Join-Path $bin $name) -Force
}
$to = Join-Path $bin 'locales'
New-Item -ItemType Directory -Force $to | Out-Null
Copy-Item -Path (Join-Path $repo 'locales\launcher\*.json') -Destination $to -Force
Write-Host "launcher and translations copied into $bin"
